#![no_main]

use libfuzzer_sys::fuzz_target;
use vyna_hl7_parser::{
    ParserConfig, SegmentEvent, StreamingParser, parse_batch, parse_file, parse_message,
    parse_message_with_config, parse_streaming, parse_streaming_with_config,
};

// Every reader agrees with `parse_message`, and batches and files read back
// what they write.
fuzz_target!(|text: &str| {
    let strict = parse_message(text);
    let streamed = parse_streaming(text);
    match (&strict, &streamed) {
        (Ok(a), Ok(b)) => assert_eq!(a, b, "streaming reads another message"),
        (Err(_), Err(_)) => {}
        (a, b) => panic!("strict {a:?}\nstreaming {b:?}"),
    }

    // Field events count 1, 2, 3 ... in every segment.
    if strict.is_ok() {
        let mut parser = StreamingParser::new(text);
        let mut next = 1;
        while let Some(Ok(event)) = parser.next_event() {
            match event {
                SegmentEvent::Start { .. } => next = 1,
                SegmentEvent::Field { index, .. } => {
                    assert_eq!(index, next, "field event out of order");
                    next += 1;
                }
                SegmentEvent::EndOfMessage => break,
                _ => {}
            }
        }
    }

    // What the strict parser takes, the lenient one reads the same way.
    let lenient = parse_message_with_config(text, &ParserConfig::lenient());
    let _ = parse_streaming_with_config(text, &ParserConfig::lenient());
    if let (Ok(a), Ok(b)) = (&strict, &lenient) {
        // The lenient parser drops empty fields at the end of a segment.
        let bare = |m: &vyna_hl7_core::Message| {
            let sep = m.delimiters.field_separator;
            m.encode().split('\r').map(|l| l.trim_end_matches(sep).to_string()).collect::<Vec<_>>()
        };
        assert_eq!(bare(a), bare(&b.value), "lenient reads another message");
    }
    if let Ok(lenient) = &lenient {
        let _ = lenient.value.encode();
    }

    if let Ok(batch) = parse_batch(text) {
        let written = batch.encode();
        let again = parse_batch(&written).expect("own batch parses");
        assert_eq!(again.messages, batch.messages);
        assert_eq!(again.encode(), written);
    }
    if let Ok(file) = parse_file(text) {
        let written = file.encode();
        let again = parse_file(&written).expect("own file parses");
        assert_eq!(again.total_message_count(), file.total_message_count());
        assert_eq!(again.encode(), written);
    }
});
