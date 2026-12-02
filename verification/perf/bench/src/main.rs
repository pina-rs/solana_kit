use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::SinkExt;
use serde::Serialize;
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
use solana_kit_core::{
    AccountMeta, AccountRole, Address, Hash, Instruction, Signature,
    codecs::{Base64 as Base64Codec, Decoder, Encoder, Limits as CodecLimits, Writer},
    compare_addresses,
    crypto::{Keypair, find_program_address, hash, verify},
    transaction::{Lifetime, LookupTable, Message, Transaction, Version},
};
use solana_kit_native::{
    HttpConfig, NativeHttp, NativeSubscriptionSocket, NativeWebSocket, WsConfig,
};
use solana_kit_system::{TransferSol, TransferSolAccounts};
use std::{
    collections::{BTreeMap, VecDeque},
    future::{Ready, ready},
    hint::black_box,
    io::Write as _,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context as TaskContext, Poll},
    time::Instant,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_tungstenite::tungstenite::Message as WsMessage;

#[derive(Serialize)]
struct BenchReport {
    latency_ns: BTreeMap<String, f64>,
    wire_bytes: BTreeMap<String, u64>,
    network_counts: BTreeMap<String, u64>,
}

fn bench_ns<F: FnMut()>(warmup_iters: usize, sample_iters: usize, mut f: F) -> f64 {
    for _ in 0..warmup_iters {
        f();
    }
    let mut samples = Vec::with_capacity(9);
    for _ in 0..9 {
        let start = Instant::now();
        for _ in 0..sample_iters {
            f();
        }
        let elapsed = start.elapsed().as_nanos() as f64 / sample_iters as f64;
        samples.push(elapsed);
    }
    samples.sort_by(|a, b| a.total_cmp(b));
    samples[samples.len() / 2]
}

struct StaticReplyTransport {
    body: Vec<u8>,
    last_req_len: Arc<AtomicUsize>,
}

impl StaticReplyTransport {
    fn new(body: Vec<u8>) -> (Self, Arc<AtomicUsize>) {
        let last_req_len = Arc::new(AtomicUsize::new(0));
        (
            Self {
                body,
                last_req_len: last_req_len.clone(),
            },
            last_req_len,
        )
    }
}

impl Transport for StaticReplyTransport {
    type Exchange<'a> = Ready<Result<Reply, TransportError>>;

    fn exchange(&self, request: Request) -> Self::Exchange<'_> {
        self.last_req_len
            .store(request.body.len(), Ordering::Relaxed);
        let id = extract_id(&request.body).unwrap_or(1);
        let mut resp = Vec::with_capacity(self.body.len() + 28);
        resp.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":");
        resp.extend_from_slice(id.to_string().as_bytes());
        resp.extend_from_slice(b",\"result\":");
        resp.extend_from_slice(&self.body);
        resp.push(b'}');
        ready(Ok(Reply {
            status: 200,
            body: resp,
        }))
    }
}

fn extract_id(req: &[u8]) -> Option<u64> {
    let needle = b"\"id\":";
    let pos = req.windows(needle.len()).position(|w| w == needle)?;
    let rest = &req[pos + needle.len()..];
    let mut id = 0u64;
    let mut any = false;
    for &b in rest {
        if b.is_ascii_digit() {
            id = id * 10 + u64::from(b - b'0');
            any = true;
        } else {
            break;
        }
    }
    any.then_some(id)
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

fn gzip_bytes(input: &[u8]) -> Vec<u8> {
    let mut child = Command::new("gzip")
        .arg("-6")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("gzip binary available");
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    out.stdout
}

fn make_account_json(owner: &str, data_b64: &str, space: usize) -> String {
    format!(
        r#"{{"executable":false,"lamports":1234567890,"owner":"{owner}","rentEpoch":0,"space":{space},"data":["{data_b64}","base64"]}}"#
    )
}

fn make_deep_tx_result(sig: &str, accounts: &[String]) -> String {
    let keys: Vec<String> = accounts.iter().map(|a| format!(r#""{a}""#)).collect();
    let logs: Vec<String> = (0..16)
        .map(|i| format!(r#""Program log: instruction step {i} completed ok""#))
        .collect();
    let pre_bal: Vec<String> = (0..accounts.len())
        .map(|i| (1_000_000_000 + i * 1000).to_string())
        .collect();
    let post_bal: Vec<String> = (0..accounts.len())
        .map(|i| (1_000_000_000 + i * 900).to_string())
        .collect();
    format!(
        r#"{{
            "slot": 312345678,
            "blockTime": 1730000000,
            "version": 0,
            "transaction": {{
                "signatures": ["{sig}"],
                "message": {{
                    "header": {{"numRequiredSignatures": 1, "numReadonlySignedAccounts": 0, "numReadonlyUnsignedAccounts": 4}},
                    "accountKeys": [{keys}],
                    "recentBlockhash": "11111111111111111111111111111111",
                    "instructions": [
                        {{"programIdIndex": 8, "accounts": [0, 1, 2, 3], "data": "3Bxs411Dvc7pkT1"}},
                        {{"programIdIndex": 9, "accounts": [0, 4, 5, 6, 7], "data": "3Bxs411Dvc7pkT2"}},
                        {{"programIdIndex": 10, "accounts": [0, 2, 5], "data": "3Bxs411Dvc7pkT3"}}
                    ],
                    "addressTableLookups": []
                }}
            }},
            "meta": {{
                "err": null,
                "status": {{"Ok": null}},
                "fee": 5000,
                "preBalances": [{pre}],
                "postBalances": [{post}],
                "innerInstructions": [
                    {{"index": 0, "instructions": [{{"programIdIndex": 11, "accounts": [0, 1], "data": "3Bxs411Dvc7pkT1"}}]}}
                ],
                "logMessages": [{logs}],
                "preTokenBalances": [],
                "postTokenBalances": [],
                "rewards": [],
                "loadedAddresses": {{"writable": [], "readonly": []}},
                "computeUnitsConsumed": 42000
            }}
        }}"#,
        keys = keys.join(","),
        pre = pre_bal.join(","),
        post = post_bal.join(","),
        logs = logs.join(","),
    )
}

fn poll_now<F: std::future::Future>(fut: F) -> F::Output {
    let waker = std::task::Waker::noop();
    let mut cx = TaskContext::from_waker(waker);
    let mut fut = std::pin::pin!(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("expected immediately ready future"),
    }
}

fn main() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut latency_ns = BTreeMap::new();
    let mut wire_bytes = BTreeMap::new();
    let mut network_counts = BTreeMap::new();

    // --- Core fixtures ---
    let addr = Address::from_bytes([
        0x06, 0x9b, 0x88, 0x57, 0xfe, 0xab, 0x81, 0x84, 0xfb, 0x68, 0x7f, 0x63, 0x46, 0x18, 0xc0,
        0x35, 0xda, 0xc4, 0x39, 0xdc, 0x1a, 0xeb, 0x3b, 0x55, 0x98, 0xa0, 0xf0, 0x00, 0x00, 0x00,
        0x00, 0x01,
    ]);
    let addr_b58 = addr.to_string();
    let addr2 = Address::from_bytes([0x42; 32]);
    let kp = Keypair::from_seed(&[0x11; 32]);
    let sig = kp.sign(b"solana-kit-benchmark-payload");
    let sig_b58 = sig.to_string();
    let blockhash = Hash::from_bytes([0xaa; 32]);

    // 1. Base58 & Address collation
    latency_ns.insert(
        "core/address_parse".into(),
        bench_ns(500, 20_000, || {
            let parsed: Address = black_box(&addr_b58).parse().unwrap();
            black_box(parsed);
        }),
    );
    latency_ns.insert(
        "core/address_display".into(),
        bench_ns(500, 20_000, || {
            let text = black_box(&addr).to_string();
            black_box(text);
        }),
    );
    latency_ns.insert(
        "core/signature_parse".into(),
        bench_ns(500, 10_000, || {
            let parsed: Signature = black_box(&sig_b58).parse().unwrap();
            black_box(parsed);
        }),
    );
    latency_ns.insert(
        "core/signature_display".into(),
        bench_ns(500, 10_000, || {
            let text = black_box(&sig).to_string();
            black_box(text);
        }),
    );
    latency_ns.insert(
        "core/address_compare".into(),
        bench_ns(500, 20_000, || {
            black_box(compare_addresses(black_box(&addr), black_box(&addr2)));
        }),
    );

    // 2. Transaction compile, wire, decompile
    let payer = kp.address();
    let ix_legacy: Vec<Instruction> = (0..3u8)
        .map(|i| {
            TransferSol {
                amount: 1000 + u64::from(i),
            }
            .instruction(
                TransferSolAccounts {
                    source: payer,
                    destination: Address::from_bytes([i + 10; 32]),
                },
                CodecLimits::new(1024, 0),
            )
            .unwrap()
        })
        .collect();
    let lifetime = Lifetime::Blockhash {
        blockhash,
        last_valid_block_height: 1_000_000,
    };

    latency_ns.insert(
        "core/tx_compile_legacy".into(),
        bench_ns(200, 2_000, || {
            let m = Message::compile(Version::Legacy, payer, lifetime, black_box(&ix_legacy), &[])
                .unwrap();
            black_box(m);
        }),
    );

    let table1_addrs: Vec<Address> = (0..32u8)
        .map(|i| Address::from_bytes([100 + i; 32]))
        .collect();
    let table2_addrs: Vec<Address> = (0..32u8)
        .map(|i| Address::from_bytes([150 + i; 32]))
        .collect();
    let tables = vec![
        LookupTable {
            address: Address::from_bytes([0xee; 32]),
            addresses: table1_addrs.clone(),
        },
        LookupTable {
            address: Address::from_bytes([0xef; 32]),
            addresses: table2_addrs.clone(),
        },
    ];
    let prog_v0 = Address::from_bytes([0x77; 32]);
    let mut v0_accounts = Vec::with_capacity(20);
    v0_accounts.push(AccountMeta {
        address: payer,
        role: AccountRole::WritableSigner,
    });
    for &address in table1_addrs.iter().take(9) {
        v0_accounts.push(AccountMeta {
            address,
            role: AccountRole::Writable,
        });
    }
    for &address in table2_addrs.iter().take(10) {
        v0_accounts.push(AccountMeta {
            address,
            role: AccountRole::Readonly,
        });
    }
    let ix_v0 = vec![Instruction {
        program_address: prog_v0,
        accounts: v0_accounts,
        data: vec![1, 2, 3, 4, 5, 6, 7, 8],
    }];

    latency_ns.insert(
        "core/tx_compile_v0_alt".into(),
        bench_ns(100, 1_000, || {
            let m = Message::compile(
                Version::V0,
                payer,
                lifetime,
                black_box(&ix_v0),
                black_box(&tables),
            )
            .unwrap();
            black_box(m);
        }),
    );

    let compiled_v0 = Message::compile(Version::V0, payer, lifetime, &ix_v0, &tables).unwrap();
    let signed_tx = Transaction::new(compiled_v0.clone()).sign(&kp).unwrap();
    let tx_sig = signed_tx.signatures()[0].unwrap();
    let tx_wire = signed_tx.encode(true).unwrap();
    wire_bytes.insert("wire/tx_v0_alt_bytes".into(), tx_wire.len() as u64);

    latency_ns.insert(
        "core/tx_wire_encode".into(),
        bench_ns(500, 10_000, || {
            let w = black_box(&signed_tx).encode(true).unwrap();
            black_box(w);
        }),
    );
    latency_ns.insert(
        "core/tx_wire_decode".into(),
        bench_ns(500, 5_000, || {
            let t = Transaction::decode(black_box(&tx_wire)).unwrap();
            black_box(t);
        }),
    );
    latency_ns.insert(
        "core/tx_decompile_v0".into(),
        bench_ns(200, 5_000, || {
            let d = black_box(&compiled_v0)
                .decompile(black_box(&tables))
                .unwrap();
            black_box(d);
        }),
    );

    // 3. Crypto & PDA
    let sha_payload = [0x5au8; 256];
    latency_ns.insert(
        "core/crypto_sha256_256b".into(),
        bench_ns(500, 20_000, || {
            let h = hash(&[b"prefix", black_box(&sha_payload), b"suffix"]);
            black_box(h);
        }),
    );
    latency_ns.insert(
        "core/pda_find_program_address".into(),
        bench_ns(50, 500, || {
            let pda = find_program_address(
                &[b"metadata", black_box(addr.as_ref()), b"edition"],
                black_box(&prog_v0),
            )
            .unwrap();
            black_box(pda);
        }),
    );
    latency_ns.insert(
        "core/crypto_ed25519_sign".into(),
        bench_ns(50, 500, || {
            let s = kp.sign(black_box(&sha_payload));
            black_box(s);
        }),
    );
    let sig_for_verify = kp.sign(&sha_payload);
    latency_ns.insert(
        "core/crypto_ed25519_verify".into(),
        bench_ns(50, 500, || {
            verify(&payer, black_box(&sha_payload), &sig_for_verify).unwrap();
        }),
    );

    // 4. Core codecs
    let raw_4kb: Vec<u8> = (0..4096usize).map(|i| (i % 251) as u8).collect();
    let b64_4kb = STANDARD.encode(&raw_4kb);
    latency_ns.insert(
        "core/codec_base64_encode_4kb".into(),
        bench_ns(100, 2_000, || {
            let mut out = vec![0u8; 4096];
            let mut w = Writer::new(&mut out);
            Base64Codec.write(black_box(&b64_4kb), &mut w).unwrap();
            black_box(w.position());
        }),
    );
    latency_ns.insert(
        "core/codec_base64_decode_4kb".into(),
        bench_ns(100, 2_000, || {
            let (decoded, _) = Base64Codec
                .decode_prefix(black_box(&raw_4kb), 0, CodecLimits::new(8192, 8192))
                .unwrap();
            black_box(decoded);
        }),
    );

    // 5. Client JSON-RPC benchmarks
    let big_limits = Limits {
        bytes: 2 * 1024 * 1024,
        depth: 64,
    };

    // getBalance
    let bal_result = br#"{"context":{"slot":312345678},"value":18446744073709551615}"#.to_vec();
    let (bal_t, bal_req_len) = StaticReplyTransport::new(bal_result);
    let bal_client = Client::new(bal_t, big_limits);
    poll_now(async {
        let _ = bal_client.call(Balance(addr, None)).await.unwrap();
    });
    wire_bytes.insert(
        "wire/rpc_req_get_balance_bytes".into(),
        bal_req_len.load(Ordering::Relaxed) as u64,
    );
    latency_ns.insert(
        "client/rpc_call_get_balance".into(),
        bench_ns(200, 5_000, || {
            poll_now(async {
                let res = bal_client.call(Balance(addr, None)).await.unwrap();
                black_box(res);
            });
        }),
    );

    // getAccountInfo 4KB
    let acc_4kb_result = format!(
        r#"{{"context":{{"slot":312345678}},"value":{}}}"#,
        make_account_json(&addr_b58, &b64_4kb, raw_4kb.len())
    )
    .into_bytes();
    let (acc_t, acc_req_len) = StaticReplyTransport::new(acc_4kb_result);
    let acc_client = Client::new(acc_t, big_limits);
    let acc_cfg = Some(AccountConfig {
        encoding: Some(AccountEncoding::Base64),
        ..AccountConfig::default()
    });
    poll_now(async {
        let _ = acc_client
            .call(AccountInfoWithConfig(addr, acc_cfg))
            .await
            .unwrap();
    });
    wire_bytes.insert(
        "wire/rpc_req_get_account_info_bytes".into(),
        acc_req_len.load(Ordering::Relaxed) as u64,
    );
    latency_ns.insert(
        "client/rpc_call_get_account_info_4kb".into(),
        bench_ns(100, 1_000, || {
            poll_now(async {
                let res = acc_client
                    .call(AccountInfoWithConfig(addr, acc_cfg))
                    .await
                    .unwrap();
                black_box(res);
            });
        }),
    );

    // getMultipleAccounts 20 x 1KB
    let raw_1kb: Vec<u8> = (0..1024usize).map(|i| (i % 199) as u8).collect();
    let b64_1kb = STANDARD.encode(&raw_1kb);
    let multi_addrs: Vec<Address> = (0..20u8)
        .map(|i| Address::from_bytes([i + 1; 32]))
        .collect();
    let multi_vals: Vec<String> = (0..20)
        .map(|_| make_account_json(&addr_b58, &b64_1kb, raw_1kb.len()))
        .collect();
    let multi_result = format!(
        r#"{{"context":{{"slot":312345678}},"value":[{}]}}"#,
        multi_vals.join(",")
    )
    .into_bytes();
    let (multi_t, _) = StaticReplyTransport::new(multi_result);
    let multi_client = Client::new(multi_t, big_limits);
    latency_ns.insert(
        "client/rpc_call_get_multiple_accounts_20x1kb".into(),
        bench_ns(20, 200, || {
            poll_now(async {
                let res = multi_client
                    .call(MultipleAccounts(multi_addrs.clone(), acc_cfg))
                    .await
                    .unwrap();
                black_box(res);
            });
        }),
    );

    // getTransaction deeply nested
    let tx_accounts: Vec<String> = (0..12u8)
        .map(|i| Address::from_bytes([i + 20; 32]).to_string())
        .collect();
    let tx_result = make_deep_tx_result(&sig_b58, &tx_accounts).into_bytes();
    let (tx_t, _) = StaticReplyTransport::new(tx_result);
    let tx_client = Client::new(tx_t, big_limits);
    let tx_cfg = Some(TransactionReadConfig {
        encoding: Some(TransactionEncoding::Json),
        max_supported_transaction_version: Some(0),
        ..TransactionReadConfig::default()
    });
    latency_ns.insert(
        "client/rpc_call_get_transaction_deep".into(),
        bench_ns(50, 500, || {
            poll_now(async {
                let res = tx_client.call(GetTransaction(sig, tx_cfg)).await.unwrap();
                black_box(res);
            });
        }),
    );

    // jsonParsed SPL Token account + decode_typed
    let parsed_token_result = format!(
        r#"{{"context":{{"slot":312345678}},"value":{{"executable":false,"lamports":2039280,"owner":"TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA","rentEpoch":0,"space":165,"data":{{"program":"spl-token","space":165,"parsed":{{"type":"account","info":{{"isNative":false,"mint":"{addr_b58}","owner":"{addr_b58}","state":"initialized","tokenAmount":{{"amount":"1000000","decimals":6,"uiAmount":1.0,"uiAmountString":"1"}}}}}}}}}}}}"#
    )
    .into_bytes();
    let (parsed_t, _) = StaticReplyTransport::new(parsed_token_result);
    let parsed_client = Client::new(parsed_t, big_limits);
    let parsed_cfg = Some(AccountConfig {
        encoding: Some(AccountEncoding::JsonParsed),
        ..AccountConfig::default()
    });
    latency_ns.insert(
        "client/rpc_call_parsed_token_account".into(),
        bench_ns(100, 1_000, || {
            poll_now(async {
                let res = parsed_client
                    .call(AccountInfoWithConfig(addr, parsed_cfg))
                    .await
                    .unwrap();
                if let solana_kit_core::accounts::MaybeAccount::Present(acct) = res.value
                    && let AccountData::Parsed(p) = acct.data
                {
                    let typed = p.decode_typed(big_limits).unwrap();
                    black_box(typed);
                }
            });
        }),
    );

    // sendTransaction base64
    let send_result = format!(r#""{tx_sig}""#).into_bytes();
    let (send_t, send_req_len) = StaticReplyTransport::new(send_result);
    let send_client = Client::new(send_t, big_limits);
    let signed_wire = SignedWire::new(&tx_wire).unwrap();
    poll_now(async {
        let _ = send_client
            .call(SendTransaction {
                wire: signed_wire,
                encoding: WireEncoding::Base64,
                config: SendConfig::default(),
            })
            .await
            .unwrap();
    });
    wire_bytes.insert(
        "wire/rpc_req_send_tx_b64_bytes".into(),
        send_req_len.load(Ordering::Relaxed) as u64,
    );
    latency_ns.insert(
        "client/rpc_call_send_tx_b64".into(),
        bench_ns(100, 2_000, || {
            poll_now(async {
                let res = send_client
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

    // getSignatureStatuses (64 signatures)
    let sigs_64: Vec<Signature> = (0..64u8)
        .map(|i| Signature::from_bytes([i + 1; 64]))
        .collect();
    let statuses_vals: Vec<&str> = (0..64)
        .map(|_| {
            r#"{"slot":312345678,"confirmations":10,"err":null,"status":{"Ok":null},"confirmationStatus":"confirmed"}"#
        })
        .collect();
    let statuses_result = format!(
        r#"{{"context":{{"slot":312345678}},"value":[{}]}}"#,
        statuses_vals.join(",")
    )
    .into_bytes();
    let (statuses_t, _) = StaticReplyTransport::new(statuses_result);
    let statuses_client = Client::new(statuses_t, big_limits);
    latency_ns.insert(
        "client/rpc_call_sig_statuses_64".into(),
        bench_ns(30, 300, || {
            poll_now(async {
                let res = statuses_client
                    .call(SignatureStatuses(&sigs_64, None))
                    .await
                    .unwrap();
                black_box(res);
            });
        }),
    );

    // Subscriptions: 100 accountNotification frames
    let ack_frame = r#"{"jsonrpc":"2.0","result":42,"id":1}"#.to_string();
    let note_frame = format!(
        r#"{{"jsonrpc":"2.0","method":"accountNotification","params":{{"result":{{"context":{{"slot":312345678}},"value":{}}},"subscription":42}}}}"#,
        make_account_json(&addr_b58, &b64_1kb, raw_1kb.len())
    );
    let unsub_frame = r#"{"jsonrpc":"2.0","result":true,"id":2}"#.to_string();
    latency_ns.insert(
        "client/subscription_account_notify_100".into(),
        bench_ns(5, 30, || {
            let mut frames = VecDeque::with_capacity(102);
            frames.push_back(ReceivedFrame::Text(ack_frame.clone()));
            for _ in 0..100 {
                frames.push_back(ReceivedFrame::Text(note_frame.clone()));
            }
            frames.push_back(ReceivedFrame::Text(unsub_frame.clone()));
            let mut session = Session::new(
                MemorySubSocket { incoming: frames },
                1,
                SubBudget::default(),
            );
            poll_now(async {
                let sub = session
                    .subscribe(
                        SubAccount(
                            addr,
                            Some(SubAccountConfig {
                                encoding: Some(AccountEncoding::Base64),
                                ..SubAccountConfig::default()
                            }),
                        ),
                        5_000,
                    )
                    .unwrap();
                for _ in 0..100 {
                    let n = std::future::poll_fn(|cx| session.poll_next(&sub, cx, 0, 5_000))
                        .await
                        .unwrap();
                    if let Drain::Notification(note) = n {
                        black_box(note.context.slot);
                    }
                }
                let _ = session.cancel(&sub, 5_000);
            });
        }),
    );

    // 6. Native HTTP loopback server benchmarks (keep-alive + gzip measurement!)
    let (seq_ns, seq_bytes, seq_conns) = rt.block_on(bench_native_http_sequential(addr, 50));
    latency_ns.insert("native/http_seq_50_balance".into(), seq_ns);
    wire_bytes.insert("wire/http_seq_50_total_bytes".into(), seq_bytes);
    network_counts.insert("native/http_seq_50_tcp_conns".into(), seq_conns);

    let (large_ns, large_wire_bytes) =
        rt.block_on(bench_native_http_large_response(&multi_addrs, &addr_b58));
    latency_ns.insert("native/http_large_64kb_response".into(), large_ns);
    wire_bytes.insert("wire/http_large_64kb_resp_bytes".into(), large_wire_bytes);

    let ws_ns = rt.block_on(bench_native_ws_frames(&note_frame, 100));
    latency_ns.insert("native/ws_100_frames".into(), ws_ns);

    let report = BenchReport {
        latency_ns,
        wire_bytes,
        network_counts,
    };
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

async fn bench_native_http_sequential(addr: Address, count: usize) -> (f64, u64, u64) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local_addr = listener.local_addr().unwrap();
    let total_bytes = Arc::new(AtomicUsize::new(0));
    let total_conns = Arc::new(AtomicUsize::new(0));
    let bytes_clone = total_bytes.clone();
    let conns_clone = total_conns.clone();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let _ = socket.set_nodelay(true);
            conns_clone.fetch_add(1, Ordering::Relaxed);
            let bytes_c = bytes_clone.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                loop {
                    let Some((req_bytes, want_close, id)) =
                        read_http_req(&mut socket, &mut buf).await
                    else {
                        break;
                    };
                    bytes_c.fetch_add(req_bytes, Ordering::Relaxed);
                    let body = format!(
                        r#"{{"jsonrpc":"2.0","id":{id},"result":{{"context":{{"slot":312345678}},"value":123456789}}}}"#
                    );
                    let conn_hdr = if want_close { "close" } else { "keep-alive" };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: {conn_hdr}\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    if socket.write_all(resp.as_bytes()).await.is_err() {
                        break;
                    }
                    bytes_c.fetch_add(resp.len(), Ordering::Relaxed);
                    if want_close {
                        break;
                    }
                }
            });
        }
    });

    let endpoint = format!("http://{local_addr}/");
    // Warmup
    {
        let http = NativeHttp::new(&endpoint, HttpConfig::default()).unwrap();
        let client = Client::new(http, Limits::default());
        for _ in 0..5 {
            let _ = client.call(Balance(addr, None)).await.unwrap();
        }
    }

    // Measured runs (median of 5 runs of `count` sequential requests)
    let mut times = Vec::with_capacity(5);
    let mut last_bytes = 0u64;
    let mut last_conns = 0u64;
    for _ in 0..5 {
        total_bytes.store(0, Ordering::Relaxed);
        total_conns.store(0, Ordering::Relaxed);
        let http = NativeHttp::new(&endpoint, HttpConfig::default()).unwrap();
        let client = Client::new(http, Limits::default());
        let start = Instant::now();
        for _ in 0..count {
            let res = client.call(Balance(addr, None)).await.unwrap();
            black_box(res.value);
        }
        times.push(start.elapsed().as_nanos() as f64);
        last_bytes = total_bytes.load(Ordering::Relaxed) as u64;
        last_conns = total_conns.load(Ordering::Relaxed) as u64;
    }
    server.abort();
    times.sort_by(|a, b| a.total_cmp(b));
    (times[times.len() / 2], last_bytes, last_conns)
}

async fn bench_native_http_large_response(addrs: &[Address], owner: &str) -> (f64, u64) {
    let mut raw_acct = vec![0u8; 2048];
    for (i, b) in raw_acct.iter_mut().enumerate() {
        *b = if i < 256 {
            (i % 64) as u8
        } else if i % 8 == 0 {
            (i / 8) as u8
        } else {
            0
        };
    }
    let b64 = STANDARD.encode(&raw_acct);
    let values: Vec<String> = (0..20)
        .map(|_| make_account_json(owner, &b64, raw_acct.len()))
        .collect();
    let payload_suffix = format!(
        r#","result":{{"context":{{"slot":312345678}},"value":[{}]}}}}"#,
        values.join(",")
    );
    let plain_bodies: Arc<Vec<Vec<u8>>> = Arc::new(
        (0..=20u64)
            .map(|id| format!(r#"{{"jsonrpc":"2.0","id":{id}{payload_suffix}"#).into_bytes())
            .collect(),
    );
    let gzip_bodies: Arc<Vec<Vec<u8>>> =
        Arc::new(plain_bodies.iter().map(|p| gzip_bytes(p)).collect());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local_addr = listener.local_addr().unwrap();
    let resp_bytes = Arc::new(AtomicUsize::new(0));
    let resp_bytes_c = resp_bytes.clone();
    let plain_arc = plain_bodies;
    let gzip_arc = gzip_bodies;

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let _ = socket.set_nodelay(true);
            let bc = resp_bytes_c.clone();
            let plain = plain_arc.clone();
            let gz = gzip_arc.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                loop {
                    let Some((_req_len, want_close, id, accepts_gzip)) =
                        read_http_req_ext(&mut socket, &mut buf).await
                    else {
                        break;
                    };
                    let idx = (id as usize).min(plain.len() - 1);
                    let (body, enc_hdr) = if accepts_gzip {
                        (&gz[idx][..], "Content-Encoding: gzip\r\n")
                    } else {
                        (&plain[idx][..], "")
                    };
                    let conn_hdr = if want_close { "close" } else { "keep-alive" };
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{enc_hdr}Connection: {conn_hdr}\r\nContent-Length: {}\r\n\r\n",
                        body.len()
                    );
                    if socket.write_all(head.as_bytes()).await.is_err() {
                        break;
                    }
                    if socket.write_all(body).await.is_err() {
                        break;
                    }
                    bc.store(head.len() + body.len(), Ordering::Relaxed);
                    if want_close {
                        break;
                    }
                }
            });
        }
    });

    let endpoint = format!("http://{local_addr}/");
    let limits = Limits {
        bytes: 1024 * 1024,
        depth: 32,
    };
    let cfg = Some(AccountConfig {
        encoding: Some(AccountEncoding::Base64),
        ..AccountConfig::default()
    });
    let http = NativeHttp::new(&endpoint, HttpConfig::default()).unwrap();
    let client = Client::new(http, limits);

    for _ in 0..3 {
        let _ = client
            .call(MultipleAccounts(addrs.to_vec(), cfg))
            .await
            .unwrap();
    }

    let mut times = Vec::with_capacity(9);
    for _ in 0..9 {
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
    times.sort_by(|a, b| a.total_cmp(b));
    (times[times.len() / 2], wire)
}

async fn bench_native_ws_frames(note_frame: &str, count: usize) -> f64 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local_addr = listener.local_addr().unwrap();
    let frame = note_frame.to_string();

    let server = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let _ = stream.set_nodelay(true);
            let f = frame.clone();
            tokio::spawn(async move {
                let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                for _ in 0..count {
                    if ws.send(WsMessage::Text(f.clone().into())).await.is_err() {
                        break;
                    }
                }
                let _ = ws.close(None).await;
            });
        }
    });

    let endpoint = format!("ws://{local_addr}/");
    {
        let ws = NativeWebSocket::connect(&endpoint, WsConfig::default())
            .await
            .unwrap();
        let mut sub_sock = NativeSubscriptionSocket::from(ws);
        for _ in 0..count {
            let frame = std::future::poll_fn(|cx| sub_sock.poll_receive(cx))
                .await
                .unwrap();
            black_box(frame);
        }
    }

    let mut times = Vec::with_capacity(5);
    for _ in 0..5 {
        let ws = NativeWebSocket::connect(&endpoint, WsConfig::default())
            .await
            .unwrap();
        let mut sub_sock = NativeSubscriptionSocket::from(ws);
        let start = Instant::now();
        for _ in 0..count {
            let frame = std::future::poll_fn(|cx| sub_sock.poll_receive(cx))
                .await
                .unwrap();
            black_box(frame);
        }
        times.push(start.elapsed().as_nanos() as f64);
    }
    server.abort();
    times.sort_by(|a, b| a.total_cmp(b));
    times[times.len() / 2]
}

async fn read_http_req(
    socket: &mut tokio::net::TcpStream,
    buf: &mut Vec<u8>,
) -> Option<(usize, bool, u64)> {
    let (len, close, id, _) = read_http_req_ext(socket, buf).await?;
    Some((len, close, id))
}

async fn read_http_req_ext(
    socket: &mut tokio::net::TcpStream,
    buf: &mut Vec<u8>,
) -> Option<(usize, bool, u64, bool)> {
    buf.clear();
    let mut header_end = None;
    let mut tmp = [0u8; 1024];
    while header_end.is_none() {
        let n = socket.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        header_end = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4);
    }
    let hend = header_end?;
    let head = std::str::from_utf8(&buf[..hend]).ok()?;
    let mut content_len = 0usize;
    let mut want_close = false;
    let mut accepts_gzip = false;
    for line in head.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            content_len = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = lower.strip_prefix("connection:") {
            if v.trim().contains("close") {
                want_close = true;
            }
        } else if let Some(v) = lower.strip_prefix("accept-encoding:")
            && v.contains("gzip")
        {
            accepts_gzip = true;
        }
    }
    while buf.len() < hend + content_len {
        let n = socket.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body = &buf[hend..hend + content_len];
    let id = extract_id(body).unwrap_or(1);
    Some((hend + content_len, want_close, id, accepts_gzip))
}
