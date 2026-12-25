//! FTP drop transport (`feature = "ftp"`).
//!
//! Plain FTP over Tokio with passive data connections and binary transfer
//! type. For encrypted transfer use the SFTP transport; explicit FTPS is not
//! yet supported.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use suppaftp::tokio::AsyncFtpStream;
use suppaftp::types::FileType;
use suppaftp::{FtpError, Status};
use tokio::io::AsyncReadExt;

use crate::{BatchError, FileEntry, FileTransport};

/// Connection parameters for [`FtpTransport`].
#[derive(Clone)]
pub struct FtpConfig {
    /// Server address as `host:port`.
    pub addr: String,
    /// Login username.
    pub username: String,
    /// Login password.
    pub password: String,
    /// TCP connect timeout.
    pub connect_timeout: Duration,
    /// Per-operation timeout for protocol commands and transfers
    /// (`None` waits forever). Defaults to
    /// [`DEFAULT_COMMAND_TIMEOUT`](crate::DEFAULT_COMMAND_TIMEOUT).
    pub command_timeout: Option<Duration>,
    /// Refuse downloads larger than this. Defaults to
    /// [`DEFAULT_MAX_FILE_BYTES`](crate::DEFAULT_MAX_FILE_BYTES).
    pub max_file_bytes: u64,
}

// The password must never leak into logs via `{:?}`.
impl std::fmt::Debug for FtpConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FtpConfig")
            .field("addr", &self.addr)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("connect_timeout", &self.connect_timeout)
            .field("command_timeout", &self.command_timeout)
            .field("max_file_bytes", &self.max_file_bytes)
            .finish()
    }
}

impl FtpConfig {
    /// Connect to `addr` (`host:port`) with the given credentials, a 10s
    /// connect timeout, and default command timeout and size caps.
    pub fn new(addr: &str, username: &str, password: &str) -> Self {
        Self {
            addr: addr.to_string(),
            username: username.to_string(),
            password: password.to_string(),
            connect_timeout: Duration::from_secs(10),
            command_timeout: Some(crate::DEFAULT_COMMAND_TIMEOUT),
            max_file_bytes: crate::DEFAULT_MAX_FILE_BYTES,
        }
    }

    /// Override the TCP connect timeout.
    pub fn with_connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    /// Override the per-operation timeout (`None` waits forever).
    pub fn with_command_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.command_timeout = timeout;
        self
    }

    /// Refuse downloads larger than `limit` bytes.
    pub fn with_max_file_bytes(mut self, limit: u64) -> Self {
        self.max_file_bytes = limit;
        self
    }
}

/// FTP [`FileTransport`].
///
/// Holds one control connection; data connections are opened per transfer.
/// Uploads go to a temp name and are renamed into place so pollers never see
/// half-written files. Missing files/directories (FTP 550) behave like the
/// filesystem transport: `list` on a missing dir is empty, `delete` of a
/// missing file succeeds (550 for a file that is still listed is an error), `get`/`rename` of a missing file is invalid.
pub struct FtpTransport {
    config: FtpConfig,
    stream: Option<AsyncFtpStream>,
    /// The reply to every command has been read. A command that timed out
    /// or was cancelled leaves its reply on the connection, where the next
    /// command would take it for its own.
    in_step: bool,
    /// Closed by the caller, so not to be connected again.
    closed: bool,
}

/// Run one command on the control connection, within the command timeout.
macro_rules! command {
    ($transport:expr, $($call:tt)+) => {{
        let transport: &mut FtpTransport = &mut *$transport;
        let timeout = transport.config.command_timeout;
        let result = match transport.stream().await {
            Ok(stream) => crate::timed(timeout, stream.$($call)+).await,
            Err(e) => Err(e),
        };
        transport.settle(&result);
        result
    }};
}

/// Disambiguates staging names across same-process transports sharing one
/// clock tick (per-instance counters all restart at 0 and collide).
static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

impl FtpTransport {
    /// Log in and select binary transfer type.
    pub async fn connect(config: FtpConfig) -> Result<Self, BatchError> {
        let mut transport = Self {
            config,
            stream: None,
            in_step: false,
            closed: false,
        };
        transport.reconnect().await?;
        Ok(transport)
    }

    /// Replace the control connection. The old one goes first: it must not
    /// be used again if this fails, and servers limit connections.
    async fn reconnect(&mut self) -> Result<(), BatchError> {
        self.in_step = false;
        self.stream = None;
        let connect_timeout = self.config.connect_timeout;
        let addrs =
            tokio::time::timeout(connect_timeout, tokio::net::lookup_host(&self.config.addr))
                .await
                .map_err(|_| BatchError::Timeout(connect_timeout))?
                .map_err(FtpError::ConnectionError)
                .map_err(BatchError::from)?;
        // Each address in turn: a host often has one that does not answer.
        let mut connected = Err(FtpError::ConnectionError(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("could not resolve '{}'", self.config.addr),
        )));
        for addr in addrs {
            connected = AsyncFtpStream::connect_timeout(addr, connect_timeout).await;
            if connected.is_ok() {
                break;
            }
        }
        let mut stream = connected?;
        let timeout = self.config.command_timeout;
        crate::timed(
            timeout,
            stream.login(&self.config.username, &self.config.password),
        )
        .await?;
        crate::timed(timeout, stream.transfer_type(FileType::Binary)).await?;
        self.stream = Some(stream);
        self.in_step = true;
        Ok(())
    }

    /// The control connection, for one command: a new one if a reply is
    /// outstanding on the old. It counts as out of step until
    /// [`settle`](Self::settle), so a cancelled command is covered too.
    async fn stream(&mut self) -> Result<&mut AsyncFtpStream, BatchError> {
        if self.closed {
            return Err(BatchError::NotConnected);
        }
        if !self.in_step {
            self.reconnect().await?;
        }
        self.in_step = false;
        self.stream.as_mut().ok_or(BatchError::NotConnected)
    }

    /// Record whether the command that gave `result` got its reply. Any
    /// error but a refusal by the server leaves that open.
    fn settle<T>(&mut self, result: &Result<T, BatchError>) {
        self.in_step = self.stream.is_some()
            && matches!(
                result,
                Ok(_) | Err(BatchError::Ftp(FtpError::UnexpectedResponse(_)))
            );
    }

    /// Create parent directories one level at a time, ignoring "already
    /// exists" failures.
    async fn mkdir_p(&mut self, dir: &str) -> Result<(), BatchError> {
        let mut prefix = String::new();
        for part in crate::transport::clean_relative_parts(dir)? {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(&part);
            match command!(self, mkdir(&prefix)) {
                Ok(()) => {}
                Err(BatchError::Ftp(e)) if is_file_unavailable(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Single-round-trip listing via MLSD. Falls back to NLST when the
    /// server does not support it.
    async fn list_via_mlsd(&mut self, dir: Option<&str>) -> Result<Vec<FileEntry>, BatchError> {
        let lines = command!(self, mlsd(dir))?;
        Ok(parse_mlsd_entries(dir, &lines))
    }

    /// Legacy listing: NLST plus a CWD probe and SIZE/MDTM per file.
    /// Kept for servers without MLSD.
    ///
    /// NLST carries no type facts, so every entry is probed with CWD:
    /// success proves a directory and the entry is skipped. Without that
    /// check a subdirectory surfaces as an ordinary file that the poller
    /// download-fails on every poll forever (SIZE/MDTM answer for
    /// directories on some servers, so their failure cannot gate the
    /// probe).
    async fn list_via_nlst(&mut self, dir: Option<&str>) -> Result<Vec<FileEntry>, BatchError> {
        let names = match command!(self, nlst(dir)) {
            Ok(names) => names,
            Err(BatchError::Ftp(e)) if is_file_unavailable(&e) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        // CWD probes change the server's working directory; capture it
        // once so every probe can restore it. When PWD itself fails,
        // probing is skipped (degrading to the old list-everything shape
        // rather than breaking the listing).
        let home = command!(self, pwd()).ok();
        let mut entries = Vec::new();
        for name in names {
            // NLST may return bare names or full paths; only the final
            // segment belongs to this listing.
            let base = name.rsplit('/').next().unwrap_or(&name);
            if base.is_empty() || base == "." || base == ".." {
                continue;
            }
            // Skip before the SIZE/MDTM round trips below.
            if is_staged_upload(base) {
                continue;
            }
            let path = match dir {
                Some(d) => format!("{d}/{base}"),
                None => base.to_string(),
            };
            // Directories probe first: SIZE/MDTM may still answer for
            // them, so the probe cannot wait on those failing.
            if self.is_remote_dir(&path, home.as_deref()).await? {
                continue;
            }
            let size = command!(self, size(&path)).ok().map(|s| s as u64);
            let modified_ms = command!(self, mdtm(&path)).ok().and_then(utc_millis);
            entries.push(FileEntry {
                path,
                size,
                modified_ms,
            });
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(entries)
    }

    /// CWD probe: success proves `path` is a directory. A failed probe
    /// (a file, a race-deleted entry, a transient error) keeps the entry
    /// listed, so files stay consumable. The working directory is
    /// restored afterwards; when the restore fails the control
    /// connection is re-established so later commands still resolve
    /// against the login directory.
    async fn is_remote_dir(&mut self, path: &str, home: Option<&str>) -> Result<bool, BatchError> {
        let Some(home) = home else {
            return Ok(false);
        };
        if command!(self, cwd(path)).is_err() {
            return Ok(false);
        }
        if command!(self, cwd(home)).is_err() {
            self.reconnect().await?;
        }
        Ok(true)
    }
}

/// FTP 550 (file unavailable): missing file or directory.
fn is_file_unavailable(e: &FtpError) -> bool {
    matches!(
        e,
        FtpError::UnexpectedResponse(resp) if resp.status == Status::FileUnavailable
    )
}

/// True when the server answered MLSD with "unknown / not implemented"
/// (500/502/504, or a 202 shrug): the only case where falling back to
/// NLST is sound. Anything else (auth, connection, ...) must propagate
/// instead of being masked by the fallback.
fn is_unsupported_command(e: &FtpError) -> bool {
    matches!(
        e,
        FtpError::UnexpectedResponse(resp) if matches!(
            resp.status,
            Status::BadCommand
                | Status::NotImplemented
                | Status::NotImplementedParameter
                | Status::CommandNotImplemented
        )
    )
}

/// Clean a transport path the way the SFTP transport resolves every op:
/// `/`-separated, relative, `..` and absolute paths rejected.
fn clean_remote(path: &str) -> Result<String, BatchError> {
    Ok(crate::transport::clean_relative_parts(path)?.join("/"))
}

/// Staging name for an upload: a sibling of `path` carrying the `.tmp-`
/// prefix, so pollers skip it via [`is_staged_upload`] (the same skip
/// convention the filesystem transport uses). The pid, clock nanos, and a
/// process-wide counter keep names unique across concurrent puts from any
/// same-process transport, so two uploads never interleave into one file.
fn staging_temp_name(path: &str) -> String {
    let (parent, base) = match path.rsplit_once('/') {
        Some((parent, base)) => (parent, base),
        None => ("", path),
    };
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let counter = STAGING_COUNTER.fetch_add(1, Ordering::SeqCst);
    if parent.is_empty() {
        format!(".tmp-{pid}-{nanos}-{counter}-{base}")
    } else {
        format!("{parent}/.tmp-{pid}-{nanos}-{counter}-{base}")
    }
}

/// True for staged-upload names, which listings must hide from pollers.
///
/// Current staging names carry the `.tmp-` prefix (see
/// [`staging_temp_name`]); `{name}.tmp-{pid}-{counter}` covers crash
/// leftovers staged by older versions.
fn is_staged_upload(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or(path);
    if base.starts_with(".tmp-") {
        return true;
    }
    match base.rsplit_once(".tmp-") {
        Some((_, suffix)) => {
            let mut chunks = suffix.split('-');
            matches!(
                (chunks.next(), chunks.next(), chunks.next()),
                (Some(a), Some(b), None)
                    if !a.is_empty()
                        && !b.is_empty()
                        && a.bytes().all(|c| c.is_ascii_digit())
                        && b.bytes().all(|c| c.is_ascii_digit())
            )
        }
        None => false,
    }
}

/// Parse MLSD lines into entries, skipping directories and unparseable
/// lines. A missing `modify` fact parses as the Unix epoch, which is
/// reported as unknown rather than as a bogus 1970 timestamp.
fn parse_mlsd_entries(dir: Option<&str>, lines: &[String]) -> Vec<FileEntry> {
    use suppaftp::list::ListParser;

    let mut entries = Vec::new();
    for line in lines {
        let Ok(file) = ListParser::parse_mlsd(line) else {
            continue;
        };
        if !file.is_file() {
            continue;
        }
        if is_staged_upload(file.name()) {
            continue;
        }
        let path = match dir {
            Some(d) => format!("{d}/{}", file.name()),
            None => file.name().to_string(),
        };
        let modified_ms = file
            .modified()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_millis() as u64)
            .filter(|ms| *ms > 0);
        entries.push(FileEntry {
            path,
            size: Some(file.size() as u64),
            modified_ms,
        });
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries
}

impl FileTransport for FtpTransport {
    async fn list(&mut self, dir: &str) -> Result<Vec<FileEntry>, BatchError> {
        let cleaned = clean_remote(dir)?;
        let dir = if cleaned.is_empty() {
            None
        } else {
            Some(cleaned.as_str())
        };
        match self.list_via_mlsd(dir).await {
            Ok(entries) => Ok(entries),
            // Missing dir behaves like the filesystem transport; servers
            // without MLSD fall back to NLST.
            Err(BatchError::Ftp(e)) if is_file_unavailable(&e) => Ok(Vec::new()),
            Err(BatchError::Ftp(e)) if is_unsupported_command(&e) => self.list_via_nlst(dir).await,
            Err(e) => Err(e),
        }
    }

    async fn get(&mut self, path: &str) -> Result<Vec<u8>, BatchError> {
        let remote = clean_remote(path)?;
        let timeout = self.config.command_timeout;
        let limit = self.config.max_file_bytes;
        // Refuse huge files before RETR when the server reports a size.
        if let Ok(size) = command!(self, size(&remote))
            && size as u64 > limit
        {
            return Err(BatchError::TooLarge {
                path: path.to_string(),
                limit,
            });
        }
        let download = match command!(self, retr_as_stream(&remote)) {
            Ok(s) => s,
            Err(BatchError::Ftp(e)) if is_file_unavailable(&e) => {
                return Err(BatchError::Invalid(format!("no such file: '{path}'")));
            }
            Err(e) => return Err(e),
        };
        // The completion reply is outstanding until `finish` has read it.
        self.in_step = false;
        // Cap the read as well: SIZE may be unsupported or lie.
        let mut capped = download.take(limit.saturating_add(1));
        let mut buf = Vec::new();
        crate::timed(timeout, async {
            capped
                .read_to_end(&mut buf)
                .await
                .map_err(FtpError::ConnectionError)
        })
        .await?;
        let download = capped.into_inner();
        if buf.len() as u64 > limit {
            // Drain the completion reply (if any) before reporting.
            let finished = crate::timed(timeout, download.finish()).await;
            self.settle(&finished);
            return Err(BatchError::TooLarge {
                path: path.to_string(),
                limit,
            });
        }
        // Some servers accept RETR and report the missing file (550) only in
        // the transfer completion reply.
        let finished = crate::timed(timeout, download.finish()).await;
        self.settle(&finished);
        finished.map_err(|e| {
            if let BatchError::Ftp(inner) = &e
                && is_file_unavailable(inner)
            {
                BatchError::Invalid(format!("no such file: '{path}'"))
            } else {
                e
            }
        })?;
        Ok(buf)
    }

    async fn put(&mut self, path: &str, data: &[u8]) -> Result<(), BatchError> {
        let parts = crate::transport::clean_relative_parts(path)?;
        if parts.is_empty() {
            return Err(BatchError::Invalid("empty path".to_string()));
        }
        if parts.len() > 1 {
            let parent = parts[..parts.len() - 1].join("/");
            self.mkdir_p(&parent).await?;
        }
        let remote = parts.join("/");
        let temp = staging_temp_name(&remote);
        let mut cursor = std::io::Cursor::new(data);
        if let Err(e) = command!(self, put_file(&temp, &mut cursor)) {
            let _ = command!(self, rm(&temp));
            return Err(e);
        }
        if let Err(e) = command!(self, rename(temp.as_str(), &remote)) {
            let _ = command!(self, rm(&temp));
            return Err(e);
        }
        Ok(())
    }

    async fn delete(&mut self, path: &str) -> Result<(), BatchError> {
        let remote = clean_remote(path)?;
        match command!(self, rm(&remote)) {
            Ok(()) => Ok(()),
            // 550 is the reply for a missing file, and for one that may not
            // be deleted.
            Err(BatchError::Ftp(e)) if is_file_unavailable(&e) => {
                let parent = remote.rsplit_once('/').map_or("", |(parent, _)| parent);
                if self.list(parent).await?.iter().any(|f| f.path == remote) {
                    return Err(e.into());
                }
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    async fn rename(&mut self, from: &str, to: &str) -> Result<(), BatchError> {
        let from_remote = clean_remote(from)?;
        let parts = crate::transport::clean_relative_parts(to)?;
        // Like MemTransport: an empty cleaned destination is Invalid.
        if parts.is_empty() {
            return Err(BatchError::Invalid("empty path".to_string()));
        }
        if parts.len() > 1 {
            let parent = parts[..parts.len() - 1].join("/");
            self.mkdir_p(&parent).await?;
        }
        let to_remote = parts.join("/");
        match command!(self, rename(&from_remote, &to_remote)) {
            Ok(()) => Ok(()),
            Err(BatchError::Ftp(e)) if is_file_unavailable(&e) => {
                Err(BatchError::Invalid(format!("no such file: '{from}'")))
            }
            Err(e) => Err(e),
        }
    }

    async fn close(&mut self) -> Result<(), BatchError> {
        self.closed = true;
        if let Some(mut stream) = self.stream.take() {
            // With a reply outstanding, QUIT has none to wait for.
            if self.in_step {
                crate::timed(self.config.command_timeout, stream.quit()).await?;
            }
        }
        Ok(())
    }
}

/// Milliseconds since the epoch of an `MDTM` reply, which is in UTC
/// (RFC 3659). Not known for a time before the epoch.
fn utc_millis(time: jiff::civil::DateTime) -> Option<u64> {
    let timestamp = jiff::tz::TimeZone::UTC.to_timestamp(time).ok()?;
    timestamp.as_millisecond().try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_password() {
        let config = FtpConfig::new("host:21", "user", "s3cr3t-pw");
        let debug = format!("{config:?}");
        assert!(!debug.contains("s3cr3t-pw"), "leaked: {debug}");
        assert!(debug.contains("host:21"));
        assert!(debug.contains("user"));
        assert!(debug.contains("<redacted>"));
    }

    #[test]
    fn defaults_carry_size_cap_and_command_timeout() {
        let config = FtpConfig::new("host:21", "u", "p");
        assert_eq!(config.max_file_bytes, crate::DEFAULT_MAX_FILE_BYTES);
        assert_eq!(config.command_timeout, Some(crate::DEFAULT_COMMAND_TIMEOUT));
        let config = config.with_max_file_bytes(1024).with_command_timeout(None);
        assert_eq!(config.max_file_bytes, 1024);
        assert_eq!(config.command_timeout, None);
    }

    #[test]
    fn mdtm_times_are_utc() {
        assert_eq!(
            utc_millis(jiff::civil::date(2024, 1, 1).at(12, 0, 0, 0)),
            Some(1_704_110_400_000)
        );
        assert_eq!(
            utc_millis(jiff::civil::date(1969, 1, 1).at(0, 0, 0, 0)),
            None
        );
    }

    #[test]
    fn mlsd_lines_parse_to_entries() {
        let lines = vec![
            "type=file;size=57;modify=20240101120000; a.hl7".to_string(),
            "type=dir;modify=20240101120000; subdir".to_string(),
            "type=bogus;size=7; nope.hl7".to_string(),
        ];
        let entries = parse_mlsd_entries(Some("inbox"), &lines);
        // Only the file survives; dirs and unparseable lines are skipped.
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "inbox/a.hl7");
        assert_eq!(entries[0].size, Some(57));
        assert!(entries[0].modified_ms == Some(1_704_110_400_000));
    }

    #[test]
    fn mlsd_without_modify_reports_unknown_time() {
        let lines = vec!["type=file;size=3; b.hl7".to_string()];
        let entries = parse_mlsd_entries(None, &lines);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "b.hl7");
        assert_eq!(entries[0].modified_ms, None);
    }

    #[test]
    fn mlsd_listing_hides_staged_uploads() {
        let lines = vec![
            "type=file;size=57;modify=20240101120000; a.hl7".to_string(),
            // In-progress staged upload (current naming).
            "type=file;size=12;modify=20240101120000; .tmp-123-1-b.hl7".to_string(),
            // Crash leftover staged by an older version (legacy naming).
            "type=file;size=12;modify=20240101120000; b.hl7.tmp-123-1".to_string(),
        ];
        let entries = parse_mlsd_entries(Some("inbox"), &lines);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "inbox/a.hl7");
    }

    #[test]
    fn remote_paths_are_cleaned_like_sftp() {
        assert_eq!(clean_remote("inbox/a.hl7").unwrap(), "inbox/a.hl7");
        assert_eq!(clean_remote("inbox\\a.hl7").unwrap(), "inbox/a.hl7");
        assert_eq!(clean_remote("inbox/./a.hl7").unwrap(), "inbox/a.hl7");
        assert_eq!(clean_remote("").unwrap(), "");
        assert!(clean_remote("../evil").is_err());
        assert!(clean_remote("a/../../evil").is_err());
        assert!(clean_remote("/abs/path.hl7").is_err());
    }

    #[test]
    fn only_unsupported_command_errors_fall_back_to_nlst() {
        use suppaftp::types::Response;

        let unexpected = |status| {
            FtpError::UnexpectedResponse(Response {
                status,
                body: Vec::new(),
            })
        };
        // Unknown / not implemented: fall back.
        for status in [
            Status::BadCommand,
            Status::NotImplemented,
            Status::NotImplementedParameter,
            Status::CommandNotImplemented,
        ] {
            assert!(is_unsupported_command(&unexpected(status)), "{status:?}");
        }
        // Auth, missing files, and transport failures: propagate.
        for status in [
            Status::NotLoggedIn,
            Status::InvalidCredentials,
            Status::FileUnavailable,
            Status::CannotOpenDataConnection,
        ] {
            assert!(!is_unsupported_command(&unexpected(status)), "{status:?}");
        }
        assert!(!is_unsupported_command(&FtpError::BadResponse));
        assert!(!is_unsupported_command(&FtpError::ConnectionError(
            std::io::Error::new(std::io::ErrorKind::BrokenPipe, "gone")
        )));
    }

    #[test]
    fn staged_upload_names_are_detected() {
        // Current staging names: `.tmp-{pid}-{nanos}-{counter}-{file}`.
        assert!(is_staged_upload("inbox/.tmp-123-1-a.hl7"));
        assert!(is_staged_upload(".tmp-123-1-a.hl7"));
        // Filesystem-style leftovers share the prefix.
        assert!(is_staged_upload("inbox/.tmp-123-456"));
        // Legacy staging names: `{file}.tmp-{pid}-{counter}`.
        assert!(is_staged_upload("inbox/b.hl7.tmp-123-1"));
        // Ordinary files are never hidden.
        assert!(!is_staged_upload("inbox/a.hl7"));
        assert!(!is_staged_upload("report.tmp-backup.hl7"));
        assert!(!is_staged_upload("inbox/x.tmp-1-2-3"));
        // The `.tmp-` prefix hides unconditionally, matching the filesystem
        // transport's convention exactly.
        assert!(is_staged_upload("inbox/.tmp-notes.hl7"));
    }

    #[test]
    fn two_instances_must_not_share_staging_names() {
        // Two same-process instances staging concurrent puts must never
        // pick the same temp name, or their bytes interleave into one
        // file while both puts report Ok.
        let names: Vec<_> = (0..64).map(|_| staging_temp_name("inbox/a.hl7")).collect();
        let unique: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "staging names collided");
    }

    #[test]
    fn staging_temp_name_is_a_hidden_sibling() {
        let pid = std::process::id();
        for temp in [staging_temp_name("inbox/a.hl7"), staging_temp_name("a.hl7")] {
            let base = temp.rsplit('/').next().unwrap();
            assert!(base.starts_with(&format!(".tmp-{pid}-")), "{temp}");
            assert!(base.ends_with("-a.hl7"), "{temp}");
            // Everything `put` stages must be invisible to `list`.
            assert!(is_staged_upload(&temp));
        }
        assert!(staging_temp_name("inbox/a.hl7").starts_with("inbox/"));
    }

    #[tokio::test]
    async fn list_hides_staged_uploads_end_to_end() {
        use libunftp::ServerBuilder;
        use libunftp::auth::AnonymousAuthenticator;
        use unftp_sbe_fs::Filesystem;

        let dir = std::env::temp_dir().join(format!(
            "vyna-ftp-staged-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        tokio::fs::create_dir_all(dir.join("inbox")).await.unwrap();
        // A finished file plus staged-upload leftovers (current and legacy
        // naming) planted as a crashed uploader would leave them.
        std::fs::write(dir.join("inbox/a.hl7"), "MSH").unwrap();
        std::fs::write(dir.join("inbox/.tmp-123-1-b.hl7"), "partial").unwrap();
        std::fs::write(dir.join("inbox/b.hl7.tmp-123-1"), "partial").unwrap();

        let root = dir.clone();
        let server = ServerBuilder::new(Box::new(move || Filesystem::new(root.clone()).unwrap()))
            .authenticator(std::sync::Arc::new(AnonymousAuthenticator))
            .greeting("vyna staged test")
            .passive_ports(33000..=33009)
            .build()
            .unwrap();
        let probe = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = probe.local_addr().unwrap();
        drop(probe);
        tokio::spawn(async move {
            server.listen(addr.to_string()).await.unwrap();
        });
        for _ in 0..100 {
            if tokio::net::TcpStream::connect(addr).await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let config = FtpConfig::new(&addr.to_string(), "anonymous", "test");
        let mut ftp = FtpTransport::connect(config).await.unwrap();
        let listed: Vec<_> = ftp
            .list("inbox")
            .await
            .unwrap()
            .iter()
            .map(|e| e.path.clone())
            .collect();
        assert_eq!(listed, ["inbox/a.hl7"]);

        // A real upload still lands visibly and leaves no temp behind.
        ftp.put("inbox/c.hl7", b"MSH").await.unwrap();
        assert_eq!(ftp.list("inbox").await.unwrap().len(), 2);

        ftp.close().await.unwrap();
        tokio::fs::remove_dir_all(&dir).await.unwrap();
    }

    #[tokio::test]
    async fn nlst_fallback_skips_subdirectories() {
        use libunftp::ServerBuilder;
        use libunftp::auth::AnonymousAuthenticator;
        use unftp_sbe_fs::Filesystem;

        let dir = std::env::temp_dir().join(format!(
            "vyna-ftp-nlstdir-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        tokio::fs::create_dir_all(dir.join("inbox/sub"))
            .await
            .unwrap();
        std::fs::write(dir.join("inbox/a.hl7"), "MSH").unwrap();

        let root = dir.clone();
        let server = ServerBuilder::new(Box::new(move || Filesystem::new(root.clone()).unwrap()))
            .authenticator(std::sync::Arc::new(AnonymousAuthenticator))
            .greeting("vyna nlst test")
            .passive_ports(33100..=33109)
            .build()
            .unwrap();
        let probe = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = probe.local_addr().unwrap();
        drop(probe);
        tokio::spawn(async move {
            server.listen(addr.to_string()).await.unwrap();
        });
        for _ in 0..100 {
            if tokio::net::TcpStream::connect(addr).await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let config = FtpConfig::new(&addr.to_string(), "anonymous", "test");
        let mut ftp = FtpTransport::connect(config).await.unwrap();
        // NLST carries no type facts: without a directory check the
        // subdir surfaces as a size-None file that the poller would
        // download-fail on every poll forever. (libunftp speaks MLSD,
        // so the fallback is exercised directly.)
        let listed = ftp.list_via_nlst(Some("inbox")).await.unwrap();
        assert_eq!(
            listed.iter().map(|e| e.path.clone()).collect::<Vec<_>>(),
            ["inbox/a.hl7"]
        );
        assert_eq!(listed[0].size, Some(3));
        // Grounds the forever-retry: RETR on the skipped subdir fails,
        // so listing it would download-fail on every poll without
        // settling (poll errors are retried, never quarantined).
        assert!(ftp.get("inbox/sub").await.is_err());

        ftp.close().await.unwrap();
        tokio::fs::remove_dir_all(&dir).await.unwrap();
    }

    /// A transport with no connection: path validation must fire before
    /// any I/O is attempted.
    fn disconnected() -> FtpTransport {
        FtpTransport {
            config: FtpConfig::new("127.0.0.1:1", "u", "p"),
            stream: None,
            in_step: false,
            closed: false,
        }
    }

    #[tokio::test]
    async fn ops_reject_escape_paths_before_touching_the_wire() {
        let mut ftp = disconnected();
        // SFTP normalizes every op; FTP must too, so `..` escapes and
        // absolute paths fail validation instead of reaching the wire.
        assert!(matches!(
            ftp.get("../evil").await,
            Err(BatchError::Invalid(_))
        ));
        assert!(matches!(
            ftp.delete("a/../../evil").await,
            Err(BatchError::Invalid(_))
        ));
        assert!(matches!(
            ftp.rename("../a", "b").await,
            Err(BatchError::Invalid(_))
        ));
        assert!(matches!(
            ftp.rename("a", "../b").await,
            Err(BatchError::Invalid(_))
        ));
        assert!(matches!(
            ftp.list("../evil").await,
            Err(BatchError::Invalid(_))
        ));
        assert!(matches!(
            ftp.get("/abs/path.hl7").await,
            Err(BatchError::Invalid(_))
        ));
    }

    #[tokio::test]
    async fn rename_rejects_empty_destination() {
        // No connection: the empty-path check must fire before any I/O,
        // mirroring MemTransport's Invalid("empty path").
        let mut ftp = disconnected();
        match ftp.rename("inbox/a.hl7", "").await {
            Err(BatchError::Invalid(msg)) => assert_eq!(msg, "empty path"),
            other => panic!("rename to empty path gave {other:?}"),
        }
    }

    #[tokio::test]
    async fn mlsd_auth_failure_is_not_masked_by_nlst_fallback() {
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        // Scripted server: login works, MLSD answers 530 (auth failure),
        // NLST would answer 550 (empty). Falling back would mask the 530
        // as an empty listing.
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_srv = seen.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = socket.into_split();
            let mut lines = BufReader::new(reader).lines();
            writer.write_all(b"220 fake\r\n").await.unwrap();
            // Held so the data ports stay open until the session ends.
            let mut data_ports: Vec<tokio::net::TcpListener> = Vec::new();
            while let Some(line) = lines.next_line().await.unwrap() {
                let verb = line
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_ascii_uppercase();
                seen_srv.lock().unwrap().push(verb.clone());
                match verb.as_str() {
                    "USER" => writer.write_all(b"331 need password\r\n").await.unwrap(),
                    "PASS" => writer.write_all(b"230 logged in\r\n").await.unwrap(),
                    "TYPE" => writer.write_all(b"200 binary\r\n").await.unwrap(),
                    "PASV" => {
                        let data = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                        let port = data.local_addr().unwrap().port();
                        data_ports.push(data);
                        let reply = format!(
                            "227 Entering Passive Mode (127,0,0,1,{},{})\r\n",
                            port / 256,
                            port % 256
                        );
                        writer.write_all(reply.as_bytes()).await.unwrap();
                    }
                    "MLSD" => writer.write_all(b"530 Not logged in.\r\n").await.unwrap(),
                    "NLST" => writer.write_all(b"550 No files.\r\n").await.unwrap(),
                    "QUIT" => {
                        writer.write_all(b"221 bye\r\n").await.unwrap();
                        break;
                    }
                    _ => writer.write_all(b"502 nah\r\n").await.unwrap(),
                }
            }
        });

        let config = FtpConfig::new(&addr.to_string(), "u", "p");
        let mut ftp = FtpTransport::connect(config).await.unwrap();
        let result = ftp.list("inbox").await;
        assert!(
            matches!(result, Err(BatchError::Ftp(_))),
            "the 530 must surface, got {result:?}"
        );
        // Drop the guard before `close()`: the server task locks the same
        // mutex to record QUIT, and holding it across an await deadlocks
        // the test runtime.
        {
            let seen = seen.lock().unwrap();
            assert!(seen.contains(&"MLSD".to_string()));
            assert!(
                !seen.iter().any(|v| v == "NLST"),
                "must not fall back to NLST on auth errors: {seen:?}"
            );
        }
        let _ = ftp.close().await;
    }

    #[tokio::test]
    async fn hanging_server_hits_command_timeout() {
        use tokio::io::AsyncWriteExt;

        // Fake server: greeting, then silence. Login must time out
        // instead of hanging on the missing USER reply.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.write_all(b"220 fake\r\n").await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let config = FtpConfig::new(&addr.to_string(), "u", "p")
            .with_connect_timeout(Duration::from_secs(5))
            .with_command_timeout(Some(Duration::from_millis(200)));
        let start = std::time::Instant::now();
        let result = FtpTransport::connect(config).await;
        assert!(start.elapsed() < Duration::from_secs(10));
        match result {
            Err(BatchError::Timeout(_)) => {}
            Err(e) => panic!("unexpected error: {e:?}"),
            Ok(_) => panic!("expected a timeout, got a connection"),
        }
    }

    #[tokio::test]
    async fn a_late_reply_is_not_taken_for_the_next_command() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        // Deleting `slow` succeeds after the client has given up; deleting
        // `busy` fails. Read off the same connection, the late reply says
        // that `busy` was deleted.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let (reader, mut writer) = socket.into_split();
                    let mut lines = BufReader::new(reader).lines();
                    let _ = writer.write_all(b"220 fake\r\n").await;
                    while let Ok(Some(line)) = lines.next_line().await {
                        let reply: &[u8] = match line.as_str() {
                            "DELE slow" => {
                                tokio::time::sleep(Duration::from_millis(600)).await;
                                b"250 deleted\r\n"
                            }
                            "DELE busy" => b"450 busy\r\n",
                            l if l.starts_with("USER") => b"331 password\r\n",
                            l if l.starts_with("PASS") => b"230 in\r\n",
                            l if l.starts_with("TYPE") => b"200 binary\r\n",
                            _ => b"502 no\r\n",
                        };
                        if writer.write_all(reply).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });

        let config = FtpConfig::new(&addr.to_string(), "u", "p")
            .with_command_timeout(Some(Duration::from_millis(400)));
        let mut ftp = FtpTransport::connect(config).await.unwrap();
        assert!(matches!(
            ftp.delete("slow").await,
            Err(BatchError::Timeout(_))
        ));
        let result = ftp.delete("busy").await;
        assert!(matches!(result, Err(BatchError::Ftp(_))), "got {result:?}");

        // Closed by the caller: stays closed.
        let _ = ftp.close().await;
        assert!(matches!(
            ftp.delete("busy").await,
            Err(BatchError::NotConnected)
        ));
    }
    #[tokio::test]
    async fn a_refused_login_does_not_bring_the_old_connection_back() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        // As above, but the server refuses the second login.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut connection = 0;
            while let Ok((socket, _)) = listener.accept().await {
                connection += 1;
                let login: &[u8] = if connection == 2 {
                    b"530 not now\r\n"
                } else {
                    b"230 in\r\n"
                };
                tokio::spawn(async move {
                    let (reader, mut writer) = socket.into_split();
                    let mut lines = BufReader::new(reader).lines();
                    let _ = writer.write_all(b"220 fake\r\n").await;
                    while let Ok(Some(line)) = lines.next_line().await {
                        let reply: &[u8] = match line.as_str() {
                            "DELE slow" => {
                                tokio::time::sleep(Duration::from_millis(600)).await;
                                b"250 deleted\r\n"
                            }
                            "DELE busy" => b"450 busy\r\n",
                            l if l.starts_with("USER") => b"331 password\r\n",
                            l if l.starts_with("PASS") => login,
                            l if l.starts_with("TYPE") => b"200 binary\r\n",
                            _ => b"502 no\r\n",
                        };
                        if writer.write_all(reply).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });

        let status = |result: Result<(), BatchError>| match result {
            Err(BatchError::Ftp(FtpError::UnexpectedResponse(response))) => response.status,
            other => panic!("got {other:?}"),
        };
        let config = FtpConfig::new(&addr.to_string(), "u", "p")
            .with_command_timeout(Some(Duration::from_millis(400)));
        let mut ftp = FtpTransport::connect(config).await.unwrap();
        assert!(matches!(
            ftp.delete("slow").await,
            Err(BatchError::Timeout(_))
        ));
        assert_eq!(status(ftp.delete("busy").await), Status::NotLoggedIn);
        // The third login is accepted, and `busy` is still busy.
        assert_eq!(
            status(ftp.delete("busy").await),
            Status::RequestFileActionIgnored
        );
    }
}
