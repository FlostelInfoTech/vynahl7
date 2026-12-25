//! Values of the rich builders are in the field the standard has for them.
//! Validation cannot see this: a quantity is a valid number of refills.
//! Sections refer to the text of v2.5.1.

use vyna_hl7_core::builders::pharmacy::RdeO11Builder;
use vyna_hl7_core::builders::rich::laboratory::{LabOrder, RichOmgO19Builder, RichOmlO21Builder};
use vyna_hl7_core::builders::rich::oru::{Observation, RichOruR01Builder};
use vyna_hl7_core::builders::rich::pharmacy::{
    AdministrationEvent, DispenseEvent, PharmacyPrescription, RichOmpO09Builder, RichRasO17Builder,
    RichRdeO11Builder, RichRdsO13Builder,
};
use vyna_hl7_core::builders::rich::referral::{ReferralInfo, RichRefI12Builder};
use vyna_hl7_core::builders::rich::siu::{AppointmentResource, RichSiuS12Builder};
use vyna_hl7_core::builders::rich::{CodedValue, PatientAllergy, PatientDemographics};
use vyna_hl7_core::{Message, Version};

/// The fields of the first segment with this ID, by their HL7 number.
fn fields(message: &Message, id: &str) -> Vec<String> {
    let wire = message.encode();
    let line = wire.split('\r').find(|line| line.starts_with(id));
    let line = line.unwrap_or_else(|| panic!("no {id} in {wire}"));
    let mut fields: Vec<String> = line.split('|').map(str::to_string).collect();
    fields.resize(40, String::new());
    fields
}

fn segment_ids(message: &Message) -> Vec<&str> {
    message.segments.iter().map(|s| s.id.as_str()).collect()
}

fn prescription() -> PharmacyPrescription {
    PharmacyPrescription {
        order_id: "RX1".to_string(),
        medication_name: "Lorazepam".to_string(),
        dose: "1".to_string(),
        dose_unit: "TAB".to_string(),
        route: "PO".to_string(),
        frequency: "BID".to_string(),
        frequency_text: Some("twice a day".to_string()),
        pharmacy_instructions: Some("with food".to_string()),
        ..Default::default()
    }
}

#[test]
fn a_prescription_says_how_often() {
    // TQ1-3 Repeat Pattern and TQ1-11 Text Instruction (4.5.4)
    for version in [Version::V2_5, Version::V2_5_1, Version::V2_8] {
        let order = RichOmpO09Builder::new(version).prescription(prescription());
        let order = order.build().unwrap();
        assert_eq!(
            segment_ids(&order),
            ["MSH", "PID", "ORC", "TQ1", "RXO", "RXR"]
        );
        let encoded = RichRdeO11Builder::new(version).prescription(prescription());
        let encoded = encoded.build().unwrap();
        for message in [&order, &encoded] {
            let tq1 = fields(message, "TQ1");
            assert_eq!((&*tq1[3], &*tq1[11]), ("BID", "twice a day"));
        }
        // RXE-22 is the time unit of a rate, such as H1 (4.14.4.22)
        assert_eq!(fields(&encoded, "RXE")[22], "");
        // "|^this is a free text administration instruction|"
        assert_eq!(fields(&order, "RXO")[7], "^with food");
        assert_eq!(fields(&encoded, "RXE")[7], "^with food");
    }
    // Before 2.5 there is no TQ1: ORC-7 and RXE-1 are a TQ
    let order = RichOmpO09Builder::new(Version::V2_4).prescription(prescription());
    let order = order.build().unwrap();
    assert_eq!(segment_ids(&order), ["MSH", "PID", "ORC", "RXO", "RXR"]);
    assert_eq!(fields(&order, "ORC")[7], "^BID^^^^^^twice a day");
    let encoded = RichRdeO11Builder::new(Version::V2_4).prescription(prescription());
    let encoded = encoded.build().unwrap();
    assert_eq!(segment_ids(&encoded), ["MSH", "PID", "ORC", "RXE", "RXR"]);
    assert_eq!(fields(&encoded, "RXE")[1], "^BID^^^^^^twice a day");
}

#[test]
fn a_laboratory_order_before_2_5_has_its_timing_in_the_orc() {
    let order = LabOrder {
        order_number: "ORD1".to_string(),
        frequency_code: Some("Q6H".to_string()),
        start_datetime: Some("202401151400".to_string()),
        priority: "S".to_string(),
        ..Default::default()
    };
    let build = |version| {
        let builder = RichOmlO21Builder::new(version).order(order.clone());
        builder.build().unwrap()
    };
    let message = build(Version::V2_4);
    assert!(!segment_ids(&message).contains(&"TQ1"));
    assert_eq!(fields(&message, "ORC")[7], "^Q6H^^202401151400^^S");
    let message = build(Version::V2_5);
    assert_eq!(fields(&message, "TQ1")[3], "Q6H");
    assert_eq!(fields(&message, "ORC")[7], "");
}

#[test]
fn a_dispense_keeps_quantity_form_strength_and_refills_apart() {
    let message = RichRdsO13Builder::new(Version::V2_5)
        .dispense(DispenseEvent {
            actual_dose: "30".to_string(),
            actual_dose_unit: "TAB".to_string(),
            dosage_form: Some("TAB^Tablet".to_string()),
            strength: Some("500".to_string()),
            strength_unit: Some("mg".to_string()),
            refills_remaining: Some("2".to_string()),
            ..Default::default()
        })
        .build()
        .unwrap();
    let rxd = fields(&message, "RXD");
    assert_eq!(
        [&rxd[4], &rxd[5], &rxd[6], &rxd[8], &rxd[16], &rxd[17]],
        ["30", "TAB", "TAB^Tablet", "2", "500", "mg"]
    );
}

#[test]
fn free_text_of_an_administration_is_no_code() {
    let message = RichRasO17Builder::new(Version::V2_5)
        .administration(AdministrationEvent {
            administration_notes: Some("left arm".to_string()),
            refusal_reason: Some("nausea".to_string()),
            ..Default::default()
        })
        .build()
        .unwrap();
    let rxa = fields(&message, "RXA");
    assert_eq!((&*rxa[9], &*rxa[18]), ("^left arm", "^nausea"));
}

#[test]
fn a_duration_in_minutes_says_so() {
    // Without AIP-10 the unit is the second (10.6.7.10)
    let resource = AppointmentResource {
        provider_id: "DOC1".to_string(),
        duration_minutes: 30,
        ..Default::default()
    };
    let message = RichSiuS12Builder::new(Version::V2_5)
        .duration_minutes(45)
        .add_resource(resource.clone())
        .build()
        .unwrap();
    let sch = fields(&message, "SCH");
    assert_eq!((&*sch[9], &*sch[10]), ("45", "min^minute^ISO+"));
    let aip = fields(&message, "AIP");
    assert_eq!((&*aip[9], &*aip[10]), ("30", "min^minute^ISO+"));

    // Not known is not zero
    let message = RichSiuS12Builder::new(Version::V2_5)
        .add_resource(AppointmentResource {
            duration_minutes: 0,
            ..resource
        })
        .build()
        .unwrap();
    let aip = fields(&message, "AIP");
    assert_eq!((&*aip[9], &*aip[10]), ("", ""));
    assert_eq!(fields(&message, "SCH")[10], "");
}

#[test]
fn a_text_without_a_code_is_in_component_2() {
    // Component 1 of a CE is the identifier (2.A.3): a name there is a code
    // of no table.
    let demographics = PatientDemographics {
        race: vec![
            CodedValue::text("Chinese"),
            CodedValue::coded("2106-3", "White", "HL70005"),
        ],
        religion: Some(CodedValue::text("Buddhism")),
        nationality: Some(CodedValue::text("")),
        ..Default::default()
    };
    let message = RichRefI12Builder::new(Version::V2_5)
        .demographics(demographics)
        .referral(ReferralInfo {
            reason: "Chest pain".to_string(),
            ..Default::default()
        })
        .build()
        .unwrap();
    let pid = fields(&message, "PID");
    assert_eq!(pid[10], "^Chinese~2106-3^White^HL70005");
    assert_eq!(pid[17], "^Buddhism");
    assert_eq!(pid[28], "");
    assert_eq!(fields(&message, "RF1")[10], "^Chest pain");

    let message = RichOruR01Builder::new(Version::V2_5)
        .universal_service("", "Complete Blood Count")
        .add_observation(Observation {
            set_id: 1,
            value_type: "NM".to_string(),
            identifier: "Haemoglobin".to_string(),
            value: "14".to_string(),
            ..Default::default()
        })
        .build()
        .unwrap();
    assert_eq!(fields(&message, "OBR")[4], "^Complete Blood Count");
    assert_eq!(fields(&message, "OBX")[3], "^Haemoglobin");

    let message = RichOmgO19Builder::new(Version::V2_5)
        .order(LabOrder {
            service_name: "Complete Blood Count".to_string(),
            ..Default::default()
        })
        .build()
        .unwrap();
    assert_eq!(fields(&message, "OBR")[4], "^Complete Blood Count");

    let allergy = PatientAllergy {
        allergen_name: "Shellfish".to_string(),
        ..Default::default()
    };
    let wire = allergy.to_al1_segment(1).encode(&Default::default());
    assert!(wire.starts_with("AL1|1||^Shellfish"), "{wire}");
}

#[test]
fn an_encoded_order_has_the_default_order_control_of_the_standard() {
    // "the default order control code for the RDE, RDS, RGV and RAS messages
    // is RE" (4.13)
    let rich = RichRdeO11Builder::new(Version::V2_5).build().unwrap();
    assert_eq!(fields(&rich, "ORC")[1], "RE");
    let plain = RdeO11Builder::new(Version::V2_5).build().unwrap();
    assert_eq!(fields(&plain, "ORC")[1], "RE");
}
