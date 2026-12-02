#[path = "support/rest.rs"]
mod rest;
mod support;
use solana_kit_client::{
    Client, Limits, Transport, TransportFailureKind as Kind, methods::Balance,
};
use solana_kit_core::Address;
use solana_kit_native::{HeaderValue, HttpConfig, NativeHttp};
use std::{error::Error, sync::Arc, time::Duration};
use support::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::oneshot,
};

const HTTP_OK: u16 = 200;
const HTTP_SERVICE_UNAVAILABLE: u16 = 503;
const OVERSIZE_HEADER_VALUE_LEN: usize = 256;
const OVERSIZE_TRAILER_VALUE_LEN: usize = 512;
const EXCHANGE_TIMEOUT_MS: u64 = 150;
const KEEP_ALIVE_REPLY_LIMIT: usize = 64;
const PEER_FIN_WAIT_MS: u64 = 20;
const GZIP_PAYLOAD_REPEATS: usize = 32;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typed_client_executes_through_generic_send_spawn() {
    let body = concat!(
        r#"{"jsonrpc":"2.0","id":1,"result":"#,
        r#"{"context":{"slot":18446744073709551615},"value":18446744073709551615}}"#,
    )
    .as_bytes();
    let (address, server) = server(response(HTTP_OK, body)).await;
    let mut config = HttpConfig::default();
    config.headers.insert(
        "authorization",
        HeaderValue::from_static("Bearer synthetic-local-token"),
    );
    let adapter = NativeHttp::new(&format!("http://{address}/rpc?fixture=1"), config).unwrap();
    let result = spawn_balance(adapter).await;

    assert_eq!(result.value, u64::MAX);
    assert_eq!(result.context.slot, u64::MAX);
    let request = server.await.unwrap();
    let request = String::from_utf8(request).unwrap();

    assert!(request.starts_with("POST /rpc?fixture=1 HTTP/1.1\r\n"));
    assert!(request.contains("content-type: application/json\r\n"));
    assert!(request.contains("authorization: Bearer synthetic-local-token\r\n"));
    let expected_body = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"getBalance","#,
        r#""params":["11111111111111111111111111111111"]}"#,
    );
    assert!(request.ends_with(expected_body));
}

async fn spawn_balance<T>(transport: T) -> solana_kit_client::methods::Contextual<u64>
where
    T: Transport + Send + Sync + 'static,
    for<'a> T::Exchange<'a>: Send,
{
    let client = Arc::new(Client::new(transport, Limits::default()));
    tokio::spawn(async move {
        client
            .call(Balance(Address::from_bytes([0; 32]), None))
            .await
            .unwrap()
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn body_budgets_apply_to_fixed_chunked_and_close_delimited_bodies() {
    for bytes in [
        response(HTTP_OK, b"1234"),
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n12\r\n2\r\n34\r\n0\r\n\r\n"
            .to_vec(),
        b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n1234".to_vec(),
    ] {
        let reply = raw(bytes.clone(), 4, HttpConfig::default()).await.unwrap();
        assert_eq!(reply.body, b"1234");
        let error = raw(bytes, 3, HttpConfig::default()).await.unwrap_err();
        assert_eq!(error.kind, Kind::BodyLimit);
    }
}

#[tokio::test]
async fn status_and_bounded_error_body_survive() {
    let payload = b"try later";
    let reply = raw(
        response(HTTP_SERVICE_UNAVAILABLE, payload),
        payload.len(),
        HttpConfig::default(),
    )
    .await
    .unwrap();
    assert_eq!(reply.status, HTTP_SERVICE_UNAVAILABLE);
    assert_eq!(reply.body, payload);
}

#[tokio::test]
async fn malformed_truncated_and_lying_framing_rejects() {
    for bytes in [
        b"garbage\r\n\r\n".as_slice(),
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nabc",
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nContent-Length: 4\r\n\r\nabc",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nZ\r\nabc\r\n",
    ] {
        let error = raw(bytes.to_vec(), 1024, HttpConfig::default())
            .await
            .unwrap_err();
        assert!(matches!(error.kind, Kind::InvalidResponse | Kind::Io));
        assert!(error.source().is_some());
    }

    // Content-Length defines the response boundary; surplus bytes are not a body.
    let reply = raw(
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcdef".to_vec(),
        3,
        HttpConfig::default(),
    )
    .await
    .unwrap();
    assert_eq!(reply.body, b"abc");
}

#[tokio::test]
async fn parser_enforces_header_byte_and_field_budgets() {
    let config = HttpConfig {
        max_header_bytes: 128,
        ..HttpConfig::default()
    };
    let bytes = format!(
        "HTTP/1.1 200 OK\r\nX-Huge: {}\r\nContent-Length: 0\r\n\r\n",
        "a".repeat(OVERSIZE_HEADER_VALUE_LEN)
    );
    assert_eq!(
        raw(bytes.into_bytes(), 0, config).await.unwrap_err().kind,
        Kind::HeaderLimit
    );
    let config = HttpConfig {
        max_headers: 1,
        ..HttpConfig::default()
    };
    assert_eq!(
        raw(response(HTTP_OK, b""), 0, config)
            .await
            .unwrap_err()
            .kind,
        Kind::HeaderLimit
    );
}

#[tokio::test]
async fn redirects_are_returned_without_forwarding_authentication() {
    let destination = listener().await;
    let address = destination.local_addr().unwrap();
    let bytes = format!(
        "HTTP/1.1 307 Redirect\r\nLocation: http://{address}/stolen\r\nContent-Length: 0\r\n\r\n"
    );
    let mut config = HttpConfig::default();
    config.headers.insert(
        "authorization",
        HeaderValue::from_static("synthetic-local-secret"),
    );
    assert_eq!(
        raw(bytes.into_bytes(), 0, config).await.unwrap().status,
        307
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), destination.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn deadline_covers_headers_and_body_and_closes_owned_socket() {
    for headers in [false, true] {
        let listener = listener().await;
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_request(&mut socket).await;

            if headers {
                socket
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n")
                    .await
                    .unwrap();
            }

            assert_eq!(eof(&mut socket).await.unwrap(), 0);
        });
        let config = HttpConfig {
            exchange_timeout: Duration::from_millis(EXCHANGE_TIMEOUT_MS),
            ..HttpConfig::default()
        };
        let adapter = NativeHttp::new(&format!("http://{address}/"), config).unwrap();
        assert_eq!(
            adapter.exchange(request(100)).await.unwrap_err().kind,
            Kind::Deadline
        );
        server.await.unwrap();
    }
}

#[tokio::test]
async fn retained_quiet_exchange_stays_open_then_abort_closes_it() {
    let listener = listener().await;
    let address = listener.local_addr().unwrap();
    let (ready, received) = oneshot::channel();
    let (check, checked) = oneshot::channel();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket).await;
        ready.send(()).unwrap();
        let pending = tokio::time::timeout(Duration::from_millis(100), socket.read(&mut [0])).await;
        assert!(pending.is_err(), "retained exchange unexpectedly closed");
        check.send(()).unwrap();
        assert_eq!(eof(&mut socket).await.unwrap(), 0);
    });
    let adapter = NativeHttp::new(&format!("http://{address}/"), HttpConfig::default()).unwrap();
    let call = tokio::spawn(async move { adapter.exchange(request(100)).await });
    received.await.unwrap();
    checked.await.unwrap();
    call.abort();
    assert!(call.await.unwrap_err().is_cancelled());
    server.await.unwrap();
}

#[test]
fn endpoints_headers_and_debug_values_do_not_leak_credentials() {
    for endpoint in [
        "ftp://localhost/",
        "http://user:secret@localhost/",
        "http://localhost/#secret",
        "http://localhost:99999/",
        "/relative",
        "http://local host/",
    ] {
        assert!(NativeHttp::new(endpoint, HttpConfig::default()).is_err());
    }

    for name in [
        "host",
        "content-length",
        "content-type",
        "transfer-encoding",
        "connection",
        "upgrade",
        "trailer",
        "expect",
        "proxy-authorization",
    ] {
        let mut config = HttpConfig::default();
        config.headers.insert(
            solana_kit_native::HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_static("synthetic-private"),
        );
        assert!(NativeHttp::new("http://localhost/", config).is_err());
    }

    let mut config = HttpConfig::default();
    config.headers.insert(
        "authorization",
        HeaderValue::from_static("synthetic-private"),
    );
    assert!(!format!("{config:?}").contains("synthetic-private"));
    let adapter = NativeHttp::new("http://localhost/?synthetic-private", config).unwrap();
    assert!(!format!("{adapter:?}").contains("synthetic-private"));
}

#[path = "support/tls.rs"]
mod tls;

#[tokio::test]
async fn known_oversize_rejects_before_waiting_for_declared_body() {
    let listener = listener().await;
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket).await;
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 65536\r\n\r\n")
            .await
            .unwrap();
        assert_eq!(eof(&mut socket).await.unwrap(), 0);
    });
    let adapter = NativeHttp::new(&format!("http://{address}/"), HttpConfig::default()).unwrap();
    assert_eq!(
        adapter.exchange(request(1)).await.unwrap_err().kind,
        Kind::BodyLimit
    );
    server.await.unwrap();
}

#[tokio::test]
async fn exact_header_byte_boundary_and_trailer_budget_are_enforced() {
    let bytes = response(HTTP_OK, b"");
    let exact = bytes.len();
    assert!(
        raw(
            bytes.clone(),
            0,
            HttpConfig {
                max_header_bytes: exact,
                ..HttpConfig::default()
            }
        )
        .await
        .is_ok()
    );
    assert_eq!(
        raw(
            bytes,
            0,
            HttpConfig {
                max_header_bytes: exact - 1,
                ..HttpConfig::default()
            }
        )
        .await
        .unwrap_err()
        .kind,
        Kind::HeaderLimit
    );
    let bytes = format!(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nX-Large: {}\r\n\r\n",
        "a".repeat(OVERSIZE_TRAILER_VALUE_LEN)
    );
    let error = raw(
        bytes.into_bytes(),
        0,
        HttpConfig {
            max_header_bytes: 128,
            ..HttpConfig::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(
        error.kind,
        Kind::InvalidResponse | Kind::HeaderLimit | Kind::Io
    ));
}

#[tokio::test]
async fn dropping_directly_polled_exchange_closes_without_a_driver_task() {
    let listener = listener().await;
    let address = listener.local_addr().unwrap();
    let (ready, received) = oneshot::channel();
    let (check, checked) = oneshot::channel();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket).await;
        ready.send(()).unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(100), socket.read(&mut [0]))
                .await
                .is_err()
        );
        check.send(()).unwrap();
        assert_eq!(eof(&mut socket).await.unwrap(), 0);
    });
    let adapter = NativeHttp::new(&format!("http://{address}/"), HttpConfig::default()).unwrap();
    let mut exchange = Box::pin(adapter.exchange(request(1)));
    let observe = async {
        received.await.unwrap();
        checked.await.unwrap();
    };
    tokio::select! {
        result = &mut exchange => panic!("quiet exchange completed: {result:?}"),
        () = observe => {}
    }
    drop(exchange);
    server.await.unwrap();
}

#[tokio::test]
async fn keep_alive_reuses_one_connection_and_reconnects_after_peer_close() {
    let listener = listener().await;
    let address = listener.local_addr().unwrap();
    let accepts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let accepts_server = Arc::clone(&accepts);

    let server = tokio::spawn(async move {
        // First connection serves 3 requests on the same socket, then closes.
        let (mut socket, _) = listener.accept().await.unwrap();
        accepts_server.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        for index in 0..3 {
            let req = read_request(&mut socket).await;
            let req_text = std::str::from_utf8(&req).unwrap();
            assert!(req_text.contains("accept-encoding: gzip\r\n"));
            let body = format!("reply-{index}");
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        }

        drop(socket);

        // Second connection serves the 4th request after idle peer close.
        let (mut socket, _) = listener.accept().await.unwrap();
        accepts_server.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let _ = read_request(&mut socket).await;
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nreply-3")
            .await
            .unwrap();
    });

    let adapter = NativeHttp::new(&format!("http://{address}/rpc"), HttpConfig::default()).unwrap();

    for index in 0..3 {
        let reply = adapter
            .exchange(request(KEEP_ALIVE_REPLY_LIMIT))
            .await
            .unwrap();
        assert_eq!(reply.body, format!("reply-{index}").as_bytes());
    }

    assert_eq!(accepts.load(std::sync::atomic::Ordering::Relaxed), 1);

    // Wait briefly so the peer's FIN reaches the idle socket, then send 4th request.
    tokio::time::sleep(Duration::from_millis(PEER_FIN_WAIT_MS)).await;
    let reply = adapter
        .exchange(request(KEEP_ALIVE_REPLY_LIMIT))
        .await
        .unwrap();
    assert_eq!(reply.body, b"reply-3");
    assert_eq!(accepts.load(std::sync::atomic::Ordering::Relaxed), 2);
    server.await.unwrap();
}

fn encode_stored_gzip(payload: &[u8]) -> Vec<u8> {
    const GZIP_HEADER: [u8; 10] = [0x1f, 0x8b, 0x08, 0, 0, 0, 0, 0, 0, 0xff];
    const FINAL_STORED_BLOCK: u8 = 0x01;
    const CRC_POLY: u32 = 0xedb8_8320;
    const BITS_PER_BYTE: usize = 8;
    const STORED_OVERHEAD: usize = 5;
    const TRAILER_BYTES: usize = 8;

    let mut crc = 0xffff_ffff_u32;

    for &byte in payload {
        crc ^= u32::from(byte);

        for _ in 0..BITS_PER_BYTE {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ CRC_POLY
            } else {
                crc >> 1
            };
        }
    }

    let len = u16::try_from(payload.len()).unwrap();
    let mut out =
        Vec::with_capacity(GZIP_HEADER.len() + STORED_OVERHEAD + payload.len() + TRAILER_BYTES);
    out.extend_from_slice(&GZIP_HEADER);
    out.push(FINAL_STORED_BLOCK);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&(!len).to_le_bytes());
    out.extend_from_slice(payload);
    out.extend_from_slice(&(!crc).to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out
}

#[tokio::test]
async fn gzip_responses_decompress_within_max_reply_bytes() {
    let plain = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":\"compressed-payload-ok\"}"
        .repeat(GZIP_PAYLOAD_REPEATS);
    let compressed = encode_stored_gzip(&plain);

    let mut wire = format!(
        concat!(
            "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\n",
            "Content-Length: {}\r\nConnection: close\r\n\r\n",
        ),
        compressed.len()
    )
    .into_bytes();
    wire.extend_from_slice(&compressed);

    let reply = raw(wire.clone(), plain.len(), HttpConfig::default())
        .await
        .unwrap();
    assert_eq!(reply.body, plain);

    let err = raw(wire, plain.len() - 1, HttpConfig::default())
        .await
        .unwrap_err();
    assert_eq!(err.kind, Kind::BodyLimit);
}
