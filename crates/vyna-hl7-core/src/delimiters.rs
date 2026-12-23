//! HL7 delimiter and encoding character handling

use crate::error::{Error, Result};

/// Default HL7 field separator as defined in the standard
pub const DEFAULT_FIELD_SEPARATOR: char = '|';
/// Default HL7 component separator as defined in the standard
pub const DEFAULT_COMPONENT_SEPARATOR: char = '^';
/// Default HL7 repetition separator as defined in the standard
pub const DEFAULT_REPETITION_SEPARATOR: char = '~';
/// Default HL7 escape character as defined in the standard
pub const DEFAULT_ESCAPE_CHARACTER: char = '\\';
/// Default HL7 subcomponent separator as defined in the standard
pub const DEFAULT_SUBCOMPONENT_SEPARATOR: char = '&';

/// HL7 message delimiters and encoding characters
///
/// These characters define how HL7 messages are structured:
/// - Field separator: `|` (separates fields in a segment)
/// - Component separator: `^` (separates components within a field)
/// - Repetition separator: `~` (separates repeated fields)
/// - Escape character: `\` (used for escape sequences)
/// - Subcomponent separator: `&` (separates subcomponents within a component)
/// - Truncation character: `#` (optional, HL7 v2.7 on)
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Delimiters {
    /// Separates fields in a segment (MSH-1)
    pub field_separator: char,
    /// Separates components within a field (MSH-2, first character)
    pub component_separator: char,
    /// Separates repeated field values (MSH-2, second character)
    pub repetition_separator: char,
    /// Introduces escape sequences (MSH-2, third character)
    pub escape_character: char,
    /// Separates subcomponents within a component (MSH-2, fourth character)
    pub subcomponent_separator: char,
    /// Marks a truncated value (MSH-2, optional fifth character). It is kept
    /// and written back; it separates and escapes nothing
    #[cfg_attr(feature = "serde", serde(default))]
    pub truncation_character: Option<char>,
}

impl Default for Delimiters {
    fn default() -> Self {
        Self {
            field_separator: DEFAULT_FIELD_SEPARATOR,
            component_separator: DEFAULT_COMPONENT_SEPARATOR,
            repetition_separator: DEFAULT_REPETITION_SEPARATOR,
            escape_character: DEFAULT_ESCAPE_CHARACTER,
            subcomponent_separator: DEFAULT_SUBCOMPONENT_SEPARATOR,
            truncation_character: None,
        }
    }
}

impl Delimiters {
    /// Create new delimiters with default values
    pub fn new() -> Self {
        Self::default()
    }

    /// Create delimiters from MSH-2 encoding characters
    ///
    /// MSH-2 contains 4 or 5 characters in order:
    /// 1. Component separator (^)
    /// 2. Repetition separator (~)
    /// 3. Escape character (\)
    /// 4. Subcomponent separator (&)
    /// 5. Truncation character (#), optional
    ///
    /// The field separator is always from MSH-1 (typically |)
    pub fn from_encoding_characters(field_sep: char, encoding_chars: &str) -> Result<Self> {
        let chars: Vec<char> = encoding_chars.chars().collect();
        if !matches!(chars.len(), 4 | 5) {
            return Err(Error::InvalidDelimiters(format!(
                "Encoding characters must be 4 or 5 characters, got {}",
                chars.len()
            )));
        }

        // Validate that all delimiters are unique
        let delims = Self {
            field_separator: field_sep,
            component_separator: chars[0],
            repetition_separator: chars[1],
            escape_character: chars[2],
            subcomponent_separator: chars[3],
            truncation_character: chars.get(4).copied(),
        };

        delims.validate()?;
        Ok(delims)
    }

    /// Get encoding characters as a string (MSH-2 format)
    pub fn encoding_characters(&self) -> String {
        [
            Some(self.component_separator),
            Some(self.repetition_separator),
            Some(self.escape_character),
            Some(self.subcomponent_separator),
            self.truncation_character,
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Validate delimiter rules: ASCII-only and unique
    ///
    /// HL7 delimiters must be single-byte ASCII characters: header
    /// framing reads MSH-1/MSH-2 at byte offsets, so multibyte
    /// separators would corrupt parsing. All of them must also differ.
    pub fn validate(&self) -> Result<()> {
        let chars: Vec<char> = std::iter::once(self.field_separator)
            .chain(self.encoding_characters().chars())
            .collect();

        for &c in &chars {
            if !c.is_ascii() {
                return Err(Error::InvalidDelimiters(format!(
                    "Delimiter characters must be ASCII, got {c:?}"
                )));
            }
            // A line break ends the segment, and a letter or digit is also
            // one of the data and of the escape sequences.
            if !c.is_ascii_punctuation() {
                return Err(Error::InvalidDelimiters(format!(
                    "Delimiter characters must be punctuation, got {c:?}"
                )));
            }
        }

        for (i, &c1) in chars.iter().enumerate() {
            for (j, &c2) in chars.iter().enumerate() {
                if i != j && c1 == c2 {
                    return Err(Error::InvalidDelimiters(format!(
                        "Duplicate delimiter character: '{}'",
                        c1
                    )));
                }
            }
        }

        Ok(())
    }

    /// Check if a character is a delimiter
    pub fn is_delimiter(&self, c: char) -> bool {
        c == self.field_separator
            || c == self.component_separator
            || c == self.repetition_separator
            || c == self.subcomponent_separator
    }

    /// Check if a character is the escape character
    pub fn is_escape(&self, c: char) -> bool {
        c == self.escape_character
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_delimiters() {
        let delims = Delimiters::default();
        assert_eq!(delims.field_separator, '|');
        assert_eq!(delims.component_separator, '^');
        assert_eq!(delims.repetition_separator, '~');
        assert_eq!(delims.escape_character, '\\');
        assert_eq!(delims.subcomponent_separator, '&');
    }

    #[test]
    fn a_truncation_character_is_kept_and_checked() {
        let delims = Delimiters::from_encoding_characters('|', "^~\\&#").unwrap();
        assert_eq!(delims.truncation_character, Some('#'));
        assert_eq!(delims.encoding_characters(), "^~\\&#");
        assert!(!delims.is_delimiter('#'));
        for bad in ["^\r\\&", "^~E&", "^ \\&", "^~\\&|", "^~\\&é", "^~\\&#$"] {
            assert!(
                Delimiters::from_encoding_characters('|', bad).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn test_from_encoding_characters() {
        let delims = Delimiters::from_encoding_characters('|', "^~\\&").unwrap();
        assert_eq!(delims.field_separator, '|');
        assert_eq!(delims.component_separator, '^');
        assert_eq!(delims.repetition_separator, '~');
        assert_eq!(delims.escape_character, '\\');
        assert_eq!(delims.subcomponent_separator, '&');
    }

    #[test]
    fn test_encoding_characters() {
        let delims = Delimiters::default();
        assert_eq!(delims.encoding_characters(), "^~\\&");
    }

    #[test]
    fn test_invalid_length() {
        let result = Delimiters::from_encoding_characters('|', "^~\\");
        assert!(result.is_err());
    }

    #[test]
    fn test_duplicate_delimiters() {
        let result = Delimiters::from_encoding_characters('|', "^^^^");
        assert!(result.is_err());
    }

    #[test]
    fn test_is_delimiter() {
        let delims = Delimiters::default();
        assert!(delims.is_delimiter('|'));
        assert!(delims.is_delimiter('^'));
        assert!(delims.is_delimiter('~'));
        assert!(delims.is_delimiter('&'));
        assert!(!delims.is_delimiter('\\'));
        assert!(!delims.is_delimiter('A'));
    }

    #[test]
    fn test_is_escape() {
        let delims = Delimiters::default();
        assert!(delims.is_escape('\\'));
        assert!(!delims.is_escape('|'));
        assert!(!delims.is_escape('A'));
    }

    #[test]
    fn test_multibyte_encoding_characters_return_error_without_panic() {
        // 4 bytes but only 3 chars: byte-length check alone would pass,
        // then indexing chars[3] would panic.
        assert!(Delimiters::from_encoding_characters('|', "é~\\").is_err());
        assert!(Delimiters::from_encoding_characters('|', "^é\\").is_err());
        // Fewer than 4 chars in more than 4 bytes.
        assert!(Delimiters::from_encoding_characters('|', "éé").is_err());
        // More than 4 chars.
        assert!(Delimiters::from_encoding_characters('|', "^~\\&&").is_err());
    }

    #[test]
    fn test_non_ascii_delimiters_are_rejected() {
        // Multibyte separators break byte-offset MSH-1/MSH-2 framing,
        // so they are rejected even when unique and correctly counted.
        assert!(Delimiters::from_encoding_characters('|', "éüäö").is_err());
        assert!(Delimiters::from_encoding_characters('é', "^~\\&").is_err());
        // ASCII custom delimiters still work.
        let delims = Delimiters::from_encoding_characters('!', ":;\\?").unwrap();
        assert_eq!(delims.field_separator, '!');
        assert_eq!(delims.encoding_characters(), ":;\\?");
    }
}
