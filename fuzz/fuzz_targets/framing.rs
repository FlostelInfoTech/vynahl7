#![no_main]

use bytes::BytesMut;
use libfuzzer_sys::fuzz_target;
use tokio_util::codec::Decoder;
use vyna_hl7_core::builders::ack::AckBuilder;
use vyna_hl7_mllp::codec::MllpCodec;

const MAX: usize = 1500;

/// The frames of `data` as it arrives in chunks, and whether it ended well.
fn frames(data: &[u8], sizes: &[u8]) -> (Vec<Vec<u8>>, bool) {
    let mut codec = MllpCodec::with_max_message_size(MAX);
    let mut buffer = BytesMut::new();
    let mut found = Vec::new();
    let mut rest = data;
    let mut turn = 0;
    while !rest.is_empty() {
        let size = match sizes {
            [] => rest.len(),
            _ => usize::from(sizes[turn % sizes.len()]) + 1,
        };
        turn += 1;
        let (now, later) = rest.split_at(size.min(rest.len()));
        rest = later;
        buffer.extend_from_slice(now);
        loop {
            match codec.decode(&mut buffer) {
                Ok(Some(frame)) => found.push(frame.to_vec()),
                Ok(None) => break,
                Err(_) => return (found, false),
            }
        }
    }
    let ended = matches!(codec.decode_eof(&mut buffer), Ok(None));
    (found, ended)
}

// Where a stream is cut does not change what is read from it.
fuzz_target!(|input: (Vec<u8>, Vec<u8>)| {
    let (sizes, mut data) = input;
    // Block characters are rare in random text.
    for b in &mut data {
        *b = match *b {
            1 => 0x0b,
            2 => 0x1c,
            3 => b'\r',
            other => other,
        };
    }
    let whole = frames(&data, &[]);
    let cut = frames(&data, &sizes);
    assert_eq!(whole, cut);

    let Ok(text) = std::str::from_utf8(&data) else {
        return;
    };
    if let Ok(intake) = vyna_hl7_batch::Intake::parse(text) {
        assert_eq!(intake.ok_count() + intake.error_count(), intake.message_count());
    }
    if let Ok(message) = vyna_hl7_parser::parse_message(text) {
        let ack = AckBuilder::for_message(&message).error("no & ^ |").error_code("1", "a&b").build();
        let ack = ack.expect("a message has an answer");
        let back = vyna_hl7_parser::parse_message(&ack.encode()).expect("the answer parses");
        assert_eq!(back.get_control_id(), ack.get_control_id());
        let msa = back.get_segment_by_id("MSA").expect("MSA");
        assert_eq!(msa.get_field_value(2).unwrap_or(""), message.get_control_id().unwrap_or(""));
        assert_eq!(msa.get_field_value(3), Some("no & ^ |"));
    }
});
