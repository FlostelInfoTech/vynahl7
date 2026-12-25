#![no_main]

use libfuzzer_sys::fuzz_target;
use vyna_hl7_core::{CharacterSet, Delimiters, Encoding, Message, diff::diff_messages};
use vyna_hl7_xml::{XmlDecoder, XmlEncoder};

const CHARSETS: [&str; 12] = [
    "ASCII", "8859/1", "8859/2", "8859/5", "8859/8", "8859/15", "SHIFT_JIS", "EUC-JP", "EUC-KR",
    "GB 18030-2000", "BIG-5", "ISO IR87",
];

// A message comes back from XML, JSON and every character set as it was.
fuzz_target!(|text: &str| {
    let d = Delimiters::default();
    let escaped = Encoding::encode(text, &d);
    assert_eq!(Encoding::decode(&escaped, &d).expect("own escapes decode").encode_utf16().count() > 0, !text.is_empty());
    let _ = XmlDecoder::new().decode(text);

    for name in CHARSETS {
        let set = CharacterSet::from_msh18(name).unwrap();
        if let Ok(bytes) = set.encode(text) {
            assert_eq!(set.decode(&bytes).unwrap(), text, "{name}");
            assert_eq!(set.find_unmappable(text), None, "{name}");
        } else {
            assert!(set.find_unmappable(text).is_some(), "{name}");
        }
    }

    let Ok(message) = vyna_hl7_parser::parse_message(text) else {
        return;
    };
    let er7 = message.encode();
    assert_eq!(diff_messages(&message, &message), vec![]);

    let json = serde_json::to_string(&message).unwrap();
    let back: Message = serde_json::from_str(&json).expect("own JSON reads");
    assert_eq!(back, message, "JSON"); // holds values, not how they were escaped

    if let Ok(xml) = XmlEncoder::new().encode(&message) {
        let back = XmlDecoder::new().decode(&xml).expect("own XML reads");
        let changes = diff_messages(&message, &back);
        assert!(changes.is_empty(), "XML {changes:?}\n{er7:?}\n{xml}");
    }
});
