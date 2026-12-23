#![no_main]

use libfuzzer_sys::fuzz_target;

// Parse-then-encode round trip: encoding a successfully parsed message must
// never panic, and what it writes reads back as the same text.
fuzz_target!(|data: &[u8]| {
    if let Ok(msg) = vyna_hl7_parser::parse_message_bytes(data) {
        let text = msg.encode();
        let again = vyna_hl7_parser::parse_message(&text).expect("own output parses");
        assert_eq!(again.encode(), text);
    }
});
