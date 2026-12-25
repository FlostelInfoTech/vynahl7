//! Reading a message for FHIR.

use vyna_hl7_core::field::NULL_VALUE;
use vyna_hl7_core::{Message, Result};

/// A [`vyna_hl7_terser::Terser`] that reads the HL7 null (`""`) as empty.
///
/// The null deletes a value. FHIR has no such thing: an element without a
/// value is left out. ⚠️ Empty, not absent: an absent repetition ends the
/// list, a deleted one does not.
pub(crate) struct Terser<'a>(vyna_hl7_terser::Terser<'a>);

impl<'a> Terser<'a> {
    pub(crate) fn new(message: &'a Message) -> Self {
        Self(vyna_hl7_terser::Terser::new(message))
    }

    /// See [`vyna_hl7_terser::Terser::get`].
    pub(crate) fn get(&self, path: &str) -> Result<Option<&str>> {
        let value = self.0.get(path)?;
        Ok(value.map(|value| if value == NULL_VALUE { "" } else { value }))
    }
}
