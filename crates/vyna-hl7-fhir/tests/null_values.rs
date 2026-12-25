//! `""` tells the receiver to delete a value: FHIR leaves the element out.

use serde::Serialize;
use vyna_hl7_core::Message;
use vyna_hl7_fhir::converters::*;
use vyna_hl7_fhir::error::ConversionResult;
use vyna_hl7_parser::parse_message;

type Fields<'a> = &'a [(usize, &'a str)];

/// A message of these segments, with this many fields: all but the valued
/// ones are `""`.
fn message(kind: &str, segments: &[(&str, usize, Fields)]) -> Message {
    let mut wire = format!("MSH|^~\\&|A|B|C|D|20240101||{kind}|1|P|2.5\r");
    for (id, fields, valued) in segments {
        wire.push_str(id);
        for field in 1..=*fields {
            let value = valued.iter().find(|(number, _)| *number == field);
            wire.push('|');
            wire.push_str(value.map_or("\"\"^\"\"^\"\"^\"\"&\"\"~\"\"", |(_, value)| value));
        }
        wire.push('\r');
    }
    parse_message(&wire).unwrap()
}

fn assert_clean<T: Serialize>(what: &str, converted: ConversionResult<T>) {
    let resource = converted.unwrap_or_else(|error| panic!("{what}: {error}"));
    let text = serde_json::to_string(&resource).unwrap();
    // `-22` is a quote in a FHIR id.
    assert!(!text.contains(r#"\""#), "{what}: {text}");
    assert!(!text.contains("-22"), "{what}: {text}");
}

const PID: (&str, usize, Fields) = ("PID", 39, &[(3, "1")]);

#[test]
fn deleted_values_of_an_admission_are_left_out() {
    let adt = message(
        "ADT^A01",
        &[
            PID,
            ("PV1", 52, &[(2, "I")]),
            ("AL1", 6, &[(3, "PEN^Penicillin^L")]),
            ("DG1", 21, &[(3, "E11^Diabetes^I10")]),
            ("PRB", 25, &[(3, "E11^Diabetes^I10"), (4, "1")]),
            ("PR1", 20, &[(3, "1^Surgery^L"), (5, "20240101")]),
        ],
    );
    assert_clean("Patient", PatientConverter::convert(&adt));
    assert_clean("Encounter", EncounterConverter::convert(&adt));
    assert_clean("Allergy", AllergyIntoleranceConverter::convert_all(&adt));
    assert_clean("Condition", ConditionConverter::convert_all(&adt));
    assert_clean("Procedure", ProcedureConverter::convert_all(&adt));
}

#[test]
fn deleted_values_of_a_result_are_left_out() {
    let code = "GLU^Glucose^LN";
    let oru = message(
        "ORU^R01",
        &[
            PID,
            ("ORC", 25, &[(1, "RE"), (2, "7")]),
            ("OBR", 45, &[(4, code), (25, "F")]),
            ("OBX", 19, &[(1, "1"), (2, "NM"), (3, code), (11, "F")]),
            ("OBX", 19, &[(1, "2"), (2, "ST"), (3, code), (11, "F")]),
            ("OBX", 19, &[(1, "3"), (2, "CE"), (3, code), (11, "F")]),
            ("OBX", 19, &[(2, "TX"), (3, code), (11, "F")]),
            ("SPM", 29, &[(4, "BLD^Blood^HL70487")]),
        ],
    );
    assert_clean("Observation", ObservationConverter::convert_all(&oru));
    assert_clean("Report", DiagnosticReportConverter::convert_all(&oru));
    assert_clean("Request", ServiceRequestConverter::convert_all(&oru));
    assert_clean("Specimen", SpecimenConverter::convert_all(&oru));
}

#[test]
fn deleted_values_of_a_vaccination_are_left_out() {
    let vxu = message(
        "VXU^V04",
        &[
            PID,
            ("ORC", 25, &[(1, "RE")]),
            (
                "RXA",
                26,
                &[(3, "20240101"), (4, "20240101"), (5, "08^HepB^CVX")],
            ),
            ("RXR", 6, &[]),
        ],
    );
    assert_clean("Immunization", ImmunizationConverter::convert_all(&vxu));
    assert_clean("Medication", MedicationConverter::convert_all(&vxu));
}

#[test]
fn a_deleted_part_does_not_end_the_list() {
    let wire = "MSH|^~\\&|A|B|C|D|20240101||ADT^A01|1|P|2.5\r\
                PID|1||1||\"\"^JOHN~DOE^JACK||||||\"\"^^Town~1 Main St||\"\"~555\r";
    let patient = PatientConverter::convert(&parse_message(wire).unwrap()).unwrap();
    assert_eq!(patient.name.unwrap().len(), 2);
    assert_eq!(patient.address.unwrap().len(), 2);
    assert_eq!(patient.telecom.unwrap()[0].value.as_deref(), Some("555"));
}
