//! Observation reverse converter - FHIR Observation resource to OBX segment
//!
//! Converts FHIR Observation resources back to HL7 v2.x OBX segments.

use super::split_trailing_zone;
use crate::converters::coding_systems::coding_system_name;
use crate::error::ConversionResult;
use crate::resources::common::*;
use crate::resources::observation::{Observation, ObservationReferenceRange};
use vyna_hl7_core::segment::Segment;

/// Reverse converter for transforming FHIR Observation resources to OBX segments
pub struct ObservationReverseConverter;

impl ObservationReverseConverter {
    /// Convert a FHIR Observation resource to an HL7 v2 OBX segment
    ///
    /// # Arguments
    ///
    /// * `observation` - The FHIR Observation resource
    /// * `set_id` - The set ID for OBX-1
    ///
    /// # Returns
    ///
    /// An HL7 v2 OBX segment
    pub fn convert(observation: &Observation, set_id: usize) -> ConversionResult<Segment> {
        let mut obx = Segment::new("OBX");

        // OBX-1: Set ID
        let _ = obx.set_field_value(1, set_id.to_string());

        // OBX-2: Value Type
        let value_type = Self::determine_value_type(observation);
        let _ = obx.set_field_value(2, &value_type);

        // OBX-3: Observation Identifier (CE/CWE)
        Self::set_coded_element(&mut obx, 3, &observation.code)?;

        // OBX-5: Observation Value
        Self::set_observation_value(&mut obx, observation, &value_type)?;

        // OBX-6: Units
        let range = observation.value_range.as_ref();
        let ratio = observation.value_ratio.as_ref();
        if let Some(value_quantity) = observation
            .value_quantity
            .as_ref()
            .or_else(|| range.and_then(|range| range.low.as_ref().or(range.high.as_ref())))
            .or_else(|| ratio.and_then(|ratio| ratio.numerator.as_ref()))
        {
            Self::set_units(&mut obx, value_quantity);
        }

        // OBX-7: Reference Range
        if let Some(ref reference_range) = observation.reference_range
            && let Some(first_range) = reference_range.first()
        {
            let range_text = Self::format_reference_range(first_range);
            if !range_text.is_empty() {
                let _ = obx.set_field_value(7, &range_text);
            }
        }

        // OBX-8: Abnormal Flags. The display rides component 2,
        // where the forward converter reads it; without it the
        // text falls back to the code.
        if let Some(ref interpretation) = observation.interpretation
            && let Some(first_interp) = interpretation.first()
            && let Some(ref coding) = first_interp.coding
            && let Some(first_coding) = coding.first()
            && let Some(ref code) = first_coding.code
        {
            let _ = obx.set_field_value(8, code);
            if let Some(display) = first_coding.display.as_deref().filter(|s| !s.is_empty()) {
                let _ = obx.set_component(8, 0, 1, display);
            }
        }

        // OBX-11: Observation Result Status
        let hl7_status = Self::convert_status_to_hl7(&observation.status);
        let _ = obx.set_field_value(11, &hl7_status);

        // OBX-14: Date/Time of Observation
        if let Some(ref effective_dt) = observation.effective_date_time {
            let hl7_datetime = Self::convert_datetime_to_hl7(effective_dt);
            let _ = obx.set_field_value(14, &hl7_datetime);
        }

        Ok(obx)
    }

    /// Determine the HL7 v2 value type from the observation
    fn determine_value_type(observation: &Observation) -> String {
        let compared = |quantity: &Quantity| quantity.comparator.is_some();
        if observation.value_quantity.as_ref().is_some_and(compared)
            || observation.value_range.is_some()
            || observation.value_ratio.is_some()
        {
            "SN".to_string() // Structured Numeric
        } else if observation.value_quantity.is_some() || observation.value_integer.is_some() {
            "NM".to_string() // Numeric
        } else if observation.value_string.is_some() {
            "ST".to_string() // String
        } else if observation.value_codeable_concept.is_some() {
            "CE".to_string() // Coded Element
        } else if observation.value_boolean.is_some() {
            // Boolean as string. valueBoolean does not round-trip:
            // the forward converter has no boolean arm, so this
            // re-forwards to valueString.
            "ST".to_string()
        } else if observation.value_time.is_some() {
            "TM".to_string() // Time
        } else if observation.value_date_time.is_some() {
            // DTM, not DT: the forward converter reads DT as date-only
            // and would drop the time on re-forward.
            "DTM".to_string() // Date/Time
        } else {
            "ST".to_string() // Default to string
        }
    }

    /// Set a coded element (CE/CWE) in a field
    fn set_coded_element(
        obx: &mut Segment,
        field_num: usize,
        concept: &CodeableConcept,
    ) -> ConversionResult<()> {
        if let Some(first_coding) = concept.coding.as_ref().and_then(|c| c.first()) {
            // CE structure: 1=Identifier, 2=Text, 3=Coding System
            if let Some(ref code) = first_coding.code {
                let _ = obx.set_component(field_num, 0, 0, code);
            }
            // The text of the concept stands in for a missing display.
            if let Some(display) = first_coding.display.as_ref().or(concept.text.as_ref()) {
                let _ = obx.set_component(field_num, 0, 1, display);
            }
            if let Some(ref system) = first_coding.system {
                let _ = obx.set_component(field_num, 0, 2, coding_system_name(system));
            }
            // 4=Alternate Identifier, 5=Alternate Text, 6=its Coding System
            if let Some(alternate) = concept.coding.iter().flatten().nth(1)
                && let Some(ref code) = alternate.code
            {
                let _ = obx.set_component(field_num, 0, 3, code);
                if let Some(ref display) = alternate.display {
                    let _ = obx.set_component(field_num, 0, 4, display);
                }
                if let Some(ref system) = alternate.system {
                    let _ = obx.set_component(field_num, 0, 5, coding_system_name(system));
                }
            }
        } else if let Some(ref text) = concept.text {
            // Text-only CE: component 1 stays empty ('^text') so
            // re-forwarding preserves the text instead of turning
            // it into a code.
            let _ = obx.set_component(field_num, 0, 1, text);
        }
        Ok(())
    }

    /// Set OBX-6 to the unit of a quantity: its code with the coding
    /// system, else the text alone.
    fn set_units(obx: &mut Segment, quantity: &Quantity) {
        let unit = quantity.unit.as_ref();
        match (&quantity.code, &quantity.system) {
            (Some(code), Some(system)) => {
                let _ = obx.set_component(6, 0, 0, code);
                if let Some(unit) = unit.filter(|unit| *unit != code) {
                    let _ = obx.set_component(6, 0, 1, unit);
                }
                let _ = obx.set_component(6, 0, 2, coding_system_name(system));
            }
            _ => {
                if let Some(unit) = unit.or(quantity.code.as_ref()) {
                    let _ = obx.set_field_value(6, unit);
                }
            }
        }
    }

    /// Set OBX-5 to an SN: comparator, number, separator, number.
    fn set_structured_numeric(
        obx: &mut Segment,
        comparator: &str,
        first: Option<f64>,
        separator: &str,
        second: Option<f64>,
    ) {
        let number = |value: Option<f64>| value.map(|v| v.to_string()).unwrap_or_default();
        let parts = [
            comparator.to_string(),
            number(first),
            separator.to_string(),
            number(second),
        ];
        for (index, part) in parts.into_iter().enumerate() {
            if !part.is_empty() {
                let _ = obx.set_component(5, 0, index, part);
            }
        }
    }

    /// Set the observation value in OBX-5
    fn set_observation_value(
        obx: &mut Segment,
        observation: &Observation,
        _value_type: &str,
    ) -> ConversionResult<()> {
        if let Some(ref quantity) = observation.value_quantity {
            match (quantity.value, &quantity.comparator) {
                (Some(value), Some(comparator)) => {
                    Self::set_structured_numeric(obx, comparator, Some(value), "", None);
                }
                (Some(value), None) => {
                    let _ = obx.set_field_value(5, value.to_string());
                }
                (None, _) => {}
            }
        } else if let Some(ref range) = observation.value_range {
            let bound = |quantity: &Option<Quantity>| quantity.as_ref().and_then(|q| q.value);
            match (bound(&range.low), bound(&range.high)) {
                (low @ Some(_), None) => Self::set_structured_numeric(obx, ">=", low, "", None),
                (None, high @ Some(_)) => Self::set_structured_numeric(obx, "<=", high, "", None),
                (low, high) => Self::set_structured_numeric(obx, "", low, "-", high),
            }
        } else if let Some(ref ratio) = observation.value_ratio {
            let part = |quantity: &Option<Quantity>| quantity.as_ref().and_then(|q| q.value);
            let (numerator, denominator) = (part(&ratio.numerator), part(&ratio.denominator));
            Self::set_structured_numeric(obx, "", numerator, ":", denominator);
        } else if let Some(integer) = observation.value_integer {
            let _ = obx.set_field_value(5, integer.to_string());
        } else if let Some(ref string_value) = observation.value_string {
            let _ = obx.set_field_value(5, string_value);
        } else if let Some(ref concept) = observation.value_codeable_concept {
            Self::set_coded_element(obx, 5, concept)?;
        } else if let Some(boolean_value) = observation.value_boolean {
            // Y/N pairing with the ST type above (which documents
            // why booleans do not round-trip).
            let _ = obx.set_field_value(5, if boolean_value { "Y" } else { "N" });
        } else if let Some(ref time) = observation.value_time {
            // FHIR `time` carries colons; HL7 TM does not.
            let _ = obx.set_field_value(5, time.replace(':', ""));
        } else if let Some(ref datetime) = observation.value_date_time {
            let hl7_datetime = Self::convert_datetime_to_hl7(datetime);
            let _ = obx.set_field_value(5, &hl7_datetime);
        }
        Ok(())
    }

    /// Convert FHIR datetime to HL7 v2 datetime.
    ///
    /// A trailing `Z` becomes `+0000`: a bare `Z` is not valid HL7 DTM.
    /// A trailing numeric zone is split off before separators are
    /// stripped so a negative offset keeps its sign.
    fn convert_datetime_to_hl7(datetime: &str) -> String {
        let zoned = match datetime.strip_suffix('Z') {
            Some(stem) => format!("{stem}+0000"),
            None => datetime.to_string(),
        };
        let (stem, zone) = split_trailing_zone(&zoned);
        format!("{}{}", stem.replace(['-', ':', 'T'], ""), zone)
    }

    /// Format a reference range as an HL7 string
    fn format_reference_range(range: &ObservationReferenceRange) -> String {
        let mut parts = Vec::new();

        if let Some(ref low) = range.low
            && let Some(value) = low.value
        {
            parts.push(value.to_string());
        }

        if let Some(ref high) = range.high
            && let Some(value) = high.value
        {
            if parts.is_empty() {
                parts.push(String::new());
            }
            parts.push(value.to_string());
        }

        if parts.len() == 2 {
            format!("{}-{}", parts[0], parts[1])
        } else if parts.len() == 1 {
            parts[0].clone()
        } else if let Some(text) = range.text.as_ref().filter(|t| !t.is_empty()) {
            // Text-only ranges round-trip: the forward converter reads
            // OBX-7 into range text.
            text.clone()
        } else {
            String::new()
        }
    }

    /// Convert FHIR observation status to HL7 v2 result status
    fn convert_status_to_hl7(status: &str) -> String {
        match status {
            "registered" => "O",  // Order received
            "preliminary" => "P", // Preliminary
            "final" => "F",       // Final
            "amended" => "C",     // Corrected
            "corrected" => "C",   // Corrected
            "cancelled" => "X",   // Cancelled
            // W ("post original as wrong") reads back the same, but it is
            // for a result that was sent for the wrong patient.
            "entered-in-error" => "D", // Deleted (entered in error)
            // HL7 has no code for it; never call such a result final.
            "unknown" => "P",
            _ => "F", // Default to final
        }
        .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_code() -> CodeableConcept {
        CodeableConcept {
            coding: Some(vec![Coding {
                system: Some("http://loinc.org".to_string()),
                version: None,
                code: Some("2339-0".to_string()),
                display: Some("Glucose".to_string()),
            }]),
            text: Some("Glucose".to_string()),
        }
    }

    fn create_test_observation() -> Observation {
        let mut obs = Observation::new("final".to_string(), create_code());

        obs.value_quantity = Some(Quantity {
            comparator: None,
            value: Some(100.0),
            unit: Some("mg/dL".to_string()),
            system: Some("http://unitsofmeasure.org".to_string()),
            code: Some("mg/dL".to_string()),
        });

        obs.reference_range = Some(vec![ObservationReferenceRange {
            low: Some(Quantity {
                comparator: None,
                value: Some(70.0),
                unit: Some("mg/dL".to_string()),
                system: None,
                code: None,
            }),
            high: Some(Quantity {
                comparator: None,
                value: Some(100.0),
                unit: Some("mg/dL".to_string()),
                system: None,
                code: None,
            }),
            type_: None,
            text: None,
        }]);

        obs
    }

    #[test]
    fn test_convert_observation_to_obx() {
        let observation = create_test_observation();
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();

        assert_eq!(obx.id, "OBX");
        assert_eq!(obx.get_field_value(1), Some("1"));
        assert_eq!(obx.get_field_value(2), Some("NM"));
        assert_eq!(obx.get_field_value(11), Some("F"));
    }

    #[test]
    fn test_determine_value_type() {
        let mut obs = Observation::new("final".to_string(), create_code());
        obs.value_quantity = Some(Quantity {
            comparator: None,
            value: Some(100.0),
            unit: None,
            system: None,
            code: None,
        });
        assert_eq!(
            ObservationReverseConverter::determine_value_type(&obs),
            "NM"
        );

        let mut obs2 = Observation::new("final".to_string(), create_code());
        obs2.value_string = Some("Test".to_string());
        assert_eq!(
            ObservationReverseConverter::determine_value_type(&obs2),
            "ST"
        );
    }

    #[test]
    fn test_convert_status() {
        assert_eq!(
            ObservationReverseConverter::convert_status_to_hl7("final"),
            "F"
        );
        assert_eq!(
            ObservationReverseConverter::convert_status_to_hl7("preliminary"),
            "P"
        );
        assert_eq!(
            ObservationReverseConverter::convert_status_to_hl7("corrected"),
            "C"
        );
    }

    #[test]
    fn test_extract_coding_system() {
        assert_eq!(coding_system_name("http://loinc.org"), "LN");
        assert_eq!(coding_system_name("http://snomed.info/sct"), "SCT");
    }

    #[test]
    fn test_format_reference_range() {
        let range = ObservationReferenceRange {
            low: Some(Quantity {
                comparator: None,
                value: Some(70.0),
                unit: None,
                system: None,
                code: None,
            }),
            high: Some(Quantity {
                comparator: None,
                value: Some(100.0),
                unit: None,
                system: None,
                code: None,
            }),
            type_: None,
            text: None,
        };
        assert_eq!(
            ObservationReverseConverter::format_reference_range(&range),
            "70-100"
        );
    }

    fn round_trip(obx: &Segment) -> Observation {
        use crate::converters::observation::ObservationConverter;
        use vyna_hl7_core::delimiters::Delimiters;
        use vyna_hl7_parser::parse_message;

        let hl7 = format!(
            "MSH|^~\\&|A|B|C|D|20240315||ORU^R01|1|P|2.5\r\
             PID|1||1||A^B||19800101|M\r{}",
            obx.encode(&Delimiters::default())
        );
        let message = parse_message(&hl7).unwrap();
        let observations = ObservationConverter::convert_all(&message).unwrap();
        assert_eq!(observations.len(), 1);
        observations.into_iter().next().unwrap()
    }

    #[test]
    fn test_entered_in_error_round_trips() {
        let mut observation = Observation::new("entered-in-error".to_string(), create_code());
        observation.value_string = Some("x".to_string());
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        // D re-forwards to entered-in-error; W would become final.
        assert_eq!(obx.get_field_value(11), Some("D"));
        assert_eq!(round_trip(&obx).status, "entered-in-error");
    }

    #[test]
    fn test_value_datetime_with_time_round_trips() {
        let mut observation = Observation::new("final".to_string(), create_code());
        observation.value_date_time = Some("2024-03-15T10:00:00".to_string());
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        assert_eq!(obx.get_field_value(2), Some("DTM"));
        let back = round_trip(&obx);
        assert_eq!(back.value_date_time.as_deref(), Some("2024-03-15T10:00:00"));
    }

    #[test]
    fn test_value_time_writes_tm_type_and_value() {
        let mut observation = Observation::new("final".to_string(), create_code());
        observation.value_time = Some("10:00:00".to_string());
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        assert_eq!(obx.get_field_value(2), Some("TM"));
        // FHIR colons are stripped: HL7 TM is HHMMSS.
        assert_eq!(obx.get_field_value(5), Some("100000"));
        let back = round_trip(&obx);
        // Full circle: forward formats the TM stem back to FHIR time.
        assert_eq!(back.value_time.as_deref(), Some("10:00:00"));
    }

    #[test]
    fn test_datetimes_map_trailing_z_to_offset() {
        let mut observation = Observation::new("final".to_string(), create_code());
        observation.effective_date_time = Some("2024-03-15T10:00:00Z".to_string());
        observation.value_date_time = Some("2024-03-15T10:00:00Z".to_string());
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        assert_eq!(obx.get_field_value(14), Some("20240315100000+0000"));
        assert_eq!(obx.get_field_value(5), Some("20240315100000+0000"));
        // A negative offset keeps its sign: the '-' is a zone sign,
        // not a date separator.
        let mut observation = Observation::new("final".to_string(), create_code());
        observation.effective_date_time = Some("2024-03-15T10:00:00-05:00".to_string());
        observation.value_date_time = Some("2024-03-15T10:00:00-05:00".to_string());
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        assert_eq!(obx.get_field_value(14), Some("20240315100000-0500"));
        assert_eq!(obx.get_field_value(5), Some("20240315100000-0500"));
    }

    #[test]
    fn test_value_boolean_documents_no_round_trip() {
        // valueBoolean degrades by design for now: ST + Y/N
        // re-forwards to valueString because the forward converter
        // has no boolean arm. Pinned until the forward arm lands.
        let mut observation = Observation::new("final".to_string(), create_code());
        observation.value_boolean = Some(true);
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        assert_eq!(obx.get_field_value(2), Some("ST"));
        assert_eq!(obx.get_field_value(5), Some("Y"));
        let back = round_trip(&obx);
        assert_eq!(back.value_boolean, None);
        assert_eq!(back.value_string.as_deref(), Some("Y"));
    }

    #[test]
    fn code_systems_come_back_as_they_were() {
        for system in [
            "http://hl7.org/fhir/sid/icd-10-cm",
            "http://www.cms.gov/Medicare/Coding/ICD10",
            "http://www.ama-assn.org/go/cpt",
            "http://hl7.org/fhir/sid/icd-10",
            "http://hl7.org/fhir/sid/icd-9-cm",
            "http://unitsofmeasure.org",
            "http://loinc.org",
        ] {
            let name = coding_system_name(system);
            assert_eq!(
                crate::converters::coding_systems::convert_coding_system(&name).as_deref(),
                Some(system)
            );
        }
    }

    #[test]
    fn the_text_of_a_concept_stands_in_for_a_display() {
        let mut code = create_code();
        code.coding.as_mut().unwrap()[0].display = None;
        let obx =
            ObservationReverseConverter::convert(&Observation::new("final".to_string(), code), 1)
                .unwrap();
        let code = obx.get_field(3).unwrap().repetitions[0].clone();
        assert_eq!(code.components[1].value(), Some("Glucose"));

        // An empty list of codings is no coding.
        let mut code = create_code();
        code.coding = Some(Vec::new());
        let obx =
            ObservationReverseConverter::convert(&Observation::new("final".to_string(), code), 1)
                .unwrap();
        let code = obx.get_field(3).unwrap().repetitions[0].clone();
        assert_eq!(code.components[1].value(), Some("Glucose"));
    }

    #[test]
    fn test_icd10_code_round_trips_stably() {
        let mut observation = Observation::new(
            "final".to_string(),
            CodeableConcept {
                coding: Some(vec![Coding {
                    system: Some("http://hl7.org/fhir/sid/icd-10".to_string()),
                    version: None,
                    code: Some("E11".to_string()),
                    display: Some("Type 2 diabetes".to_string()),
                }]),
                text: None,
            },
        );
        observation.value_string = Some("x".to_string());
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        let system = obx
            .get_field(3)
            .and_then(|f| f.repetitions.first())
            .and_then(|r| r.components.get(2))
            .and_then(|c| c.value());
        assert_eq!(system, Some("I10"));
        let back = round_trip(&obx);
        let coding = back.code.coding.as_ref().unwrap();
        assert_eq!(
            coding[0].system.as_deref(),
            Some("http://hl7.org/fhir/sid/icd-10")
        );
    }

    #[test]
    fn test_text_only_value_concept_round_trips_as_text() {
        // A text-only CE ('^Positive') forwards to {coding: None,
        // text: Positive}; the reverse must keep component 1 empty
        // so re-forwarding does not turn the text into a code.
        let mut observation = Observation::new("final".to_string(), create_code());
        observation.value_codeable_concept = Some(CodeableConcept {
            coding: None,
            text: Some("Positive".to_string()),
        });
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        let components = &obx
            .get_field(5)
            .unwrap()
            .repetitions
            .first()
            .unwrap()
            .components;
        assert!(components[0].is_empty());
        assert_eq!(components[1].value(), Some("Positive"));
        let back = round_trip(&obx);
        let concept = back.value_codeable_concept.as_ref().unwrap();
        assert_eq!(concept.coding, None);
        assert_eq!(concept.text.as_deref(), Some("Positive"));
    }

    #[test]
    fn test_unknown_coding_system_round_trips_stably() {
        // Releases before 0.13 made 'urn:oid:LOCAL' of 'C1^Disp^LOCAL'.
        // The name comes back, and does not become an address again.
        let mut observation = Observation::new("final".to_string(), create_code());
        observation.value_codeable_concept = Some(CodeableConcept {
            coding: Some(vec![Coding {
                system: Some("urn:oid:LOCAL".to_string()),
                version: None,
                code: Some("C1".to_string()),
                display: Some("Disp".to_string()),
            }]),
            text: None,
        });
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        let system = obx
            .get_field(5)
            .and_then(|f| f.repetitions.first())
            .and_then(|r| r.components.get(2))
            .and_then(|c| c.value());
        assert_eq!(system, Some("LOCAL"));
        let back = round_trip(&obx);
        let coding = back
            .value_codeable_concept
            .as_ref()
            .unwrap()
            .coding
            .as_ref()
            .unwrap();
        assert_eq!(coding[0].system, None);
    }

    #[test]
    fn test_cvx_ndc_mvx_systems_round_trip() {
        use crate::converters::observation::ObservationConverter;
        use vyna_hl7_parser::parse_message;

        for (uri, table) in [
            ("http://hl7.org/fhir/sid/cvx", "CVX"),
            ("http://hl7.org/fhir/sid/ndc", "NDC"),
            ("http://hl7.org/fhir/sid/mvx", "MVX"),
        ] {
            assert_eq!(coding_system_name(uri), table, "{uri}");
            // Forward -> reverse -> forward preserves the URI.
            let hl7 = format!(
                "MSH|^~\\&|A|B|C|D|20240315||ORU^R01|1|P|2.5\r\
                 PID|1||1||A^B||19800101|M\r\
                 OBX|1|ST|C1^Disp^{table}||x||||||F"
            );
            let message = parse_message(&hl7).unwrap();
            let forward = ObservationConverter::convert_all(&message).unwrap();
            assert_eq!(forward.len(), 1);
            let system = forward[0].code.coding.as_ref().unwrap()[0]
                .system
                .as_deref();
            assert_eq!(system, Some(uri), "forward {table}");
            let obx = ObservationReverseConverter::convert(&forward[0], 1).unwrap();
            let back_system = obx
                .get_field(3)
                .and_then(|f| f.repetitions.first())
                .and_then(|r| r.components.get(2))
                .and_then(|c| c.value());
            assert_eq!(back_system, Some(table), "reverse {uri}");
            let back = round_trip(&obx);
            let coding = back.code.coding.as_ref().unwrap();
            assert_eq!(coding[0].system.as_deref(), Some(uri), "re-forward");
        }
    }

    #[test]
    fn test_value_integer_writes_nm_type_and_value() {
        let mut observation = Observation::new("final".to_string(), create_code());
        observation.value_integer = Some(5);
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        assert_eq!(obx.get_field_value(2), Some("NM"));
        assert_eq!(obx.get_field_value(5), Some("5"));
        // Re-forward lands in valueQuantity: the forward converter
        // has no integer arm, but the numeric value is preserved.
        let back = round_trip(&obx);
        assert_eq!(
            back.value_quantity.as_ref().and_then(|q| q.value),
            Some(5.0)
        );
    }

    #[test]
    fn test_text_only_reference_range_round_trips() {
        let mut observation = Observation::new("final".to_string(), create_code());
        observation.value_string = Some("x".to_string());
        observation.reference_range = Some(vec![ObservationReferenceRange {
            low: None,
            high: None,
            type_: None,
            text: Some("normal range".to_string()),
        }]);
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        assert_eq!(obx.get_field_value(7), Some("normal range"));
        let back = round_trip(&obx);
        let ranges = back.reference_range.as_ref().unwrap();
        assert_eq!(ranges[0].text.as_deref(), Some("normal range"));
    }

    #[test]
    fn test_interpretation_display_round_trips() {
        use vyna_hl7_core::delimiters::Delimiters;

        let mut observation = Observation::new("final".to_string(), create_code());
        observation.value_string = Some("x".to_string());
        observation.interpretation = Some(vec![CodeableConcept {
            coding: Some(vec![Coding {
                system: Some(
                    "http://terminology.hl7.org/CodeSystem/v3-ObservationInterpretation"
                        .to_string(),
                ),
                version: None,
                code: Some("H".to_string()),
                display: Some("High".to_string()),
            }]),
            text: Some("High".to_string()),
        }]);
        let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
        // The display rides OBX-8-2, where the forward converter
        // reads it; without it the text falls back to the code.
        assert_eq!(
            obx.get_field(8).unwrap().encode(&Delimiters::default()),
            "H^High"
        );
        let back = round_trip(&obx);
        let interp = &back.interpretation.as_ref().unwrap()[0];
        let coding = interp.coding.as_ref().unwrap();
        assert_eq!(coding[0].code.as_deref(), Some("H"));
        assert_eq!(coding[0].display.as_deref(), Some("High"));
        assert_eq!(interp.text.as_deref(), Some("High"));
    }

    #[test]
    fn structured_numerics_round_trip() {
        use crate::converters::observation::ObservationConverter;

        for value in [">^100", "<=^0.5", "^1^-^5", "^1^:^128"] {
            let text = format!(
                "MSH|^~\\&|A|B|C|D|20240315||ORU^R01|1|P|2.5\rOBX|1|SN|G^Glu||{value}|mg/dL|||||F"
            );
            let message = vyna_hl7_parser::parse_message(&text).unwrap();
            let observation = ObservationConverter::convert_single(&message, 0).unwrap();
            let obx = ObservationReverseConverter::convert(&observation, 1).unwrap();
            assert_eq!(obx.get_field_value(2), Some("SN"), "{value}");
            assert_eq!(obx.get_field_value(6), Some("mg/dL"), "{value}");
            let encoded = obx.encode(&message.delimiters);
            assert!(encoded.contains(&format!("|{value}|")), "{encoded}");
        }
    }

    #[test]
    fn an_unknown_status_does_not_become_final() {
        assert_eq!(
            ObservationReverseConverter::convert_status_to_hl7("unknown"),
            "P"
        );
    }
}
