#![no_main]

use libfuzzer_sys::fuzz_target;
use vyna_hl7_core::diff::diff_messages;
use vyna_hl7_terser::{BulkTerser, CachedTerser, Terser, TerserMut};

// The input is `path \0 value \0 message`.
fuzz_target!(|text: &str| {
    let mut parts = text.splitn(3, '\0');
    let (Some(path), Some(value), Some(er7)) = (parts.next(), parts.next(), parts.next()) else {
        return;
    };
    let Ok(message) = vyna_hl7_parser::parse_message(er7) else {
        return;
    };
    let terser = Terser::new(&message);
    let read = terser.get(path);
    assert_eq!(read.as_ref().ok(), CachedTerser::new(&message).get(path).as_ref().ok());
    let _ = BulkTerser::new(&message).get_pattern(path);

    // Writing a composite back changes nothing.
    if let Ok(Some(composite)) = terser.get_composite(path) {
        let mut copy = message.clone();
        if TerserMut::new(&mut copy).set_composite(path, &composite).is_ok() {
            assert_eq!(
                Terser::new(&copy).get_composite(path).unwrap().as_deref(),
                Some(&*composite)
            );
        }
    }

    let mut copy = message.clone();
    if TerserMut::new(&mut copy).set(path, value).is_err() {
        assert_eq!(copy, message, "a refused write changed the message");
        return;
    }
    assert_eq!(Terser::new(&copy).get(path).unwrap(), Some(value));
    // One field changed at most, and the wire holds the same value.
    let changed = diff_messages(&message, &copy);
    let segments: std::collections::HashSet<_> =
        changed.iter().map(|c| c.path.split('-').take(2).collect::<Vec<_>>()).collect();
    assert!(segments.len() <= 1 || copy.segments.len() > message.segments.len(), "{changed:?}");
    // Space at the end of a line is not part of a message.
    if copy.segments.len() == message.segments.len() && value.trim_end() == value {
        let again = vyna_hl7_parser::parse_message(&copy.encode()).expect("written message parses");
        let field = path.split('-').take(2).collect::<Vec<_>>().join("-");
        assert_eq!(
            Terser::new(&again).get_composite(&field).unwrap().unwrap_or_default().trim_end(),
            Terser::new(&copy).get_composite(&field).unwrap().unwrap_or_default().trim_end()
        );
    }
});
