//! `""` tells the receiver to delete a value (HL7 v2.5.1 section 2.5.3).

use vyna_hl7_core::Version;
use vyna_hl7_parser::parse_message;
use vyna_hl7_validator::Validator;
use vyna_hl7_validator::rules::{RuleSeverity, ValidationRule, cross_field::CrossFieldValidator};

fn errors(version: Version, pid: &str, pv1: &str) -> Vec<String> {
    let wire = format!(
        "MSH|^~\\&|A|B|C|D|20240101||ADT^A01^ADT_A01|1|P|{}\r\
         EVN|A01|20240101\r{pid}\rNK1|1|DOE^JANE\r{pv1}\r",
        version.as_str()
    );
    let validator = Validator::for_message_type(version, "ADT", "A01").unwrap();
    let result = validator.validate(&parse_message(&wire).unwrap());
    let errors = result.errors.into_iter();
    errors
        .map(|error| format!("{} {}", error.location, error.message))
        .collect()
}

#[test]
fn a_deleted_value_fits_every_field() {
    let pid = "PID|1||1^^^H^MR||DOE^JOHN^\"\"||\"\"|\"\"||\"\"\
               |\"\"^\"\"^\"\"^\"\"^\"\"^\"\"|||||\"\"|\"\"||||||\"\"|\"\"||||\"\"|\"\"";
    let pv1 = "PV1|1|I|W1|\"\"||||||||||||||||||||||||||||||||\"\"||||||||\"\"|\"\"";
    for version in [
        Version::V2_1,
        Version::V2_2,
        Version::V2_3,
        Version::V2_3_1,
        Version::V2_4,
        Version::V2_5,
        Version::V2_5_1,
        Version::V2_6,
        Version::V2_7,
        Version::V2_8,
    ] {
        assert_eq!(errors(version, pid, pv1), [""; 0], "{version:?}");
    }
}

#[test]
fn a_quote_that_is_no_null_is_still_checked() {
    let found = errors(
        Version::V2_5,
        "PID|1||1^^^H^MR||DOE^JOHN||\"|\"\"\"",
        "PV1|1|I",
    );
    assert!(
        found.iter().any(|e| e.starts_with("PID[2]-7 ")),
        "{found:?}"
    );
    assert!(
        found.iter().any(|e| e.starts_with("PID[2]-8 ")),
        "{found:?}"
    );
}

#[test]
fn rules_take_a_deleted_value_as_no_value() {
    let holds = |rule: ValidationRule, pid: &str| {
        let wire = format!("MSH|^~\\&|A|B|C|D|20240101||ADT^A01|1|P|2.5\r{pid}\r");
        rule.evaluate(&parse_message(&wire).unwrap()).is_none()
    };
    let error = RuleSeverity::Error;
    let in_set = || CrossFieldValidator::field_in_set("r", "r", error, "PID-8", vec!["F", "M"]);
    assert!(holds(in_set(), "PID|1|||||||\"\""));
    assert!(!holds(in_set(), "PID|1|||||||X"));
    let indexed = CrossFieldValidator::field_in_set("r", "r", error, "PID(1)-8", vec!["F"]);
    assert!(holds(indexed, "PID|1|||||||\"\""));

    let one = || CrossFieldValidator::mutually_exclusive("r", "r", error, vec!["PID-2", "PID-4"]);
    assert!(holds(one(), "PID|1|A||\"\""));
    assert!(!holds(one(), "PID|1|A||B"));

    let needs = || CrossFieldValidator::dependent_fields("r", "r", error, "PID-2", "PID-4");
    assert!(holds(needs(), "PID|1|\"\"||"));
    assert!(!holds(needs(), "PID|1|A||"));

    let all = || CrossFieldValidator::all_or_none("r", "r", error, vec!["PID-2", "PID-4"]);
    assert!(holds(all(), "PID|1|\"\"||"));
    assert!(holds(all(), "PID|1|\"\"||A"));
    assert!(!holds(all(), "PID|1|||A"));
}
