//! Real bounded connection admission, routing, acknowledgement and failures.

use super::{
    events::{FROZEN, transaction},
    filters::open,
};
use serde_json::json;
use solana_kit_client::{
    Error,
    subscriptions::{Budget, Drain, Failure, Provider, ProviderMethod, Status},
};
use solana_kit_helius::preconf::{Event, Filter, Options, Stream, Subscribe};

fn active(slots: bool) -> Stream {
    let filter = Filter {
        failed: Some(false),
        ..Default::default()
    };
    let mut stream = open(Some(filter), slots);
    let connection = stream.connection();
    connection.outbound().expect("subscribe");
    connection
        .ingest(1, br#"{"jsonrpc":"2.0","id":1,"result":7}"#)
        .unwrap();
    assert_eq!(stream.status().unwrap(), Status::Active);
    stream
}

pub(super) fn vectors() {
    let original = Subscribe {
        max_frame_bytes: 184,
    };
    assert_eq!(serde_json::to_value(original).unwrap(), json!([]));
    assert!(original.decode_binary(&FROZEN).is_err());
    assert_eq!(original.decode_binary(&transaction()).unwrap().slot, 123);

    let mut first = active(true);
    let mut second = active(false);
    assert!(matches!(
        first.connection().subscribe(Provider(original), 100),
        Err(Failure::Capacity)
    ));
    first.connection().ingest_binary(1, &FROZEN).unwrap();
    assert!(matches!(second.next_event(), Ok(Drain::Pending)));
    assert!(matches!(
        first.next_event(),
        Ok(Drain::Notification(Event::Slot(_)))
    ));

    second.connection().ingest_binary(1, &FROZEN).unwrap();
    second
        .connection()
        .ingest_binary(1, &transaction())
        .unwrap();
    assert!(matches!(
        second.next_event(),
        Ok(Drain::Notification(Event::Transaction(_)))
    ));

    unsubscribe(first);
    invalid_frames();
    invalid_filter();
}

fn unsubscribe(mut stream: Stream) {
    stream.unsubscribe(100).unwrap();
    let bytes = stream.connection().outbound().expect("unsubscribe");
    let request: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        request,
        json!({
            "jsonrpc":"2.0","id":2,"method":"preconfUnsubscribe","params":[7]
        })
    );
    stream
        .connection()
        .ingest(1, br#"{"jsonrpc":"2.0","id":2,"result":true}"#)
        .unwrap();
    assert!(matches!(stream.next_event(), Ok(Drain::Closed)));
}

fn invalid_frames() {
    for slots in [false, true] {
        let mut stream = active(slots);
        stream.connection().ingest_binary(1, &FROZEN[..9]).unwrap();
        assert!(matches!(
            stream.next_event(),
            Err(Failure::Protocol(Error::Schema(_)))
        ));
        assert!(matches!(stream.status(), Err(Failure::Closed)));
    }

    let mut stream = active(true);
    stream.connection().ingest_binary(1, &[0; 185]).unwrap();
    assert!(matches!(
        stream.next_event(),
        Err(Failure::Protocol(Error::BodyLimit))
    ));

    let zero = Budget {
        subscriptions: 0,
        ..Default::default()
    };
    let subscribe = Subscribe {
        max_frame_bytes: 184,
    };
    assert!(matches!(
        subscribe.dedicated(Options::default(), 1, zero, 100),
        Err(Failure::Capacity)
    ));
}

fn invalid_filter() {
    const INVALID_PARAMS: i64 = -32602;
    let mut stream = open(
        Some(Filter {
            region_include: Some(vec!["xyz".into()]),
            ..Default::default()
        }),
        true,
    );
    stream.connection().outbound().expect("subscribe");
    let error = br#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"invalid region"}}"#;
    stream.connection().ingest(1, error).expect("RPC rejection");
    assert!(matches!(
        stream.next_event(), Err(Failure::Protocol(Error::Remote(remote))) if remote.code == INVALID_PARAMS
    ));
}
