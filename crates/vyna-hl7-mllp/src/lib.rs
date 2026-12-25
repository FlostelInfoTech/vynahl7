//! MLLP (Minimal Lower Layer Protocol) support
//!
//! MLLP is a simple framing protocol used for transmitting HL7 messages over TCP.
//! Format: \<VT\>message\<FS\>\<CR\>
//! - VT (Vertical Tab): 0x0B - Start of block
//! - FS (File Separator): 0x1C - End of block
//! - CR (Carriage Return): 0x0D - End of message

// Streaming codec (tokio_util Framed support)
pub mod codec;

// Message routing
pub mod router;

// Connection pooling
pub mod pool;

// TLS/mTLS support (optional)
#[cfg(feature = "tls")]
pub mod tls;

// Testing utilities (optional)
#[cfg(feature = "testing")]
pub mod testing;

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf, ReadHalf, WriteHalf},
    net::{TcpListener, TcpStream},
};
use vyna_hl7_core::{
    charset::CharacterSet,
    error::{Error, Result},
    message::Message,
};
use vyna_hl7_parser::parse_message;

#[cfg(feature = "tls")]
use rustls::pki_types::ServerName;
#[cfg(feature = "tls")]
use tokio_rustls::{TlsAcceptor, TlsConnector};

// Stream wrapper to support both plain TCP and TLS
enum MllpStream {
    Plain(TcpStream),
    #[cfg(feature = "tls")]
    TlsClient(tokio_rustls::client::TlsStream<TcpStream>),
    #[cfg(feature = "tls")]
    TlsServer(tokio_rustls::server::TlsStream<TcpStream>),
}

impl MllpStream {
    async fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            MllpStream::Plain(stream) => stream.read(buf).await,
            #[cfg(feature = "tls")]
            MllpStream::TlsClient(stream) => stream.read(buf).await,
            #[cfg(feature = "tls")]
            MllpStream::TlsServer(stream) => stream.read(buf).await,
        }
    }

    /// Whether the peer has neither closed the connection nor sent anything,
    /// as far as is known now. Does not wait.
    fn is_quiet(&mut self) -> bool {
        use std::task::{Context, Waker};
        use tokio::io::{AsyncRead, ReadBuf};

        let mut byte = [0u8; 1];
        let mut buf = ReadBuf::new(&mut byte);
        let mut cx = Context::from_waker(Waker::noop());
        match self {
            MllpStream::Plain(stream) => std::pin::Pin::new(stream).poll_read(&mut cx, &mut buf),
            #[cfg(feature = "tls")]
            MllpStream::TlsClient(stream) => {
                std::pin::Pin::new(stream).poll_read(&mut cx, &mut buf)
            }
            #[cfg(feature = "tls")]
            MllpStream::TlsServer(stream) => {
                std::pin::Pin::new(stream).poll_read(&mut cx, &mut buf)
            }
        }
        .is_pending()
    }

    async fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
        match self {
            MllpStream::Plain(stream) => stream.write_all(buf).await,
            #[cfg(feature = "tls")]
            MllpStream::TlsClient(stream) => stream.write_all(buf).await,
            #[cfg(feature = "tls")]
            MllpStream::TlsServer(stream) => stream.write_all(buf).await,
        }
    }

    async fn flush(&mut self) -> std::io::Result<()> {
        match self {
            MllpStream::Plain(stream) => stream.flush().await,
            #[cfg(feature = "tls")]
            MllpStream::TlsClient(stream) => stream.flush().await,
            #[cfg(feature = "tls")]
            MllpStream::TlsServer(stream) => stream.flush().await,
        }
    }

    async fn shutdown(&mut self) -> std::io::Result<()> {
        match self {
            MllpStream::Plain(stream) => stream.shutdown().await,
            #[cfg(feature = "tls")]
            MllpStream::TlsClient(stream) => stream.shutdown().await,
            #[cfg(feature = "tls")]
            MllpStream::TlsServer(stream) => stream.shutdown().await,
        }
    }

    fn is_tls(&self) -> bool {
        match self {
            MllpStream::Plain(_) => false,
            #[cfg(feature = "tls")]
            MllpStream::TlsClient(_) => true,
            #[cfg(feature = "tls")]
            MllpStream::TlsServer(_) => true,
        }
    }

    /// Leaf certificate presented by the TLS peer, if any.
    ///
    /// On a server-side stream this is the mTLS client certificate; on a
    /// client-side stream it is the server certificate.
    #[cfg(feature = "tls")]
    fn peer_certificate(&self) -> Option<rustls::pki_types::CertificateDer<'static>> {
        let chain = match self {
            MllpStream::Plain(_) => return None,
            MllpStream::TlsClient(stream) => stream.get_ref().1.peer_certificates(),
            MllpStream::TlsServer(stream) => stream.get_ref().1.peer_certificates(),
        };
        chain.and_then(|chain| chain.first().cloned())
    }
}

// All variants wrap types that are `Unpin` (TcpStream, and tokio-rustls
// streams over TcpStream), so delegating through `Pin::new` is sound and
// `tokio::io::split` can be used on the enum directly.
impl AsyncRead for MllpStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            MllpStream::Plain(stream) => Pin::new(stream).poll_read(cx, buf),
            #[cfg(feature = "tls")]
            MllpStream::TlsClient(stream) => Pin::new(stream).poll_read(cx, buf),
            #[cfg(feature = "tls")]
            MllpStream::TlsServer(stream) => Pin::new(stream).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for MllpStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            MllpStream::Plain(stream) => Pin::new(stream).poll_write(cx, buf),
            #[cfg(feature = "tls")]
            MllpStream::TlsClient(stream) => Pin::new(stream).poll_write(cx, buf),
            #[cfg(feature = "tls")]
            MllpStream::TlsServer(stream) => Pin::new(stream).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            MllpStream::Plain(stream) => Pin::new(stream).poll_flush(cx),
            #[cfg(feature = "tls")]
            MllpStream::TlsClient(stream) => Pin::new(stream).poll_flush(cx),
            #[cfg(feature = "tls")]
            MllpStream::TlsServer(stream) => Pin::new(stream).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            MllpStream::Plain(stream) => Pin::new(stream).poll_shutdown(cx),
            #[cfg(feature = "tls")]
            MllpStream::TlsClient(stream) => Pin::new(stream).poll_shutdown(cx),
            #[cfg(feature = "tls")]
            MllpStream::TlsServer(stream) => Pin::new(stream).poll_shutdown(cx),
        }
    }
}

// Re-export pool types
pub use pool::{MllpPool, PoolConfig, PoolStats};

/// MLLP start-of-block marker: Vertical Tab (VT), `0x0B`
pub const START_OF_BLOCK: u8 = 0x0B;
/// MLLP end-of-block marker: File Separator (FS), `0x1C`
pub const END_OF_BLOCK: u8 = 0x1C;
/// MLLP frame terminator: Carriage Return (CR), `0x0D`
pub const CARRIAGE_RETURN: u8 = 0x0D;

/// Default maximum message size (10 MB)
/// This prevents DoS attacks via unbounded buffer growth
pub const DEFAULT_MAX_MESSAGE_SIZE: usize = 10 * 1024 * 1024;

/// Default read timeout (30 seconds)
pub const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Default write timeout (30 seconds)
pub const DEFAULT_WRITE_TIMEOUT: Duration = Duration::from_secs(30);

/// Default connection timeout (10 seconds)
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Hook called on each accepted TCP stream before any TLS handshake.
///
/// The hook receives the raw [`TcpStream`] so the caller can apply socket
/// options (e.g. TCP keep-alive via `socket2::SockRef`). An error fails
/// the accept.
pub type PostAcceptHook = Arc<dyn Fn(&TcpStream) -> Result<()> + Send + Sync>;

/// Configuration for MLLP client and server
#[derive(Clone)]
pub struct MllpConfig {
    /// Maximum message size in bytes (default: 10 MB)
    pub max_message_size: usize,
    /// Read timeout (default: 30 seconds)
    pub read_timeout: Duration,
    /// Write timeout (default: 30 seconds)
    pub write_timeout: Duration,
    /// TCP connect and TLS handshake timeout (default: 10 seconds).
    ///
    /// Each phase gets the full timeout; on the server it bounds the
    /// handshake in `accept` so one stalled peer cannot wedge the loop.
    pub connect_timeout: Duration,
    /// Forced inbound character set, overriding MSH-18 detection.
    /// Set this only for peers that misdeclare their encoding;
    /// `None` (default) decodes per MSH-18.
    pub charset_override: Option<CharacterSet>,
    /// Optional hook called on each accepted TCP stream before any TLS
    /// handshake. Intended for applying socket options (e.g. TCP keep-alive).
    pub post_accept_hook: Option<PostAcceptHook>,
}

impl std::fmt::Debug for MllpConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MllpConfig")
            .field("max_message_size", &self.max_message_size)
            .field("read_timeout", &self.read_timeout)
            .field("write_timeout", &self.write_timeout)
            .field("connect_timeout", &self.connect_timeout)
            .field("charset_override", &self.charset_override)
            .field(
                "post_accept_hook",
                &self.post_accept_hook.as_ref().map(|_| "<hook>"),
            )
            .finish()
    }
}

impl Default for MllpConfig {
    fn default() -> Self {
        Self {
            max_message_size: DEFAULT_MAX_MESSAGE_SIZE,
            read_timeout: DEFAULT_READ_TIMEOUT,
            write_timeout: DEFAULT_WRITE_TIMEOUT,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            charset_override: None,
            post_accept_hook: None,
        }
    }
}

impl MllpConfig {
    /// Create a new configuration with custom settings
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the maximum message size
    pub fn with_max_message_size(mut self, size: usize) -> Self {
        self.max_message_size = size;
        self
    }

    /// Set the read timeout
    pub fn with_read_timeout(mut self, timeout: Duration) -> Self {
        self.read_timeout = timeout;
        self
    }

    /// Set the write timeout
    pub fn with_write_timeout(mut self, timeout: Duration) -> Self {
        self.write_timeout = timeout;
        self
    }

    /// Set the connection timeout
    pub fn with_connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    /// Force inbound decoding to `charset`, ignoring MSH-18
    ///
    /// Use only for peers that misdeclare their encoding. Outbound
    /// messages are always encoded in their own MSH-18 declaration.
    pub fn with_charset_override(mut self, charset: CharacterSet) -> Self {
        self.charset_override = Some(charset);
        self
    }

    /// Install a post-accept hook invoked on each accepted TCP stream before
    /// any TLS handshake. Typical use: apply `SO_KEEPALIVE` and related socket
    /// options via `socket2::SockRef`.
    pub fn with_post_accept_hook(mut self, hook: PostAcceptHook) -> Self {
        self.post_accept_hook = Some(hook);
        self
    }
}

/// MLLP message framing
pub struct MllpFrame;

impl MllpFrame {
    /// Wrap an HL7 message in MLLP framing, encoded as UTF-8
    ///
    /// For any other character set, encode first (see
    /// [`wrap_with_charset`](Self::wrap_with_charset)) or frame
    /// pre-encoded bytes with [`wrap_bytes`](Self::wrap_bytes).
    pub fn wrap(message: &str) -> Vec<u8> {
        Self::wrap_bytes(message.as_bytes())
    }

    /// Wrap pre-encoded wire bytes in MLLP framing
    pub fn wrap_bytes(message: &[u8]) -> Vec<u8> {
        let mut framed = Vec::with_capacity(message.len() + 3);
        framed.push(START_OF_BLOCK);
        framed.extend_from_slice(message);
        framed.push(END_OF_BLOCK);
        framed.push(CARRIAGE_RETURN);
        framed
    }

    /// Wrap an HL7 message in MLLP framing, encoded in `charset`
    pub fn wrap_with_charset(message: &str, charset: CharacterSet) -> Result<Vec<u8>> {
        Ok(Self::wrap_bytes(&charset.encode(message)?))
    }

    /// Unwrap an MLLP frame to get the HL7 message
    ///
    /// The payload is decoded using the character set declared in MSH-18
    /// (HL7 table 0211), defaulting to UTF-8 when MSH-18 is empty.
    pub fn unwrap(framed: &[u8]) -> Result<String> {
        let message_bytes = Self::payload(framed)?;
        CharacterSet::decode_message(message_bytes)
    }

    /// Unwrap an MLLP frame, decoding the payload in `charset`
    ///
    /// Unlike [`unwrap`](Self::unwrap), the MSH-18 declaration is ignored.
    /// Use only for peers that misdeclare their encoding.
    pub fn unwrap_with_charset(framed: &[u8], charset: CharacterSet) -> Result<String> {
        let message_bytes = Self::payload(framed)?;
        charset.decode(message_bytes)
    }

    /// Validate framing and return the payload bytes
    fn payload(framed: &[u8]) -> Result<&[u8]> {
        if framed.len() < 3 {
            return Err(Error::Mllp("Frame too short".to_string()));
        }

        if framed[0] != START_OF_BLOCK {
            return Err(Error::Mllp("Missing start-of-block marker".to_string()));
        }

        let end_pos = framed.len() - 2;
        if framed[end_pos] != END_OF_BLOCK {
            return Err(Error::Mllp("Missing end-of-block marker".to_string()));
        }

        if framed[framed.len() - 1] != CARRIAGE_RETURN {
            return Err(Error::Mllp("Missing carriage return".to_string()));
        }

        Ok(&framed[1..end_pos])
    }
}

/// Unwrap a received frame, honoring a configured charset override
fn unwrap_received(buffer: &[u8], charset_override: Option<CharacterSet>) -> Result<String> {
    match charset_override {
        Some(charset) => MllpFrame::unwrap_with_charset(buffer, charset),
        None => MllpFrame::unwrap(buffer),
    }
}

/// Resumable end-of-frame scan position for incremental MLLP reassembly.
///
/// The frame extractor runs once per socket read against a retained
/// buffer; without remembered progress each call would rescan the whole
/// partial frame, making reassembly O(n²) in buffered bytes — a
/// multi-megabyte frame then burns the read timeout in scan time before
/// the size cap can engage (SIT FIND-003). The offset records how far the
/// previous scan got, so each buffered byte is examined a constant
/// number of times overall and the cap check engages promptly.
///
/// The offset is relative to the live buffer: callers reset it whenever
/// they drain the buffer and shift it whenever they drain a prefix.
#[derive(Debug, Clone, Default)]
pub(crate) struct FrameScanState {
    offset: usize,
}

impl FrameScanState {
    /// Forget all scan progress (buffer was cleared or a frame drained).
    fn reset(&mut self) {
        self.offset = 0;
    }
}

/// Extract the first complete MLLP frame from `buf`, if one is present.
///
/// Leading bytes before the first `VT` are discarded as line noise; any
/// bytes after the frame's closing `FS CR` stay in `buf` for the next
/// call, so pipelined frames that arrive in a single TCP read are all
/// delivered instead of only the first. Decoding mirrors
/// [`codec::MllpCodec`]: the frame ends at the first `FS CR` pair and
/// frames (markers included) larger than `max_message_size` are rejected.
///
/// The end-of-frame scan resumes at `scan` instead of restarting at the
/// `VT`, which keeps incremental reassembly linear. The size cap is
/// checked after the scan — not up front — so a complete frame that
/// arrived alongside a large pipelined tail is still delivered rather
/// than misreported as oversize.
fn take_complete_frame(
    buf: &mut Vec<u8>,
    max_message_size: usize,
    scan: &mut FrameScanState,
) -> Result<Option<Vec<u8>>> {
    let start = match buf.iter().position(|b| *b == START_OF_BLOCK) {
        Some(pos) => pos,
        None => {
            buf.clear();
            scan.reset();
            return Ok(None);
        }
    };
    if start > 0 {
        buf.drain(..start);
        // Indices shifted left with the drain; previously scanned bytes
        // stay scanned.
        scan.offset = scan.offset.saturating_sub(start);
    }

    // Resume where the previous call left off (never at the `VT` itself).
    // A stale-huge offset simply skips the loop and is re-synced below.
    let mut idx = scan.offset.max(1);
    while idx + 1 < buf.len() {
        if buf[idx] == END_OF_BLOCK && buf[idx + 1] == CARRIAGE_RETURN {
            let frame_len = idx + 2;
            if frame_len > max_message_size {
                return Err(Error::MllpMessageTooLarge {
                    limit: max_message_size,
                    actual: frame_len,
                });
            }
            let frame = buf.drain(..frame_len).collect();
            scan.reset();
            return Ok(Some(frame));
        }
        idx += 1;
    }

    // No terminator yet: remember the progress, but re-examine the last
    // byte next call — it may be an `FS` whose `CR` has not arrived.
    scan.offset = buf.len().saturating_sub(1).max(1);
    if buf.len() > max_message_size {
        return Err(Error::MllpMessageTooLarge {
            limit: max_message_size,
            actual: buf.len(),
        });
    }
    buf.reserve(8192);
    Ok(None)
}

/// MLLP client for sending messages
pub struct MllpClient {
    stream: MllpStream,
    max_message_size: usize,
    read_timeout: Duration,
    write_timeout: Duration,
    charset_override: Option<CharacterSet>,
    /// Bytes already read past the last delivered frame's `FS CR`.
    pending: Vec<u8>,
    /// Resumable scan position for `pending` (see [`FrameScanState`]).
    pending_scan: FrameScanState,
}

impl std::fmt::Debug for MllpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MllpClient")
            .field("tls", &self.stream.is_tls())
            .field("max_message_size", &self.max_message_size)
            .field("read_timeout", &self.read_timeout)
            .field("write_timeout", &self.write_timeout)
            .field("charset_override", &self.charset_override)
            .field("pending_len", &self.pending.len())
            .finish()
    }
}

impl MllpClient {
    /// Connect to an MLLP server with default settings
    pub async fn connect(addr: &str) -> Result<Self> {
        Self::connect_with_config(addr, MllpConfig::default()).await
    }

    /// Connect to an MLLP server with custom configuration
    pub async fn connect_with_config(addr: &str, config: MllpConfig) -> Result<Self> {
        let tcp_stream = tokio::time::timeout(config.connect_timeout, TcpStream::connect(addr))
            .await
            .map_err(|_| {
                Error::Network(format!(
                    "Connection timeout after {:?}",
                    config.connect_timeout
                ))
            })?
            .map_err(|e| Error::Network(format!("Failed to connect: {}", e)))?;

        // Disable Nagle's algorithm for low-latency messaging
        tcp_stream
            .set_nodelay(true)
            .map_err(|e| Error::Network(format!("Failed to set TCP_NODELAY: {}", e)))?;

        Ok(Self {
            stream: MllpStream::Plain(tcp_stream),
            max_message_size: config.max_message_size,
            read_timeout: config.read_timeout,
            write_timeout: config.write_timeout,
            charset_override: config.charset_override,
            pending: Vec::new(),
            pending_scan: FrameScanState::default(),
        })
    }

    /// Connect to an MLLP server with TLS encryption
    ///
    /// # TLS 1.3 handshake timing
    ///
    /// A successful return means the client's handshake flight completed,
    /// not that the server accepted the peer: under TLS 1.3 the client
    /// finishes its flight before the server's abort for a missing or
    /// rejected client certificate arrives. Against an mTLS server, a
    /// certificate problem therefore surfaces on the first
    /// [`send_message`](Self::send_message) instead of here. Treat the
    /// first successful message exchange — not this call — as proof the
    /// server admitted the connection.
    ///
    /// # Arguments
    ///
    /// * `addr` - Server address (e.g., "localhost:2575")
    /// * `server_name` - Server name for SNI (e.g., "localhost" or "example.com")
    /// * `tls_config` - TLS configuration (basic TLS or mTLS)
    ///
    /// # Example
    ///
    /// ```no_run
    /// # #[cfg(feature = "tls")]
    /// # async fn example() -> vyna_hl7_core::error::Result<()> {
    /// use vyna_hl7_mllp::{MllpClient, tls::TlsClientConfig};
    ///
    /// // Basic TLS
    /// let tls_config = TlsClientConfig::new()?;
    /// let mut client = MllpClient::connect_tls(
    ///     "localhost:2575",
    ///     "localhost",
    ///     tls_config
    /// ).await?;
    ///
    /// // Or with mTLS
    /// let mtls_config = TlsClientConfig::with_mtls(
    ///     "ca-cert.pem",
    ///     "client-cert.pem",
    ///     "client-key.pem"
    /// )?;
    /// let mut client = MllpClient::connect_tls(
    ///     "localhost:2575",
    ///     "localhost",
    ///     mtls_config
    /// ).await?;
    /// # Ok(())
    /// # }
    /// ```
    #[cfg(feature = "tls")]
    pub async fn connect_tls(
        addr: &str,
        server_name: &str,
        tls_config: crate::tls::TlsClientConfig,
    ) -> Result<Self> {
        Self::connect_tls_with_config(addr, server_name, tls_config, MllpConfig::default()).await
    }

    /// Connect to an MLLP server with TLS encryption and custom configuration
    ///
    /// # TLS 1.3 handshake timing
    ///
    /// See [`connect_tls`](Self::connect_tls): `Ok` means the client's
    /// handshake flight completed, not that an mTLS server admitted the
    /// peer — a certificate problem surfaces on the first
    /// [`send_message`](Self::send_message) instead.
    ///
    /// # Arguments
    ///
    /// * `addr` - Server address (e.g., "localhost:2575")
    /// * `server_name` - Server name for SNI (e.g., "localhost" or "example.com")
    /// * `tls_config` - TLS configuration (basic TLS or mTLS)
    /// * `config` - MLLP configuration (timeouts, buffer sizes)
    ///
    /// # Example
    ///
    /// ```no_run
    /// # #[cfg(feature = "tls")]
    /// # async fn example() -> vyna_hl7_core::error::Result<()> {
    /// use vyna_hl7_mllp::{MllpClient, MllpConfig, tls::TlsClientConfig};
    /// use std::time::Duration;
    ///
    /// let tls_config = TlsClientConfig::new()?;
    /// let mllp_config = MllpConfig::new()
    ///     .with_read_timeout(Duration::from_secs(60))
    ///     .with_write_timeout(Duration::from_secs(60));
    ///
    /// let mut client = MllpClient::connect_tls_with_config(
    ///     "localhost:2575",
    ///     "localhost",
    ///     tls_config,
    ///     mllp_config
    /// ).await?;
    /// # Ok(())
    /// # }
    /// ```
    #[cfg(feature = "tls")]
    pub async fn connect_tls_with_config(
        addr: &str,
        server_name: &str,
        tls_config: crate::tls::TlsClientConfig,
        config: MllpConfig,
    ) -> Result<Self> {
        // Establish TCP connection first
        let tcp_stream = tokio::time::timeout(config.connect_timeout, TcpStream::connect(addr))
            .await
            .map_err(|_| {
                Error::Network(format!(
                    "Connection timeout after {:?}",
                    config.connect_timeout
                ))
            })?
            .map_err(|e| Error::Network(format!("Failed to connect: {}", e)))?;

        // Disable Nagle's algorithm for low-latency messaging
        tcp_stream
            .set_nodelay(true)
            .map_err(|e| Error::Network(format!("Failed to set TCP_NODELAY: {}", e)))?;

        // Perform TLS handshake, bounded so a stalled peer cannot hang
        // the caller forever.
        let connector = TlsConnector::from(tls_config.config.clone());
        let server_name = ServerName::try_from(server_name.to_string())
            .map_err(|e| Error::Network(format!("Invalid server name: {}", e)))?;

        let timeout = config.connect_timeout;
        let tls_stream = tokio::time::timeout(timeout, connector.connect(server_name, tcp_stream))
            .await
            .map_err(|_| Error::Network(format!("TLS handshake timed out after {timeout:?}")))?
            .map_err(|e| Error::Network(format!("TLS handshake failed: {}", e)))?;

        Ok(Self {
            stream: MllpStream::TlsClient(tls_stream),
            max_message_size: config.max_message_size,
            read_timeout: config.read_timeout,
            write_timeout: config.write_timeout,
            charset_override: config.charset_override,
            pending: Vec::new(),
            pending_scan: FrameScanState::default(),
        })
    }

    /// Set the maximum message size
    pub fn set_max_message_size(&mut self, size: usize) {
        self.max_message_size = size;
    }

    /// Set the read timeout
    pub fn set_read_timeout(&mut self, timeout: Duration) {
        self.read_timeout = timeout;
    }

    /// Set the write timeout
    pub fn set_write_timeout(&mut self, timeout: Duration) {
        self.write_timeout = timeout;
    }

    /// Force inbound decoding to `charset`, ignoring MSH-18
    ///
    /// Pass `None` to decode per MSH-18 again.
    pub fn set_charset_override(&mut self, charset: Option<CharacterSet>) {
        self.charset_override = charset;
    }

    /// Whether this connection runs over TLS.
    ///
    /// Always `false` when the `tls` feature is disabled.
    pub fn is_tls(&self) -> bool {
        self.stream.is_tls()
    }

    /// Leaf certificate presented by the TLS peer, if any.
    ///
    /// On a client this is the server certificate the handshake verified.
    /// Returns `None` for plain connections, and on the server side when
    /// the peer presented no certificate (non-mTLS).
    #[cfg(feature = "tls")]
    pub fn peer_certificate(&self) -> Option<rustls::pki_types::CertificateDer<'static>> {
        self.stream.peer_certificate()
    }

    /// Test-only probe for the underlying TCP `TCP_NODELAY` state.
    ///
    /// Returns `None` when the state cannot be read.
    #[cfg(all(test, feature = "tls"))]
    fn tcp_nodelay(&self) -> Option<bool> {
        match &self.stream {
            MllpStream::Plain(stream) => stream.nodelay().ok(),
            #[cfg(feature = "tls")]
            MllpStream::TlsClient(stream) => stream.get_ref().0.nodelay().ok(),
            #[cfg(feature = "tls")]
            MllpStream::TlsServer(stream) => stream.get_ref().0.nodelay().ok(),
        }
    }

    /// Send a message and wait for acknowledgment
    ///
    /// The message is encoded in the character set declared in its MSH-18
    /// (HL7 table 0211), defaulting to UTF-8 when MSH-18 is empty.
    ///
    /// Fails without sending when a complete frame is already buffered:
    /// ACKs must arrive after the request, so a pre-send buffered frame
    /// is stale and would be misattributed to this send. Do not reuse
    /// the client after a mid-exchange read timeout either: a late ACK
    /// for the timed-out request may arrive after the retry. Open a new
    /// connection instead.
    pub async fn send_message(&mut self, message: &Message) -> Result<Message> {
        // Fail loudly on a pre-send buffered frame instead of silently
        // returning a stale pipelined response for this request.
        {
            let mut probe = self.pending.clone();
            // Fresh scan state: the probe is a throwaway clone scanned
            // once per send, so there is no progress to resume.
            let mut probe_scan = FrameScanState::default();
            match take_complete_frame(&mut probe, self.max_message_size, &mut probe_scan) {
                Ok(Some(_)) => {
                    return Err(Error::Mllp(
                        "stale buffered frame before send; open a new connection".to_string(),
                    ));
                }
                Err(e) => return Err(e),
                Ok(None) => {}
            }
        }

        // Encode message in its declared character set
        let hl7_bytes = message.encode_bytes()?;

        // Wrap in MLLP frame
        let framed = MllpFrame::wrap_bytes(&hl7_bytes);

        // Enforce the size limit outbound too, mirroring the inbound
        // check (and MllpCodec::encode_payload), so oversize messages
        // fail before any bytes hit the wire.
        if framed.len() > self.max_message_size {
            return Err(Error::MllpMessageTooLarge {
                limit: self.max_message_size,
                actual: framed.len(),
            });
        }

        // Send with timeout
        tokio::time::timeout(self.write_timeout, async {
            self.stream.write_all(&framed).await?;
            self.stream.flush().await
        })
        .await
        .map_err(|_| Error::Network(format!("Write timeout after {:?}", self.write_timeout)))?
        .map_err(|e| Error::Network(format!("Failed to send: {}", e)))?;

        // Receive acknowledgment
        self.receive_message().await
    }

    /// Receive a message with timeout and size limit.
    ///
    /// A complete frame already sitting in the reassembly buffer is
    /// delivered without arming the read timeout; otherwise the timeout
    /// reports how many bytes were buffered when it fired
    /// ([`Error::MllpReadTimeout`]), so callers can tell an idle peer
    /// (`buffered == 0`) from a stalled mid-frame sender.
    pub async fn receive_message(&mut self) -> Result<Message> {
        // Fast path: a buffered frame must not wait on the timeout.
        if let Some(frame) = take_complete_frame(
            &mut self.pending,
            self.max_message_size,
            &mut self.pending_scan,
        )? {
            let hl7_text = unwrap_received(&frame, self.charset_override)?;
            return parse_message(&hl7_text);
        }
        match tokio::time::timeout(self.read_timeout, self.receive_message_internal()).await {
            Ok(result) => result,
            Err(_elapsed) => Err(Error::MllpReadTimeout {
                after: self.read_timeout,
                buffered: self.pending.len(),
            }),
        }
    }

    /// Whether the next exchange can use this connection: the peer has not
    /// closed it, and no byte is left of an earlier exchange. Takes a byte
    /// that did arrive, so the client is of no use after `false`.
    pub(crate) fn is_reusable(&mut self) -> bool {
        self.pending.is_empty() && self.stream.is_quiet()
    }

    /// Internal method to receive a message with buffer size protection
    ///
    /// Bytes left over from a previous read (pipelined frames sharing one
    /// TCP read) are drained from `pending` before touching the socket.
    async fn receive_message_internal(&mut self) -> Result<Message> {
        let mut chunk = [0u8; 4096]; // Read in larger chunks for efficiency

        loop {
            if let Some(frame) = take_complete_frame(
                &mut self.pending,
                self.max_message_size,
                &mut self.pending_scan,
            )? {
                let hl7_text = unwrap_received(&frame, self.charset_override)?;
                return parse_message(&hl7_text);
            }

            let n = self
                .stream
                .read(&mut chunk)
                .await
                .map_err(|e| Error::Network(format!("Failed to read: {}", e)))?;

            if n == 0 {
                // EOF with a partial frame buffered means the peer went
                // away mid-frame (mirrors MllpCodec::decode_eof); a clean
                // EOF with nothing pending keeps the generic error.
                if self.pending.is_empty() {
                    return Err(Error::Network("Connection closed".to_string()));
                }
                return Err(Error::MllpTruncatedFrame {
                    buffered: self.pending.len(),
                });
            }

            self.pending.extend_from_slice(&chunk[..n]);
        }
    }

    /// Close the connection
    pub async fn close(mut self) -> Result<()> {
        self.stream
            .shutdown()
            .await
            .map_err(|e| Error::Network(format!("Failed to close: {}", e)))
    }
}

/// MLLP server for receiving messages
pub struct MllpServer {
    listener: TcpListener,
    config: MllpConfig,
    #[cfg(feature = "tls")]
    tls_acceptor: Option<TlsAcceptor>,
}

impl std::fmt::Debug for MllpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MllpServer")
            .field("local_addr", &self.listener.local_addr().ok())
            .field("config", &self.config)
            .field("tls", &self.tls_enabled())
            .finish()
    }
}

impl MllpServer {
    /// Bind to an address with default configuration
    pub async fn bind(addr: &str) -> Result<Self> {
        Self::bind_with_config(addr, MllpConfig::default()).await
    }

    /// Bind to an address with custom configuration
    pub async fn bind_with_config(addr: &str, config: MllpConfig) -> Result<Self> {
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| Error::Network(format!("Failed to bind: {}", e)))?;

        Ok(Self {
            listener,
            config,
            #[cfg(feature = "tls")]
            tls_acceptor: None,
        })
    }

    /// Bind to an address with TLS encryption
    ///
    /// # Arguments
    ///
    /// * `addr` - Server address (e.g., "0.0.0.0:2575")
    /// * `tls_config` - TLS configuration (basic TLS or mTLS)
    ///
    /// # Example
    ///
    /// ```no_run
    /// # #[cfg(feature = "tls")]
    /// # async fn example() -> vyna_hl7_core::error::Result<()> {
    /// use vyna_hl7_mllp::{MllpServer, tls::TlsServerConfig};
    ///
    /// // Basic TLS
    /// let tls_config = TlsServerConfig::new("server-cert.pem", "server-key.pem")?;
    /// let server = MllpServer::bind_tls("0.0.0.0:2575", tls_config).await?;
    ///
    /// // Or with mTLS (client certificate verification)
    /// let mtls_config = TlsServerConfig::with_mtls(
    ///     "server-cert.pem",
    ///     "server-key.pem",
    ///     "ca-cert.pem"
    /// )?;
    /// let server = MllpServer::bind_tls("0.0.0.0:2575", mtls_config).await?;
    /// # Ok(())
    /// # }
    /// ```
    #[cfg(feature = "tls")]
    pub async fn bind_tls(addr: &str, tls_config: crate::tls::TlsServerConfig) -> Result<Self> {
        Self::bind_tls_with_config(addr, tls_config, MllpConfig::default()).await
    }

    /// Bind to an address with TLS encryption and custom configuration
    ///
    /// # Arguments
    ///
    /// * `addr` - Server address (e.g., "0.0.0.0:2575")
    /// * `tls_config` - TLS configuration (basic TLS or mTLS)
    /// * `config` - MLLP configuration (timeouts, buffer sizes)
    ///
    /// # Example
    ///
    /// ```no_run
    /// # #[cfg(feature = "tls")]
    /// # async fn example() -> vyna_hl7_core::error::Result<()> {
    /// use vyna_hl7_mllp::{MllpServer, MllpConfig, tls::TlsServerConfig};
    /// use std::time::Duration;
    ///
    /// let tls_config = TlsServerConfig::new("server-cert.pem", "server-key.pem")?;
    /// let mllp_config = MllpConfig::new()
    ///     .with_read_timeout(Duration::from_secs(60))
    ///     .with_write_timeout(Duration::from_secs(60));
    ///
    /// let server = MllpServer::bind_tls_with_config(
    ///     "0.0.0.0:2575",
    ///     tls_config,
    ///     mllp_config
    /// ).await?;
    /// # Ok(())
    /// # }
    /// ```
    #[cfg(feature = "tls")]
    pub async fn bind_tls_with_config(
        addr: &str,
        tls_config: crate::tls::TlsServerConfig,
        config: MllpConfig,
    ) -> Result<Self> {
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| Error::Network(format!("Failed to bind: {}", e)))?;

        let tls_acceptor = TlsAcceptor::from(tls_config.config.clone());

        Ok(Self {
            listener,
            config,
            tls_acceptor: Some(tls_acceptor),
        })
    }

    /// Accept a connection and return an MllpConnection with the server's configuration
    ///
    /// If the server was created with `bind_tls()` or `bind_tls_with_config()`, this will
    /// perform TLS handshake on the accepted connection. If a `post_accept_hook` is
    /// installed on the config, it is called before the handshake so the caller can
    /// apply socket options (e.g. TCP keep-alive) on the raw `TcpStream`.
    pub async fn accept(&self) -> Result<MllpConnection> {
        let (tcp_stream, _addr) = self
            .listener
            .accept()
            .await
            .map_err(|e| Error::Network(format!("Failed to accept: {}", e)))?;

        // Disable Nagle's algorithm for low-latency messaging
        tcp_stream
            .set_nodelay(true)
            .map_err(|e| Error::Network(format!("Failed to set TCP_NODELAY: {}", e)))?;

        if let Some(hook) = self.config.post_accept_hook.as_ref() {
            hook(&tcp_stream)?;
        }

        #[cfg(feature = "tls")]
        let stream = if let Some(ref acceptor) = self.tls_acceptor {
            // Bound the handshake so one stalled peer fails fast instead
            // of wedging the accept loop.
            let timeout = self.config.connect_timeout;
            let tls_stream = tokio::time::timeout(timeout, acceptor.accept(tcp_stream))
                .await
                .map_err(|_| Error::Network(format!("TLS handshake timed out after {timeout:?}")))?
                .map_err(|e| Error::Network(format!("TLS handshake failed: {}", e)))?;
            MllpStream::TlsServer(tls_stream)
        } else {
            MllpStream::Plain(tcp_stream)
        };

        #[cfg(not(feature = "tls"))]
        let stream = MllpStream::Plain(tcp_stream);

        Ok(MllpConnection {
            stream,
            max_message_size: self.config.max_message_size,
            read_timeout: self.config.read_timeout,
            write_timeout: self.config.write_timeout,
            charset_override: self.config.charset_override,
            pending: Vec::new(),
            pending_scan: FrameScanState::default(),
        })
    }

    /// Get the local address
    pub fn local_addr(&self) -> Result<std::net::SocketAddr> {
        self.listener
            .local_addr()
            .map_err(|e| Error::Network(format!("Failed to get local addr: {}", e)))
    }

    /// Whether accepted connections run over TLS.
    fn tls_enabled(&self) -> bool {
        #[cfg(feature = "tls")]
        {
            self.tls_acceptor.is_some()
        }
        #[cfg(not(feature = "tls"))]
        {
            false
        }
    }
}

/// An MLLP connection
pub struct MllpConnection {
    stream: MllpStream,
    max_message_size: usize,
    read_timeout: Duration,
    write_timeout: Duration,
    charset_override: Option<CharacterSet>,
    /// Bytes already read past the last delivered frame's `FS CR`.
    pending: Vec<u8>,
    /// Resumable scan position for `pending` (see [`FrameScanState`]).
    pending_scan: FrameScanState,
}

impl std::fmt::Debug for MllpConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MllpConnection")
            .field("tls", &self.stream.is_tls())
            .field("max_message_size", &self.max_message_size)
            .field("read_timeout", &self.read_timeout)
            .field("write_timeout", &self.write_timeout)
            .field("charset_override", &self.charset_override)
            .field("pending_len", &self.pending.len())
            .finish()
    }
}

impl MllpConnection {
    /// Whether this connection runs over TLS.
    ///
    /// Always `false` when the `tls` feature is disabled.
    pub fn is_tls(&self) -> bool {
        self.stream.is_tls()
    }

    /// Leaf certificate presented by the TLS peer, if any.
    ///
    /// On a server-side connection this is the mTLS client certificate,
    /// suitable as an audit-actor identity signal. Returns `None` for
    /// plain connections, and when the peer presented no certificate
    /// (non-mTLS).
    #[cfg(feature = "tls")]
    pub fn peer_certificate(&self) -> Option<rustls::pki_types::CertificateDer<'static>> {
        self.stream.peer_certificate()
    }

    /// Receive a message with timeout and size limit.
    ///
    /// A complete frame already sitting in the reassembly buffer is
    /// delivered without arming the read timeout; otherwise the timeout
    /// reports how many bytes were buffered when it fired
    /// ([`Error::MllpReadTimeout`]), so callers can tell an idle peer
    /// (`buffered == 0`) from a stalled mid-frame sender.
    pub async fn receive_message(&mut self) -> Result<Message> {
        // Fast path: a buffered frame must not wait on the timeout.
        if let Some(frame) = take_complete_frame(
            &mut self.pending,
            self.max_message_size,
            &mut self.pending_scan,
        )? {
            let hl7_text = unwrap_received(&frame, self.charset_override)?;
            return parse_message(&hl7_text);
        }
        match tokio::time::timeout(self.read_timeout, self.receive_message_internal()).await {
            Ok(result) => result,
            Err(_elapsed) => Err(Error::MllpReadTimeout {
                after: self.read_timeout,
                buffered: self.pending.len(),
            }),
        }
    }

    /// Internal method to receive a message with buffer size protection
    ///
    /// Bytes left over from a previous read (pipelined frames sharing one
    /// TCP read) are drained from `pending` before touching the socket.
    async fn receive_message_internal(&mut self) -> Result<Message> {
        let mut chunk = [0u8; 4096]; // Read in larger chunks for efficiency

        loop {
            if let Some(frame) = take_complete_frame(
                &mut self.pending,
                self.max_message_size,
                &mut self.pending_scan,
            )? {
                let hl7_text = unwrap_received(&frame, self.charset_override)?;
                return parse_message(&hl7_text);
            }

            let n = self
                .stream
                .read(&mut chunk)
                .await
                .map_err(|e| Error::Network(format!("Failed to read: {}", e)))?;

            if n == 0 {
                // EOF with a partial frame buffered means the peer went
                // away mid-frame (mirrors MllpCodec::decode_eof); a clean
                // EOF with nothing pending keeps the generic error.
                if self.pending.is_empty() {
                    return Err(Error::Network("Connection closed".to_string()));
                }
                return Err(Error::MllpTruncatedFrame {
                    buffered: self.pending.len(),
                });
            }

            self.pending.extend_from_slice(&chunk[..n]);
        }
    }

    /// Send a message with timeout
    ///
    /// The message is encoded in the character set declared in its MSH-18
    /// (HL7 table 0211), defaulting to UTF-8 when MSH-18 is empty.
    pub async fn send_message(&mut self, message: &Message) -> Result<()> {
        let hl7_bytes = message.encode_bytes()?;
        let framed = MllpFrame::wrap_bytes(&hl7_bytes);

        // Enforce the size limit outbound too, mirroring the inbound
        // check (and MllpCodec::encode_payload), so oversize messages
        // fail before any bytes hit the wire.
        if framed.len() > self.max_message_size {
            return Err(Error::MllpMessageTooLarge {
                limit: self.max_message_size,
                actual: framed.len(),
            });
        }

        tokio::time::timeout(self.write_timeout, async {
            self.stream.write_all(&framed).await?;
            self.stream.flush().await
        })
        .await
        .map_err(|_| Error::Network(format!("Write timeout after {:?}", self.write_timeout)))?
        .map_err(|e| Error::Network(format!("Failed to send: {}", e)))
    }

    /// Close the connection
    pub async fn close(mut self) -> Result<()> {
        self.stream
            .shutdown()
            .await
            .map_err(|e| Error::Network(format!("Failed to close: {}", e)))
    }

    /// Split the connection into independent read and write halves for
    /// full-duplex use.
    ///
    /// The read half can block in [`MllpReadHalf::receive_message`] while the
    /// write half concurrently pushes messages (e.g. deferred Application
    /// ACKs) through [`MllpWriteHalf::send_message`]. Both halves inherit the
    /// connection's timeouts, maximum message size and charset override, and
    /// bytes already buffered past the last delivered frame move into the
    /// read half.
    pub fn into_split(self) -> (MllpReadHalf, MllpWriteHalf) {
        let (reader, writer) = tokio::io::split(self.stream);
        (
            MllpReadHalf {
                reader,
                max_message_size: self.max_message_size,
                read_timeout: self.read_timeout,
                charset_override: self.charset_override,
                buffer: self.pending,
                buffer_scan: self.pending_scan,
            },
            MllpWriteHalf {
                writer,
                write_timeout: self.write_timeout,
                max_message_size: self.max_message_size,
            },
        )
    }
}

/// Read half of a split [`MllpConnection`] (see [`MllpConnection::into_split`]).
///
/// Unlike the request-response [`MllpConnection`], the read half keeps a
/// persistent receive buffer: bytes read from the socket but not yet consumed
/// as a complete MLLP frame (a pipelined next frame, or a partially delivered
/// frame) are retained across `receive_message*` calls.
pub struct MllpReadHalf {
    reader: ReadHalf<MllpStream>,
    max_message_size: usize,
    read_timeout: Duration,
    charset_override: Option<CharacterSet>,
    /// Bytes received but not yet consumed as a complete frame. Survives
    /// across calls so pipelined frames (two frames in one read) and
    /// timed-out mid-frame receives are never lost.
    buffer: Vec<u8>,
    /// Resumable scan position for `buffer` (see [`FrameScanState`]).
    buffer_scan: FrameScanState,
}

impl MllpReadHalf {
    /// Receive a message with timeout and size limit.
    ///
    /// Same MLLP framing rules as [`MllpConnection::receive_message`]
    /// (0x0B start scan, size cap, 0x1C 0x0D end detection), but backed by
    /// the half's persistent buffer, so back-to-back frames delivered in a
    /// single read are all received by consecutive calls.
    ///
    /// # Cancel safety
    ///
    /// This method is cancel-safe: if it is dropped (e.g. it times out, or
    /// loses a `select!`) while a frame is partially read, the bytes already
    /// received remain in the internal buffer and the next call resumes
    /// frame reassembly exactly where it left off — no bytes are lost and
    /// the stream does not desynchronize.
    ///
    /// The timeout error reports how many bytes were buffered when it
    /// fired ([`Error::MllpReadTimeout`]), so callers can tell an idle
    /// peer (`buffered == 0`) from a stalled mid-frame sender.
    pub async fn receive_message(&mut self) -> Result<Message> {
        match self.receive_message_opt().await? {
            Some(message) => Ok(message),
            None => Err(Error::MllpReadTimeout {
                after: self.read_timeout,
                buffered: self.buffer.len(),
            }),
        }
    }

    /// Receive a message, treating the read timeout as idle rather than
    /// as an error.
    ///
    /// Returns `Ok(Some(message))` when a message arrives, `Ok(None)` when
    /// the read timeout elapses with no complete message (idle), and `Err`
    /// on real failures (connection closed, I/O error, oversized or invalid
    /// frame). This lets a duplex reader loop keep looping on idle without
    /// string-matching error messages.
    ///
    /// # Cancel safety
    ///
    /// Cancel-safe with the same guarantee as [`Self::receive_message`]:
    /// an idle `Ok(None)` return (or an outright drop) mid-frame leaves the
    /// partially received bytes buffered for the next call.
    pub async fn receive_message_opt(&mut self) -> Result<Option<Message>> {
        let Some(frame) = self.receive_frame_opt().await? else {
            return Ok(None);
        };
        parse_message(&unwrap_received(&frame, self.charset_override)?).map(Some)
    }

    /// Receive the bytes of a message, neither decoded nor parsed.
    ///
    /// For a receiver that answers messages it cannot parse, or keeps them as
    /// they were received: with [`Self::receive_message_opt`] such a message
    /// is only an error. Decode them with [`CharacterSet::decode_message`];
    /// a charset override does not apply.
    ///
    /// Idle, failure and cancel safety are those of
    /// [`Self::receive_message_opt`].
    pub async fn receive_payload_opt(&mut self) -> Result<Option<Vec<u8>>> {
        let Some(frame) = self.receive_frame_opt().await? else {
            return Ok(None);
        };
        MllpFrame::payload(&frame).map(|payload| Some(payload.to_vec()))
    }

    async fn receive_frame_opt(&mut self) -> Result<Option<Vec<u8>>> {
        match tokio::time::timeout(self.read_timeout, self.receive_buffered()).await {
            Ok(result) => result.map(Some),
            Err(_elapsed) => Ok(None),
        }
    }

    /// Buffered frame reassembly: drain a complete frame from the internal
    /// buffer if one is present, otherwise read more bytes from the socket.
    ///
    /// The only await point is the socket read, and bytes are appended to
    /// `self.buffer` synchronously after it completes — which is what makes
    /// the public receive methods cancel-safe.
    async fn receive_buffered(&mut self) -> Result<Vec<u8>> {
        loop {
            if let Some(frame) = take_complete_frame(
                &mut self.buffer,
                self.max_message_size,
                &mut self.buffer_scan,
            )? {
                return Ok(frame);
            }

            let mut chunk = [0u8; 4096];
            let n = self
                .reader
                .read(&mut chunk)
                .await
                .map_err(|e| Error::Network(format!("Failed to read: {}", e)))?;

            if n == 0 {
                if self.buffer.is_empty() {
                    return Err(Error::Network("Connection closed".to_string()));
                }
                return Err(Error::MllpTruncatedFrame {
                    buffered: self.buffer.len(),
                });
            }

            self.buffer.extend_from_slice(&chunk[..n]);
        }
    }
}

/// Write half of a split [`MllpConnection`] (see [`MllpConnection::into_split`]).
pub struct MllpWriteHalf {
    writer: WriteHalf<MllpStream>,
    write_timeout: Duration,
    max_message_size: usize,
}

impl MllpWriteHalf {
    /// Send a message with timeout.
    ///
    /// Mirrors [`MllpConnection::send_message`]: encode in the message's
    /// MSH-18 character set, wrap in MLLP framing, enforce the size limit,
    /// write + flush under the write timeout.
    pub async fn send_message(&mut self, message: &Message) -> Result<()> {
        let hl7_bytes = message.encode_bytes()?;
        let framed = MllpFrame::wrap_bytes(&hl7_bytes);

        if framed.len() > self.max_message_size {
            return Err(Error::Mllp(format!(
                "Message exceeds maximum size of {} bytes",
                self.max_message_size
            )));
        }

        tokio::time::timeout(self.write_timeout, async {
            self.writer.write_all(&framed).await?;
            self.writer.flush().await
        })
        .await
        .map_err(|_| Error::Network(format!("Write timeout after {:?}", self.write_timeout)))?
        .map_err(|e| Error::Network(format!("Failed to send: {}", e)))
    }

    /// Shut down the write side of the connection.
    pub async fn close(mut self) -> Result<()> {
        self.writer
            .shutdown()
            .await
            .map_err(|e| Error::Network(format!("Failed to close: {}", e)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wrap_frame() {
        let message = "MSH|^~\\&|TEST";
        let framed = MllpFrame::wrap(message);

        assert_eq!(framed[0], START_OF_BLOCK);
        assert_eq!(framed[framed.len() - 2], END_OF_BLOCK);
        assert_eq!(framed[framed.len() - 1], CARRIAGE_RETURN);
    }

    #[test]
    fn test_unwrap_frame() {
        let message = "MSH|^~\\&|TEST";
        let framed = MllpFrame::wrap(message);
        let unwrapped = MllpFrame::unwrap(&framed).unwrap();

        assert_eq!(unwrapped, message);
    }

    #[test]
    fn test_unwrap_invalid_frame() {
        let invalid = vec![0x00, 0x01, 0x02];
        assert!(MllpFrame::unwrap(&invalid).is_err());
    }

    #[test]
    fn test_unwrap_missing_start() {
        let mut framed = MllpFrame::wrap("TEST");
        framed[0] = 0x00; // Corrupt start marker
        assert!(MllpFrame::unwrap(&framed).is_err());
    }

    #[test]
    fn test_unwrap_missing_end() {
        let mut framed = MllpFrame::wrap("TEST");
        let len = framed.len();
        framed[len - 2] = 0x00; // Corrupt end marker
        assert!(MllpFrame::unwrap(&framed).is_err());
    }

    #[test]
    fn test_wrap_unwrap_with_charset_round_trip() {
        let hl7 = "MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|1|P|2.5.1||||||8859/1\rPID|1||12345^^^FAC^MR||Müller||19800101|M\r";
        let framed = MllpFrame::wrap_with_charset(hl7, CharacterSet::Iso8859(1)).unwrap();

        // Latin-1 0xFC on the wire, not the UTF-8 sequence 0xC3 0xBC.
        assert!(framed.contains(&0xFC));
        assert!(!framed.windows(2).any(|w| w == [0xC3, 0xBC]));
        assert_eq!(MllpFrame::unwrap(&framed).unwrap(), hl7);
    }

    #[test]
    fn test_unwrap_decodes_declared_charset() {
        // Latin-1 framed bytes, which previously failed as invalid UTF-8.
        let mut payload =
            b"MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|1|P|2.5.1||||||8859/1\rPID|1||12345^^^FAC^MR||M"
                .to_vec();
        payload.push(0xFC);
        payload.extend_from_slice(b"ller||19800101|M\r");
        let framed = MllpFrame::wrap_bytes(&payload);

        let text = MllpFrame::unwrap(&framed).unwrap();
        assert!(text.contains("Müller"));
    }

    #[tokio::test]
    async fn test_send_receive_latin1_message() {
        let hl7 = "MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|1|P|2.5.1||||||8859/1\rPID|1||12345^^^FAC^MR||Müller^Jörg||19800101|M\r";
        let message = parse_message(hl7).unwrap();

        let server = MllpServer::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();

        let server_task = tokio::spawn(async move {
            let mut conn = server.accept().await.unwrap();
            let received = conn.receive_message().await.unwrap();
            let ack = parse_message(
                "MSH|^~\\&|RCV|RFAC|SND|FAC|20240115120100||ACK^A01^ACK|ACK1|P|2.5.1\rMSA|AA|1\r",
            )
            .unwrap();
            conn.send_message(&ack).await.unwrap();
            received
        });

        let mut client = MllpClient::connect(&addr.to_string()).await.unwrap();
        let ack = client.send_message(&message).await.unwrap();
        assert!(ack.is_acknowledgment());

        let received = server_task.await.unwrap();
        let pid = received.get_segment_by_id("PID").unwrap();
        let name = pid.get_field(5).unwrap().get_repetition(0).unwrap();
        assert_eq!(name.get_component(0).unwrap().value(), Some("Müller"));
        assert_eq!(name.get_component(1).unwrap().value(), Some("Jörg"));
    }

    const PIPELINED_MSG1: &str = "MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|PIPE1|P|2.5\r";
    const PIPELINED_MSG2: &str = "MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|PIPE2|P|2.5\r";

    /// Two frames in one TCP read: the server must deliver both, not drop
    /// the bytes past the first frame's `FS CR`.
    #[tokio::test]
    async fn test_connection_delivers_pipelined_frames() {
        let config = MllpConfig::new().with_read_timeout(Duration::from_secs(5));
        let server = MllpServer::bind_with_config("127.0.0.1:0", config)
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();

        let server_task = tokio::spawn(async move {
            let mut conn = server.accept().await.unwrap();
            let first = conn.receive_message().await.unwrap();
            let second = conn.receive_message().await.unwrap();
            assert_eq!(first.get_control_id(), Some("PIPE1"));
            assert_eq!(second.get_control_id(), Some("PIPE2"));
        });

        let mut stream = TcpStream::connect(addr).await.unwrap();
        let mut both = MllpFrame::wrap(PIPELINED_MSG1);
        both.extend_from_slice(&MllpFrame::wrap(PIPELINED_MSG2));
        stream.write_all(&both).await.unwrap();

        server_task.await.unwrap();
    }

    /// Two frames in one TCP read: the client must deliver both, not drop
    /// the bytes past the first frame's `FS CR`.
    #[tokio::test]
    async fn test_client_delivers_pipelined_frames() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server_task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut both = MllpFrame::wrap(PIPELINED_MSG1);
            both.extend_from_slice(&MllpFrame::wrap(PIPELINED_MSG2));
            socket.write_all(&both).await.unwrap();
        });

        let config = MllpConfig::new().with_read_timeout(Duration::from_secs(5));
        let mut client = MllpClient::connect_with_config(&addr.to_string(), config)
            .await
            .unwrap();
        let first = client.receive_message().await.unwrap();
        let second = client.receive_message().await.unwrap();
        assert_eq!(first.get_control_id(), Some("PIPE1"));
        assert_eq!(second.get_control_id(), Some("PIPE2"));

        server_task.await.unwrap();
    }

    #[test]
    fn test_charset_override_defaults_to_none() {
        assert!(MllpConfig::default().charset_override.is_none());
        let config = MllpConfig::new().with_charset_override(CharacterSet::Iso8859(1));
        assert_eq!(config.charset_override, Some(CharacterSet::Iso8859(1)));
    }

    #[test]
    fn test_unwrap_with_charset_ignores_declaration() {
        // Latin-1 bytes that wrongly declare ASCII.
        let mut payload =
            b"MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|1|P|2.5.1||||||ASCII\rPID|1||12345^^^FAC^MR||M"
                .to_vec();
        payload.push(0xFC);
        payload.extend_from_slice(b"ller||19800101|M\r");
        let framed = MllpFrame::wrap_bytes(&payload);

        assert!(MllpFrame::unwrap(&framed).is_err());
        let text = MllpFrame::unwrap_with_charset(&framed, CharacterSet::Iso8859(1)).unwrap();
        assert!(text.contains("Müller"));
    }

    #[tokio::test]
    async fn test_server_charset_override_decodes_misdeclared_peer() {
        // Latin-1 bytes that wrongly declare ASCII.
        let mut payload =
            b"MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|1|P|2.5.1||||||ASCII\rPID|1||12345^^^FAC^MR||M"
                .to_vec();
        payload.push(0xFC);
        payload.extend_from_slice(b"ller||19800101|M\r");
        let framed = MllpFrame::wrap_bytes(&payload);

        let config = MllpConfig::new().with_charset_override(CharacterSet::Iso8859(1));
        let server = MllpServer::bind_with_config("127.0.0.1:0", config)
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();

        let server_task = tokio::spawn(async move {
            let mut conn = server.accept().await.unwrap();
            conn.receive_message().await.unwrap()
        });

        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(&framed).await.unwrap();

        let received = server_task.await.unwrap();
        let pid = received.get_segment_by_id("PID").unwrap();
        assert_eq!(pid.get_field_value(5), Some("Müller"));
    }

    /// Outbound size limit (client): a message over `max_message_size`
    /// must fail before any bytes hit the wire, not only when the echo
    /// trips the inbound limit.
    #[tokio::test]
    async fn test_client_send_rejects_oversize_before_transmit() {
        let server = MllpServer::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let mut conn = server.accept().await.unwrap();
            let res =
                tokio::time::timeout(Duration::from_millis(500), conn.receive_message()).await;
            assert!(res.is_err(), "oversize message was transmitted: {res:?}");
        });

        let config = MllpConfig::new().with_max_message_size(10);
        let mut client = MllpClient::connect_with_config(&addr.to_string(), config)
            .await
            .unwrap();
        let msg = parse_message(PIPELINED_MSG1).unwrap();
        assert!(MllpFrame::wrap(&msg.encode()).len() > 10);
        let err = client.send_message(&msg).await.unwrap_err();
        assert!(
            matches!(err, Error::MllpMessageTooLarge { limit: 10, .. }),
            "unexpected variant: {err:?}"
        );
        assert!(
            err.to_string().contains("exceeds maximum size"),
            "unexpected: {err}"
        );

        server_task.await.unwrap();
    }

    /// Outbound size limit (connection): same guarantee server-side.
    #[tokio::test]
    async fn test_connection_send_rejects_oversize_before_transmit() {
        use tokio::io::AsyncReadExt;

        let config = MllpConfig::new().with_max_message_size(10);
        let server = MllpServer::bind_with_config("127.0.0.1:0", config)
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let mut conn = server.accept().await.unwrap();
            let msg = parse_message(PIPELINED_MSG1).unwrap();
            let err = conn.send_message(&msg).await.unwrap_err();
            assert!(
                matches!(err, Error::MllpMessageTooLarge { limit: 10, .. }),
                "unexpected variant: {err:?}"
            );
            assert!(
                err.to_string().contains("exceeds maximum size"),
                "unexpected: {err}"
            );
        });

        // The server must not transmit anything: either no bytes arrive
        // or the connection closes without data.
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let mut buf = [0u8; 64];
        let res = tokio::time::timeout(Duration::from_millis(500), stream.read(&mut buf)).await;
        match res {
            Err(_) | Ok(Ok(0)) => {}
            other => panic!("oversize message was transmitted: {other:?}"),
        }

        server_task.await.unwrap();
    }

    /// EOF after a partial frame (client): must report a truncated-frame
    /// error, not the generic "Connection closed".
    #[tokio::test]
    async fn test_client_receive_partial_frame_eof_is_truncated() {
        async fn receive_after(peer_writes: Option<Vec<u8>>) -> Result<Message> {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server_task = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                if let Some(bytes) = peer_writes {
                    use tokio::io::AsyncWriteExt;
                    socket.write_all(&bytes).await.unwrap();
                }
                socket.shutdown().await.unwrap();
            });
            let mut client = MllpClient::connect_with_config(
                &addr.to_string(),
                MllpConfig::new().with_read_timeout(Duration::from_secs(5)),
            )
            .await
            .unwrap();
            let res = client.receive_message().await;
            server_task.await.unwrap();
            res
        }

        // Partial frame then EOF: truncation-specific error carrying the
        // buffered byte count.
        let partial = b"\x0BMSH|partial-no-terminator".to_vec();
        let partial_len = partial.len();
        let err = receive_after(Some(partial)).await.unwrap_err();
        assert!(
            matches!(err, Error::MllpTruncatedFrame { buffered } if buffered == partial_len),
            "unexpected variant: {err:?}"
        );
        assert!(err.to_string().contains("mid-frame"), "unexpected: {err}");

        // Clean EOF with nothing pending: still the generic error.
        let err = receive_after(None).await.unwrap_err();
        assert!(
            matches!(err, Error::Network(_)),
            "unexpected variant: {err:?}"
        );
        assert!(
            err.to_string().contains("Connection closed"),
            "unexpected: {err}"
        );
    }

    /// EOF after a partial frame (connection): same guarantee server-side.
    #[tokio::test]
    async fn test_connection_receive_partial_frame_eof_is_truncated() {
        async fn receive_after(peer_writes: Option<Vec<u8>>) -> Result<Message> {
            let server = MllpServer::bind_with_config(
                "127.0.0.1:0",
                MllpConfig::new().with_read_timeout(Duration::from_secs(5)),
            )
            .await
            .unwrap();
            let addr = server.local_addr().unwrap();
            let server_task = tokio::spawn(async move {
                let mut conn = server.accept().await.unwrap();
                conn.receive_message().await
            });
            let mut stream = TcpStream::connect(addr).await.unwrap();
            if let Some(bytes) = peer_writes {
                use tokio::io::AsyncWriteExt;
                stream.write_all(&bytes).await.unwrap();
            }
            stream.shutdown().await.unwrap();
            server_task.await.unwrap()
        }

        // Partial frame then EOF: truncation-specific error carrying the
        // buffered byte count.
        let partial = b"\x0BMSH|partial-no-terminator".to_vec();
        let partial_len = partial.len();
        let err = receive_after(Some(partial)).await.unwrap_err();
        assert!(
            matches!(err, Error::MllpTruncatedFrame { buffered } if buffered == partial_len),
            "unexpected variant: {err:?}"
        );
        assert!(err.to_string().contains("mid-frame"), "unexpected: {err}");

        // Clean EOF with nothing pending: still the generic error.
        let err = receive_after(None).await.unwrap_err();
        assert!(
            matches!(err, Error::Network(_)),
            "unexpected variant: {err:?}"
        );
        assert!(
            err.to_string().contains("Connection closed"),
            "unexpected: {err}"
        );
    }

    #[cfg(feature = "tls")]
    #[tokio::test]
    async fn tls_connect_handshake_times_out() {
        // Blackhole: accept TCP, then never speak TLS.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (_socket, _peer) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(60)).await;
        });

        let tls_config = crate::tls::TlsClientConfig::new().unwrap();
        let config = MllpConfig::new().with_connect_timeout(Duration::from_millis(200));
        let addr = addr.to_string();
        let connect = MllpClient::connect_tls_with_config(&addr, "localhost", tls_config, config);
        // The outer timeout only bounds a wedged (pre-fix) handshake.
        let result = tokio::time::timeout(Duration::from_secs(15), connect)
            .await
            .expect("connect_tls() wedged on a stalled TLS handshake");
        match result {
            Ok(_) => panic!("expected a handshake timeout, got a connection"),
            Err(err) => assert!(err.to_string().contains("timed out"), "unexpected: {err}"),
        }
    }

    #[cfg(feature = "tls")]
    #[tokio::test]
    async fn tls_accept_handshake_times_out() {
        use std::process::Command;

        // Self-signed server cert (never verified here: the stalled peer
        // sends nothing, so the server only needs something loadable).
        let dir = std::env::temp_dir().join(format!(
            "vyna_mllp_probe_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cert = dir.join("srv-cert.pem").to_str().unwrap().to_string();
        let key = dir.join("srv-key.pem").to_str().unwrap().to_string();
        let status = Command::new("openssl")
            .args([
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-keyout",
                &key,
                "-out",
                &cert,
                "-days",
                "2",
                "-subj",
                "/CN=localhost",
            ])
            .status()
            .expect("openssl must be installed for TLS tests");
        assert!(status.success(), "openssl req -x509 failed");

        let tls_config = crate::tls::TlsServerConfig::new(&cert, &key).unwrap();
        let config = MllpConfig::new().with_connect_timeout(Duration::from_millis(200));
        let server = MllpServer::bind_tls_with_config("127.0.0.1:0", tls_config, config)
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();

        // Stalled peer: connect, then never speak TLS. The socket must stay
        // open (an EOF would fail the handshake immediately instead).
        let _stall = TcpStream::connect(addr).await.unwrap();
        // The outer timeout only bounds a wedged (pre-fix) handshake; the
        // accept loop must stay usable for the next connection instead.
        let result = tokio::time::timeout(Duration::from_secs(15), server.accept())
            .await
            .expect("accept() wedged on a stalled TLS handshake");
        match result {
            Ok(_) => panic!("expected a handshake timeout, got a connection"),
            Err(err) => assert!(err.to_string().contains("timed out"), "unexpected: {err}"),
        }

        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Generate a CA plus a server certificate signed by it (requires
    /// openssl). Returns `(ca_cert, server_cert, server_key)`.
    #[cfg(feature = "tls")]
    fn generate_tls_test_certs(dir: &std::path::Path) -> (String, String, String) {
        use std::process::Command;

        let path = |name: &str| dir.join(name).to_str().unwrap().to_string();
        let (ca_key, ca_cert) = (path("ca-key.pem"), path("ca-cert.pem"));
        let (srv_key, srv_csr, srv_cert, srv_ext) = (
            path("srv-key.pem"),
            path("srv.csr"),
            path("srv-cert.pem"),
            path("srv-ext.cnf"),
        );
        std::fs::write(
            &srv_ext,
            "[v3_req]\nbasicConstraints = CA:FALSE\n\
             keyUsage = digitalSignature, keyEncipherment\n\
             extendedKeyUsage = serverAuth\n\
             subjectAltName = DNS:localhost,IP:127.0.0.1\n",
        )
        .unwrap();
        let run = |args: &[&str]| {
            let status = Command::new("openssl")
                .args(args)
                .status()
                .expect("openssl must be installed for TLS tests");
            assert!(status.success(), "openssl {args:?} failed");
        };
        run(&[
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            &ca_key,
            "-out",
            &ca_cert,
            "-days",
            "2",
            "-subj",
            "/CN=Test CA",
        ]);
        run(&[
            "req",
            "-new",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            &srv_key,
            "-out",
            &srv_csr,
            "-subj",
            "/CN=localhost",
        ]);
        run(&[
            "x509",
            "-req",
            "-in",
            &srv_csr,
            "-CA",
            &ca_cert,
            "-CAkey",
            &ca_key,
            "-CAcreateserial",
            "-out",
            &srv_cert,
            "-days",
            "2",
            "-extfile",
            &srv_ext,
            "-extensions",
            "v3_req",
        ]);
        (ca_cert, srv_cert, srv_key)
    }

    /// The TLS connect path must disable Nagle like the plain path, so
    /// small request/ACK turns do not stall on delayed-ACK interaction.
    #[cfg(feature = "tls")]
    #[tokio::test]
    async fn tls_client_enables_tcp_nodelay() {
        let dir = std::env::temp_dir().join(format!(
            "vyna_mllp_nodelay_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let (ca_cert, srv_cert, srv_key) = generate_tls_test_certs(&dir);

        let server_tls = crate::tls::TlsServerConfig::new(&srv_cert, &srv_key).unwrap();
        let server = MllpServer::bind_tls_with_config("127.0.0.1:0", server_tls, MllpConfig::new())
            .await
            .unwrap();
        let addr = server.local_addr().unwrap().to_string();
        let accept = tokio::spawn(async move { server.accept().await });

        let client_tls = crate::tls::TlsClientConfig::with_ca_cert(&ca_cert).unwrap();
        let client =
            MllpClient::connect_tls_with_config(&addr, "localhost", client_tls, MllpConfig::new())
                .await
                .unwrap();
        accept.await.unwrap().unwrap();

        assert_eq!(
            client.tcp_nodelay(),
            Some(true),
            "TLS connect left Nagle enabled"
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Pipelined extra ACK for request 1 must not be silently returned
    /// as the ACK for request 2: the second send fails loudly instead.
    #[tokio::test]
    async fn test_send_rejects_stale_buffered_frame() {
        async fn read_frame(socket: &mut TcpStream) -> Vec<u8> {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let n = socket.read(&mut chunk).await.unwrap();
                assert!(n > 0, "peer closed before sending frame");
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.iter().position(|b| *b == 0x0B) {
                    buf.drain(..pos);
                    break;
                }
            }
            loop {
                for i in 0..buf.len().saturating_sub(1) {
                    if buf[i] == 0x1C && buf[i + 1] == 0x0D {
                        return buf.drain(..i + 2).collect();
                    }
                }
                let n = socket.read(&mut chunk).await.unwrap();
                assert!(n > 0, "peer closed mid-frame");
                buf.extend_from_slice(&chunk[..n]);
            }
        }

        let ack1 = "MSH|^~\\&|R|F|S|F|20240115120100||ACK^A01^ACK|ACK1|P|2.5\rMSA|AA|REQ1\r";
        let stale = "MSH|^~\\&|R|F|S|F|20240115120100||ACK^A01^ACK|ACK-STALE|P|2.5\rMSA|AA|STALE\r";
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let server_task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _req1 = read_frame(&mut socket).await;
            let mut both = MllpFrame::wrap(ack1);
            both.extend_from_slice(&MllpFrame::wrap(stale));
            socket.write_all(&both).await.unwrap();
            // Client must refuse to send request 2 once the stale frame
            // is buffered, so this read must time out.
            let second =
                tokio::time::timeout(Duration::from_millis(500), read_frame(&mut socket)).await;
            assert!(second.is_err(), "stale frame did not block send #2");
        });

        let mut client = MllpClient::connect(&addr).await.unwrap();
        let req1 = parse_message("MSH|^~\\&|S|F|R|F|20240115||||ADT^A01|REQ1|P|2.5\r").unwrap();
        let req2 = parse_message("MSH|^~\\&|S|F|R|F|20240115||||ADT^A01|REQ2|P|2.5\r").unwrap();
        let first = client.send_message(&req1).await.unwrap();
        assert_eq!(first.get_control_id(), Some("ACK1"));
        let err = client.send_message(&req2).await.unwrap_err();
        assert!(
            err.to_string().contains("stale buffered"),
            "unexpected: {err}"
        );
        server_task.await.unwrap();
    }

    #[tokio::test]
    async fn test_post_accept_hook_runs_on_accepted_stream() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = calls.clone();

        let hook: PostAcceptHook = Arc::new(move |stream: &TcpStream| {
            // Verify we can read the peer address from the raw stream, then
            // bump a counter so the test can observe the hook ran.
            stream
                .peer_addr()
                .map_err(|e| Error::Network(format!("peer_addr failed: {e}")))?;
            calls_clone.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });

        let config = MllpConfig::default().with_post_accept_hook(hook);
        let server = MllpServer::bind_with_config("127.0.0.1:0", config)
            .await
            .expect("bind should succeed");
        let addr = server.local_addr().expect("local_addr");

        let accept_task = tokio::spawn(async move {
            let _ = server.accept().await;
        });

        let _client = TcpStream::connect(addr).await.expect("client connect");
        // Give the accept task a chance to run the hook.
        tokio::time::sleep(Duration::from_millis(50)).await;

        assert_eq!(calls.load(Ordering::SeqCst), 1);

        accept_task.abort();
        let _ = accept_task.await;
    }

    /// Split halves duplex independently: the read half delivers two
    /// pipelined frames from one TCP write, and the write half sends an
    /// ACK the peer reads back.
    #[tokio::test]
    async fn test_into_split_duplex_with_pipelined_frames() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let server = MllpServer::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();

        let server_task = tokio::spawn(async move {
            let conn = server.accept().await.unwrap();
            let (mut read_half, mut write_half) = conn.into_split();
            let first = read_half.receive_message().await.unwrap();
            let second = read_half.receive_message().await.unwrap();
            let ack = parse_message("MSH|^~\\&|R|F|S|F|20240115||ACK^A01^ACK|A1|P|2.5\rMSA|AA|1\r")
                .unwrap();
            write_half.send_message(&ack).await.unwrap();
            (first, second)
        });

        let mut sock = TcpStream::connect(addr).await.unwrap();
        let f1 = MllpFrame::wrap("MSH|^~\\&|S|F|R|F|20240115||ADT^A01|M1|P|2.5\r");
        let f2 = MllpFrame::wrap("MSH|^~\\&|S|F|R|F|20240115||ADT^A01|M2|P|2.5\r");
        let mut both = f1;
        both.extend_from_slice(&f2);
        sock.write_all(&both).await.unwrap();

        let mut buf = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let n = sock.read(&mut chunk).await.unwrap();
            assert!(n > 0, "server closed before ACK");
            buf.extend_from_slice(&chunk[..n]);
            if buf.ends_with(&[END_OF_BLOCK, CARRIAGE_RETURN]) {
                break;
            }
        }
        let ack_text = MllpFrame::unwrap(&buf).unwrap();
        assert!(ack_text.contains("MSA|AA|1"));

        let (first, second) = server_task.await.unwrap();
        assert_eq!(first.get_control_id(), Some("M1"));
        assert_eq!(second.get_control_id(), Some("M2"));
    }

    #[tokio::test]
    async fn the_payload_is_received_though_it_does_not_parse() {
        use tokio::io::AsyncWriteExt;

        let server = MllpServer::bind("127.0.0.1:0").await.unwrap();
        let mut sock = TcpStream::connect(server.local_addr().unwrap())
            .await
            .unwrap();
        let (mut read_half, _write_half) = server.accept().await.unwrap().into_split();

        let bad = b"MSH|^~\\&|S|F\rnot a segment \xFF";
        let good = "MSH|^~\\&|S|F|R|F|20240115||ADT^A01|M2|P|2.5\r";
        sock.write_all(&MllpFrame::wrap_bytes(bad)).await.unwrap();
        sock.write_all(&MllpFrame::wrap(good)).await.unwrap();

        let payload = read_half.receive_payload_opt().await.unwrap();
        assert_eq!(payload.as_deref(), Some(&bad[..]));
        // The next message is not affected.
        let next = read_half.receive_message().await.unwrap();
        assert_eq!(next.get_control_id(), Some("M2"));
    }

    /// ENH-001: downstream `bind_tls` error assertions need `MllpServer:
    /// Debug` for `unwrap_err` (E0277 without it).
    #[tokio::test]
    async fn test_server_bind_error_supports_unwrap_err() {
        let first = MllpServer::bind("127.0.0.1:0").await.unwrap();
        let addr = first.local_addr().unwrap();
        let err = MllpServer::bind(&addr.to_string()).await.unwrap_err();
        assert!(err.to_string().contains("Failed to bind"), "{err}");
    }

    /// ENH-001/ENH-003, plain side: server, client and connection all
    /// render with `Debug`, report `is_tls() == false`, and expose no
    /// peer certificate.
    #[tokio::test]
    async fn test_debug_and_plain_channel_introspection() {
        let server = MllpServer::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        let rendered = format!("{server:?}");
        assert!(rendered.contains("MllpServer"), "{rendered}");
        assert!(rendered.contains("tls: false"), "{rendered}");

        let accept_task = tokio::spawn(async move {
            let conn = server.accept().await.unwrap();
            assert!(!conn.is_tls());
            let rendered = format!("{conn:?}");
            assert!(rendered.contains("MllpConnection"), "{rendered}");
            #[cfg(feature = "tls")]
            assert!(conn.peer_certificate().is_none());
        });

        let client = MllpClient::connect(&addr.to_string()).await.unwrap();
        assert!(!client.is_tls());
        let rendered = format!("{client:?}");
        assert!(rendered.contains("MllpClient"), "{rendered}");
        #[cfg(feature = "tls")]
        assert!(client.peer_certificate().is_none());

        accept_task.await.unwrap();
    }

    /// The end-of-frame scan resumes across calls: feeding a frame one
    /// byte at a time tracks the buffer end, and a terminator split
    /// across calls still delivers exactly once.
    #[test]
    fn take_complete_frame_scan_resumes_and_delivers() {
        let mut buf = vec![START_OF_BLOCK];
        let mut scan = FrameScanState::default();
        for b in b"HELLO" {
            buf.push(*b);
            assert!(
                take_complete_frame(&mut buf, 1024, &mut scan)
                    .unwrap()
                    .is_none()
            );
            assert_eq!(scan.offset, buf.len() - 1);
        }
        // Terminator split across calls: FS first (no delivery, offset
        // parks on the FS), then CR delivers the frame.
        buf.push(END_OF_BLOCK);
        assert!(
            take_complete_frame(&mut buf, 1024, &mut scan)
                .unwrap()
                .is_none()
        );
        assert_eq!(buf[scan.offset], END_OF_BLOCK);
        buf.push(CARRIAGE_RETURN);
        let frame = take_complete_frame(&mut buf, 1024, &mut scan)
            .unwrap()
            .unwrap();
        assert_eq!(frame, MllpFrame::wrap("HELLO"));
        assert!(buf.is_empty());
    }

    /// Incremental reassembly must be linear, not O(n²): feed an 8 MB
    /// unterminated frame in 4 KB increments (the socket read size) and
    /// require the whole pass to finish promptly. Without the resumable
    /// scan each increment rescans the retained buffer (~8 GB of
    /// comparisons, ~40 s in debug — the shape that burned the SIT 30 s
    /// read timeout before the size cap could engage); with it each byte
    /// is examined once and the pass takes milliseconds.
    #[test]
    fn take_complete_frame_incremental_scan_is_linear() {
        const TOTAL: usize = 8 * 1024 * 1024;
        const CHUNK: usize = 4096;
        let mut buf = vec![START_OF_BLOCK];
        let mut scan = FrameScanState::default();
        let started = std::time::Instant::now();
        let mut fed = 1;
        while fed < TOTAL {
            let take = (TOTAL - fed).min(CHUNK);
            buf.resize(buf.len() + take, b'X');
            fed += take;
            assert!(
                take_complete_frame(&mut buf, 16 * 1024 * 1024, &mut scan)
                    .unwrap()
                    .is_none()
            );
        }
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "incremental scan took {} ms — O(n²) regression?",
            started.elapsed().as_millis()
        );
        assert_eq!(scan.offset, buf.len() - 1, "scan did not resume");
    }

    /// A complete frame that arrived alongside an oversize pipelined tail
    /// must still be delivered: the cap trips only once no complete
    /// frame remains. (This is why the cap is checked after the scan,
    /// not up front.)
    #[test]
    fn take_complete_frame_delivers_complete_frame_before_capping_tail() {
        let mut buf = MllpFrame::wrap("OK");
        buf.push(START_OF_BLOCK);
        buf.extend([b'Y'; 200]);
        let mut scan = FrameScanState::default();
        let frame = take_complete_frame(&mut buf, 100, &mut scan)
            .unwrap()
            .unwrap();
        assert_eq!(frame, MllpFrame::wrap("OK"));
        let err = take_complete_frame(&mut buf, 100, &mut scan).unwrap_err();
        assert!(
            matches!(
                err,
                Error::MllpMessageTooLarge {
                    limit: 100,
                    actual: 201
                }
            ),
            "unexpected: {err:?}"
        );
    }

    /// SIT FIND-003 mirror: an 11 MB frame against the 10 MB default cap
    /// with a 30 s read timeout must fail fast with `MllpMessageTooLarge`,
    /// not burn the timeout in scan time and report a bare timeout.
    #[tokio::test]
    async fn test_inbound_oversize_frame_fails_fast_with_too_large() {
        const CAP: usize = 10 * 1024 * 1024;
        let payload = vec![b'X'; 11 * 1024 * 1024];
        let framed = MllpFrame::wrap_bytes(&payload);

        let config = MllpConfig::new()
            .with_max_message_size(CAP)
            .with_read_timeout(Duration::from_secs(30));
        let server = MllpServer::bind_with_config("127.0.0.1:0", config)
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let mut conn = server.accept().await.unwrap();
            let started = std::time::Instant::now();
            let err = conn.receive_message().await.unwrap_err();
            (err, started.elapsed())
        });

        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(&framed).await.unwrap();

        let (err, elapsed) = server_task.await.unwrap();
        assert!(
            matches!(err, Error::MllpMessageTooLarge { limit: CAP, .. }),
            "oversize frame misreported: {err:?}"
        );
        assert!(
            elapsed < Duration::from_secs(10),
            "cap engaged after {} ms — scan regressed to O(n²)?",
            elapsed.as_millis()
        );
    }

    /// A read timeout with bytes already reassembled reports the buffered
    /// count (stalled mid-frame sender), not a context-free timeout.
    #[tokio::test]
    async fn test_connection_mid_frame_timeout_reports_buffered_bytes() {
        let partial = b"\x0BMSH|partial-no-terminator".to_vec();
        let partial_len = partial.len();
        let config = MllpConfig::new().with_read_timeout(Duration::from_millis(200));
        let server = MllpServer::bind_with_config("127.0.0.1:0", config)
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let mut conn = server.accept().await.unwrap();
            conn.receive_message().await.unwrap_err()
        });

        // Hold the socket open: EOF would report truncation instead.
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(&partial).await.unwrap();
        let err = server_task.await.unwrap();
        assert!(
            matches!(err, Error::MllpReadTimeout { buffered, .. } if buffered == partial_len),
            "unexpected: {err:?}"
        );
        assert!(
            err.to_string()
                .contains(&format!("{partial_len} bytes buffered")),
            "unexpected: {err}"
        );
        drop(stream);
    }

    /// A read timeout with nothing received reports zero buffered bytes
    /// (idle peer) — the other half of the mid-frame/idle distinction.
    #[tokio::test]
    async fn test_connection_idle_timeout_reports_zero_buffered() {
        let config = MllpConfig::new().with_read_timeout(Duration::from_millis(200));
        let server = MllpServer::bind_with_config("127.0.0.1:0", config)
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let mut conn = server.accept().await.unwrap();
            conn.receive_message().await.unwrap_err()
        });

        // Connect and stay silent with the socket held open.
        let _stream = TcpStream::connect(addr).await.unwrap();
        let err = server_task.await.unwrap();
        assert!(
            matches!(err, Error::MllpReadTimeout { buffered: 0, .. }),
            "unexpected: {err:?}"
        );
    }

    /// Client side of the mid-frame timeout: the buffered count is
    /// reported here too.
    #[tokio::test]
    async fn test_client_mid_frame_timeout_reports_buffered_bytes() {
        let partial = b"\x0BMSH|partial-no-terminator".to_vec();
        let partial_len = partial.len();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.write_all(&partial).await.unwrap();
            // Hold the socket open past the client timeout.
            tokio::time::sleep(Duration::from_secs(5)).await;
        });

        let mut client = MllpClient::connect_with_config(
            &addr.to_string(),
            MllpConfig::new().with_read_timeout(Duration::from_millis(200)),
        )
        .await
        .unwrap();
        let err = client.receive_message().await.unwrap_err();
        assert!(
            matches!(err, Error::MllpReadTimeout { buffered, .. } if buffered == partial_len),
            "unexpected: {err:?}"
        );

        server_task.abort();
        let _ = server_task.await;
    }

    /// Split read half: the timeout error carries the buffered count,
    /// and the retained bytes still assemble once the rest arrives.
    #[tokio::test]
    async fn test_read_half_timeout_keeps_buffered_bytes() {
        let text = "MSH|^~\\&|S|F|R|F|20240115||ADT^A01|T1|P|2.5\r";
        let mut partial = vec![START_OF_BLOCK];
        partial.extend_from_slice(text.as_bytes());
        let partial_len = partial.len();

        let config = MllpConfig::new().with_read_timeout(Duration::from_millis(200));
        let server = MllpServer::bind_with_config("127.0.0.1:0", config)
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let conn = server.accept().await.unwrap();
            let (mut read_half, _write_half) = conn.into_split();
            let err = read_half.receive_message().await.unwrap_err();
            (err, read_half)
        });

        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(&partial).await.unwrap();
        let (err, mut read_half) = server_task.await.unwrap();
        assert!(
            matches!(err, Error::MllpReadTimeout { buffered, .. } if buffered == partial_len),
            "unexpected: {err:?}"
        );

        // The rest of the frame arrives late: reassembly resumes where
        // the timeout left off instead of losing the buffered bytes.
        stream
            .write_all(&[END_OF_BLOCK, CARRIAGE_RETURN])
            .await
            .unwrap();
        let message = read_half.receive_message().await.unwrap();
        assert_eq!(message.get_control_id(), Some("T1"));
    }

    /// A pipelined frame already buffered is delivered even after the
    /// read-timeout window has passed: buffered frames never wait on
    /// the timeout.
    #[tokio::test]
    async fn test_buffered_frame_survives_timeout_window() {
        let config = MllpConfig::new().with_read_timeout(Duration::from_millis(50));
        let server = MllpServer::bind_with_config("127.0.0.1:0", config)
            .await
            .unwrap();
        let addr = server.local_addr().unwrap();

        let server_task = tokio::spawn(async move {
            let mut conn = server.accept().await.unwrap();
            let first = conn.receive_message().await.unwrap();
            // Sleep past the read-timeout window before the second
            // receive: it must still be served from the buffer.
            tokio::time::sleep(Duration::from_millis(200)).await;
            let second = conn.receive_message().await.unwrap();
            (first, second)
        });

        let mut stream = TcpStream::connect(addr).await.unwrap();
        let mut both = MllpFrame::wrap(PIPELINED_MSG1);
        both.extend_from_slice(&MllpFrame::wrap(PIPELINED_MSG2));
        stream.write_all(&both).await.unwrap();

        let (first, second) = server_task.await.unwrap();
        assert_eq!(first.get_control_id(), Some("PIPE1"));
        assert_eq!(second.get_control_id(), Some("PIPE2"));
    }
}
