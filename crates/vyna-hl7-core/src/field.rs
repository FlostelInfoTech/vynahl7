//! HL7 field, component, and subcomponent structures

use crate::delimiters::Delimiters;
use crate::encoding::Encoding;
use crate::error::Result;

/// The HL7 null: two double quotes.
///
/// "Sending the null value, which is transmitted as two double quote marks
/// (`""`), is different from omitting an optional data field. [...] If no
/// value is sent, (i.e., it is omitted) the old value should remain
/// unchanged. If the null value is sent, the old value should be changed to
/// null." (HL7 v2.5.1 section 2.5.3, the same since v2.3)
pub const NULL_VALUE: &str = "\"\"";

/// A subcomponent within a component
///
/// This is the smallest unit in HL7 message hierarchy.
/// Example: In "Smith&John", "Smith" and "John" are subcomponents
///
/// A subcomponent that was read from a message is written back exactly as it
/// was received, until its `value` is changed.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone)]
pub struct SubComponent {
    /// The decoded subcomponent text
    pub value: String,
    /// The text `value` was read from, where encoding `value` would give
    /// another. ⚠️ `value` is public and can be assigned, so this counts only
    /// while it still decodes to `value` (see [`SubComponent::encode`]).
    /// Not shown by `Debug`: `value` may have been assigned to redact it.
    #[cfg_attr(feature = "serde", serde(skip))]
    raw: Option<Box<str>>,
}

impl std::fmt::Debug for SubComponent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubComponent")
            .field("value", &self.value)
            .finish()
    }
}

/// Two subcomponents are equal if their values are, however they were written.
impl PartialEq for SubComponent {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl Eq for SubComponent {}

impl SubComponent {
    /// Create a new subcomponent
    pub fn new<S: Into<String>>(value: S) -> Self {
        Self {
            value: value.into(),
            raw: None,
        }
    }

    /// Check if subcomponent is empty
    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    /// Whether this is the HL7 null, see [`NULL_VALUE`]
    pub fn is_null(&self) -> bool {
        self.value == NULL_VALUE
    }

    /// Get the raw value
    pub fn as_str(&self) -> &str {
        &self.value
    }

    /// Encode the subcomponent value: as it was received if it still has the
    /// value it was read with, escaped otherwise
    pub fn encode(&self, delimiters: &Delimiters) -> String {
        let mut result = String::new();
        self.encode_into(&mut result, delimiters);
        result
    }

    fn encode_into(&self, out: &mut String, delimiters: &Delimiters) {
        match &self.raw {
            // The delimiters may be others than it was read with.
            Some(raw)
                if !raw.contains(|c| delimiters.is_delimiter(c) || c == '\r' || c == '\n')
                    && Encoding::decode_lossy(raw, delimiters).0 == self.value =>
            {
                out.push_str(raw);
            }
            _ => Encoding::encode_into(out, &self.value, delimiters),
        }
    }

    /// Decode from string
    pub fn decode(value: &str, delimiters: &Delimiters) -> Result<Self> {
        Encoding::decode(value, delimiters)
            .map(|decoded| Self::received(decoded, value, delimiters))
    }

    /// Decode from string, keeping what is not an escape sequence as literal
    /// text; the flag says whether there was any (see
    /// [`Encoding::decode_lossy`])
    pub fn decode_lossy(value: &str, delimiters: &Delimiters) -> (Self, bool) {
        let (decoded, malformed) = Encoding::decode_lossy(value, delimiters);
        (Self::received(decoded, value, delimiters), malformed)
    }

    fn received(value: String, raw: &str, delimiters: &Delimiters) -> Self {
        let raw = (raw.contains(delimiters.escape_character)
            && Encoding::encode(&value, delimiters) != raw)
            .then(|| raw.into());
        Self { value, raw }
    }
}

impl From<String> for SubComponent {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<&str> for SubComponent {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

/// A component within a field
///
/// Components can contain subcomponents separated by the subcomponent separator (&).
/// Example: In "Smith&John^MD", "Smith&John" is a component with two subcomponents
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    /// Subcomponents split on `&` (exactly one entry when none is present)
    pub subcomponents: Vec<SubComponent>,
}

impl Component {
    /// Create a new component
    pub fn new() -> Self {
        Self {
            subcomponents: Vec::new(),
        }
    }

    /// Create a component from a single value
    pub fn from_value<S: Into<String>>(value: S) -> Self {
        Self {
            subcomponents: vec![SubComponent::new(value)],
        }
    }

    /// Add a subcomponent
    pub fn add_subcomponent(&mut self, subcomponent: SubComponent) {
        self.subcomponents.push(subcomponent);
    }

    /// Get a subcomponent by index (0-based)
    pub fn get_subcomponent(&self, index: usize) -> Option<&SubComponent> {
        self.subcomponents.get(index)
    }

    /// Get a mutable subcomponent by index (0-based)
    pub fn get_subcomponent_mut(&mut self, index: usize) -> Option<&mut SubComponent> {
        self.subcomponents.get_mut(index)
    }

    /// Check if component is empty
    pub fn is_empty(&self) -> bool {
        self.subcomponents.is_empty() || self.subcomponents.iter().all(|s| s.is_empty())
    }

    /// Whether all it holds is the HL7 null, see [`NULL_VALUE`]
    pub fn is_null(&self) -> bool {
        !self.is_empty()
            && self
                .subcomponents
                .iter()
                .all(|s| s.is_empty() || s.is_null())
    }

    /// Get the first subcomponent value (most common case)
    ///
    /// Returns only the first subcomponent; use [`Component::encode`]
    /// when the wire-complete value is needed.
    pub fn value(&self) -> Option<&str> {
        self.subcomponents.first().map(|s| s.as_str())
    }

    /// Encode the component
    pub fn encode(&self, delimiters: &Delimiters) -> String {
        let mut result = String::new();
        self.encode_into(&mut result, delimiters);
        result
    }

    fn encode_into(&self, out: &mut String, delimiters: &Delimiters) {
        for (i, sc) in self.subcomponents.iter().enumerate() {
            if i > 0 {
                out.push(delimiters.subcomponent_separator);
            }
            sc.encode_into(out, delimiters);
        }
    }
}

impl Default for Component {
    fn default() -> Self {
        Self::new()
    }
}

/// A repetition of a field
///
/// Fields can repeat, with each repetition containing components.
/// Example: In "Value1~Value2~Value3", there are 3 repetitions
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repetition {
    /// Components split on `^` (exactly one entry when none is present)
    pub components: Vec<Component>,
}

impl Repetition {
    /// Create a new repetition
    pub fn new() -> Self {
        Self {
            components: Vec::new(),
        }
    }

    /// Create from a single value
    pub fn from_value<S: Into<String>>(value: S) -> Self {
        Self {
            components: vec![Component::from_value(value)],
        }
    }

    /// Add a component
    pub fn add_component(&mut self, component: Component) {
        self.components.push(component);
    }

    /// Get a component by index (0-based)
    pub fn get_component(&self, index: usize) -> Option<&Component> {
        self.components.get(index)
    }

    /// Get a mutable component by index (0-based)
    pub fn get_component_mut(&mut self, index: usize) -> Option<&mut Component> {
        self.components.get_mut(index)
    }

    /// Check if repetition is empty
    pub fn is_empty(&self) -> bool {
        self.components.is_empty() || self.components.iter().all(|c| c.is_empty())
    }

    /// Whether all it holds is the HL7 null, see [`NULL_VALUE`]
    pub fn is_null(&self) -> bool {
        !self.is_empty() && self.components.iter().all(|c| c.is_empty() || c.is_null())
    }

    /// Get the first component's value (most common case)
    ///
    /// Returns only the first component's first subcomponent; use
    /// [`Repetition::encode`] when the wire-complete value is needed.
    pub fn value(&self) -> Option<&str> {
        self.components.first().and_then(|c| c.value())
    }

    /// Get the full value of all components joined by the component separator (^)
    ///
    /// This returns the complete field value including all components.
    /// For example, for MSH-9 with "ADT^A01", this returns "ADT^A01" instead of just "ADT".
    ///
    /// Only the FIRST subcomponent of each component is included:
    /// `A&B^C&D` yields `A^C`, dropping `B` and `D`. This is
    /// intentional — downstream callers rely on this shape — so use
    /// [`Repetition::encode`] when the wire-complete value is needed.
    pub fn full_value(&self) -> Option<String> {
        if self.components.is_empty() {
            return None;
        }

        // Get values from all components, using empty string for None
        let values: Vec<&str> = self
            .components
            .iter()
            .map(|c| c.value().unwrap_or(""))
            .collect();

        // Trim trailing empty components
        let last_non_empty = values.iter().rposition(|v| !v.is_empty());
        match last_non_empty {
            Some(idx) => Some(values[..=idx].join("^")),
            None => self.value().map(|s| s.to_string()),
        }
    }

    /// Encode the repetition
    pub fn encode(&self, delimiters: &Delimiters) -> String {
        let mut result = String::new();
        self.encode_into(&mut result, delimiters);
        result
    }

    fn encode_into(&self, out: &mut String, delimiters: &Delimiters) {
        for (i, c) in self.components.iter().enumerate() {
            if i > 0 {
                out.push(delimiters.component_separator);
            }
            c.encode_into(out, delimiters);
        }
    }
}

impl Default for Repetition {
    fn default() -> Self {
        Self::new()
    }
}

/// A field within a segment
///
/// Fields can contain multiple repetitions, each with components and subcomponents.
/// The hierarchy is: Field -> Repetitions -> Components -> Subcomponents
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Repetitions split on `~` (exactly one entry when none is present)
    pub repetitions: Vec<Repetition>,
}

impl Field {
    /// Create a new empty field
    pub fn new() -> Self {
        Self {
            repetitions: Vec::new(),
        }
    }

    /// Create from a single value
    ///
    /// The value is stored literally as one repetition with one component:
    /// HL7 delimiters (`~`, `^`, `&`) in the input are NOT split and will be
    /// escape-encoded on output. For delimited content use [`Field::from_delimited`].
    pub fn from_value<S: Into<String>>(value: S) -> Self {
        Self {
            repetitions: vec![Repetition::from_value(value)],
        }
    }

    /// Create from HL7-delimited content, splitting repetitions (`~`),
    /// components (`^`), and subcomponents (`&`) into structure
    ///
    /// Unlike [`Field::from_value`], delimiter characters here are structure,
    /// not literal text: `Field::from_delimited("DOE^JOHN")` yields two
    /// components and encodes back to `DOE^JOHN`, while
    /// `Field::from_value("DOE^JOHN")` yields one component and encodes to
    /// `DOE\S\JOHN`. Use this constructor for composite values; use
    /// [`Field::from_value`] for literal values that may contain delimiter
    /// characters as text.
    ///
    /// Splits on the default HL7 separators; for messages with custom
    /// encoding characters use [`Field::from_delimited_with`].
    pub fn from_delimited<S: AsRef<str>>(value: S) -> Self {
        Self::from_delimited_with(value, &Delimiters::default())
    }

    /// Create from delimited content using explicit delimiters
    ///
    /// Same as [`Field::from_delimited`], but splits repetitions,
    /// components, and subcomponents on the separators from `delimiters`
    /// instead of the `~`/`^`/`&` defaults. Use this when building fields
    /// for a message that declares custom encoding characters in MSH-2.
    pub fn from_delimited_with<S: AsRef<str>>(value: S, delimiters: &Delimiters) -> Self {
        let rep_sep = delimiters.repetition_separator;
        let comp_sep = delimiters.component_separator;
        let sub_sep = delimiters.subcomponent_separator;
        let repetitions = value
            .as_ref()
            .split(rep_sep)
            .map(|rep| {
                let components = rep
                    .split(comp_sep)
                    .map(|comp| {
                        let subcomponents = comp.split(sub_sep).map(SubComponent::new).collect();
                        Component { subcomponents }
                    })
                    .collect();
                Repetition { components }
            })
            .collect();
        Self { repetitions }
    }

    /// Add a repetition
    pub fn add_repetition(&mut self, repetition: Repetition) {
        self.repetitions.push(repetition);
    }

    /// Get a repetition by index (0-based)
    pub fn get_repetition(&self, index: usize) -> Option<&Repetition> {
        self.repetitions.get(index)
    }

    /// Get a mutable repetition by index (0-based)
    pub fn get_repetition_mut(&mut self, index: usize) -> Option<&mut Repetition> {
        self.repetitions.get_mut(index)
    }

    /// Check if field is empty
    pub fn is_empty(&self) -> bool {
        self.repetitions.is_empty() || self.repetitions.iter().all(|r| r.is_empty())
    }

    /// Whether all it holds is the HL7 null, see [`NULL_VALUE`]
    ///
    /// ```
    /// use vyna_hl7_core::field::{Field, NULL_VALUE};
    ///
    /// assert!(Field::from_value(NULL_VALUE).is_null());
    /// assert!(!Field::from_value("DOE").is_null());
    /// assert!(!Field::new().is_null());
    /// ```
    pub fn is_null(&self) -> bool {
        !self.is_empty() && self.repetitions.iter().all(|r| r.is_empty() || r.is_null())
    }

    /// Get the first repetition's value (most common case)
    ///
    /// Returns only the first repetition's first component; use
    /// [`Field::encode`] when the wire-complete value is needed.
    pub fn value(&self) -> Option<&str> {
        self.repetitions.first().and_then(|r| r.value())
    }

    /// Encode the field
    pub fn encode(&self, delimiters: &Delimiters) -> String {
        let mut result = String::new();
        self.encode_into(&mut result, delimiters);
        result
    }

    pub(crate) fn encode_into(&self, out: &mut String, delimiters: &Delimiters) {
        for (i, r) in self.repetitions.iter().enumerate() {
            if i > 0 {
                out.push(delimiters.repetition_separator);
            }
            r.encode_into(out, delimiters);
        }
    }

    /// Get component at path (e.g., \[0\]\[2\] for first repetition, third component)
    ///
    /// Both indices are 0-based storage indices, matching
    /// [`Field::get_repetition`] and [`Repetition::get_component`].
    pub fn get_component(&self, rep_index: usize, comp_index: usize) -> Option<&Component> {
        self.get_repetition(rep_index)
            .and_then(|r| r.get_component(comp_index))
    }

    /// Get subcomponent at path
    ///
    /// All three indices are 0-based storage indices.
    pub fn get_subcomponent(
        &self,
        rep_index: usize,
        comp_index: usize,
        sub_index: usize,
    ) -> Option<&SubComponent> {
        self.get_component(rep_index, comp_index)
            .and_then(|c| c.get_subcomponent(sub_index))
    }
}

impl Default for Field {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Text alphabet without the wire-escaped characters (escape, field
    /// separator, CR/LF): structural separators are included, since
    /// split-then-rejoin round-trips them.
    fn wire_text() -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop::sample::select(vec![
                'A', 'B', 'a', 'z', '0', '9', ' ', '.', '-', '%', '^', '~', '&',
            ]),
            0..40,
        )
        .prop_map(|chars| chars.into_iter().collect())
    }

    proptest! {
        #[test]
        fn from_delimited_with_roundtrips(s in wire_text()) {
            let custom = Delimiters {
                field_separator: '|',
                component_separator: ':',
                repetition_separator: ';',
                escape_character: '\\',
                subcomponent_separator: '!',
                truncation_character: None,
            };
            for delims in [Delimiters::default(), custom] {
                let field = Field::from_delimited_with(&s, &delims);
                prop_assert_eq!(&field.encode(&delims), &s);
            }
        }

        #[test]
        fn from_value_survives_encode_decode(s in wire_text()) {
            // Literal values escape and decode back exactly.
            let delims = Delimiters::default();
            let field = Field::from_value(&s);
            let encoded = field.encode(&delims);
            let decoded = Encoding::decode(&encoded, &delims).unwrap();
            prop_assert_eq!(decoded, s);
        }
    }

    #[test]
    fn a_received_value_is_written_back_as_it_came() {
        let delims = Delimiters::default();
        for wire in [
            "one\\.br\\two",
            "\\H\\high\\N\\",
            "a\\X0D0A\\b",
            "a\\X0d\\b",
            "\\X41\\",
            "caf\\XC3A9\\",
            "\\E\\.sp\\E\\",
            "a\\.sp\\b",
            "a\\F\\b",
            "C:\\temp",
            "\\\\srv\\share",
        ] {
            let (sc, _) = SubComponent::decode_lossy(wire, &delims);
            assert_eq!(sc.encode(&delims), wire);
            assert_eq!(sc.clone().encode(&delims), wire);
        }
    }

    #[test]
    fn a_changed_value_is_escaped_and_not_the_received_text() {
        let delims = Delimiters::default();
        let mut sc = SubComponent::decode("one\\.br\\two", &delims).unwrap();
        assert_eq!(sc, SubComponent::new("one\ntwo"));
        sc.value.push('|');
        assert_eq!(sc.encode(&delims), "one\\X0A\\two\\F\\");
    }

    /// `value` is assigned to redact it; logs must not show the old text.
    #[test]
    fn debug_does_not_show_the_received_text() {
        let delims = Delimiters::default();
        let mut sc = SubComponent::decode("\\H\\DIABETES\\N\\", &delims).unwrap();
        sc.value = "***".to_string();
        assert_eq!(format!("{sc:?}"), "SubComponent { value: \"***\" }");
    }

    #[test]
    fn received_text_is_not_reused_where_it_would_mean_something_else() {
        let delims = Delimiters::default();
        // '!' is text here and a separator there.
        let other = Delimiters::from_encoding_characters('!', "^~\\&").unwrap();
        let sc = SubComponent::decode("a!b\\H\\", &delims).unwrap();
        assert_eq!(sc.encode(&delims), "a!b\\H\\");
        assert_eq!(sc.encode(&other), "a\\F\\b");
        // Another escape character: the old one is text.
        let other = Delimiters::from_encoding_characters('|', "^~@&").unwrap();
        let sc = SubComponent::decode("one\\.br\\two", &delims).unwrap();
        assert_eq!(sc.encode(&other), "one@X0A@two");
    }

    #[test]
    fn test_subcomponent() {
        let sc = SubComponent::new("Test");
        assert_eq!(sc.as_str(), "Test");
        assert!(!sc.is_empty());

        let empty = SubComponent::new("");
        assert!(empty.is_empty());
    }

    #[test]
    fn test_component() {
        let mut comp = Component::new();
        comp.add_subcomponent(SubComponent::new("First"));
        comp.add_subcomponent(SubComponent::new("Second"));

        assert_eq!(comp.subcomponents.len(), 2);
        assert_eq!(comp.value(), Some("First"));
    }

    #[test]
    fn test_repetition() {
        let mut rep = Repetition::new();
        rep.add_component(Component::from_value("Component1"));
        rep.add_component(Component::from_value("Component2"));

        assert_eq!(rep.components.len(), 2);
        assert_eq!(rep.value(), Some("Component1"));
    }

    #[test]
    fn test_full_value_keeps_first_subcomponent_only() {
        // Pinned behavior: full_value joins first subcomponents;
        // encode() keeps the wire-complete value.
        let field = Field::from_delimited("A&B^C&D");
        let rep = &field.repetitions[0];
        assert_eq!(rep.full_value().as_deref(), Some("A^C"));
        assert_eq!(rep.encode(&Delimiters::default()), "A&B^C&D");
    }

    #[test]
    fn test_field() {
        let mut field = Field::new();
        field.add_repetition(Repetition::from_value("Rep1"));
        field.add_repetition(Repetition::from_value("Rep2"));

        assert_eq!(field.repetitions.len(), 2);
        assert_eq!(field.value(), Some("Rep1"));
    }

    #[test]
    fn test_field_hierarchy() {
        let mut field = Field::new();
        let mut rep = Repetition::new();
        let mut comp = Component::new();
        comp.add_subcomponent(SubComponent::new("SubValue"));
        rep.add_component(comp);
        field.add_repetition(rep);

        let subcomp = field.get_subcomponent(0, 0, 0);
        assert_eq!(subcomp.map(|s| s.as_str()), Some("SubValue"));
    }

    #[test]
    fn test_encoding() {
        let delims = Delimiters::default();

        let mut field = Field::new();
        let mut rep = Repetition::new();
        rep.add_component(Component::from_value("Test|Value"));
        field.add_repetition(rep);

        let encoded = field.encode(&delims);
        assert!(encoded.contains("\\F\\"));
    }

    #[test]
    fn test_from_delimited_splits_structure() {
        let field = Field::from_delimited("DOE^JOHN^A");
        assert_eq!(field.get_component(0, 0).unwrap().value(), Some("DOE"));
        assert_eq!(field.get_component(0, 1).unwrap().value(), Some("JOHN"));
        assert_eq!(field.get_component(0, 2).unwrap().value(), Some("A"));

        let field = Field::from_delimited("A1&B1^C1~A2&B2^C2");
        assert_eq!(field.get_subcomponent(0, 0, 1).unwrap().as_str(), "B1");
        assert_eq!(field.get_subcomponent(1, 0, 1).unwrap().as_str(), "B2");

        // Empty segments are preserved as empty structure
        let field = Field::from_delimited("DOE^^A");
        assert_eq!(field.get_component(0, 1).unwrap().value(), Some(""));
    }

    #[test]
    fn test_from_delimited_roundtrip() {
        let delims = Delimiters::default();
        for value in ["DOE^JOHN", "A&B^C~D^E&F", "", "PLAIN"] {
            let field = Field::from_delimited(value);
            assert_eq!(field.encode(&delims), value);
        }
    }

    #[test]
    fn test_from_delimited_with_custom_delimiters() {
        let delims = Delimiters {
            field_separator: '|',
            component_separator: ':',
            repetition_separator: ';',
            escape_character: '\\',
            subcomponent_separator: '!',
            truncation_character: None,
        };
        let field = Field::from_delimited_with("DOE:JOHN;A!B:C", &delims);
        assert_eq!(field.get_component(0, 0).unwrap().value(), Some("DOE"));
        assert_eq!(field.get_component(0, 1).unwrap().value(), Some("JOHN"));
        assert_eq!(field.get_subcomponent(1, 0, 0).unwrap().as_str(), "A");
        assert_eq!(field.get_subcomponent(1, 0, 1).unwrap().as_str(), "B");
        assert_eq!(field.get_subcomponent(1, 1, 0).unwrap().as_str(), "C");
        assert_eq!(field.encode(&delims), "DOE:JOHN;A!B:C");

        // Default separators are literal text under custom delimiters.
        let field = Field::from_delimited_with("DOE^JOHN~A&B", &delims);
        assert_eq!(field.repetitions.len(), 1);
        assert_eq!(field.get_repetition(0).unwrap().components.len(), 1);
        assert_eq!(
            field.get_subcomponent(0, 0, 0).unwrap().as_str(),
            "DOE^JOHN~A&B"
        );
    }

    #[test]
    fn test_from_value_keeps_delimiters_literal() {
        let delims = Delimiters::default();
        let field = Field::from_value("DOE^JOHN");
        assert_eq!(field.get_repetition(0).unwrap().components.len(), 1);
        assert_eq!(field.encode(&delims), "DOE\\S\\JOHN");
    }
}
