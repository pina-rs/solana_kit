use crate::{
    BenchReport, bench_ns, core_benches::CoreFixtures, http_server::extract_id, make_account_json,
};
use solana_kit_client::{
    Client, Limits, Reply, Request, Transport, TransportError,
    methods::{
        Balance,
        accounts::{
            AccountConfig, AccountData, AccountEncoding, AccountInfoWithConfig, MultipleAccounts,
        },
        submission::{SendConfig, SendTransaction, SignatureStatuses, SignedWire, WireEncoding},
        transaction_results::{
            Transaction as GetTransaction, TransactionEncoding, TransactionReadConfig,
        },
    },
    subscriptions::{
        Account as SubAccount, AccountConfig as SubAccountConfig, Budget as SubBudget, Drain,
        ReceivedFrame, Session, TextSocket,
    },
};
use solana_kit_core::{Address, Signature, accounts::MaybeAccount};
use std::{
    collections::VecDeque,
    future::{Future, Ready, ready},
    hint::black_box,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context as TaskContext, Poll},
};

const HTTP_OK_STATUS: u16 = 200;
const JSONRPC_ENVELOPE_OVERHEAD: usize = 28;
const BIG_LIMIT_BYTES: usize = 2 * 1024 * 1024;
const BIG_LIMIT_DEPTH: usize = 64;

const DEEP_TX_LOG_COUNT: usize = 16;
const DEEP_TX_ACCOUNT_COUNT: u8 = 12;
const DEEP_TX_ADDR_OFFSET: u8 = 20;
const BASE_LAMPORTS: usize = 1_000_000_000;
const PRE_BALANCE_STEP: usize = 1000;
const POST_BALANCE_STEP: usize = 900;

const MULTI_ACCOUNT_COUNT: usize = 20;
const SIG_STATUS_COUNT: u8 = 64;
const SUB_NOTIFY_COUNT: usize = 100;
const SUB_FRAME_CAPACITY: usize = 102;
const SUB_DEADLINE_MS: u64 = 5_000;

const WARMUP_200: usize = 200;
const WARMUP_100: usize = 100;
const WARMUP_50: usize = 50;
const WARMUP_30: usize = 30;
const WARMUP_20: usize = 20;
const WARMUP_5: usize = 5;

const ITERS_5K: usize = 5_000;
const ITERS_2K: usize = 2_000;
const ITERS_1K: usize = 1_000;
const ITERS_500: usize = 500;
const ITERS_300: usize = 300;
const ITERS_200: usize = 200;
const ITERS_30: usize = 30;

struct StaticReplyTransport {
    body: Vec<u8>,
    last_req_len: Arc<AtomicUsize>,
}

impl StaticReplyTransport {
    fn new(body: Vec<u8>) -> (Self, Arc<AtomicUsize>) {
        let last_req_len = Arc::new(AtomicUsize::new(0));
        let transport = Self {
            body,
            last_req_len: last_req_len.clone(),
        };

        (transport, last_req_len)
    }
}

impl Transport for StaticReplyTransport {
    type Exchange<'a> = Ready<Result<Reply, TransportError>>;

    fn exchange(&self, request: Request) -> Self::Exchange<'_> {
        self.last_req_len
            .store(request.body.len(), Ordering::Relaxed);
        let id = extract_id(&request.body).unwrap_or(1);
        let mut resp = Vec::with_capacity(self.body.len() + JSONRPC_ENVELOPE_OVERHEAD);
        resp.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":");
        resp.extend_from_slice(id.to_string().as_bytes());
        resp.extend_from_slice(b",\"result\":");
        resp.extend_from_slice(&self.body);
        resp.push(b'}');

        ready(Ok(Reply {
            status: HTTP_OK_STATUS,
            body: resp,
        }))
    }
}

struct MemorySubSocket {
    incoming: VecDeque<ReceivedFrame>,
}

impl TextSocket for MemorySubSocket {
    type Error = std::io::Error;

    fn start_send(&mut self, _text: &str) -> Result<(), Self::Error> {
        Ok(())
    }

    fn poll_flush(&mut self, _cx: &mut TaskContext<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn poll_receive(
        &mut self,
        _cx: &mut TaskContext<'_>,
    ) -> Poll<Result<Option<ReceivedFrame>, Self::Error>> {
        Poll::Ready(Ok(self.incoming.pop_front()))
    }

    fn poll_close(&mut self, _cx: &mut TaskContext<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }
}

fn poll_now<F: Future>(fut: F) -> F::Output {
    let waker = std::task::Waker::noop();
    let mut cx = TaskContext::from_waker(waker);
    let mut fut = std::pin::pin!(fut);

    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(val) => val,
        Poll::Pending => panic!("expected immediately ready future"),
    }
}

fn make_deep_tx_result(sig: &str, accounts: &[String]) -> String {
    let keys: Vec<String> = accounts.iter().map(|acc| format!(r#""{acc}""#)).collect();
    let logs: Vec<String> = (0..DEEP_TX_LOG_COUNT)
        .map(|idx| format!(r#""Program log: instruction step {idx} completed ok""#))
        .collect();
    let pre_bal: Vec<String> = (0..accounts.len())
        .map(|idx| (BASE_LAMPORTS + idx * PRE_BALANCE_STEP).to_string())
        .collect();
    let post_bal: Vec<String> = (0..accounts.len())
        .map(|idx| (BASE_LAMPORTS + idx * POST_BALANCE_STEP).to_string())
        .collect();

    format!(
        concat!(
            r#"{{"slot":312345678,"blockTime":1730000000,"version":0,"transaction":{{"#,
            r#""signatures":["{sig}"],"message":{{"header":{{"numRequiredSignatures":1,"#,
            r#""numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":4}},"#,
            r#""accountKeys":[{keys}],"#,
            r#""recentBlockhash":"11111111111111111111111111111111","instructions":["#,
            r#"{{"programIdIndex":8,"accounts":[0,1,2,3],"data":"3Bxs411Dvc7pkT1"}},"#,
            r#"{{"programIdIndex":9,"accounts":[0,4,5,6,7],"data":"3Bxs411Dvc7pkT2"}},"#,
            r#"{{"programIdIndex":10,"accounts":[0,2,5],"data":"3Bxs411Dvc7pkT3"}}],"#,
            r#""addressTableLookups":[]}}}},"meta":{{"err":null,"status":{{"Ok":null}},"#,
            r#""fee":5000,"preBalances":[{pre}],"postBalances":[{post}],"#,
            r#""innerInstructions":[{{"index":0,"instructions":["#,
            r#"{{"programIdIndex":11,"accounts":[0,1],"data":"3Bxs411Dvc7pkT1"}}]}}],"#,
            r#""logMessages":[{logs}],"preTokenBalances":[],"postTokenBalances":[],"#,
            r#""rewards":[],"loadedAddresses":{{"writable":[],"readonly":[]}},"#,
            r#""computeUnitsConsumed":42000}}}}"#,
        ),
        sig = sig,
        keys = keys.join(","),
        pre = pre_bal.join(","),
        post = post_bal.join(","),
        logs = logs.join(","),
    )
}

fn bench_get_balance(addr: Address, limits: Limits, report: &mut BenchReport) {
    let body = br#"{"context":{"slot":312345678},"value":18446744073709551615}"#.to_vec();
    let (transport, req_len) = StaticReplyTransport::new(body);
    let client = Client::new(transport, limits);

    poll_now(async {
        let _ = client.call(Balance(addr, None)).await.unwrap();
    });

    report.wire_bytes.insert(
        "wire/rpc_req_get_balance_bytes".into(),
        req_len.load(Ordering::Relaxed) as u64,
    );
    report.latency_ns.insert(
        "client/rpc_call_get_balance".into(),
        bench_ns(WARMUP_200, ITERS_5K, || {
            poll_now(async {
                let res = client.call(Balance(addr, None)).await.unwrap();
                black_box(res);
            });
        }),
    );
}

fn bench_get_account_info(fixtures: &CoreFixtures, limits: Limits, report: &mut BenchReport) {
    let body = format!(
        r#"{{"context":{{"slot":312345678}},"value":{}}}"#,
        make_account_json(
            &fixtures.addr_b58,
            &fixtures.b64_4kb,
            fixtures.raw_4kb.len()
        )
    )
    .into_bytes();
    let (transport, req_len) = StaticReplyTransport::new(body);
    let client = Client::new(transport, limits);
    let acc_cfg = Some(AccountConfig {
        encoding: Some(AccountEncoding::Base64),
        ..AccountConfig::default()
    });

    poll_now(async {
        let _ = client
            .call(AccountInfoWithConfig(fixtures.addr, acc_cfg))
            .await
            .unwrap();
    });

    report.wire_bytes.insert(
        "wire/rpc_req_get_account_info_bytes".into(),
        req_len.load(Ordering::Relaxed) as u64,
    );
    report.latency_ns.insert(
        "client/rpc_call_get_account_info_4kb".into(),
        bench_ns(WARMUP_100, ITERS_1K, || {
            poll_now(async {
                let res = client
                    .call(AccountInfoWithConfig(fixtures.addr, acc_cfg))
                    .await
                    .unwrap();
                black_box(res);
            });
        }),
    );
}

fn bench_get_multiple_accounts(fixtures: &CoreFixtures, limits: Limits, report: &mut BenchReport) {
    let values: Vec<String> = (0..MULTI_ACCOUNT_COUNT)
        .map(|_| {
            make_account_json(
                &fixtures.addr_b58,
                &fixtures.b64_1kb,
                fixtures.raw_1kb.len(),
            )
        })
        .collect();
    let body = format!(
        r#"{{"context":{{"slot":312345678}},"value":[{}]}}"#,
        values.join(",")
    )
    .into_bytes();
    let (transport, _) = StaticReplyTransport::new(body);
    let client = Client::new(transport, limits);
    let acc_cfg = Some(AccountConfig {
        encoding: Some(AccountEncoding::Base64),
        ..AccountConfig::default()
    });

    report.latency_ns.insert(
        "client/rpc_call_get_multiple_accounts_20x1kb".into(),
        bench_ns(WARMUP_20, ITERS_200, || {
            poll_now(async {
                let res = client
                    .call(MultipleAccounts(fixtures.multi_addrs.clone(), acc_cfg))
                    .await
                    .unwrap();
                black_box(res);
            });
        }),
    );
}

fn bench_get_transaction_deep(fixtures: &CoreFixtures, limits: Limits, report: &mut BenchReport) {
    let tx_accounts: Vec<String> = (0..DEEP_TX_ACCOUNT_COUNT)
        .map(|idx| Address::from_bytes([idx + DEEP_TX_ADDR_OFFSET; 32]).to_string())
        .collect();
    let body = make_deep_tx_result(&fixtures.sig_b58, &tx_accounts).into_bytes();
    let (transport, _) = StaticReplyTransport::new(body);
    let client = Client::new(transport, limits);
    let tx_cfg = Some(TransactionReadConfig {
        encoding: Some(TransactionEncoding::Json),
        max_supported_transaction_version: Some(0),
        ..TransactionReadConfig::default()
    });

    report.latency_ns.insert(
        "client/rpc_call_get_transaction_deep".into(),
        bench_ns(WARMUP_50, ITERS_500, || {
            poll_now(async {
                let res = client
                    .call(GetTransaction(fixtures.sig, tx_cfg))
                    .await
                    .unwrap();
                black_box(res);
            });
        }),
    );
}

fn bench_parsed_token_account(fixtures: &CoreFixtures, limits: Limits, report: &mut BenchReport) {
    let body = format!(
        concat!(
            r#"{{"context":{{"slot":312345678}},"value":{{"executable":false,"#,
            r#""lamports":2039280,"owner":"TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA","#,
            r#""rentEpoch":0,"space":165,"data":{{"program":"spl-token","space":165,"#,
            r#""parsed":{{"type":"account","info":{{"isNative":false,"mint":"{addr}","#,
            r#""owner":"{addr}","state":"initialized","tokenAmount":{{"amount":"1000000","#,
            r#""decimals":6,"uiAmount":1.0,"uiAmountString":"1"}}}}}}}}}}}}"#,
        ),
        addr = fixtures.addr_b58,
    )
    .into_bytes();
    let (transport, _) = StaticReplyTransport::new(body);
    let client = Client::new(transport, limits);
    let parsed_cfg = Some(AccountConfig {
        encoding: Some(AccountEncoding::JsonParsed),
        ..AccountConfig::default()
    });

    report.latency_ns.insert(
        "client/rpc_call_parsed_token_account".into(),
        bench_ns(WARMUP_100, ITERS_1K, || {
            poll_now(async {
                let res = client
                    .call(AccountInfoWithConfig(fixtures.addr, parsed_cfg))
                    .await
                    .unwrap();

                if let MaybeAccount::Present(acct) = res.value
                    && let AccountData::Parsed(parsed) = acct.data
                {
                    let typed = parsed.decode_typed(limits).unwrap();
                    black_box(typed);
                }
            });
        }),
    );
}

fn bench_send_tx(fixtures: &CoreFixtures, limits: Limits, report: &mut BenchReport) {
    let body = format!(r#""{}""#, fixtures.tx_sig).into_bytes();
    let (transport, req_len) = StaticReplyTransport::new(body);
    let client = Client::new(transport, limits);
    let signed_wire = SignedWire::new(&fixtures.tx_wire).unwrap();

    poll_now(async {
        let _ = client
            .call(SendTransaction {
                wire: signed_wire,
                encoding: WireEncoding::Base64,
                config: SendConfig::default(),
            })
            .await
            .unwrap();
    });

    report.wire_bytes.insert(
        "wire/rpc_req_send_tx_b64_bytes".into(),
        req_len.load(Ordering::Relaxed) as u64,
    );
    report.latency_ns.insert(
        "client/rpc_call_send_tx_b64".into(),
        bench_ns(WARMUP_100, ITERS_2K, || {
            poll_now(async {
                let res = client
                    .call(SendTransaction {
                        wire: signed_wire,
                        encoding: WireEncoding::Base64,
                        config: SendConfig::default(),
                    })
                    .await
                    .unwrap();
                black_box(res);
            });
        }),
    );
}

fn bench_signature_statuses(limits: Limits, report: &mut BenchReport) {
    let sigs_64: Vec<Signature> = (0..SIG_STATUS_COUNT)
        .map(|idx| Signature::from_bytes([idx + 1; 64]))
        .collect();
    let status_entry = concat!(
        r#"{"slot":312345678,"confirmations":10,"err":null,"#,
        r#""status":{"Ok":null},"confirmationStatus":"confirmed"}"#,
    );
    let values: Vec<&str> = (0..SIG_STATUS_COUNT).map(|_| status_entry).collect();
    let body = format!(
        r#"{{"context":{{"slot":312345678}},"value":[{}]}}"#,
        values.join(",")
    )
    .into_bytes();
    let (transport, _) = StaticReplyTransport::new(body);
    let client = Client::new(transport, limits);

    report.latency_ns.insert(
        "client/rpc_call_sig_statuses_64".into(),
        bench_ns(WARMUP_30, ITERS_300, || {
            poll_now(async {
                let res = client
                    .call(SignatureStatuses(&sigs_64, None))
                    .await
                    .unwrap();
                black_box(res);
            });
        }),
    );
}

fn run_subscription_iteration(addr: Address, ack_frame: &str, note_frame: &str, unsub_frame: &str) {
    let mut frames = VecDeque::with_capacity(SUB_FRAME_CAPACITY);
    frames.push_back(ReceivedFrame::Text(ack_frame.to_string()));

    for _ in 0..SUB_NOTIFY_COUNT {
        frames.push_back(ReceivedFrame::Text(note_frame.to_string()));
    }

    frames.push_back(ReceivedFrame::Text(unsub_frame.to_string()));
    let mut session = Session::new(
        MemorySubSocket { incoming: frames },
        1,
        SubBudget::default(),
    );
    let sub_cfg = Some(SubAccountConfig {
        encoding: Some(AccountEncoding::Base64),
        ..SubAccountConfig::default()
    });

    poll_now(async {
        let sub = session
            .subscribe(SubAccount(addr, sub_cfg), SUB_DEADLINE_MS)
            .unwrap();

        for _ in 0..SUB_NOTIFY_COUNT {
            let next = std::future::poll_fn(|cx| session.poll_next(&sub, cx, 0, SUB_DEADLINE_MS))
                .await
                .unwrap();

            if let Drain::Notification(note) = next {
                black_box(note.context.slot);
            }
        }

        let _ = session.cancel(&sub, SUB_DEADLINE_MS);
    });
}

fn bench_subscriptions(fixtures: &CoreFixtures, report: &mut BenchReport) -> String {
    let ack_frame = r#"{"jsonrpc":"2.0","result":42,"id":1}"#;
    let note_frame = format!(
        concat!(
            r#"{{"jsonrpc":"2.0","method":"accountNotification","params":{{"result":{{"#,
            r#""context":{{"slot":312345678}},"value":{acct}}},"subscription":42}}}}"#,
        ),
        acct = make_account_json(
            &fixtures.addr_b58,
            &fixtures.b64_1kb,
            fixtures.raw_1kb.len()
        ),
    );
    let unsub_frame = r#"{"jsonrpc":"2.0","result":true,"id":2}"#;

    report.latency_ns.insert(
        "client/subscription_account_notify_100".into(),
        bench_ns(WARMUP_5, ITERS_30, || {
            run_subscription_iteration(fixtures.addr, ack_frame, &note_frame, unsub_frame);
        }),
    );

    note_frame
}

pub(crate) fn run_client_benchmarks(fixtures: &CoreFixtures, report: &mut BenchReport) -> String {
    let big_limits = Limits {
        bytes: BIG_LIMIT_BYTES,
        depth: BIG_LIMIT_DEPTH,
    };

    bench_get_balance(fixtures.addr, big_limits, report);
    bench_get_account_info(fixtures, big_limits, report);
    bench_get_multiple_accounts(fixtures, big_limits, report);
    bench_get_transaction_deep(fixtures, big_limits, report);
    bench_parsed_token_account(fixtures, big_limits, report);
    bench_send_tx(fixtures, big_limits, report);
    bench_signature_statuses(big_limits, report);

    bench_subscriptions(fixtures, report)
}
