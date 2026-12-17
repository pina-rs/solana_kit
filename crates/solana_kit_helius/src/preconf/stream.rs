//! A filtered stream needs a dedicated socket because binary frames carry no subscription ID.

use super::{Error, Event, EventError, Filter, Subscribe, decode_event};
use serde::Serialize;
use solana_kit_client::{
    Error as ClientError,
    methods::Method,
    subscriptions::{
        Budget, Connection, Drain, Failure, NotificationKind, Provider, ProviderMethod, Status,
        Subscription,
    },
};

/// Opt-in preconfirmation settings. Defaults to unfiltered transactions.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Options {
    /// Server-side constraints, serialized as the sole positional parameter when present.
    pub filter: Option<Filter>,
    /// Locally deliver bank events in addition to transactions.
    pub slots: bool,
}

/// One caller-driven subscription. Give each stream a separate socket.
pub struct Stream {
    connection: Connection,
    subscription: Subscription<Provider<Request>>,
    slots: bool,
}

impl Subscribe {
    /// Registers on a fresh connection with room for just this subscription.
    /// The caller drives I/O and acknowledgement deadlines through [`Stream::connection`].
    pub fn dedicated(
        self,
        options: Options,
        generation: u64,
        mut budget: Budget,
        deadline: u64,
    ) -> Result<Stream, Failure> {
        if let Some(filter) = &options.filter {
            filter.validate().map_err(schema)?;
        }

        budget.subscriptions = budget.subscriptions.min(1);
        let mut connection = Connection::new(generation, budget);
        let request = Request {
            subscribe: self,
            filter: options.filter,
        };
        let subscription = connection.subscribe(Provider(request), deadline)?;

        Ok(Stream {
            connection,
            subscription,
            slots: options.slots,
        })
    }
}

impl Stream {
    /// Send outbound frames, ingest complete text or binary frames and advance ticks here.
    pub fn connection(&mut self) -> &mut Connection {
        &mut self.connection
    }

    /// Reports acknowledgement state even when the stream is quiet.
    pub fn status(&self) -> Result<Status, Failure> {
        self.connection.status(&self.subscription)
    }

    /// Drains the next event. Only validated slot frames are skipped when slots are disabled.
    pub fn next_event(&mut self) -> Result<Drain<Event>, Failure> {
        loop {
            let next = self.connection.next(&self.subscription)?;

            if self.slots || !matches!(next, Drain::Notification(Event::Slot(_))) {
                return Ok(next);
            }
        }
    }

    /// Queues a bounded unsubscribe. The caller drives its acknowledgement and closes the socket.
    pub fn unsubscribe(&mut self, deadline: u64) -> Result<(), Failure> {
        self.connection.unsubscribe(&self.subscription, deadline)
    }
}

// Keep this provider private so callers cannot multiplex independent filters on a broadcast owner.
struct Request {
    subscribe: Subscribe,
    filter: Option<Filter>,
}

impl Serialize for Request {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.filter.as_slice().serialize(serializer)
    }
}

impl Method for Request {
    type Response = Event;
    const NAME: &'static str = Subscribe::NAME;

    fn decode(&self, _result: &str) -> Result<Event, ClientError> {
        Err(ClientError::Envelope)
    }
}

impl ProviderMethod for Request {
    const UNSUBSCRIBE: &'static str = Subscribe::UNSUBSCRIBE;
    const NOTIFICATION: &'static str = Subscribe::NOTIFICATION;
    const NOTIFICATION_KIND: NotificationKind = Subscribe::NOTIFICATION_KIND;

    fn decode_binary(&self, bytes: &[u8]) -> Result<Event, ClientError> {
        decode_event(bytes, self.subscribe.max_frame_bytes).map_err(|error| match error {
            EventError::Frame(Error::BodyLimit) => ClientError::BodyLimit,
            other => schema(other),
        })
    }
}

fn schema(error: impl core::fmt::Display) -> ClientError {
    ClientError::Schema(<serde_json::Error as serde::de::Error>::custom(error))
}
