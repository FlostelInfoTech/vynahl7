//! A coded field with a text and no code (`^Shellfish`), as the rich builders
//! write it, keeps its text in FHIR.

use vyna_hl7_fhir::converters::{
    AllergyIntoleranceConverter, DiagnosticReportConverter, ObservationConverter, PatientConverter,
    ServiceRequestConverter, reverse::PatientReverseConverter,
};

#[test]
fn the_text_is_kept() {
    let message = vyna_hl7_parser::parse_message(
        "MSH|^~\\&|A|B|C|D|20240115||ORU^R01^ORU_R01|1|P|2.5\r\
         PID|1||123^^^HOSP^MR||Doe^Jane||19800101|F||||||||^Married\r\
         AL1|1|FA|^Shellfish\r\
         ORC|RE|O1\r\
         OBR|1|O1||^Complete Blood Count|||20240115\r\
         OBX|1|NM|^Haemoglobin||14|||||F\r",
    )
    .unwrap();
    let json = |value: serde_json::Value| value.to_string();
    let patient = PatientConverter::convert(&message).unwrap();
    let back = PatientReverseConverter::convert(&patient).unwrap();
    assert!(back.encode(&Default::default()).contains("|^Married"));
    let texts = [
        ("Married", json(serde_json::to_value(patient).unwrap())),
        (
            "Shellfish",
            json(
                serde_json::to_value(AllergyIntoleranceConverter::convert_all(&message).unwrap())
                    .unwrap(),
            ),
        ),
        (
            "Complete Blood Count",
            json(
                serde_json::to_value(DiagnosticReportConverter::convert_all(&message).unwrap())
                    .unwrap(),
            ),
        ),
        (
            "Complete Blood Count",
            json(
                serde_json::to_value(ServiceRequestConverter::convert_all(&message).unwrap())
                    .unwrap(),
            ),
        ),
        (
            "Haemoglobin",
            json(
                serde_json::to_value(ObservationConverter::convert_all(&message).unwrap()).unwrap(),
            ),
        ),
    ];
    for (text, json) in texts {
        assert!(
            json.contains(&format!("\"text\":\"{text}\"")),
            "{text}: {json}"
        );
        assert!(!json.contains("\"code\":\"\""), "{json}");
    }
}
