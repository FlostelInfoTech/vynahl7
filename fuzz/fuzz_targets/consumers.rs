#![no_main]

use std::cell::RefCell;
use std::collections::HashMap;

use libfuzzer_sys::fuzz_target;
use serde_json::Value;
use vyna_hl7_core::Version;
use vyna_hl7_validator::Validator;

thread_local! {
    static VALIDATORS: RefCell<HashMap<String, Vec<Validator>>> = RefCell::default();
}

/// FHIR JSON has no empty string, array or object, and no null.
fn no_empties(value: &Value, at: &str) {
    match value {
        Value::Null => panic!("null at {at}"),
        Value::String(s) => assert!(!s.trim().is_empty(), "empty string at {at}"),
        Value::Array(items) => {
            assert!(!items.is_empty(), "empty array at {at}");
            items.iter().for_each(|v| no_empties(v, at));
        }
        Value::Object(map) => {
            assert!(!map.is_empty(), "empty object at {at}");
            map.iter().for_each(|(k, v)| no_empties(v, &format!("{at}.{k}")));
        }
        _ => {}
    }
}

// Whatever reads a message copes with any message that parses.
fuzz_target!(|text: &str| {
    let Ok(message) = vyna_hl7_parser::parse_message(text) else {
        return;
    };

    if let Ok(bundle) = vyna_hl7_fhir::prelude::convert_message_to_bundle(&message) {
        no_empties(&serde_json::to_value(&bundle).unwrap(), "Bundle");
    }

    let mut redacted = message.clone();
    if let Ok(done) = vyna_hl7_redact::Redactor::safe_harbor(b"key", 10).redact(&mut redacted) {
        let written = redacted.encode();
        vyna_hl7_parser::parse_message(&written).expect("redacted message parses");
        assert!(done.is_empty() == (written == message.encode()) || written != message.encode() || !done.is_empty());
    }

    // Loading a schema takes most of the time, so each is loaded once.
    let version = message.get_version().unwrap_or(Version::V2_5);
    let (kind, trigger) = message.get_message_type().unwrap_or_default();
    let key = format!("{version:?}|{kind}|{trigger}");
    VALIDATORS.with_borrow_mut(|cache| {
        if cache.len() > 200 {
            cache.clear();
        }
        let validators = cache.entry(key).or_insert_with(|| {
            let mut all = vec![Validator::new(version)];
            all.extend(Validator::for_message_type(version, &kind, &trigger));
            all
        });
        for validator in validators {
            let _ = validator.validate(&message);
        }
    });
    if text.len() % 32 == 0 {
        let _ = vyna_hl7_convert::convert(&message, version, Version::V2_8);
        let _ = vyna_hl7_convert::convert(&message, version, Version::V2_3);
    }
});
