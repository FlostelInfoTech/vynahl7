//! HL7 escape sequence encoding and decoding

use crate::delimiters::Delimiters;
use crate::error::{Error, Result};

/// HL7 escape sequences
///
/// HL7 uses escape sequences to represent special characters:
/// - `\F\` - Field separator
/// - `\S\` - Component separator
/// - `\T\` - Subcomponent separator
/// - `\R\` - Repetition separator
/// - `\E\` - Escape character
/// - `\Xnn\` - Hexadecimal character (e.g., \X0D\ for carriage return)
/// - `\Znn...nn\` - Locally defined escape sequence
/// - `\.br\` - Line break (formatting)
/// - `\H\` and `\N\` - Highlight on/off (formatting)
/// - `\.sp\`, `\.in+4\`, `\.ce\` and the like - Other formatting, kept in the text
/// - `\Cxxyy\` and `\Mxxyyzz\` - Character set switches, kept in the text
pub struct Encoding;

impl Encoding {
    /// Encode a string by replacing special characters with escape sequences
    ///
    /// The sequences [`Encoding::decode`] leaves in the text (`\.sp\`,
    /// `\C2842\`, `\Z01\`) are written as they are.
    pub fn encode(input: &str, delimiters: &Delimiters) -> String {
        let mut result = String::with_capacity(input.len());
        Self::encode_into(&mut result, input, delimiters);
        result
    }

    /// [`Encoding::encode`], appending to `out`
    pub(crate) fn encode_into(out: &mut String, input: &str, delimiters: &Delimiters) {
        let escape = delimiters.escape_character;
        let special = |c: char| c == escape || delimiters.is_delimiter(c) || c == '\r' || c == '\n';
        let mut rest = input;

        while let Some(at) = rest.find(special) {
            out.push_str(&rest[..at]);
            let Some(ch) = rest[at..].chars().next() else {
                break;
            };
            let after = &rest[at + ch.len_utf8()..];
            rest = after;
            let sequence = if ch == escape {
                if let Some(end) = after.find(escape)
                    && stays_in_text(&after[..end])
                    && !after[..end].contains(special)
                {
                    let body_and_end = end + escape.len_utf8();
                    out.push(escape);
                    out.push_str(&after[..body_and_end]);
                    rest = &after[body_and_end..];
                    continue;
                }
                "E"
            } else if ch == delimiters.field_separator {
                "F"
            } else if ch == delimiters.component_separator {
                "S"
            } else if ch == delimiters.subcomponent_separator {
                "T"
            } else if ch == delimiters.repetition_separator {
                "R"
            } else if ch == '\r' {
                "X0D"
            } else {
                "X0A"
            };
            out.push(escape);
            out.push_str(sequence);
            out.push(escape);
        }

        out.push_str(rest);
    }

    /// Decode a string by replacing escape sequences with their actual characters
    ///
    /// Formatting (`\.sp\`), character set (`\C2842\`) and local (`\Z01\`)
    /// escapes have no character to stand for: they stay in the text as
    /// written, and [`Encoding::encode`] writes them back. A sequence HL7
    /// does not define is an error; see [`Encoding::decode_lossy`].
    pub fn decode(input: &str, delimiters: &Delimiters) -> Result<String> {
        decode_with(input, delimiters, |reason| {
            Err(Error::Decoding(reason.to_string()))
        })
    }

    /// Decode like [`Encoding::decode`], keeping what is not an escape
    /// sequence as literal text
    ///
    /// An escape character that starts no sequence (`C:\temp`) stands for
    /// itself, and what follows it is still decoded. The flag is true when
    /// there was one.
    pub fn decode_lossy(input: &str, delimiters: &Delimiters) -> (String, bool) {
        let mut malformed = false;
        let text = decode_with(input, delimiters, |_| {
            malformed = true;
            Ok(())
        });
        (text.unwrap_or_else(|_| input.to_string()), malformed)
    }
}

/// `malformed` decides about an escape character that starts no sequence:
/// an error ends the decoding, `Ok` keeps the character.
///
/// The reasons never quote the input: it is patient text, and errors are
/// logged.
fn decode_with(
    input: &str,
    delimiters: &Delimiters,
    mut malformed: impl FnMut(&'static str) -> Result<()>,
) -> Result<String> {
    let escape = delimiters.escape_character;
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(at) = rest.find(escape) {
        result.push_str(&rest[..at]);
        rest = &rest[at + escape.len_utf8()..];
        let decoded = match rest.find(escape) {
            None => Err("Unterminated escape sequence"),
            Some(end) => decode_sequence(&rest[..end], delimiters, &mut result)
                .map(|()| end + escape.len_utf8()),
        };
        match decoded {
            Ok(consumed) => rest = &rest[consumed..],
            Err(reason) => {
                malformed(reason)?;
                result.push(escape);
            }
        }
    }
    result.push_str(rest);
    Ok(result)
}

/// Append what the escape sequence `body` (without its escape characters)
/// stands for. Appends nothing on error.
fn decode_sequence(
    body: &str,
    delimiters: &Delimiters,
    result: &mut String,
) -> std::result::Result<(), &'static str> {
    match body {
        "F" => result.push(delimiters.field_separator),
        "S" => result.push(delimiters.component_separator),
        "T" => result.push(delimiters.subcomponent_separator),
        "R" => result.push(delimiters.repetition_separator),
        "E" => result.push(delimiters.escape_character),
        ".br" => result.push('\n'),
        // Highlighting on and off
        "H" | "N" => {}
        body if stays_in_text(body) => {
            result.push(delimiters.escape_character);
            result.push_str(body);
            result.push(delimiters.escape_character);
        }
        body => {
            let Some(hex) = body.strip_prefix('X') else {
                return Err("Unknown escape sequence");
            };
            if hex.is_empty() || hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("Invalid hexadecimal escape sequence");
            }
            // Each pair is one Latin-1 codepoint, not all of them one
            // character: "\X0D0A\" is CR LF.
            let nibble = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
            for pair in hex.as_bytes().chunks(2) {
                result.push((nibble(pair[0]) << 4 | nibble(pair[1])) as char);
            }
        }
    }
    Ok(())
}

/// Whether an escape sequence is valid and has no character to stand for.
///
/// ⚠️ [`Encoding::encode`] and the decoder must agree on these: the one
/// writes unescaped what the other leaves in the text.
fn stays_in_text(body: &str) -> bool {
    let hex = |digits: &str| digits.bytes().all(|b| b.is_ascii_hexdigit());
    match body.as_bytes() {
        // Formatting: \.sp\ \.sp2\ \.in+4\ \.ti-2\ \.ce\ \.fi\ \.nf\ \.sk3\
        [b'.', a, b, count @ ..] => {
            a.is_ascii_alphabetic()
                && b.is_ascii_alphabetic()
                && body != ".br"
                && count
                    .iter()
                    .all(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-' | b' '))
        }
        // Character sets: \Cxxyy\ and \Mxxyyzz\, zz optional
        [b'C', _, _, _, _] => hex(&body[1..]),
        [b'M', _, _, _, _] | [b'M', _, _, _, _, _, _] => hex(&body[1..]),
        // Locally defined
        [b'Z', ..] => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_delimiters() {
        let delims = Delimiters::default();

        assert_eq!(Encoding::encode("|", &delims), "\\F\\");
        assert_eq!(Encoding::encode("^", &delims), "\\S\\");
        assert_eq!(Encoding::encode("&", &delims), "\\T\\");
        assert_eq!(Encoding::encode("~", &delims), "\\R\\");
        assert_eq!(Encoding::encode("\\", &delims), "\\E\\");
    }

    #[test]
    fn test_encode_mixed() {
        let delims = Delimiters::default();
        assert_eq!(
            Encoding::encode("Test|Value^Component", &delims),
            "Test\\F\\Value\\S\\Component"
        );
    }

    #[test]
    fn test_encode_newlines() {
        let delims = Delimiters::default();
        assert_eq!(Encoding::encode("\r\n", &delims), "\\X0D\\\\X0A\\");
    }

    #[test]
    fn test_decode_delimiters() {
        let delims = Delimiters::default();

        assert_eq!(Encoding::decode("\\F\\", &delims).unwrap(), "|");
        assert_eq!(Encoding::decode("\\S\\", &delims).unwrap(), "^");
        assert_eq!(Encoding::decode("\\T\\", &delims).unwrap(), "&");
        assert_eq!(Encoding::decode("\\R\\", &delims).unwrap(), "~");
        assert_eq!(Encoding::decode("\\E\\", &delims).unwrap(), "\\");
    }

    #[test]
    fn test_decode_hexadecimal() {
        let delims = Delimiters::default();
        assert_eq!(Encoding::decode("\\X0D\\", &delims).unwrap(), "\r");
        assert_eq!(Encoding::decode("\\X0A\\", &delims).unwrap(), "\n");
        assert_eq!(Encoding::decode("\\X20\\", &delims).unwrap(), " ");
    }

    #[test]
    fn test_decode_line_break() {
        let delims = Delimiters::default();
        assert_eq!(Encoding::decode("\\.br\\", &delims).unwrap(), "\n");
    }

    #[test]
    fn test_decode_highlight() {
        let delims = Delimiters::default();
        // Highlighting sequences are ignored
        assert_eq!(Encoding::decode("\\H\\bold\\N\\", &delims).unwrap(), "bold");
    }

    #[test]
    fn test_roundtrip() {
        let delims = Delimiters::default();
        let original = "Test|Value^Component&Sub~Rep\\Escape";
        let encoded = Encoding::encode(original, &delims);
        let decoded = Encoding::decode(&encoded, &delims).unwrap();
        assert_eq!(original, decoded);
    }

    #[test]
    fn test_invalid_escape_sequence() {
        let delims = Delimiters::default();
        let result = Encoding::decode("\\INVALID\\", &delims);
        assert!(result.is_err());
    }

    #[test]
    fn test_invalid_hex_sequence() {
        let delims = Delimiters::default();
        let result = Encoding::decode("\\XZZ\\", &delims);
        assert!(result.is_err());
    }

    #[test]
    fn test_unterminated_escape_sequence_errors() {
        let delims = Delimiters::default();
        // A known sequence without its closer must not decode silently.
        let err = Encoding::decode("A\\X0D", &delims).unwrap_err().to_string();
        assert!(err.contains("Unterminated"), "{err}");
        let err = Encoding::decode("A\\H", &delims).unwrap_err().to_string();
        assert!(err.contains("Unterminated"), "{err}");
        // Terminated forms still decode.
        assert_eq!(Encoding::decode("A\\X0D\\", &delims).unwrap(), "A\r");
        assert_eq!(Encoding::decode("A\\H\\", &delims).unwrap(), "A");
    }

    #[test]
    fn errors_do_not_quote_the_text() {
        let delims = Delimiters::default();
        for bad in ["\\DIABETES\\", "C:\\DIABETES", "\\XDIABETES\\"] {
            let err = Encoding::decode(bad, &delims).unwrap_err().to_string();
            assert!(!err.contains("DIABETES"), "{err}");
        }
    }

    #[test]
    fn sequences_without_a_character_stay_in_the_text() {
        let delims = Delimiters::default();
        for seq in [
            "\\.sp\\",
            "\\.sp2\\",
            "\\.in+4\\",
            "\\.ti-2\\",
            "\\.ce\\",
            "\\.fi\\",
            "\\.nf\\",
            "\\.sk 3\\",
            "\\C2842\\",
            "\\M2428\\",
            "\\M242A42\\",
            "\\Z01\\",
        ] {
            let text = format!("a{seq}b");
            assert_eq!(Encoding::decode(&text, &delims).unwrap(), text);
            assert_eq!(Encoding::encode(&text, &delims), text);
        }
        // Not sequences: escaped when written, refused when read.
        for no in [
            "\\.s\\",
            "\\.spx\\",
            "\\C28\\",
            "\\C28GG\\",
            "\\M24284\\",
            "\\srv\\",
        ] {
            assert!(Encoding::decode(no, &delims).is_err(), "{no}");
            assert!(Encoding::encode(no, &delims).starts_with("\\E\\"), "{no}");
        }
        // A separator is escaped wherever it stands.
        assert_eq!(Encoding::encode("\\Za|b\\", &delims), "\\E\\Za\\F\\b\\E\\");
    }

    #[test]
    fn lossy_keeps_a_stray_escape_character_and_reads_on() {
        let delims = Delimiters::default();
        for (wire, text) in [
            ("C:\\temp", "C:\\temp"),
            ("\\\\srv\\share", "\\\\srv\\share"),
            ("C:\\temp and \\F\\ after", "C:\\temp and | after"),
            ("a\\", "a\\"),
        ] {
            assert_eq!(
                Encoding::decode_lossy(wire, &delims),
                (text.to_string(), true)
            );
        }
        assert_eq!(
            Encoding::decode_lossy("a\\F\\b", &delims),
            ("a|b".to_string(), false)
        );
    }

    #[test]
    fn test_decode_multi_pair_hex_escape_decodes_each_byte() {
        // Each hex pair is one byte: \X0D0A\ is CR LF, not U+0D0A.
        let delims = Delimiters::default();
        assert_eq!(Encoding::decode("\\X0D0A\\", &delims).unwrap(), "\r\n");
        assert_eq!(Encoding::decode("\\X4142\\", &delims).unwrap(), "AB");
        // Single-pair escapes are unaffected.
        assert_eq!(Encoding::decode("\\X41\\", &delims).unwrap(), "A");
        // Empty, odd-length, and non-hex bodies stay errors.
        for bad in ["\\X\\", "\\X0\\", "\\X0D0\\", "\\XZZ\\", "\\X0G\\"] {
            assert!(Encoding::decode(bad, &delims).is_err(), "{bad}");
        }
    }
}
