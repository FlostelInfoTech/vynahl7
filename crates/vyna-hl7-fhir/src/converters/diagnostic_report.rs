//! DiagnosticReport converter - OBR segment to FHIR DiagnosticReport resource

use super::coding_systems::convert_coding_system;
use super::patient::{
    hl7_fraction_suffix, split_hl7_offset, valid_hl7_date, valid_hl7_hour_min, valid_hl7_time,
    valid_hl7_year_month,
};
use crate::error::{ConversionError, ConversionResult};
use crate::resources::common::*;
use crate::resources::diagnostic_report::*;
use vyna_hl7_core::Message;
use vyna_hl7_terser::Terser;

/// Converter for transforming OBR segments to FHIR DiagnosticReport resources
pub struct DiagnosticReportConverter;

impl DiagnosticReportConverter {
    /// Convert an HL7 v2 message containing OBR segments to FHIR DiagnosticReport resources
    pub fn convert_all(message: &Message) -> ConversionResult<Vec<DiagnosticReport>> {
        let obr_segments: Vec<_> = message
            .segments
            .iter()
            .enumerate()
            .filter(|(_, s)| s.id == "OBR")
            .collect();

        if obr_segments.is_empty() {
            return Err(ConversionError::MissingSegment("OBR".to_string()));
        }

        let mut reports = Vec::new();
        for (obr_count, _) in obr_segments.iter().enumerate() {
            let report = Self::convert_single(message, obr_count)?;
            reports.push(report);
        }

        Ok(reports)
    }

    /// Convert a single OBR segment to a FHIR DiagnosticReport resource
    pub fn convert_single(
        message: &Message,
        obr_index: usize,
    ) -> ConversionResult<DiagnosticReport> {
        let terser = Terser::new(message);

        // OBR-4: Universal Service Identifier -> DiagnosticReport.code
        let code_path = if obr_index == 0 {
            "OBR-4".to_string()
        } else {
            format!("OBR({})-4", obr_index + 1)
        };

        // Empty is missing: the report code is required, so a
        // present-but-empty OBR-4 errors instead of yielding an
        // empty coding.
        let code = if let Ok(Some(code_id)) = terser.get(&code_path)
            && !code_id.is_empty()
        {
            let mut coding = Coding {
                system: None,
                version: None,
                code: Some(code_id.to_string()),
                display: None,
            };

            // OBR-4-2: Text (component 2, 1-based indexing)
            if let Ok(Some(text)) = terser.get(&format!("{}-2", code_path))
                && !text.is_empty()
            {
                coding.display = Some(text.to_string());
            }

            // OBR-4-3: Coding System (component 3, 1-based indexing)
            if let Ok(Some(system)) = terser.get(&format!("{}-3", code_path))
                && !system.is_empty()
            {
                coding.system = Some(convert_coding_system(system));
            }

            CodeableConcept {
                coding: Some(vec![coding]),
                text: None,
            }
        } else if let Ok(Some(text)) = terser.get(&format!("{}-2", code_path))
            && !text.is_empty()
        {
            CodeableConcept {
                coding: None,
                text: Some(text.to_string()),
            }
        } else {
            return Err(ConversionError::MissingField(
                "OBR-4".to_string(),
                "OBR".to_string(),
            ));
        };

        // OBR-25: Result Status -> DiagnosticReport.status
        let status_path = if obr_index == 0 {
            "OBR-25".to_string()
        } else {
            format!("OBR({})-25", obr_index + 1)
        };
        let status = if let Ok(Some(status_code)) = terser.get(&status_path) {
            Self::convert_status(status_code)
        } else {
            "final".to_string()
        };

        let mut report = DiagnosticReport::new(status, code);

        // OBR-2: Placer Order Number + OBR-3: Filler Order Number ->
        // DiagnosticReport.identifier, tagged PLAC/FILL from HL7 table
        // 0203 like the ServiceRequest ORC-2/ORC-3 pair.
        let placer_path = if obr_index == 0 {
            "OBR-2".to_string()
        } else {
            format!("OBR({})-2", obr_index + 1)
        };
        let filler_path = if obr_index == 0 {
            "OBR-3".to_string()
        } else {
            format!("OBR({})-3", obr_index + 1)
        };
        let mut identifiers = Vec::new();
        if let Ok(Some(placer)) = terser.get(&placer_path)
            && !placer.is_empty()
        {
            identifiers.push(Identifier {
                use_: Some("official".to_string()),
                type_: Some(Self::order_number_type("PLAC")),
                system: None,
                value: Some(placer.to_string()),
                assigner: None,
            });
            report.id = Some(placer.to_string());
        }
        if let Ok(Some(filler)) = terser.get(&filler_path)
            && !filler.is_empty()
        {
            identifiers.push(Identifier {
                use_: None,
                type_: Some(Self::order_number_type("FILL")),
                system: None,
                value: Some(filler.to_string()),
                assigner: None,
            });
        }
        if !identifiers.is_empty() {
            report.identifier = Some(identifiers);
        }

        // OBR-7: Observation Date/Time -> DiagnosticReport.effectiveDateTime
        let obs_dt_path = if obr_index == 0 {
            "OBR-7".to_string()
        } else {
            format!("OBR({})-7", obr_index + 1)
        };
        if let Ok(Some(obs_dt)) = terser.get(&obs_dt_path)
            && !obs_dt.is_empty()
        {
            report.effective_date_time = Some(Self::convert_datetime(obs_dt)?);
        }

        // OBR-22: Results Report Date/Time -> DiagnosticReport.issued
        let issued_path = if obr_index == 0 {
            "OBR-22".to_string()
        } else {
            format!("OBR({})-22", obr_index + 1)
        };
        if let Ok(Some(issued)) = terser.get(&issued_path)
            && !issued.is_empty()
        {
            report.issued = Some(Self::convert_datetime(issued)?);
        }

        // Link to patient from PID segment
        if let Ok(Some(patient_id)) = terser.get("PID-3")
            && !patient_id.is_empty()
        {
            report.subject = Some(Reference {
                reference: Some(format!("Patient/{}", patient_id)),
                type_: Some("Patient".to_string()),
                identifier: None,
                display: None,
            });
        }

        // Link this report's own observations: the OBX segments
        // following its OBR in message order, up to the next OBR. IDs use
        // the shared `observation_id` scheme so the references resolve
        // even when OBX-1 restarts per OBR group.
        let obr_positions: Vec<usize> = message
            .segments
            .iter()
            .enumerate()
            .filter(|(_, s)| s.id == "OBR")
            .map(|(i, _)| i)
            .collect();
        if let Some(&obr_pos) = obr_positions.get(obr_index) {
            let end = message.segments[obr_pos + 1..]
                .iter()
                .position(|s| s.id == "OBR")
                .map(|p| obr_pos + 1 + p)
                .unwrap_or(message.segments.len());
            let mut result_refs = Vec::new();
            // Global OBX ordinal at the slice start: every OBX at or
            // before this OBR precedes it.
            let mut ordinal = message.segments[..=obr_pos]
                .iter()
                .filter(|s| s.id == "OBX")
                .count();
            for segment in &message.segments[obr_pos + 1..end] {
                if segment.id != "OBX" {
                    continue;
                }
                if let Some(id) = super::observation_id(message, ordinal) {
                    result_refs.push(Reference {
                        reference: Some(format!("Observation/{id}")),
                        type_: Some("Observation".to_string()),
                        identifier: None,
                        display: None,
                    });
                }
                ordinal += 1;
            }
            if !result_refs.is_empty() {
                report.result = Some(result_refs);
            }
        }

        Ok(report)
    }

    fn convert_status(code: &str) -> String {
        // IG ConceptMap table-hl70123-to-diagnostic-report-status:
        // R -> partial, I/S -> registered. The IG does not map A
        // (some, but not all, results available) or M/N/Y/Z.
        match code {
            "O" => "registered".to_string(),
            "P" => "preliminary".to_string(),
            "R" => "partial".to_string(),
            "I" | "S" => "registered".to_string(),
            "F" => "final".to_string(),
            "C" => "corrected".to_string(),
            "X" => "cancelled".to_string(),
            "A" => "partial".to_string(),
            "" => "final".to_string(),
            // Never report a result as final that the sender did not.
            _ => "unknown".to_string(),
        }
    }

    /// HL7 table 0203 identifier type (`PLAC`/`FILL`) for order numbers.
    fn order_number_type(code: &str) -> CodeableConcept {
        CodeableConcept {
            coding: Some(vec![Coding {
                system: Some("http://terminology.hl7.org/CodeSystem/v2-0203".to_string()),
                version: None,
                code: Some(code.to_string()),
                display: None,
            }]),
            text: None,
        }
    }

    /// `YYYYMMDDHHMM` keeps its minutes and a trailing HL7 zone is
    /// preserved as `±HH:MM`. Validated fractional seconds are kept
    /// as `.digits`. Shorter `YYYYMM`/`YYYY` stems delegate to
    /// [`Self::convert_date`].
    fn convert_datetime(datetime: &str) -> ConversionResult<String> {
        let (stem, offset) = split_hl7_offset(datetime);
        let zone = offset.as_deref().unwrap_or("");
        // Byte-slice checks on `[u8]` never split a char boundary, and an
        // all-ASCII-digit prefix makes the `&str` slices below safe.
        let bytes = stem.as_bytes();
        if bytes.len() >= 14 && bytes[..14].iter().all(|b| b.is_ascii_digit()) {
            if valid_hl7_date(&stem[0..8]) && valid_hl7_time(&stem[8..14]) {
                Ok(format!(
                    "{}-{}-{}T{}:{}:{}{}{}",
                    &stem[0..4],
                    &stem[4..6],
                    &stem[6..8],
                    &stem[8..10],
                    &stem[10..12],
                    &stem[12..14],
                    hl7_fraction_suffix(stem, 14),
                    zone
                ))
            } else {
                Err(Self::invalid_datetime(datetime))
            }
        } else if bytes.len() >= 12 && bytes[..12].iter().all(|b| b.is_ascii_digit()) {
            if valid_hl7_date(&stem[0..8]) && valid_hl7_hour_min(&stem[8..12]) {
                Ok(format!(
                    "{}-{}-{}T{}:{}{}",
                    &stem[0..4],
                    &stem[4..6],
                    &stem[6..8],
                    &stem[8..10],
                    &stem[10..12],
                    zone
                ))
            } else {
                Err(Self::invalid_datetime(datetime))
            }
        } else if bytes.len() >= 8 && bytes[..8].iter().all(|b| b.is_ascii_digit()) {
            // Date only; still requires a real calendar date.
            if valid_hl7_date(&stem[0..8]) {
                Ok(format!("{}-{}-{}", &stem[0..4], &stem[4..6], &stem[6..8]))
            } else {
                Err(Self::invalid_datetime(datetime))
            }
        } else if bytes.len() >= 4 {
            // Month or year precision, like the patient converter.
            Self::convert_date(stem)
        } else {
            Err(Self::invalid_datetime(datetime))
        }
    }

    /// Convert HL7 date (YYYYMMDD) to FHIR date format
    ///
    /// `YYYYMM` month precision is preserved as `YYYY-MM`.
    fn convert_date(date: &str) -> ConversionResult<String> {
        let (stem, _) = split_hl7_offset(date);
        let bytes = stem.as_bytes();
        if bytes.len() >= 8 && bytes[..8].iter().all(|b| b.is_ascii_digit()) {
            if valid_hl7_date(&stem[0..8]) {
                Ok(format!("{}-{}-{}", &stem[0..4], &stem[4..6], &stem[6..8]))
            } else {
                Err(Self::invalid_date())
            }
        } else if bytes.len() >= 6 && bytes[..6].iter().all(|b| b.is_ascii_digit()) {
            if valid_hl7_year_month(&stem[0..6]) {
                Ok(format!("{}-{}", &stem[0..4], &stem[4..6]))
            } else {
                Err(Self::invalid_date())
            }
        } else if bytes.len() >= 4 && bytes[..4].iter().all(|b| b.is_ascii_digit()) {
            Ok(stem[0..4].to_string())
        } else {
            Err(Self::invalid_date())
        }
    }

    /// Redacted bad-date error: field location + reason only, never the value.
    fn invalid_date() -> ConversionError {
        ConversionError::InvalidFormat(
            "datetime".to_string(),
            "OBR".to_string(),
            // Redacted: never embed the source value (may be PHI).
            "expected YYYYMMDD calendar date, YYYYMM month, or YYYY year".to_string(),
        )
    }

    /// Redacted bad-datetime error: field location + reason only, never the value.
    fn invalid_datetime(_datetime: &str) -> ConversionError {
        ConversionError::InvalidFormat(
            "datetime".to_string(),
            "OBR".to_string(),
            "expected YYYYMMDDHHMMSS calendar datetime or YYYYMMDD date".to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vyna_hl7_parser::parse_message;

    #[test]
    fn test_convert_diagnostic_report() {
        let hl7 = "MSH|^~\\&|LAB|Hospital|EMR|Hospital|20240315||ORU^R01|MSG123|P|2.5\r\
                   PID|1||12345|||DOE^JOHN||19800101|M\r\
                   OBR|1|LAB123|LAB123-01|24331-1^Lipid Panel^LN|||20240315080000|||||||||||||||20240315100000||||F\r\
                   OBX|1|NM|2093-3^Cholesterol^LN||195|mg/dL||||F";

        let message = parse_message(hl7).unwrap();
        let reports = DiagnosticReportConverter::convert_all(&message).unwrap();

        assert_eq!(reports.len(), 1);
        let report = &reports[0];

        assert_eq!(report.resource_type, "DiagnosticReport");
        assert_eq!(report.status, "final");
        assert_eq!(
            report.code.coding.as_ref().unwrap()[0].code,
            Some("24331-1".to_string())
        );
    }

    #[test]
    fn test_result_refs_match_observation_ids() {
        let hl7 = "MSH|^~\\&|LAB|Hospital|EMR|Hospital|20240315||ORU^R01|MSG123|P|2.5\r\
                   PID|1||12345|||DOE^JOHN||19800101|M\r\
                   OBR|1|LAB123|LAB123-01|24331-1^Lipid Panel^LN\r\
                   OBX|1|NM|2093-3^Cholesterol^LN||195|mg/dL||||F\r\
                   OBX|2|NM|2085-9^HDL^LN||55|mg/dL||||F";

        let message = parse_message(hl7).unwrap();
        let observations =
            crate::converters::observation::ObservationConverter::convert_all(&message).unwrap();
        let reports = DiagnosticReportConverter::convert_all(&message).unwrap();

        let refs: Vec<_> = reports[0]
            .result
            .as_ref()
            .unwrap()
            .iter()
            .map(|r| r.reference.clone().unwrap())
            .collect();
        let expected: Vec<_> = observations
            .iter()
            .map(|o| format!("Observation/{}", o.id.clone().unwrap()))
            .collect();
        assert_eq!(refs, expected);
        assert_eq!(refs, vec!["Observation/obs-1", "Observation/obs-2"]);
    }

    #[test]
    fn test_non_ascii_datetime_returns_error_without_panic() {
        assert!(DiagnosticReportConverter::convert_datetime("123\u{e9}56789012").is_err());
        assert_eq!(
            DiagnosticReportConverter::convert_datetime("20240315100000").unwrap(),
            "2024-03-15T10:00:00"
        );
    }

    #[test]
    fn test_impossible_calendar_datetime_rejected() {
        assert!(DiagnosticReportConverter::convert_datetime("20240230100000").is_err());

        // OBR-7 is a primary timestamp: an impossible date must fail.
        let hl7 = "MSH|^~\\&|LAB|Hospital|EMR|Hospital|20240315||ORU^R01|MSG123|P|2.5\r\
                   PID|1||12345|||DOE^JOHN||19800101|M\r\
                   OBR|1|LAB123|LAB123-01|24331-1^Lipid Panel^LN|||20240230100000";

        let message = parse_message(hl7).unwrap();
        assert!(DiagnosticReportConverter::convert_all(&message).is_err());
    }

    #[test]
    fn test_each_report_links_only_its_own_obx() {
        let hl7 = "MSH|^~\\&|LAB|Hospital|EMR|Hospital|20240315||ORU^R01|MSG123|P|2.5\r\
                   PID|1||12345|||DOE^JOHN||19800101|M\r\
                   OBR|1|||24331-1^Lipid Panel^LN\r\
                   OBX|1|NM|2093-3^Cholesterol^LN||195|mg/dL||||F\r\
                   OBR|2|||24342-8^Metabolic Panel^LN\r\
                   OBX|2|NM|2085-9^HDL^LN||55|mg/dL||||F";

        let message = parse_message(hl7).unwrap();
        let reports = DiagnosticReportConverter::convert_all(&message).unwrap();
        assert_eq!(reports.len(), 2);
        let refs = |report: &DiagnosticReport| {
            report
                .result
                .as_ref()
                .unwrap()
                .iter()
                .map(|r| r.reference.clone().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(refs(&reports[0]), vec!["Observation/obs-1"]);
        assert_eq!(refs(&reports[1]), vec!["Observation/obs-2"]);
    }

    #[test]
    fn test_datetime_preserves_minutes_and_zone() {
        assert_eq!(
            DiagnosticReportConverter::convert_datetime("202403151000").unwrap(),
            "2024-03-15T10:00"
        );
        assert_eq!(
            DiagnosticReportConverter::convert_datetime("20240315100000+0500").unwrap(),
            "2024-03-15T10:00:00+05:00"
        );
    }

    #[test]
    fn test_empty_obr4_is_missing_field() {
        // OBR-4 present-but-empty (OBR-5 forces presence) errors
        // instead of yielding a coding with an empty code.
        let hl7 = "MSH|^~\\&|LAB|Hospital|EMR|Hospital|20240315||ORU^R01|MSG123|P|2.5\r\
                   PID|1||12345|||DOE^JOHN||19800101|M\r\
                   OBR|1|LAB123|LAB123-01||R";
        let message = parse_message(hl7).unwrap();
        let err = DiagnosticReportConverter::convert_all(&message).unwrap_err();
        assert!(matches!(
            err,
            crate::error::ConversionError::MissingField(_, _)
        ));
    }

    #[test]
    fn test_convert_report_second_repetition_reads_second_segment() {
        let hl7 = "MSH|^~\\&|System|Hospital|EMR|Hospital|20240315||ORU^R01|MSG123|P|2.5\r\
                   PID|1||12345|||DOE^JOHN||19800101|M\r\
                   OBR|1|||24331-1^Lipid Panel^LN\r\
                   OBR|2|||24342-8^Metabolic Panel^LN";

        let message = parse_message(hl7).unwrap();
        let reports = DiagnosticReportConverter::convert_all(&message).unwrap();

        assert_eq!(reports.len(), 2);
        assert_eq!(
            reports[0].code.coding.as_ref().unwrap()[0].code,
            Some("24331-1".to_string())
        );
        assert_eq!(
            reports[1].code.coding.as_ref().unwrap()[0].code,
            Some("24342-8".to_string())
        );
    }

    #[test]
    fn test_coding_system_uses_shared_table() {
        // OBR-4-3 resolves via the shared table: CPT/ICD9/ICD10
        // must not fall back to `urn:oid:`.
        let cases = [
            ("99213^Visit^CPT", "http://www.ama-assn.org/go/cpt"),
            ("I10^HTN^ICD10", "http://hl7.org/fhir/sid/icd-10"),
            ("410^MI^ICD9", "http://hl7.org/fhir/sid/icd-9-cm"),
        ];
        for (obr4, expected) in cases {
            let hl7 = format!(
                "MSH|^~\\&|LAB|Hospital|EMR|Hospital|20240315||ORU^R01|M|P|2.5\r\
                 PID|1||12345|||DOE^JOHN||19800101|M\r\
                 OBR|1|LAB123|LAB123-01|{obr4}"
            );
            let message = parse_message(&hl7).unwrap();
            let reports = DiagnosticReportConverter::convert_all(&message).unwrap();
            let coding = &reports[0].code.coding.as_ref().unwrap()[0];
            assert_eq!(coding.system.as_deref(), Some(expected), "OBR-4 {obr4}");
        }
    }

    #[test]
    fn test_datetime_preserves_fractional_seconds() {
        assert_eq!(
            DiagnosticReportConverter::convert_datetime("20240315100000.123").unwrap(),
            "2024-03-15T10:00:00.123"
        );
    }

    #[test]
    fn test_convert_datetime_accepts_month_and_year_precision() {
        assert_eq!(
            DiagnosticReportConverter::convert_datetime("202403").unwrap(),
            "2024-03"
        );
        assert_eq!(
            DiagnosticReportConverter::convert_datetime("2024").unwrap(),
            "2024"
        );
    }

    #[test]
    fn test_text_only_obr4_preserved_as_text() {
        // Empty code with valued text keeps the report, like the
        // service-request converter (fully-empty still errors).
        let hl7 = "MSH|^~\\&|LAB|Hospital|EMR|Hospital|20240315||ORU^R01|M|P|2.5\r\
                   PID|1||12345|||DOE^JOHN||19800101|M\r\
                   OBR|1|L|L|^Lipid panel free text";
        let message = parse_message(hl7).unwrap();
        let reports = DiagnosticReportConverter::convert_all(&message).unwrap();
        let code = &reports[0].code;
        assert_eq!(code.coding, None);
        assert_eq!(code.text.as_deref(), Some("Lipid panel free text"));
    }

    #[test]
    fn test_restarted_obx1_links_each_report_to_its_own() {
        // OBX-1 restarts per OBR group: ids stay unique and each
        // report references its own observation.
        use crate::converters::observation::ObservationConverter;
        let hl7 = "MSH|^~\\&|LAB|Hospital|EMR|Hospital|20240315||ORU^R01|M|P|2.5\r\
                   PID|1||12345|||DOE^JOHN||19800101|M\r\
                   OBR|1|||24331-1^Lipid Panel^LN\r\
                   OBX|1|NM|2093-3^Cholesterol^LN||195|mg/dL||||F\r\
                   OBR|2|||24342-8^Metabolic Panel^LN\r\
                   OBX|1|NM|2085-9^HDL^LN||55|mg/dL||||F";
        let message = parse_message(hl7).unwrap();
        let observations = ObservationConverter::convert_all(&message).unwrap();
        let ids: Vec<_> = observations
            .iter()
            .map(|o| format!("Observation/{}", o.id.clone().unwrap()))
            .collect();
        assert_eq!(ids, vec!["Observation/obs-1-1", "Observation/obs-1-2"]);
        let reports = DiagnosticReportConverter::convert_all(&message).unwrap();
        let refs = |report: &DiagnosticReport| {
            report
                .result
                .as_ref()
                .unwrap()
                .iter()
                .map(|r| r.reference.clone().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(refs(&reports[0]), vec!["Observation/obs-1-1"]);
        assert_eq!(refs(&reports[1]), vec!["Observation/obs-1-2"]);
    }

    #[test]
    fn test_obr2_obr3_become_typed_placer_filler_identifiers() {
        // OBR-3 (filler order number) is kept beside OBR-2, tagged
        // FILL/PLAC from HL7 table 0203; the report id stays placer.
        let hl7 = "MSH|^~\\&|LAB|Hospital|EMR|Hospital|20240315||ORU^R01|M|P|2.5\r\
                   PID|1||12345|||DOE^JOHN||19800101|M\r\
                   OBR|1|PLACER1|FILLER1|24331-1^Lipid Panel^LN";
        let message = parse_message(hl7).unwrap();
        let reports = DiagnosticReportConverter::convert_all(&message).unwrap();
        let identifiers = reports[0].identifier.as_ref().unwrap();
        assert_eq!(identifiers.len(), 2);
        assert_eq!(identifiers[0].value.as_deref(), Some("PLACER1"));
        assert_eq!(identifiers[1].value.as_deref(), Some("FILLER1"));
        for (identifier, expected) in [(&identifiers[0], "PLAC"), (&identifiers[1], "FILL")] {
            let coding = &identifier.type_.as_ref().unwrap().coding.as_ref().unwrap()[0];
            assert_eq!(
                coding.system.as_deref(),
                Some("http://terminology.hl7.org/CodeSystem/v2-0203")
            );
            assert_eq!(coding.code.as_deref(), Some(expected));
        }
        assert_eq!(reports[0].id.as_deref(), Some("PLACER1"));
    }

    #[test]
    fn test_coding_system_short_forms_use_shared_table() {
        // OBR-4-3 short forms resolve, not `urn:oid:` fallbacks.
        for (obr4, expected) in [
            ("I10^HTN^I10", "http://hl7.org/fhir/sid/icd-10"),
            ("99213^Visit^C4", "http://www.ama-assn.org/go/cpt"),
        ] {
            let hl7 = format!(
                "MSH|^~\\&|LAB|Hospital|EMR|Hospital|20240315||ORU^R01|M|P|2.5\r\
                 PID|1||12345|||DOE^JOHN||19800101|M\r\
                 OBR|1|LAB123|LAB123-01|{obr4}"
            );
            let message = parse_message(&hl7).unwrap();
            let reports = DiagnosticReportConverter::convert_all(&message).unwrap();
            let coding = &reports[0].code.coding.as_ref().unwrap()[0];
            assert_eq!(coding.system.as_deref(), Some(expected), "OBR-4 {obr4}");
        }
    }

    #[test]
    fn test_obr25_maps_ris_per_ig_concept_map() {
        // IG ConceptMap table-hl70123-to-diagnostic-report-status:
        // R -> partial, I/S -> registered; A/M/N/Y/Z and
        // garbage stay final (the IG-unmapped default).
        let message_for = |status: &str| {
            let mut obr = vec![String::new(); 25];
            obr[0] = "1".to_string();
            obr[3] = "24331-1^Lipid Panel^LN".to_string();
            obr[24] = status.to_string();
            parse_message(&format!(
                "MSH|^~\\&|LAB|Hospital|EMR|Hospital|20240315||ORU^R01|M|P|2.5\r\
                 PID|1||12345|||DOE^JOHN||19800101|M\rOBR|{}",
                obr.join("|")
            ))
            .unwrap()
        };
        for (status, expected) in [
            ("R", "partial"),
            ("I", "registered"),
            ("S", "registered"),
            ("O", "registered"),
            ("P", "preliminary"),
            ("F", "final"),
            ("C", "corrected"),
            ("X", "cancelled"),
            // Table 0123: some results available, corrected but not final,
            // results pending, no order, no patient.
            ("A", "partial"),
            ("M", "unknown"),
            ("N", "unknown"),
            ("Y", "unknown"),
            ("Z", "unknown"),
            ("garbage", "unknown"),
        ] {
            let message = message_for(status);
            let reports = DiagnosticReportConverter::convert_all(&message).unwrap();
            assert_eq!(reports[0].status, expected, "OBR-25 {status}");
        }
    }

    #[test]
    fn a_status_is_final_only_when_the_message_says_so() {
        for (code, status) in [
            ("F", "final"),
            ("", "final"),
            ("A", "partial"),
            ("Y", "unknown"),
            ("?", "unknown"),
        ] {
            assert_eq!(
                DiagnosticReportConverter::convert_status(code),
                status,
                "{code}"
            );
        }
    }
}
