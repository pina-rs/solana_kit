//! Literal Helius v5.0.0 preconfWs.test.ts buildTxBytes and buildSlotFrame vectors.

use solana_kit_helius::preconf::{
    Error, Event, EventError, SlotNotification, SlotStatus, Status, decode_event, decode_frame,
};

pub(super) const FROZEN: [u8; 10] = [128, 5, 0, 0, 0, 0, 0, 0, 0, 1];
const STATUS_OFFSET: usize = FROZEN.len() - 1;
const CREATED: [u8; 10] = [128, 255, 255, 255, 255, 255, 255, 255, 255, 0];

pub(super) fn transaction() -> Vec<u8> {
    let header: [u8; 18] = [1, 123, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 1];
    let mut bytes = header.to_vec();
    bytes.push(1);
    bytes.extend([0; 64]);

    bytes.extend([1, 0, 1, 2]);
    bytes.extend([7; 32]);
    bytes.extend([9; 32]);
    bytes.extend([0; 32]);
    bytes.push(0);
    bytes
}

pub(super) fn vectors() {
    let frame = transaction();
    assert_eq!(frame.len(), 184);
    let decoded = decode_frame(&frame, frame.len()).expect("SDK transaction");
    assert_eq!((decoded.slot, decoded.transaction_index), (123, 7));
    assert_eq!(decoded.status, Status::Success);
    assert_eq!(decoded.transaction_bytes, frame[18..]);
    assert_eq!(
        decode_event(&frame, frame.len()),
        Ok(Event::Transaction(Box::new(decoded)))
    );

    for (frame, slot, status) in [
        (CREATED, u64::MAX, SlotStatus::BankCreated),
        (FROZEN, 5, SlotStatus::BankFrozen),
    ] {
        assert_eq!(decode_frame(&frame, 10), Err(Error::TooShort));
        let expected = SlotNotification {
            version: 128,
            slot,
            status,
        };
        assert_eq!(decode_event(&frame, 10), Ok(Event::Slot(expected)));
    }

    invalid_slots();
    invalid_transactions(frame);
}

fn invalid_slots() {
    assert_eq!(
        decode_event(&FROZEN, STATUS_OFFSET),
        Err(EventError::Frame(Error::BodyLimit))
    );
    assert_eq!(
        decode_event(&FROZEN[..STATUS_OFFSET], 10),
        Err(EventError::SlotLength(STATUS_OFFSET))
    );
    let mut bytes = FROZEN.to_vec();
    bytes.push(0);
    assert_eq!(decode_event(&bytes, 11), Err(EventError::SlotLength(11)));
    let mut unknown = FROZEN;
    unknown[STATUS_OFFSET] = 2;
    assert_eq!(decode_event(&unknown, 10), Err(EventError::SlotStatus(2)));
}

fn invalid_transactions(mut bytes: Vec<u8>) {
    let limit = bytes.len();
    assert_eq!(
        decode_event(&[], limit),
        Err(EventError::Frame(Error::TooShort))
    );
    assert_eq!(
        decode_event(&bytes, limit - 1),
        Err(EventError::Frame(Error::BodyLimit))
    );
    assert!(matches!(
        decode_event(&bytes[..limit - 1], limit),
        Err(EventError::Frame(Error::Transaction(_)))
    ));
    bytes[0] = 2;
    assert_eq!(
        decode_event(&bytes, limit),
        Err(EventError::Frame(Error::Version(2)))
    );
    bytes[0] = 128;
    assert_eq!(
        decode_event(&bytes, limit),
        Err(EventError::SlotLength(limit))
    );
}
