//! HL7 character set support (MSH-18, HL7 table 0211)
//!
//! HL7 messages declare their wire encoding in MSH-18. [`CharacterSet`] maps
//! that declaration to a text encoding so inbound wire bytes can be decoded
//! and outbound messages encoded in anything from ASCII to ISO-8859-16 to
//! the multibyte East-Asian encodings APAC senders declare:
//!
//! ```rust
//! use vyna_hl7_core::charset::CharacterSet;
//!
//! // ISO-8859-1 bytes for "M\xfcller" with MSH-18 = 8859/1.
//! let wire: &[u8] = b"MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|1|P|2.5.1||||||8859/1\rPID|1||1||M\xfcller||19800101|M\r";
//! let text = CharacterSet::decode_message(wire).unwrap();
//! assert!(text.contains("M\u{fc}ller"));
//! ```
//!
//! Conversion is strict: malformed input and unmappable characters are
//! errors, never silent replacements.

use std::fmt;
use std::str::FromStr;

use crate::error::{Error, Result};

/// Suffix listing every supported MSH-18 value, shared by error messages.
const SUPPORTED_SETS: &str = "supported: ASCII, UNICODE UTF-8, 8859/1-8859/11, 8859/13-8859/16, \
     SHIFT_JIS, EUC-JP, EUC-KR, GB 18030-2000, BIG-5, ISO IR87";

/// HL7 character set from MSH-18 (HL7 table 0211).
///
/// Single-byte encodings, UTF-8, and the multibyte East-Asian encodings
/// APAC senders declare. `UNICODE` (UTF-16) is rejected because MLLP
/// framing is byte-oriented and cannot frame UTF-16 payloads; peers must
/// send `UNICODE UTF-8` instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CharacterSet {
    /// 7-bit ASCII (`ASCII`).
    Ascii,
    /// UTF-8 (`UNICODE UTF-8`). Also the default when MSH-18 is empty, and
    /// what the table's other name for ASCII (`ISO IR6`) parses to: UTF-8
    /// decoding is byte-identical on ASCII input, and tolerates the UTF-8
    /// senders who declare the ASCII name in practice.
    Utf8,
    /// ISO-8859-N single-byte encoding (`8859/N`).
    ///
    /// `N` must be 1-11 or 13-16; anything else fails conversion with an
    /// unsupported-character-set error instead of panicking.
    Iso8859(u8),
    /// Shift_JIS (`SHIFT_JIS`, also `SHIFT-JIS` / `SJIS`).
    ShiftJis,
    /// EUC-JP (`EUC-JP`).
    EucJp,
    /// EUC-KR (`EUC-KR`, also the table spelling `KS X 1001`).
    EucKr,
    /// GB18030 (`GB 18030-2000`, also `GB18030`).
    Gb18030,
    /// Big5 (`BIG-5`, also `BIG5`).
    Big5,
    /// ISO-2022-JP (`ISO IR87`, also `ISO IR14` / `ISO IR159`).
    ///
    /// The IR values name a character SET carried with ISO-2022 escape
    /// sequences, so ISO-2022-JP is the decoder — not a flat 8-bit table.
    Iso2022Jp,
}

impl CharacterSet {
    /// Parse an MSH-18 character set declaration.
    ///
    /// Matching is case-insensitive, surrounding whitespace is ignored, and
    /// only the first repetition is used when MSH-18 repeats. An empty value
    /// means the sender declared nothing and returns the default (UTF-8).
    /// Common aliases (`UTF-8`, `ISO-8859-1`, `WINDOWS-1252`, `SHIFT-JIS`,
    /// ...) are accepted alongside the canonical table 0211 values.
    pub fn from_msh18(value: &str) -> Result<Self> {
        let first = value.split('~').next().unwrap_or("").trim();
        if first.is_empty() {
            return Ok(Self::default());
        }
        let upper = first.to_ascii_uppercase();
        let words: Vec<&str> = upper.split_whitespace().collect();
        let normalized = words.join(" ");
        match normalized.as_str() {
            "ASCII" => Ok(Self::Ascii),
            // The table's other name for ASCII decodes as UTF-8: identical
            // on ASCII input, and the tolerant reading for UTF-8 senders.
            "ISO IR6" => Ok(Self::Utf8),
            "UNICODE UTF-8" | "UTF-8" | "UTF8" => Ok(Self::Utf8),
            // The JIS character sets ride ISO-2022 escape sequences, so one
            // decoder serves all three IR declarations (plus the encoding's
            // own name, which senders use as well).
            "ISO IR14" | "ISO IR87" | "ISO IR159" | "ISO-2022-JP" => Ok(Self::Iso2022Jp),
            "GB 18030-2000" | "GB18030" => Ok(Self::Gb18030),
            "KS X 1001" => Ok(Self::EucKr),
            "BIG-5" | "BIG5" => Ok(Self::Big5),
            "SHIFT_JIS" | "SHIFT-JIS" | "SJIS" => Ok(Self::ShiftJis),
            "EUC-JP" => Ok(Self::EucJp),
            "EUC-KR" => Ok(Self::EucKr),
            "UNICODE" => Err(Error::Decoding(
                "character set 'UNICODE' (UTF-16) is not supported; use 'UNICODE UTF-8' or a single-byte encoding instead"
                    .to_string(),
            )),
            "WINDOWS-1252" | "WINDOWS1252" => Ok(Self::Iso8859(1)),
            _ => {
                if let Some(number) = parse_8859_number(&normalized) {
                    return match number {
                        1..=11 | 13..=16 => Ok(Self::Iso8859(number)),
                        12 => Err(Error::Decoding(
                            "character set '8859/12' was withdrawn and has no registered encoding"
                                .to_string(),
                        )),
                        _ => Err(Error::Decoding(format!(
                            "unsupported character set '{}' in MSH-18 ({SUPPORTED_SETS})",
                            truncate_declaration(first)
                        ))),
                    };
                }
                Err(Error::Decoding(format!(
                    "unsupported character set '{}' in MSH-18 ({SUPPORTED_SETS})",
                    truncate_declaration(first)
                )))
            }
        }
    }

    /// Detect the character set of raw wire bytes from MSH-18.
    ///
    /// Returns the default (UTF-8) when the bytes do not start with an MSH
    /// segment or MSH-18 is empty. A UTF-16 byte-order mark is rejected
    /// because UTF-16 cannot be framed by MLLP.
    pub fn detect(bytes: &[u8]) -> Result<Self> {
        if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
            return Err(Error::Decoding(
                "message appears to be UTF-16 encoded (byte-order mark found); UTF-16 is not supported, send as UNICODE UTF-8 instead"
                    .to_string(),
            ));
        }
        match extract_msh18(bytes) {
            Some(value) => Self::from_msh18(value),
            None => Ok(Self::default()),
        }
    }

    /// Decode raw wire bytes to text using the MSH-18 declaration.
    ///
    /// This is [`detect`](Self::detect) followed by [`decode`](Self::decode), plus
    /// tolerance for a leading UTF-8 byte-order mark when the declared (or
    /// default) character set is UTF-8.
    pub fn decode_message(bytes: &[u8]) -> Result<String> {
        let charset = Self::detect(bytes)?;
        let body = match charset {
            Self::Utf8 => bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes),
            _ => bytes,
        };
        charset.decode(body)
    }

    /// Decode bytes in this character set. Malformed input is an error.
    pub fn decode(self, bytes: &[u8]) -> Result<String> {
        match self {
            Self::Ascii => decode_ascii(bytes),
            Self::Utf8 => std::str::from_utf8(bytes).map(str::to_string).map_err(|e| {
                Error::Decoding(format!(
                    "message bytes are not valid UTF-8: {e}; declare the sender's character set in MSH-18"
                ))
            }),
            Self::Iso8859(number) => {
                let encoding = single_byte_encoding(number).ok_or_else(|| {
                    Error::Decoding(unsupported_8859_message(number))
                })?;
                decode_with_encoding(encoding, bytes, &format!("8859/{number}"))
            }
            Self::ShiftJis | Self::EucJp | Self::EucKr | Self::Gb18030 | Self::Big5
            | Self::Iso2022Jp => decode_with_encoding(multibyte_encoding(self), bytes, &self.msh18()),
        }
    }

    /// Encode text to wire bytes in this character set.
    ///
    /// Characters that have no representation in the target set are an
    /// error; nothing is silently replaced or dropped.
    pub fn encode(self, text: &str) -> Result<Vec<u8>> {
        match self {
            Self::Ascii => {
                if let Some(offender) = text.chars().find(|c| !c.is_ascii()) {
                    return Err(Error::Encoding(format!(
                        "character U+{:04X} cannot be encoded in ASCII",
                        offender as u32
                    )));
                }
                Ok(text.as_bytes().to_vec())
            }
            Self::Utf8 => Ok(text.as_bytes().to_vec()),
            Self::Iso8859(number) => {
                let encoding = single_byte_encoding(number)
                    .ok_or_else(|| Error::Encoding(unsupported_8859_message(number)))?;
                encode_with_encoding(encoding, text, &format!("8859/{number}"), self)
            }
            Self::ShiftJis
            | Self::EucJp
            | Self::EucKr
            | Self::Gb18030
            | Self::Big5
            | Self::Iso2022Jp => {
                encode_with_encoding(multibyte_encoding(self), text, &self.msh18(), self)
            }
        }
    }

    /// First character with no representation in this character set, if any.
    ///
    /// Returns `None` for UTF-8 (everything is representable) and for
    /// 8859 parts with no registered encoding.
    pub fn find_unmappable(self, text: &str) -> Option<char> {
        match self {
            Self::Ascii => text.chars().find(|c| !c.is_ascii()),
            Self::Utf8 => None,
            Self::Iso8859(number) => find_unmappable_with(single_byte_encoding(number)?, text),
            Self::ShiftJis
            | Self::EucJp
            | Self::EucKr
            | Self::Gb18030
            | Self::Big5
            | Self::Iso2022Jp => find_unmappable_with(multibyte_encoding(self), text),
        }
    }

    /// Canonical MSH-18 declaration for this set: the HL7 table 0211 value
    /// where the table names one, otherwise the spelling senders use.
    pub fn msh18(self) -> String {
        match self {
            Self::Ascii => "ASCII".to_string(),
            Self::Utf8 => "UNICODE UTF-8".to_string(),
            Self::Iso8859(number) => format!("8859/{number}"),
            Self::ShiftJis => "SHIFT_JIS".to_string(),
            Self::EucJp => "EUC-JP".to_string(),
            Self::EucKr => "EUC-KR".to_string(),
            Self::Gb18030 => "GB 18030-2000".to_string(),
            Self::Big5 => "BIG-5".to_string(),
            Self::Iso2022Jp => "ISO IR87".to_string(),
        }
    }

    /// IANA character set name, for MIME parameters such as HTTP
    /// `Content-Type: ...; charset=iso-8859-1`.
    pub fn iana_name(self) -> String {
        match self {
            Self::Ascii => "us-ascii".to_string(),
            Self::Utf8 => "utf-8".to_string(),
            Self::Iso8859(number) => format!("iso-8859-{number}"),
            Self::ShiftJis => "shift_jis".to_string(),
            Self::EucJp => "euc-jp".to_string(),
            Self::EucKr => "euc-kr".to_string(),
            Self::Gb18030 => "gb18030".to_string(),
            Self::Big5 => "big5".to_string(),
            Self::Iso2022Jp => "iso-2022-jp".to_string(),
        }
    }

    /// Parse an IANA character set name from a MIME `charset` parameter.
    ///
    /// Matching is case-insensitive and surrounding quotes are ignored, so
    /// both `charset=iso-8859-1` and `charset="ISO-8859-1"` work. Names
    /// outside the supported set are an error.
    pub fn from_iana(value: &str) -> Result<Self> {
        let unquoted = value.trim().trim_matches('"').trim();
        if unquoted.eq_ignore_ascii_case("us-ascii") || unquoted.eq_ignore_ascii_case("usascii") {
            return Ok(Self::Ascii);
        }
        Self::from_msh18(unquoted).map_err(|_| {
            Error::Decoding(format!(
                "unsupported IANA character set '{}' ({SUPPORTED_SETS})",
                truncate_declaration(value)
            ))
        })
    }
}

impl Default for CharacterSet {
    /// UTF-8: preserves the historical behavior of accepting UTF-8 text when
    /// the sender declares no character set in MSH-18.
    fn default() -> Self {
        Self::Utf8
    }
}

impl FromStr for CharacterSet {
    type Err = Error;

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        Self::from_msh18(value)
    }
}

impl fmt::Display for CharacterSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.msh18())
    }
}

/// Parse the numeric part of an `8859/N` style label. Returns `None` when the
/// label has no recognized 8859 prefix or the suffix is not a number.
fn parse_8859_number(normalized: &str) -> Option<u8> {
    for prefix in ["8859/", "8859-", "ISO-8859-", "ISO_8859-"] {
        if let Some(number) = normalized.strip_prefix(prefix) {
            return number.parse().ok();
        }
    }
    None
}

/// The `encoding_rs` encoding for a multibyte [`CharacterSet`].
///
/// Total over the six multibyte sets: each has a registered encoding, so
/// unlike [`single_byte_encoding`] this cannot return `None`. The three
/// non-multibyte arms are unreachable by construction — [`decode`](CharacterSet::decode),
/// [`encode`](CharacterSet::encode) and
/// [`find_unmappable`](CharacterSet::find_unmappable) only call this for the
/// six — and a newly added set is a compile error here, which is the point:
/// it forces the author to choose that set's decoder deliberately.
fn multibyte_encoding(set: CharacterSet) -> &'static encoding_rs::Encoding {
    use encoding_rs::{BIG5, EUC_JP, EUC_KR, GB18030, ISO_2022_JP, SHIFT_JIS};
    match set {
        CharacterSet::ShiftJis => SHIFT_JIS,
        CharacterSet::EucJp => EUC_JP,
        CharacterSet::EucKr => EUC_KR,
        CharacterSet::Gb18030 => GB18030,
        CharacterSet::Big5 => BIG5,
        CharacterSet::Iso2022Jp => ISO_2022_JP,
        CharacterSet::Ascii | CharacterSet::Utf8 | CharacterSet::Iso8859(_) => {
            unreachable!("multibyte_encoding called for a non-multibyte set")
        }
    }
}

/// Decode through an `encoding_rs` encoding. Malformed input is an error
/// naming the declared set — never a silent replacement.
fn decode_with_encoding(
    encoding: &'static encoding_rs::Encoding,
    bytes: &[u8],
    label: &str,
) -> Result<String> {
    encoding
        .decode_without_bom_handling_and_without_replacement(bytes)
        .map(|text| text.into_owned())
        .ok_or_else(|| Error::Decoding(format!("message bytes cannot be decoded as {label}")))
}

/// Encode through an `encoding_rs` encoding. Unmappable characters are an
/// error naming the offender's codepoint (never echoing patient data);
/// nothing is silently replaced or dropped.
fn encode_with_encoding(
    encoding: &'static encoding_rs::Encoding,
    text: &str,
    label: &str,
    set: CharacterSet,
) -> Result<Vec<u8>> {
    let (bytes, _, had_errors) = encoding.encode(text);
    if !had_errors && !text.contains(|c| becomes_ascii(encoding, c)) {
        return Ok(bytes.into_owned());
    }
    match set.find_unmappable(text) {
        Some(offender) => Err(Error::Encoding(format!(
            "character U+{:04X} cannot be encoded in {label}",
            offender as u32
        ))),
        None => Err(Error::Encoding(format!(
            "message text cannot be encoded in {label}"
        ))),
    }
}

/// Whether `encoding` writes the non-ASCII character `c` as an ASCII byte.
///
/// The Shift_JIS and EUC-JP encoders write YEN SIGN as 0x5C and OVERLINE as
/// 0x7E. The reader takes these for `\` and `~`, which are HL7 delimiters by
/// default, so the two characters count as unmappable.
fn becomes_ascii(encoding: &'static encoding_rs::Encoding, c: char) -> bool {
    matches!(c, '\u{A5}' | '\u{203E}')
        && (encoding == encoding_rs::SHIFT_JIS || encoding == encoding_rs::EUC_JP)
}

/// First character with no representation under an `encoding_rs` encoding.
fn find_unmappable_with(encoding: &'static encoding_rs::Encoding, text: &str) -> Option<char> {
    let mut buffer = [0u8; 4];
    text.chars().find(|c| {
        if becomes_ascii(encoding, *c) {
            return true;
        }
        let encoded = c.encode_utf8(&mut buffer);
        let (_, _, failed) = encoding.encode(encoded);
        failed
    })
}

/// Map an 8859 part number to its `encoding_rs` encoding.
///
/// Part 1 resolves to windows-1252 per the WHATWG Encoding Standard, which
/// unifies ISO-8859-1 with windows-1252 (a strict superset that also maps
/// 0x80-0x9F to printable characters such as the euro sign).
fn single_byte_encoding(number: u8) -> Option<&'static encoding_rs::Encoding> {
    use encoding_rs::{
        ISO_8859_2, ISO_8859_3, ISO_8859_4, ISO_8859_5, ISO_8859_6, ISO_8859_7, ISO_8859_8,
        ISO_8859_10, ISO_8859_13, ISO_8859_14, ISO_8859_15, ISO_8859_16, WINDOWS_874, WINDOWS_1252,
        WINDOWS_1254,
    };
    match number {
        1 => Some(WINDOWS_1252),
        2 => Some(ISO_8859_2),
        3 => Some(ISO_8859_3),
        4 => Some(ISO_8859_4),
        5 => Some(ISO_8859_5),
        6 => Some(ISO_8859_6),
        7 => Some(ISO_8859_7),
        8 => Some(ISO_8859_8),
        9 => Some(WINDOWS_1254),
        10 => Some(ISO_8859_10),
        11 => Some(WINDOWS_874),
        13 => Some(ISO_8859_13),
        14 => Some(ISO_8859_14),
        15 => Some(ISO_8859_15),
        16 => Some(ISO_8859_16),
        _ => None,
    }
}

/// Cap an echoed MSH-18 declaration at 32 chars plus length.
fn truncate_declaration(value: &str) -> String {
    const MAX: usize = 32;
    let count = value.chars().count();
    if count <= MAX {
        value.to_string()
    } else {
        let head: String = value.chars().take(MAX).collect();
        format!("{head}... ({} chars total)", count)
    }
}

/// Error message for an 8859 part with no registered encoding.
fn unsupported_8859_message(number: u8) -> String {
    if number == 12 {
        "character set '8859/12' was withdrawn and has no registered encoding".to_string()
    } else {
        format!("unsupported character set '8859/{number}' ({SUPPORTED_SETS})")
    }
}

/// Strict 7-bit ASCII decode with the offending byte in the error.
fn decode_ascii(bytes: &[u8]) -> Result<String> {
    if let Some((offset, byte)) = bytes
        .iter()
        .enumerate()
        .find(|(_, byte)| !byte.is_ascii())
        .map(|(index, byte)| (index, *byte))
    {
        return Err(Error::Decoding(format!(
            "message bytes are not valid ASCII (byte 0x{byte:02X} at offset {offset}); declare the sender's character set in MSH-18"
        )));
    }
    // Every byte is ASCII, so this conversion cannot fail.
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_string()),
        Err(e) => Err(Error::Decoding(format!(
            "message bytes are not valid ASCII: {e}"
        ))),
    }
}

/// Extract the raw MSH-18 value from wire bytes without decoding them.
///
/// MSH-18 is *inside* the message whose encoding it declares, so finding it
/// means scanning bytes before knowing how to read them. `0x7C` (`|`) is a
/// legal trail byte in Shift_JIS, Big5 and GB18030, so a naive split can land
/// inside a multi-byte character when MSH-3/4/5/6 carry non-ASCII text.
///
/// That is tolerated rather than solved, because it degrades safely: only an
/// entirely ASCII value is even considered, so a mis-split either yields
/// non-ASCII bytes (no declaration found — [`detect`](CharacterSet::detect)
/// falls back to UTF-8) or an unknown token (a loud refusal). Either way
/// nothing is silently mis-decoded, and a partner can never be made *worse*
/// off by the scan going wrong.
///
/// Returns `None` when the bytes do not start with an MSH segment or MSH-18
/// is absent or non-ASCII.
fn extract_msh18(bytes: &[u8]) -> Option<&str> {
    let scanned = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let end = scanned
        .iter()
        .position(|&byte| byte == b'\r' || byte == b'\n')
        .unwrap_or(scanned.len());
    let header = &scanned[..end];
    if !header.starts_with(b"MSH") {
        return None;
    }
    // MSH-1 is the separator itself, stored at index 3.
    let separator = *header.get(3)?;
    let mut fields = header.split(|&byte| byte == separator);
    fields.next()?;
    // MSH-2 is now at index 0, so MSH-18 is at index 16.
    let raw = fields.nth(16)?;
    std::str::from_utf8(raw).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn msh18_labels_parse_to_expected_sets() {
        let cases = [
            ("ASCII", CharacterSet::Ascii),
            ("ascii", CharacterSet::Ascii),
            ("  ASCII  ", CharacterSet::Ascii),
            ("UNICODE UTF-8", CharacterSet::Utf8),
            ("unicode utf-8", CharacterSet::Utf8),
            ("UTF-8", CharacterSet::Utf8),
            ("utf8", CharacterSet::Utf8),
            ("8859/1", CharacterSet::Iso8859(1)),
            ("8859/15", CharacterSet::Iso8859(15)),
            ("8859-2", CharacterSet::Iso8859(2)),
            ("ISO-8859-3", CharacterSet::Iso8859(3)),
            ("iso_8859-4", CharacterSet::Iso8859(4)),
            ("WINDOWS-1252", CharacterSet::Iso8859(1)),
            // The table's other name for ASCII decodes as UTF-8.
            ("ISO IR6", CharacterSet::Utf8),
            // Multibyte East-Asian declarations.
            ("SHIFT_JIS", CharacterSet::ShiftJis),
            ("shift-jis", CharacterSet::ShiftJis),
            ("SJIS", CharacterSet::ShiftJis),
            ("EUC-JP", CharacterSet::EucJp),
            ("EUC-KR", CharacterSet::EucKr),
            ("KS X 1001", CharacterSet::EucKr),
            ("GB 18030-2000", CharacterSet::Gb18030),
            ("gb18030", CharacterSet::Gb18030),
            ("BIG-5", CharacterSet::Big5),
            ("big5", CharacterSet::Big5),
            ("ISO IR14", CharacterSet::Iso2022Jp),
            ("ISO IR87", CharacterSet::Iso2022Jp),
            ("ISO IR159", CharacterSet::Iso2022Jp),
            ("iso-2022-jp", CharacterSet::Iso2022Jp),
            // First repetition wins; empty means undeclared.
            ("8859/1~8859/2", CharacterSet::Iso8859(1)),
            ("", CharacterSet::Utf8),
            ("   ", CharacterSet::Utf8),
        ];
        for (label, expected) in cases {
            assert_eq!(
                CharacterSet::from_msh18(label).unwrap(),
                expected,
                "label {label:?}"
            );
        }
    }

    #[test]
    fn unsupported_msh18_labels_are_rejected() {
        for label in [
            "FOO-99",
            "8859/12",
            "8859/0",
            "8859/17",
            "UNICODE",
            "CNS 11643-1992",
            "UNICODE UTF-32",
            "UTF-16",
        ] {
            assert!(
                CharacterSet::from_msh18(label).is_err(),
                "label {label:?} must be rejected"
            );
        }
        let withdrawn = CharacterSet::from_msh18("8859/12").unwrap_err();
        assert!(withdrawn.to_string().contains("withdrawn"));
        let utf16 = CharacterSet::from_msh18("UNICODE").unwrap_err();
        assert!(utf16.to_string().contains("UTF-16"));
    }

    #[test]
    fn canonical_msh18_values_round_trip() {
        let sets = [
            CharacterSet::Ascii,
            CharacterSet::Utf8,
            CharacterSet::Iso8859(1),
            CharacterSet::Iso8859(2),
            CharacterSet::Iso8859(5),
            CharacterSet::Iso8859(9),
            CharacterSet::Iso8859(11),
            CharacterSet::Iso8859(15),
            CharacterSet::Iso8859(16),
            CharacterSet::ShiftJis,
            CharacterSet::EucJp,
            CharacterSet::EucKr,
            CharacterSet::Gb18030,
            CharacterSet::Big5,
            CharacterSet::Iso2022Jp,
        ];
        for set in sets {
            assert_eq!(CharacterSet::from_msh18(&set.msh18()).unwrap(), set);
            assert_eq!(set.to_string(), set.msh18());
        }
        assert_eq!(CharacterSet::Ascii.msh18(), "ASCII");
        assert_eq!(CharacterSet::Utf8.msh18(), "UNICODE UTF-8");
        assert_eq!(CharacterSet::Iso8859(1).msh18(), "8859/1");
        assert_eq!(CharacterSet::ShiftJis.msh18(), "SHIFT_JIS");
        assert_eq!(CharacterSet::EucJp.msh18(), "EUC-JP");
        assert_eq!(CharacterSet::EucKr.msh18(), "EUC-KR");
        assert_eq!(CharacterSet::Gb18030.msh18(), "GB 18030-2000");
        assert_eq!(CharacterSet::Big5.msh18(), "BIG-5");
        assert_eq!(CharacterSet::Iso2022Jp.msh18(), "ISO IR87");
    }

    #[test]
    fn invalid_part_numbers_fail_conversion_without_panicking() {
        for number in [0, 12, 17, 99, 255] {
            let set = CharacterSet::Iso8859(number);
            assert!(set.encode("plain").is_err());
            assert!(set.decode(b"plain").is_err());
        }
    }

    #[test]
    fn single_byte_encodings_round_trip() {
        let cases = [
            (CharacterSet::Ascii, "Muller 123"),
            (CharacterSet::Utf8, "Müller 北京 €"),
            (CharacterSet::Iso8859(1), "Müller € naïve"),
            (CharacterSet::Iso8859(2), "Łódź Ąćę"),
            (CharacterSet::Iso8859(3), "Ħaż-Żmien"),
            (CharacterSet::Iso8859(4), "Ēķu Āč"),
            (CharacterSet::Iso8859(5), "АБВ абв"),
            (CharacterSet::Iso8859(6), "ا ب ت"),
            (CharacterSet::Iso8859(7), "αβγ ΑΒΓ"),
            (CharacterSet::Iso8859(8), "אבג"),
            (CharacterSet::Iso8859(9), "ğüşöçı İĞ"),
            (CharacterSet::Iso8859(10), "Āčē Đš"),
            (CharacterSet::Iso8859(11), "กขค"),
            (CharacterSet::Iso8859(13), "ąčę ĄČĘ"),
            (CharacterSet::Iso8859(14), "ḃċḋ ĊḊ"),
            (CharacterSet::Iso8859(15), "Müller € ŠšŽž"),
            (CharacterSet::Iso8859(16), "ȘșȚț Ăâ"),
        ];
        for (set, text) in cases {
            let bytes = set.encode(text).unwrap();
            assert_eq!(set.decode(&bytes).unwrap(), text, "charset {set}");
        }
    }

    #[test]
    fn multibyte_encodings_round_trip() {
        let cases = [
            // One patient name per script, in the encoding its sender uses.
            (CharacterSet::ShiftJis, "田中太郎"),
            (CharacterSet::EucJp, "田中太郎"),
            (CharacterSet::Iso2022Jp, "田中太郎"),
            (CharacterSet::EucKr, "홍길동"),
            (CharacterSet::Gb18030, "李小明"),
            (CharacterSet::Big5, "陳大文"),
        ];
        for (set, text) in cases {
            let bytes = set.encode(text).unwrap();
            assert_eq!(set.decode(&bytes).unwrap(), text, "charset {set}");
        }
    }

    #[test]
    fn known_characters_map_to_expected_bytes() {
        // Spot checks cross-verified against Python's codecs module.
        let cases = [
            (CharacterSet::Iso8859(1), "é", vec![0xE9]),
            (CharacterSet::Iso8859(1), "€", vec![0x80]),
            // A round trip alone cannot catch two swapped encodings, so each
            // multibyte set pins one character's exact wire bytes.
            (CharacterSet::ShiftJis, "あ", vec![0x82, 0xA0]),
            (CharacterSet::EucJp, "あ", vec![0xA4, 0xA2]),
            (CharacterSet::EucKr, "가", vec![0xB0, 0xA1]),
            (CharacterSet::Gb18030, "中", vec![0xD6, 0xD0]),
            (CharacterSet::Big5, "中", vec![0xA4, 0xA4]),
            (
                CharacterSet::Iso2022Jp,
                "あ",
                vec![0x1B, 0x24, 0x42, 0x24, 0x22, 0x1B, 0x28, 0x42],
            ),
            (
                CharacterSet::Iso8859(2),
                "Łódź",
                vec![0xA3, 0xF3, 0x64, 0xBC],
            ),
            (CharacterSet::Iso8859(2), "Ą", vec![0xA1]),
            (CharacterSet::Iso8859(3), "é", vec![0xE9]),
            (CharacterSet::Iso8859(4), "é", vec![0xE9]),
            (CharacterSet::Iso8859(5), "А", vec![0xB0]),
            (CharacterSet::Iso8859(6), "ا", vec![0xC7]),
            (CharacterSet::Iso8859(7), "α", vec![0xE1]),
            (CharacterSet::Iso8859(8), "א", vec![0xE0]),
            (CharacterSet::Iso8859(9), "é", vec![0xE9]),
            (CharacterSet::Iso8859(10), "é", vec![0xE9]),
            (CharacterSet::Iso8859(11), "ก", vec![0xA1]),
            (CharacterSet::Iso8859(13), "é", vec![0xE9]),
            (CharacterSet::Iso8859(14), "é", vec![0xE9]),
            (CharacterSet::Iso8859(15), "€", vec![0xA4]),
            (CharacterSet::Iso8859(16), "é", vec![0xE9]),
            (CharacterSet::Utf8, "é", vec![0xC3, 0xA9]),
        ];
        for (set, text, expected) in cases {
            assert_eq!(set.encode(text).unwrap(), expected, "charset {set}");
            assert_eq!(set.decode(&expected).unwrap(), text, "charset {set}");
        }
    }

    #[test]
    fn unmappable_characters_are_errors_not_replacements() {
        let ascii = CharacterSet::Ascii.encode("Müller").unwrap_err();
        assert!(ascii.to_string().contains("U+00FC"));
        let latin2 = CharacterSet::Iso8859(2).encode("price: €").unwrap_err();
        assert!(latin2.to_string().contains("U+20AC"));
        let latin1 = CharacterSet::Iso8859(1).encode("北京").unwrap_err();
        assert!(latin1.to_string().contains("U+5317"));
        // No silent numeric character references may leak into output.
        assert!(CharacterSet::Iso8859(2).encode("€").is_err());
        // Thai has no representation in Shift_JIS; GB18030 covers it, which
        // is the contrast that proves the error is about the ENCODING.
        let thai = CharacterSet::ShiftJis.encode("ก").unwrap_err();
        assert!(thai.to_string().contains("U+0E01"), "{thai}");
        assert!(thai.to_string().contains("SHIFT_JIS"), "{thai}");
        assert!(CharacterSet::Gb18030.encode("ก").is_ok());
    }

    #[test]
    fn encode_errors_redact_the_character_keep_the_codepoint() {
        // Patient data must not echo in errors; only the codepoint is shown.
        let ascii = CharacterSet::Ascii
            .encode("Müller")
            .unwrap_err()
            .to_string();
        assert!(!ascii.contains('ü'), "{ascii}");
        assert!(ascii.contains("U+00FC"), "{ascii}");
        let latin = CharacterSet::Iso8859(1)
            .encode("北京")
            .unwrap_err()
            .to_string();
        assert!(!latin.contains('北'), "{latin}");
        assert!(latin.contains("U+5317"), "{latin}");
    }

    #[test]
    fn malformed_bytes_are_errors_not_replacements() {
        let ascii = CharacterSet::Ascii.decode(b"abc\xE9").unwrap_err();
        assert!(ascii.to_string().contains("0xE9"));
        let utf8 = CharacterSet::Utf8.decode(b"abc\xE9").unwrap_err();
        assert!(utf8.to_string().contains("UTF-8"));
        assert!(CharacterSet::Utf8.decode(b"\xFF\xFE").is_err());
        // Stray UTF-8 continuation bytes stay invalid even as ASCII.
        assert!(CharacterSet::Ascii.decode("é".as_bytes()).is_err());
    }

    #[test]
    fn detect_reads_msh18_from_wire_bytes() {
        let latin1 =
            b"MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|1|P|2.5.1||||||8859/1\rPID|1";
        assert_eq!(
            CharacterSet::detect(latin1).unwrap(),
            CharacterSet::Iso8859(1)
        );
        let utf8 = b"MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|1|P|2.5.1||||||UNICODE UTF-8\rPID|1";
        assert_eq!(CharacterSet::detect(utf8).unwrap(), CharacterSet::Utf8);
        // Empty or missing MSH-18 falls back to the UTF-8 default.
        let empty = b"MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|1|P|2.5.1\rPID|1";
        assert_eq!(CharacterSet::detect(empty).unwrap(), CharacterSet::Utf8);
        let short = b"MSH|^~\\&|SND\rPID|1";
        assert_eq!(CharacterSet::detect(short).unwrap(), CharacterSet::Utf8);
        let not_msh = b"PID|1||12345\r";
        assert_eq!(CharacterSet::detect(not_msh).unwrap(), CharacterSet::Utf8);
    }

    #[test]
    fn detect_honors_custom_field_separators() {
        let wire =
            b"MSH#^~\\&#SND#FAC#RCV#RFAC#20240115120000##ADT^A01#1#P#2.5.1######8859/2\rPID#1";
        assert_eq!(
            CharacterSet::detect(wire).unwrap(),
            CharacterSet::Iso8859(2)
        );
    }

    #[test]
    fn detect_rejects_utf16_byte_order_marks() {
        for bom in [&[0xFF, 0xFE][..], &[0xFE, 0xFF][..]] {
            let mut wire = bom.to_vec();
            wire.extend_from_slice(b"MSH|^~\\&|SND\r");
            let error = CharacterSet::detect(&wire).unwrap_err();
            assert!(error.to_string().contains("UTF-16"));
        }
    }

    #[test]
    fn decode_message_tolerates_utf8_byte_order_mark() {
        let mut wire = vec![0xEF, 0xBB, 0xBF];
        wire.extend_from_slice(
            b"MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|1|P|2.5.1\rPID|1",
        );
        let text = CharacterSet::decode_message(&wire).unwrap();
        assert!(text.starts_with("MSH|"));
        // The declared set still wins when a BOM is present.
        let mut latin1 = vec![0xEF, 0xBB, 0xBF];
        latin1.extend_from_slice(
            b"MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|1|P|2.5.1||||||8859/1\rPID|1",
        );
        assert_eq!(
            CharacterSet::detect(&latin1).unwrap(),
            CharacterSet::Iso8859(1)
        );
    }

    #[test]
    fn decode_message_honours_a_shift_jis_declaration() {
        // MSH line is ASCII (as it must be for the MSH-18 scan); the PID
        // carries Shift_JIS bytes for 田中 (verified against Python codecs).
        let mut wire =
            b"MSH|^~\\&|SND|FAC|RCV|RFAC|20240115120000||ADT^A01|1|P|2.5.1||||||SHIFT_JIS\rPID|1||1||".to_vec();
        wire.extend_from_slice(&[0x93, 0x63, 0x92, 0x86]);
        wire.extend_from_slice(b"\r");
        let text = CharacterSet::decode_message(&wire).unwrap();
        assert!(
            text.contains("田中"),
            "Shift_JIS PID must decode to 田中, got {text:?}"
        );
    }

    #[test]
    fn default_character_set_is_utf8() {
        assert_eq!(CharacterSet::default(), CharacterSet::Utf8);
    }

    #[test]
    fn iana_names_parse_and_round_trip() {
        let cases = [
            ("us-ascii", CharacterSet::Ascii),
            ("US-ASCII", CharacterSet::Ascii),
            ("utf-8", CharacterSet::Utf8),
            ("UTF-8", CharacterSet::Utf8),
            ("iso-8859-1", CharacterSet::Iso8859(1)),
            ("\"ISO-8859-15\"", CharacterSet::Iso8859(15)),
            ("windows-1252", CharacterSet::Iso8859(1)),
            ("shift_jis", CharacterSet::ShiftJis),
            ("euc-jp", CharacterSet::EucJp),
            ("euc-kr", CharacterSet::EucKr),
            ("gb18030", CharacterSet::Gb18030),
            ("big5", CharacterSet::Big5),
            ("iso-2022-jp", CharacterSet::Iso2022Jp),
        ];
        for (name, expected) in cases {
            assert_eq!(CharacterSet::from_iana(name).unwrap(), expected);
        }
        assert!(CharacterSet::from_iana("gbk").is_err());
        assert!(CharacterSet::from_iana("utf-16").is_err());

        assert_eq!(CharacterSet::Ascii.iana_name(), "us-ascii");
        assert_eq!(CharacterSet::Utf8.iana_name(), "utf-8");
        assert_eq!(CharacterSet::Iso8859(1).iana_name(), "iso-8859-1");
        for set in [
            CharacterSet::Ascii,
            CharacterSet::Utf8,
            CharacterSet::Iso8859(2),
        ] {
            assert_eq!(CharacterSet::from_iana(&set.iana_name()).unwrap(), set);
        }
    }

    #[test]
    fn test_from_iana_truncates_long_declaration_in_error() {
        // Same 32-char cap as the from_msh18 error sites: a 5000-char
        // input must not echo back 5000 chars.
        let long = "X".repeat(5000);
        let err = CharacterSet::from_iana(&long).unwrap_err().to_string();
        assert!(!err.contains(&long), "must not echo full value: {err}");
        assert!(err.contains("5000 chars total"), "{err}");
        assert!(err.contains(&"X".repeat(32)), "{err}");
        // Short declarations stay verbatim.
        let err = CharacterSet::from_iana("FOO-99").unwrap_err().to_string();
        assert!(err.contains("FOO-99"), "{err}");
    }

    #[test]
    fn test_from_msh18_truncates_long_declaration_in_error() {
        let long = "Z".repeat(300);
        let err = CharacterSet::from_msh18(&long).unwrap_err().to_string();
        assert!(!err.contains(&long), "must not echo full value: {err}");
        assert!(err.contains("300 chars total"), "{err}");
        assert!(err.contains(&"Z".repeat(32)), "{err}");
        // Short declarations stay verbatim.
        let err = CharacterSet::from_msh18("BOGUS-CHARSET")
            .unwrap_err()
            .to_string();
        assert!(err.contains("BOGUS-CHARSET"), "{err}");
    }

    #[test]
    fn a_character_is_never_encoded_as_a_delimiter() {
        // The encoders for these sets write YEN SIGN as 0x5C and OVERLINE
        // as 0x7E: the default escape character and repetition separator.
        for set in [CharacterSet::ShiftJis, CharacterSet::EucJp] {
            for c in ['\u{A5}', '\u{203E}'] {
                assert!(set.encode(&format!("1{c}2")).is_err(), "{set} {c}");
                assert_eq!(set.find_unmappable(&format!("1{c}2")), Some(c));
            }
        }
        // Every character that a set accepts comes back, or as a
        // compatible form; none becomes ASCII.
        for set in [
            CharacterSet::ShiftJis,
            CharacterSet::EucJp,
            CharacterSet::EucKr,
            CharacterSet::Gb18030,
            CharacterSet::Big5,
            CharacterSet::Iso2022Jp,
        ]
        .into_iter()
        .chain((1..=16).filter(|n| *n != 12).map(CharacterSet::Iso8859))
        {
            for c in
                ('\u{80}'..='\u{FFFF}').filter(|c| set.find_unmappable(&c.to_string()).is_none())
            {
                let back = set.decode(&set.encode(&c.to_string()).unwrap()).unwrap();
                assert!(!back.is_ascii(), "{set}: U+{:04X} -> {back:?}", c as u32);
            }
        }
    }
}
