//! A value replaced through the terser leaves nothing of the received text.

use vyna_hl7_parser::{ParserConfig, parse_message_with_config};
use vyna_hl7_terser::TerserMut;

#[test]
fn a_masked_value_leaves_no_received_text() {
    for (path, received) in [
        ("OBX-5", r"\H\DIABETES\N\ and\.br\more"),
        ("OBX-5", r"C:\DIABETES"),
        ("OBX-5-1", r"\H\DIABETES\N\^other"),
        ("OBX-5-1-1", r"\H\DIABETES\N\&other"),
        ("OBX-5", r"\Z01\DIABETES\.sp\"),
    ] {
        for config in [
            ParserConfig::lenient(),
            ParserConfig::strict().preserve_invalid_escapes(true),
        ] {
            let text = format!("MSH|^~\\&|APP\rOBX|1|FT|N||{received}|||F");
            let mut msg = parse_message_with_config(&text, &config).unwrap().value;
            TerserMut::new(&mut msg).set(path, "***").unwrap();
            let encoded = msg.encode();
            assert!(encoded.contains("***"), "{path}: {encoded}");
            assert!(!encoded.contains("DIABETES"), "{path}: {encoded}");
            assert!(!format!("{msg:?}").contains("DIABETES"), "{path}");
        }
    }
}
