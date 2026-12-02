use crate::{
    BenchReport,
    http_server::{gzip_bytes, spawn_balance_server, spawn_large_response_server, spawn_ws_server},
    make_account_json, median_f64,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use solana_kit_client::{
    Client, Limits,
    methods::{
        Balance,
        accounts::{AccountConfig, AccountEncoding, MultipleAccounts},
    },
    subscriptions::TextSocket,
};
use solana_kit_core::Address;
use solana_kit_native::{
    HttpConfig, NativeHttp, NativeSubscriptionSocket, NativeWebSocket, WsConfig,
};
use std::{
    hint::black_box,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};
use tokio::{net::TcpListener, runtime::Runtime};

const SEQ_REQUEST_COUNT: usize = 50;
const SEQ_WARMUP_CALLS: usize = 5;
const SEQ_SAMPLE_RUNS: usize = 5;

const LARGE_ACCOUNT_BYTES: usize = 2048;
const LARGE_HEADER_BYTES: usize = 256;
const LARGE_HEADER_MOD: usize = 64;
const LARGE_STRIDE: usize = 8;
const LARGE_ACCOUNT_COUNT: usize = 20;

const LARGE_MAX_RPC_ID: u64 = 20;
const LARGE_LIMIT_BYTES: usize = 1024 * 1024;
const LARGE_LIMIT_DEPTH: usize = 32;
const LARGE_WARMUP_CALLS: usize = 3;
const LARGE_SAMPLE_RUNS: usize = 9;

const WS_FRAME_COUNT: usize = 100;
const WS_SAMPLE_RUNS: usize = 5;

async fn bench_native_http_sequential(addr: Address, count: usize) -> (f64, u64, u64) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local_addr = listener.local_addr().unwrap();
    let total_bytes = Arc::new(AtomicUsize::new(0));
    let total_conns = Arc::new(AtomicUsize::new(0));
    let server = spawn_balance_server(listener, total_bytes.clone(), total_conns.clone());
    let endpoint = format!("http://{local_addr}/");

    warmup_balance_client(&endpoint, addr).await;

    let mut times = Vec::with_capacity(SEQ_SAMPLE_RUNS);
    let mut last_bytes = 0u64;
    let mut last_conns = 0u64;

    for _ in 0..SEQ_SAMPLE_RUNS {
        total_bytes.store(0, Ordering::Relaxed);
        total_conns.store(0, Ordering::Relaxed);
        let elapsed = run_sequential_balance_batch(&endpoint, addr, count).await;
        times.push(elapsed);
        last_bytes = total_bytes.load(Ordering::Relaxed) as u64;
        last_conns = total_conns.load(Ordering::Relaxed) as u64;
    }

    server.abort();

    (median_f64(&mut times), last_bytes, last_conns)
}

async fn warmup_balance_client(endpoint: &str, addr: Address) {
    let http = NativeHttp::new(endpoint, HttpConfig::default()).unwrap();
    let client = Client::new(http, Limits::default());

    for _ in 0..SEQ_WARMUP_CALLS {
        let _ = client.call(Balance(addr, None)).await.unwrap();
    }
}

async fn run_sequential_balance_batch(endpoint: &str, addr: Address, count: usize) -> f64 {
    let http = NativeHttp::new(endpoint, HttpConfig::default()).unwrap();
    let client = Client::new(http, Limits::default());
    let start = Instant::now();

    for _ in 0..count {
        let res = client.call(Balance(addr, None)).await.unwrap();
        black_box(res.value);
    }

    start.elapsed().as_nanos() as f64
}

type SharedBodies = Arc<Vec<Vec<u8>>>;

fn large_account_byte(idx: usize) -> u8 {
    if idx < LARGE_HEADER_BYTES {
        (idx % LARGE_HEADER_MOD) as u8
    } else if idx.is_multiple_of(LARGE_STRIDE) {
        (idx / LARGE_STRIDE) as u8
    } else {
        0
    }
}

fn build_large_account_bytes() -> Vec<u8> {
    (0..LARGE_ACCOUNT_BYTES).map(large_account_byte).collect()
}

fn build_large_response_bodies(owner: &str) -> (SharedBodies, SharedBodies) {
    let raw_acct = build_large_account_bytes();
    let b64 = STANDARD.encode(&raw_acct);
    let values: Vec<String> = (0..LARGE_ACCOUNT_COUNT)
        .map(|_| make_account_json(owner, &b64, raw_acct.len()))
        .collect();
    let payload_suffix = format!(
        r#","result":{{"context":{{"slot":312345678}},"value":[{}]}}}}"#,
        values.join(",")
    );
    let plain_bodies: Arc<Vec<Vec<u8>>> = Arc::new(
        (0..=LARGE_MAX_RPC_ID)
            .map(|id| format!(r#"{{"jsonrpc":"2.0","id":{id}{payload_suffix}"#).into_bytes())
            .collect(),
    );
    let gzip_bodies: Arc<Vec<Vec<u8>>> =
        Arc::new(plain_bodies.iter().map(|body| gzip_bytes(body)).collect());

    (plain_bodies, gzip_bodies)
}

async fn bench_native_http_large_response(addrs: &[Address], owner: &str) -> (f64, u64) {
    let (plain_bodies, gzip_bodies) = build_large_response_bodies(owner);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local_addr = listener.local_addr().unwrap();
    let resp_bytes = Arc::new(AtomicUsize::new(0));
    let server =
        spawn_large_response_server(listener, resp_bytes.clone(), plain_bodies, gzip_bodies);

    let endpoint = format!("http://{local_addr}/");
    let limits = Limits {
        bytes: LARGE_LIMIT_BYTES,
        depth: LARGE_LIMIT_DEPTH,
    };
    let cfg = Some(AccountConfig {
        encoding: Some(AccountEncoding::Base64),
        ..AccountConfig::default()
    });
    let http = NativeHttp::new(&endpoint, HttpConfig::default()).unwrap();
    let client = Client::new(http, limits);

    for _ in 0..LARGE_WARMUP_CALLS {
        let _ = client
            .call(MultipleAccounts(addrs.to_vec(), cfg))
            .await
            .unwrap();
    }

    let mut times = Vec::with_capacity(LARGE_SAMPLE_RUNS);

    for _ in 0..LARGE_SAMPLE_RUNS {
        let start = Instant::now();
        let res = client
            .call(MultipleAccounts(addrs.to_vec(), cfg))
            .await
            .unwrap();
        black_box(res.value.len());
        times.push(start.elapsed().as_nanos() as f64);
    }

    let wire = resp_bytes.load(Ordering::Relaxed) as u64;
    server.abort();

    (median_f64(&mut times), wire)
}

async fn receive_ws_frames(endpoint: &str, count: usize) -> f64 {
    let socket = NativeWebSocket::connect(endpoint, WsConfig::default())
        .await
        .unwrap();
    let mut sub_sock = NativeSubscriptionSocket::from(socket);
    let start = Instant::now();

    for _ in 0..count {
        let frame = std::future::poll_fn(|cx| sub_sock.poll_receive(cx))
            .await
            .unwrap();
        black_box(frame);
    }

    start.elapsed().as_nanos() as f64
}

async fn bench_native_ws_frames(note_frame: &str, count: usize) -> f64 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local_addr = listener.local_addr().unwrap();
    let server = spawn_ws_server(listener, note_frame.to_string(), count);
    let endpoint = format!("ws://{local_addr}/");

    let _ = receive_ws_frames(&endpoint, count).await;

    let mut times = Vec::with_capacity(WS_SAMPLE_RUNS);

    for _ in 0..WS_SAMPLE_RUNS {
        times.push(receive_ws_frames(&endpoint, count).await);
    }

    server.abort();

    median_f64(&mut times)
}

pub(crate) fn run_native_benchmarks(
    runtime: &Runtime,
    addr: Address,
    multi_addrs: &[Address],
    addr_b58: &str,
    note_frame: &str,
    report: &mut BenchReport,
) {
    let (seq_ns, seq_bytes, seq_conns) =
        runtime.block_on(bench_native_http_sequential(addr, SEQ_REQUEST_COUNT));
    report
        .latency_ns
        .insert("native/http_seq_50_balance".into(), seq_ns);
    report
        .wire_bytes
        .insert("wire/http_seq_50_total_bytes".into(), seq_bytes);
    report
        .network_counts
        .insert("native/http_seq_50_tcp_conns".into(), seq_conns);

    let (large_ns, large_wire_bytes) =
        runtime.block_on(bench_native_http_large_response(multi_addrs, addr_b58));
    report
        .latency_ns
        .insert("native/http_large_64kb_response".into(), large_ns);
    report
        .wire_bytes
        .insert("wire/http_large_64kb_resp_bytes".into(), large_wire_bytes);

    let ws_ns = runtime.block_on(bench_native_ws_frames(note_frame, WS_FRAME_COUNT));
    report
        .latency_ns
        .insert("native/ws_100_frames".into(), ws_ns);
}
