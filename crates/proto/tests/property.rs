use proto::{Bitmap, WireMessage};

#[test]
fn bitmap_round_trip_and_missing_ranges() {
    let mut bitmap = Bitmap::new(130);
    bitmap.set(0);
    bitmap.set(65);
    bitmap.set(129);

    assert!(bitmap.is_set(0));
    assert!(bitmap.is_set(65));
    assert!(bitmap.is_set(129));
    assert_eq!(bitmap.missing_ranges(130), vec![(1, 65), (66, 129)]);
}

#[test]
fn wire_message_postcard_round_trip() {
    let message = WireMessage::Hello {
        version: 1,
        device_id: [7; 16],
        capabilities: 3,
    };
    let encoded = proto::encode(&message).unwrap();
    let decoded: WireMessage = proto::decode(&encoded).unwrap();
    assert_eq!(message, decoded);
}
