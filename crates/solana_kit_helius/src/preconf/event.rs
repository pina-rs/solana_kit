//! Transaction and slot notifications have independent wire versions and status domains.

use super::{Error, Notification, decode_frame, read_u64};

/// Wire version for slot lifecycle notifications.
pub const SLOT_WIRE_VERSION: u8 = 128;
const SLOT_FRAME_LENGTH: usize = 10;

/// Lifecycle of a slot leader's bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotStatus {
    /// The slot has started.
    BankCreated,
    /// The slot has ended. More transactions for this slot can still arrive.
    BankFrozen,
}

/// An early bank lifecycle signal without a transaction payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotNotification {
    /// Slot frame version, currently 128.
    pub version: u8,
    /// Slot of the leader bank.
    pub slot: u64,
    /// Lifecycle change for this bank.
    pub status: SlotStatus,
}

/// A notification from a stream that can deliver both frame kinds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A scheduled transaction with its original bytes.
    Transaction(Box<Notification>),
    /// A slot leader's bank lifecycle event.
    Slot(SlotNotification),
}

/// Failure to decode a complete event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventError {
    /// The transaction decoder rejected the frame, including unsupported versions and byte limits.
    Frame(Error),
    /// A slot frame must contain exactly ten bytes.
    SlotLength(usize),
    /// The slot status was neither created nor frozen.
    SlotStatus(u8),
}

impl core::fmt::Display for EventError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "invalid preconfirmation event: {self:?}")
    }
}

impl std::error::Error for EventError {}

/// Decodes a bounded transaction or slot frame. Invalid frames always return errors.
pub fn decode_event(bytes: &[u8], max_frame_bytes: usize) -> Result<Event, EventError> {
    if bytes.len() > max_frame_bytes {
        return Err(EventError::Frame(Error::BodyLimit));
    }

    if bytes.first() != Some(&SLOT_WIRE_VERSION) {
        return decode_frame(bytes, max_frame_bytes)
            .map(Box::new)
            .map(Event::Transaction)
            .map_err(EventError::Frame);
    }

    if bytes.len() != SLOT_FRAME_LENGTH {
        return Err(EventError::SlotLength(bytes.len()));
    }

    let status = match bytes[9] {
        0 => SlotStatus::BankCreated,
        1 => SlotStatus::BankFrozen,
        other => return Err(EventError::SlotStatus(other)),
    };

    Ok(Event::Slot(SlotNotification {
        version: SLOT_WIRE_VERSION,
        slot: read_u64(&bytes[1..9]),
        status,
    }))
}
