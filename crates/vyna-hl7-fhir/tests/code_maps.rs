//! The code maps of HL7's v2-to-FHIR guide, through whole messages.
//! <https://build.fhir.org/ig/HL7/v2-to-fhir/coding_system_maps.html>

use serde_json::{Value, json, to_value};
use vyna_hl7_core::{Delimiters, Message};
use vyna_hl7_fhir::converters::*;
use vyna_hl7_fhir::resources::patient::Patient;
use vyna_hl7_parser::parse_message;

const MSH: &str = "MSH|^~\\&|A|B|C|D|20240101||ADT^A01|1|P|2.5\r";

fn message(segments: &str) -> Message {
    parse_message(&format!("{MSH}{segments}\r")).unwrap()
}

fn patient(pid: &str) -> Value {
    to_value(PatientConverter::convert(&message(pid)).unwrap()).unwrap()
}

/// The PID of a FHIR patient, encoded.
fn pid(patient: &Value) -> String {
    let patient: Patient = serde_json::from_value(patient.clone()).unwrap();
    let pid = PatientReverseConverter::convert(&patient).unwrap();
    pid.encode(&Delimiters::default())
}

#[test]
fn administrative_sex() {
    for (code, gender) in [
        ("F", "female"),
        ("M", "male"),
        ("O", "other"),
        ("U", "unknown"),
        ("A", "other"),
        ("N", "other"),
    ] {
        let patient = patient(&format!("PID|1||1||DOE|||{code}"));
        assert_eq!(patient["gender"], gender, "{code}");
    }
}

#[test]
fn marital_status_both_ways() {
    let v3 = "http://terminology.hl7.org/CodeSystem/v3-MaritalStatus";
    let null = "http://terminology.hl7.org/CodeSystem/v3-NullFlavor";
    for (code, system, status, back) in [
        ("A", v3, "L", "A"),
        ("E", v3, "L", "A"),
        ("D", v3, "D", "D"),
        ("M", v3, "M", "M"),
        ("S", v3, "S", "S"),
        ("W", v3, "W", "W"),
        ("C", v3, "C", "C"),
        ("G", v3, "T", "P"),
        ("P", v3, "T", "P"),
        ("R", v3, "T", "P"),
        ("N", v3, "A", "N"),
        ("I", v3, "I", "I"),
        ("B", v3, "U", "B"),
        ("U", null, "UNK", "U"),
        ("O", null, "OTH", "O"),
        ("T", null, "NAVU", "T"),
    ] {
        let read = patient(&format!("PID|1||1||DOE|||||||||||{code}^Text^HL70002"));
        let coding = &read["maritalStatus"]["coding"][0];
        assert_eq!(coding, &json!({"system": system, "code": status}), "{code}");
        assert_eq!(read["maritalStatus"]["text"], "Text");
        assert_eq!(pid(&read).split('|').nth(16), Some(back), "{code}");
    }
    // A code of the site has no system, and comes back.
    let read = patient("PID|1||1||DOE|||||||||||X9");
    assert_eq!(read["maritalStatus"]["coding"][0], json!({"code": "X9"}));
    assert_eq!(pid(&read).split('|').nth(16), Some("X9"));
}

#[test]
fn name_type_both_ways() {
    for (code, use_, back) in [
        ("L", "official", "L"),
        ("R", "official", "L"),
        ("D", "usual", "D"),
        ("M", "maiden", "M"),
        ("N", "nickname", "N"),
        ("TEMP", "temp", "TEMP"),
        ("NAV", "temp", "TEMP"),
        ("BAD", "old", "BAD"),
        ("MSK", "anonymous", "MSK"),
    ] {
        let read = patient(&format!("PID|1||1||DOE^JOHN^^^^^{code}"));
        assert_eq!(read["name"][0]["use"], use_, "{code}");
        let back = format!("DOE^JOHN^^^^^{back}");
        assert_eq!(pid(&read).split('|').nth(5), Some(&*back), "{code}");
    }
    // Tribal, alias, name at birth, ... have no counterpart.
    for code in ["T", "A", "B", "C", "P", "S", "U"] {
        let read = patient(&format!("PID|1||1||DOE^JOHN^^^^^{code}"));
        assert_eq!(read["name"][0]["use"], Value::Null, "{code}");
    }
}

#[test]
fn address_type_both_ways() {
    for (code, use_, type_, back) in [
        ("H", json!("home"), Value::Null, "H"),
        ("O", json!("work"), Value::Null, "O"),
        ("B", json!("work"), Value::Null, "O"),
        ("C", json!("temp"), Value::Null, "C"),
        ("BA", json!("old"), Value::Null, "BA"),
        ("BI", json!("billing"), Value::Null, "BI"),
        ("M", Value::Null, json!("postal"), "M"),
        ("SH", Value::Null, json!("postal"), "M"),
    ] {
        let read = patient(&format!("PID|1||1||DOE||||||1 Main St^^Town^^^^{code}"));
        assert_eq!(read["address"][0]["use"], use_, "{code}");
        assert_eq!(read["address"][0]["type"], type_, "{code}");
        let back = format!("1 Main St^^Town^^^^{back}");
        assert_eq!(pid(&read).split('|').nth(11), Some(&*back), "{code}");
    }
    let read = patient("PID|1||1||DOE||||||1 Main St^^Town^^^^P");
    assert_eq!(read["address"][0]["use"], Value::Null);
}

#[test]
fn telecom_use_and_equipment() {
    for (xtn, system, use_) in [
        ("555^PRN^PH", "phone", "home"),
        ("555^WPN^PH", "phone", "work"),
        ("555^PRS^PH", "phone", "mobile"),
        ("555^PRN^CP", "phone", "mobile"),
        ("555^^FX", "fax", "home"),
        ("555^^BP", "pager", "home"),
        ("555^^SAT", "other", "home"),
        ("555^^TTY", "other", "home"),
        ("^NET^Internet^a@example.com", "email", "home"),
        // A second home is a home, not a cell phone or a temporary one.
        ("555^ORN^PH", "phone", "home"),
        ("555^VHN^PH", "phone", "home"),
    ] {
        let read = patient(&format!("PID|1||1||DOE||||||||{xtn}"));
        assert_eq!(read["telecom"][0]["system"], system, "{xtn}");
        assert_eq!(read["telecom"][0]["use"], use_, "{xtn}");
    }
}

#[test]
fn patient_class() {
    let act = "http://terminology.hl7.org/CodeSystem/v3-ActCode";
    let table = "http://terminology.hl7.org/CodeSystem/v2-0004";
    for (code, system, class, status) in [
        ("E", json!(act), "EMER", "in-progress"),
        ("I", json!(act), "IMP", "in-progress"),
        ("O", json!(act), "AMB", "in-progress"),
        ("P", json!(act), "PRENC", "planned"),
        ("R", json!(table), "R", "in-progress"),
        ("B", json!(table), "B", "in-progress"),
        ("C", json!(table), "C", "in-progress"),
        ("N", json!(table), "N", "in-progress"),
        ("U", json!(table), "U", "unknown"),
        ("Z", Value::Null, "Z", "in-progress"),
    ] {
        let message = message(&format!("PID|1||1||DOE\rPV1|1|{code}"));
        let encounter = EncounterConverter::convert(&message).unwrap();
        let read = to_value(&encounter).unwrap();
        assert_eq!(read["class"]["system"], system, "{code}");
        assert_eq!(read["class"]["code"], class, "{code}");
        assert_eq!(read["status"], status, "{code}");
        let pv1 = EncounterReverseConverter::convert(&encounter).unwrap();
        assert_eq!(pv1.get_field_value(2), Some(code));
    }
}

#[test]
fn allergy_type_and_severity() {
    let allergy = |al1: &str| {
        let message = message(&format!("PID|1||1||DOE\r{al1}"));
        to_value(&AllergyIntoleranceConverter::convert_all(&message).unwrap()[0]).unwrap()
    };
    for (code, category, type_) in [
        ("DA", json!(["medication"]), json!("allergy")),
        ("FA", json!(["food"]), json!("allergy")),
        ("EA", json!(["environment"]), json!("allergy")),
        ("PA", json!(["environment"]), json!("allergy")),
        ("LA", json!(["environment"]), json!("allergy")),
        ("AA", json!(["biologic"]), json!("allergy")),
        ("MA", Value::Null, json!("allergy")),
        ("MC", Value::Null, Value::Null),
        ("X", Value::Null, Value::Null),
    ] {
        let read = allergy(&format!("AL1|1|{code}|PEN"));
        assert_eq!(read["category"], category, "{code}");
        assert_eq!(read["type"], type_, "{code}");
    }
    for (code, criticality, severity) in [
        ("SV", json!("high"), json!("severe")),
        ("MO", Value::Null, json!("moderate")),
        ("MI", json!("low"), json!("mild")),
        ("U", Value::Null, Value::Null),
    ] {
        let read = allergy(&format!("AL1|1|DA|PEN|{code}|Rash~Nausea"));
        assert_eq!(read["criticality"], criticality, "{code}");
        assert_eq!(read["reaction"][0]["severity"], severity, "{code}");
        let manifestation = &read["reaction"][0]["manifestation"];
        assert_eq!(
            manifestation,
            &json!([{"text": "Rash"}, {"text": "Nausea"}])
        );
    }
}

#[test]
fn order_status_and_priority() {
    let request = |orc: &str, obr: &str| {
        let message = message(&format!("PID|1||1||DOE\r{orc}\r{obr}"));
        to_value(&ServiceRequestConverter::convert_all(&message).unwrap()[0]).unwrap()
    };
    for (codes, status) in [
        ("AF NW OK PR PY RL RO", "active"),
        ("CA CR DC DF DR OC OD", "revoked"),
        ("HR OH", "on-hold"),
        ("FU", "completed"),
        // The guide does not map these.
        ("UA DE SC SR SS", "unknown"),
    ] {
        for code in codes.split(' ') {
            let read = request(&format!("ORC|{code}|1"), "OBR|1|1||GLU");
            assert_eq!(read["status"], status, "{code}");
        }
    }
    for (code, priority) in [
        ("S", json!("stat")),
        ("A", json!("asap")),
        ("R", json!("routine")),
        ("P", Value::Null),
        ("T", Value::Null),
        ("TS10", Value::Null),
    ] {
        let read = request("ORC|NW|1", &format!("OBR|1|1||GLU|{code}"));
        assert_eq!(read["priority"], priority, "{code}");
    }
}

#[test]
fn interpretation_codes_have_a_system_that_knows_them() {
    let v3 = "http://terminology.hl7.org/CodeSystem/v3-ObservationInterpretation";
    for (interpretation, system) in [
        ("H", json!(v3)),
        ("H^High^HL70078", json!(v3)),
        ("SYN-R", json!(v3)),
        ("XYZ", Value::Null),
        ("1^One^L", Value::Null),
    ] {
        let message = message(&format!(
            "PID|1||1||DOE\rOBR|1|||GLU\rOBX|1|NM|GLU||7|||{interpretation}|||F"
        ));
        let read = &ObservationConverter::convert_all(&message).unwrap()[0];
        let read = to_value(read).unwrap();
        let coding = &read["interpretation"][0]["coding"][0];
        assert_eq!(coding["system"], system, "{interpretation}");
    }
}

#[test]
fn units_name_their_own_coding_system() {
    let ucum = "http://unitsofmeasure.org";
    for (units, quantity, back) in [
        (
            "mg/dL^^UCUM",
            json!({"unit": "mg/dL", "system": ucum, "code": "mg/dL"}),
            "mg/dL^^UCUM",
        ),
        (
            "mg/dL^milligram per deciliter^UCUM",
            json!({"unit": "milligram per deciliter", "system": ucum, "code": "mg/dL"}),
            "mg/dL^milligram per deciliter^UCUM",
        ),
        // Without a coding system it is ISO+, or anything: no UCUM code.
        ("DEGF", json!({"unit": "DEGF"}), "DEGF"),
        ("K/uL^^L", json!({"unit": "K/uL"}), "K/uL"),
        ("", json!({}), ""),
    ] {
        let message = message(&format!(
            "PID|1||1||DOE\rOBR|1|||GLU\rOBX|1|NM|GLU||7|{units}|||||F"
        ));
        let observation = &ObservationConverter::convert_all(&message).unwrap()[0];
        let mut read = to_value(observation).unwrap()["valueQuantity"].take();
        read.as_object_mut().unwrap().remove("value");
        assert_eq!(read, quantity, "{units}");
        let obx = ObservationReverseConverter::convert(observation, 1).unwrap();
        let obx = obx.encode(&Delimiters::default());
        assert_eq!(obx.split('|').nth(6).unwrap(), back);
    }
}

#[test]
fn the_alternate_code_and_the_original_text_are_kept() {
    let read = |code: &str| {
        let message = message(&format!(
            "PID|1||1||DOE\rOBR|1|||{code}\rOBX|1|CWE|{code}||{code}||||||F"
        ));
        let observation = ObservationConverter::convert_all(&message)
            .unwrap()
            .remove(0);
        let report = &DiagnosticReportConverter::convert_all(&message).unwrap()[0];
        let json = to_value(&observation).unwrap();
        assert_eq!(json["code"], to_value(report).unwrap()["code"]);
        assert_eq!(json["code"], json["valueCodeableConcept"]);
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        let obx = obx.encode(&Delimiters::default());
        (
            json["code"].clone(),
            obx.split('|').nth(3).unwrap().to_string(),
        )
    };
    let loinc = json!({"system": "http://loinc.org", "code": "2345-7", "display": "Glucose"});
    let (code, back) = read("GLU^Glucose^L^2345-7^Glucose^LN");
    assert_eq!(
        code,
        json!({"coding": [{"code": "GLU", "display": "Glucose"}, loinc]})
    );
    assert_eq!(back, "GLU^Glucose^^2345-7^Glucose^LN");
    assert_eq!(read("^^^2345-7^Glucose^LN").0, json!({"coding": [loinc]}));
    let (code, _) = read("2345-7^Glucose^LN^^^^^^Blood sugar");
    assert_eq!(code, json!({"coding": [loinc], "text": "Blood sugar"}));
    assert_eq!(
        read("^^^^^^^^Blood sugar").0,
        json!({"text": "Blood sugar"})
    );
}
