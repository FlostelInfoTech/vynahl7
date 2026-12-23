//! What was read from a message is written back as it was received, by both
//! parsers.

use proptest::prelude::*;
use vyna_hl7_parser::streaming::parse_streaming_with_config;
use vyna_hl7_parser::{ParserConfig, parse_batch, parse_message, parse_message_with_config};

fn message(msh2: &str, obx5: &str) -> String {
    format!(
        "MSH|{msh2}|APP|FAC|RCV|RFAC|20260101120000||ORU^R01|C1|P|2.7\r\
         PID|1||MRN1^^^HOSPA^MR||Doe^Jane\rOBX|1|FT|N^Note||{obx5}|||F||"
    )
}

/// Both parsers, malformed escapes kept.
fn written_back(text: &str) -> [String; 2] {
    let config = ParserConfig::strict().preserve_invalid_escapes(true);
    [
        parse_message_with_config(text, &config),
        parse_streaming_with_config(text, &config),
    ]
    .map(|parsed| parsed.expect(text).value.encode())
}

#[test]
fn valid_escapes_are_accepted_and_kept() {
    for obx5 in [
        r"line one\.br\line two",
        r"\H\CRITICAL\N\ potassium",
        r"a\.sp\b\.sp2\c\.in+4\d\.ti-2\e\.ce\f\.nf\g\.fi\h",
        r"\C2842\text\M242A42\text",
        r"a\Z01\b\X41\c\X0D0A\d\X0d\e\XC3A9\f",
        r"a\F\b\S\c\T\d\R\e\E\f\E\.sp\E\g",
    ] {
        let text = message(r"^~\&", obx5);
        assert_eq!(parse_message(&text).expect(obx5).encode(), text);
        assert_eq!(written_back(&text), [text.clone(), text.clone()]);
    }
}

#[test]
fn a_stray_backslash_is_an_error_only_in_strict_mode() {
    for obx5 in [
        r"C:\temp",
        r"\\srv\share\r.pdf",
        r"C:\temp and \F\ after",
        "end\\",
    ] {
        let text = message(r"^~\&", obx5);
        assert!(parse_message(&text).is_err(), "{obx5}");
        assert_eq!(written_back(&text), [text.clone(), text.clone()]);
    }
}

#[test]
fn a_truncation_character_is_accepted_and_kept() {
    let text = message(r"^~\&#", "cut of#");
    assert_eq!(parse_message(&text).unwrap().encode(), text);
    assert_eq!(written_back(&text), [text.clone(), text.clone()]);
    let msg = parse_message(&text).unwrap();
    assert_eq!(msg.segments[0].get_field_value(3), Some("APP"));
    // Only right before the field separator.
    for bad in [r"^~\&#$", r"^~\&X", r"^~\&&"] {
        assert!(parse_message(&message(bad, "x")).is_err(), "{bad}");
        let strict = ParserConfig::strict();
        assert!(
            parse_streaming_with_config(&message(bad, "x"), &strict).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn errors_name_the_segment_and_do_not_quote_it() {
    let text = message(r"^~\&", "Diagnosis:\nDIABETES mellitus");
    let error = parse_message(&text).unwrap_err().to_string();
    assert!(error.contains("segment 4"), "{error}");
    assert!(!error.contains("DIABETES"), "{error}");
    let error = parse_streaming_with_config(&text, &ParserConfig::strict())
        .unwrap_err()
        .to_string();
    assert!(!error.contains("DIABETES"), "{error}");
}

#[test]
fn a_header_segment_inside_a_message_keeps_its_fields() {
    for msh2 in [r"^~\&", r"^~\&#"] {
        for id in ["MSH", "BHS", "FHS"] {
            for rest in ["", "|", "|APP2|FAC2||a\\F\\b", "|APP2||"] {
                let text = format!("MSH|{msh2}|APP|FAC\rPID|1\r{id}|{msh2}{rest}\rNTE|1");
                assert_eq!(parse_message(&text).expect(&text).encode(), text);
                assert_eq!(written_back(&text), [text.clone(), text.clone()]);
            }
            let text = format!("MSH|{msh2}|APP\r{id}|{msh2}|APP2");
            let msg = parse_message(&text).unwrap();
            assert_eq!(msg.segments[1].get_field_value(3), Some("APP2"));
        }
    }
}

#[test]
fn a_header_segment_with_other_delimiters_is_refused_and_not_cut() {
    for bad in [
        "MSH|x",
        "BHS|1|NM|WBC||5.4",
        "FHS|x|y|z",
        r"MSH|$%*@|APP2",
        r"BHS|^~\&#|APP2",
        r"BHS|^~\&APP2",
    ] {
        let text = format!("MSH|^~\\&|APP|FAC\r{bad}");
        assert!(parse_message(&text).is_err(), "{bad}");
        let strict = ParserConfig::strict();
        assert!(
            parse_streaming_with_config(&text, &strict).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn no_parse_error_or_warning_quotes_the_message() {
    let strict = ParserConfig::strict();
    for line in ["PIDé|x", "PID§x", "PID|1|C:\\DIABETES", "DIABETES|x"] {
        let text = format!("MSH|^~\\&|APP\r{line}");
        for error in [
            parse_message(&text).unwrap_err().to_string(),
            parse_streaming_with_config(&text, &strict)
                .unwrap_err()
                .to_string(),
        ] {
            for quoted in ["é", "§", "DIABETES"] {
                assert!(!error.contains(quoted), "{error}");
            }
            assert!(error.contains('2'), "names the segment: {error}");
        }
    }
    let message = "MSH|^~\\&|APP";
    for batch in [
        format!("BHS|^~\\&|APP\r{message}\rBTS|DIABETES"),
        format!("BHS|^~\\&|APP\r{message}\rBTS|1||DIABETES"),
        format!("BHS|^~\\&|APP||||DIABETES\r{message}\rBTS|1"),
        format!("BHS|^~\\&|APP\r{message}\rBTS§DIABETES"),
    ] {
        let error = parse_batch(&batch).unwrap_err().to_string();
        assert!(
            !error.contains("DIABETES") && !error.contains('§'),
            "{error}"
        );
    }
    let config = ParserConfig::strict()
        .validate_segment_ids(true)
        .allow_non_standard_segment_ids(true);
    let parsed = parse_message_with_config("MSH|^~\\&|APP\rDIABETES|x", &config).unwrap();
    assert!(!parsed.warnings.is_empty());
    for warning in parsed.warnings {
        assert!(!warning.message.contains("DIABETES"), "{}", warning.message);
    }
}

proptest! {
    #[test]
    fn any_field_is_written_back_as_received(
        obx5 in r"([a-zA-Z0-9 .+é^&~-]|\\|\\[FSTREHN]\\|\\\.(br|sp|in\+4)\\|\\X[0-9a-fA-F]{2}\\|\\Z[a-z]{0,3}\\){0,30}"
    ) {
        let text = message(r"^~\&", &obx5);
        prop_assert_eq!(written_back(&text), [text.clone(), text.clone()]);
    }
}
