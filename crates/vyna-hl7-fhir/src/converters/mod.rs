//! Converters for transforming HL7 v2.x segments to FHIR resources
//!
//! This module provides bidirectional conversion between HL7 v2.x and FHIR R4:
//!
//! - Forward converters: HL7 v2.x -> FHIR R4
//! - Reverse converters: FHIR R4 -> HL7 v2.x

pub mod allergy_intolerance;
mod codes;
pub mod coding_systems;
pub mod condition;
pub mod diagnostic_report;
pub mod encounter;
pub mod identifiers;
pub mod immunization;
pub mod medication;
pub mod observation;
pub mod patient;
pub mod practitioner;
pub mod procedure;
pub mod service_request;
mod site;
pub mod specimen;

/// Reverse converters for FHIR R4 -> HL7 v2.x conversion
pub mod reverse;

// Forward converters (HL7 v2.x -> FHIR R4)
pub use allergy_intolerance::AllergyIntoleranceConverter;
pub use condition::ConditionConverter;
pub use diagnostic_report::DiagnosticReportConverter;
pub use encounter::EncounterConverter;
pub use immunization::ImmunizationConverter;
pub use medication::MedicationConverter;
pub use observation::ObservationConverter;
pub use patient::PatientConverter;
pub use practitioner::PractitionerConverter;
pub use procedure::ProcedureConverter;
pub use service_request::ServiceRequestConverter;
pub use specimen::SpecimenConverter;

// Reverse converters (FHIR R4 -> HL7 v2.x)
pub use reverse::EncounterReverseConverter;
pub use reverse::ObservationReverseConverter;
pub use reverse::PatientReverseConverter;
pub use reverse::PractitionerReverseConverter;

use crate::terser::Terser;
use std::borrow::Cow;
use vyna_hl7_core::Message;
use vyna_hl7_core::field::NULL_VALUE;

/// A value as a FHIR `id`: letters, digits, `-` and `.`, at most 64.
///
/// Anything else becomes `-` and its hexadecimal bytes, so two identifiers
/// that differ (`A 1`, `A/1`) keep different ids. One that is too long ends
/// in a hash of all of it.
pub(crate) fn fhir_id(value: &str) -> String {
    let mut id = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' => id.push(byte as char),
            _ => id.push_str(&format!("-{byte:02x}")),
        }
    }
    if id.len() > 64 {
        // FNV-1a: the id must be the same in every release.
        let hash = value.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        id.truncate(47);
        id.push_str(&format!("-{hash:016x}"));
    }
    id
}

/// A reference to a resource of the message, see [`fhir_id`].
pub(crate) fn reference_to(resource: &str, id: &str) -> String {
    format!("{resource}/{}", fhir_id(id))
}

/// A date/time with the time zone of the message (MSH-7) when it has none.
///
/// HL7: "If the time zone is specified, it will be used throughout the
/// message as the default time zone." A value without a time stays as it is.
pub(crate) fn in_message_zone<'v>(terser: &Terser, value: &'v str) -> Cow<'v, str> {
    let has_time = value.len() >= 12 && value.bytes().take(12).all(|b| b.is_ascii_digit());
    if has_time
        && patient::split_hl7_offset(value).1.is_none()
        && let Ok(Some(sent)) = terser.get("MSH-7")
        && patient::split_hl7_offset(sent).1.is_some()
    {
        return Cow::Owned(format!("{value}{}", &sent[sent.len() - 5..]));
    }
    Cow::Borrowed(value)
}

/// Stable Observation id for the Nth OBX segment (`obx_ordinal` is the
/// 0-based ordinal among OBX segments in message order).
///
/// `obs-{OBX-1}` while every set id is unique in the message; when any
/// set id repeats, every valued id carries its 1-based global ordinal
/// (`obs-{set-id}-{ordinal}`) so a literal set id like `1-2` cannot
/// collide with a disambiguated one. `None` when the OBX has no valued
/// set id. Both the Observation converter and the DiagnosticReport
/// linking use this so references resolve.
pub(crate) fn observation_id(message: &Message, obx_ordinal: usize) -> Option<String> {
    let set_ids: Vec<Option<&str>> = message
        .segments
        .iter()
        .filter(|s| s.id == "OBX")
        .map(|s| {
            s.get_field_value(1)
                .filter(|v| !v.is_empty() && *v != NULL_VALUE)
        })
        .collect();
    let set_id = set_ids.get(obx_ordinal).copied().flatten()?;
    let any_repeat = set_ids.iter().filter_map(|set| *set).any(|candidate| {
        set_ids
            .iter()
            .filter(|set| **set == Some(candidate))
            .count()
            > 1
    });
    if any_repeat {
        Some(fhir_id(&format!("obs-{set_id}-{}", obx_ordinal + 1)))
    } else {
        Some(fhir_id(&format!("obs-{set_id}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vyna_hl7_parser::parse_message;

    #[test]
    fn ids_are_valid_and_stay_apart() {
        assert_eq!(fhir_id("MRN-1.2"), "MRN-1.2");
        assert_eq!(fhir_id("A 1"), "A-201");
        assert_ne!(fhir_id("A 1"), fhir_id("A/1"));
        let (long, other) = (
            format!("{}1", "x".repeat(80)),
            format!("{}2", "x".repeat(80)),
        );
        assert_eq!(fhir_id(&long).len(), 64);
        assert_ne!(fhir_id(&long), fhir_id(&other));
    }

    #[test]
    fn references_resolve_and_times_take_the_zone_of_the_message() {
        let message = parse_message(
            "MSH|^~\\&|A|B|C|D|20240315100000-0500||ORU^R01|1|P|2.5\r\
             PID|1||MRN 7||Doe\r\
             OBR|1|P/1||CBC|||202403151000\r\
             OBX|1|NM|WBC||7||||||F|||20240315093000+0100\r\
             OBX|2|DTM|D||20240315",
        )
        .unwrap();
        let patient = PatientConverter::convert(&message).unwrap();
        assert_eq!(patient.id.as_deref(), Some("MRN-207"));
        let report = DiagnosticReportConverter::convert_single(&message, 0).unwrap();
        assert_eq!(report.id.as_deref(), Some("P-2f1"));
        assert_eq!(
            report.subject.unwrap().reference.as_deref(),
            Some("Patient/MRN-207")
        );
        assert_eq!(
            report.effective_date_time.as_deref(),
            Some("2024-03-15T10:00:00-05:00")
        );
        let observations = ObservationConverter::convert_all(&message).unwrap();
        assert_eq!(
            observations[0].effective_date_time.as_deref(),
            Some("2024-03-15T09:30:00+01:00")
        );
        assert_eq!(
            observations[1].value_date_time.as_deref(),
            Some("2024-03-15")
        );
    }
}
