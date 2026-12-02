use crate::{BenchReport, bench_ns};
use base64::{Engine, engine::general_purpose::STANDARD};
use solana_kit_core::{
    AccountMeta, AccountRole, Address, Hash, Instruction, Signature,
    codecs::{Base64 as Base64Codec, Decoder, Encoder, Limits as CodecLimits, Writer},
    compare_addresses,
    crypto::{Keypair, find_program_address, hash, verify},
    transaction::{Lifetime, LookupTable, Message, Transaction, Version},
};
use solana_kit_system::{TransferSol, TransferSolAccounts};
use std::hint::black_box;

const ADDR_SAMPLE_BYTES: [u8; 32] = [
    0x06, 0x9b, 0x88, 0x57, 0xfe, 0xab, 0x81, 0x84, 0xfb, 0x68, 0x7f, 0x63, 0x46, 0x18, 0xc0, 0x35,
    0xda, 0xc4, 0x39, 0xdc, 0x1a, 0xeb, 0x3b, 0x55, 0x98, 0xa0, 0xf0, 0x00, 0x00, 0x00, 0x00, 0x01,
];
const ADDR2_FILL: u8 = 0x42;
const KEYPAIR_SEED_FILL: u8 = 0x11;
const BLOCKHASH_FILL: u8 = 0xaa;
const PROG_V0_FILL: u8 = 0x77;

const TABLE1_ADDR_FILL: u8 = 0xee;
const TABLE2_ADDR_FILL: u8 = 0xef;
const SHA_FILL: u8 = 0x5a;
const SHA_PAYLOAD_LEN: usize = 256;

const LEGACY_IX_COUNT: u8 = 3;
const LEGACY_BASE_LAMPORTS: u64 = 1000;
const LEGACY_DEST_OFFSET: u8 = 10;
const CODEC_IX_LIMIT: usize = 1024;
const LAST_VALID_BLOCK_HEIGHT: u64 = 1_000_000;

const ALT_SIZE: u8 = 32;
const TABLE1_SEED_OFFSET: u8 = 100;
const TABLE2_SEED_OFFSET: u8 = 150;
const V0_ACCOUNT_CAPACITY: usize = 20;
const V0_WRITABLE_COUNT: usize = 9;
const V0_READONLY_COUNT: usize = 10;
const V0_IX_DATA: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

const RAW_4KB_LEN: usize = 4096;
const RAW_4KB_MOD: usize = 251;
const RAW_1KB_LEN: usize = 1024;
const RAW_1KB_MOD: usize = 199;
const BASE64_DECODE_LIMIT: usize = 8192;
const MULTI_ACCOUNT_COUNT: u8 = 20;

const WARMUP_FAST: usize = 500;
const WARMUP_MEDIUM: usize = 200;
const WARMUP_SLOW: usize = 100;
const WARMUP_CRYPTO: usize = 50;

const ITERS_20K: usize = 20_000;
const ITERS_10K: usize = 10_000;
const ITERS_5K: usize = 5_000;
const ITERS_2K: usize = 2_000;
const ITERS_1K: usize = 1_000;
const ITERS_500: usize = 500;

pub(crate) struct CoreFixtures {
    pub(crate) addr: Address,
    pub(crate) addr_b58: String,
    pub(crate) addr2: Address,
    pub(crate) keypair: Keypair,
    pub(crate) payer: Address,
    pub(crate) sig: Signature,
    pub(crate) sig_b58: String,
    pub(crate) prog_v0: Address,
    pub(crate) raw_4kb: Vec<u8>,
    pub(crate) b64_4kb: String,
    pub(crate) raw_1kb: Vec<u8>,
    pub(crate) b64_1kb: String,
    pub(crate) multi_addrs: Vec<Address>,
    pub(crate) tx_sig: Signature,
    pub(crate) tx_wire: Vec<u8>,
}

struct TxFixtures {
    lifetime: Lifetime,
    ix_legacy: Vec<Instruction>,
    tables: Vec<LookupTable>,
    ix_v0: Vec<Instruction>,
    compiled_v0: Message,
    signed_tx: Transaction,
    tx_sig: Signature,
    tx_wire: Vec<u8>,
}

fn build_legacy_instructions(payer: Address) -> Vec<Instruction> {
    (0..LEGACY_IX_COUNT)
        .map(|idx| {
            TransferSol {
                amount: LEGACY_BASE_LAMPORTS + u64::from(idx),
            }
            .instruction(
                TransferSolAccounts {
                    source: payer,
                    destination: Address::from_bytes([idx + LEGACY_DEST_OFFSET; 32]),
                },
                CodecLimits::new(CODEC_IX_LIMIT, 0),
            )
            .unwrap()
        })
        .collect()
}

fn build_v0_instructions(
    payer: Address,
    prog_v0: Address,
    table1_addrs: &[Address],
    table2_addrs: &[Address],
) -> Vec<Instruction> {
    let mut accounts = Vec::with_capacity(V0_ACCOUNT_CAPACITY);
    accounts.push(AccountMeta {
        address: payer,
        role: AccountRole::WritableSigner,
    });

    for &address in table1_addrs.iter().take(V0_WRITABLE_COUNT) {
        accounts.push(AccountMeta {
            address,
            role: AccountRole::Writable,
        });
    }

    for &address in table2_addrs.iter().take(V0_READONLY_COUNT) {
        accounts.push(AccountMeta {
            address,
            role: AccountRole::Readonly,
        });
    }

    vec![Instruction {
        program_address: prog_v0,
        accounts,
        data: V0_IX_DATA.to_vec(),
    }]
}

fn build_tx_fixtures(keypair: &Keypair, blockhash: Hash, prog_v0: Address) -> TxFixtures {
    let payer = keypair.address();
    let ix_legacy = build_legacy_instructions(payer);
    let lifetime = Lifetime::Blockhash {
        blockhash,
        last_valid_block_height: LAST_VALID_BLOCK_HEIGHT,
    };

    let table1_addrs: Vec<Address> = (0..ALT_SIZE)
        .map(|idx| Address::from_bytes([TABLE1_SEED_OFFSET + idx; 32]))
        .collect();
    let table2_addrs: Vec<Address> = (0..ALT_SIZE)
        .map(|idx| Address::from_bytes([TABLE2_SEED_OFFSET + idx; 32]))
        .collect();
    let tables = vec![
        LookupTable {
            address: Address::from_bytes([TABLE1_ADDR_FILL; 32]),
            addresses: table1_addrs.clone(),
        },
        LookupTable {
            address: Address::from_bytes([TABLE2_ADDR_FILL; 32]),
            addresses: table2_addrs.clone(),
        },
    ];

    let ix_v0 = build_v0_instructions(payer, prog_v0, &table1_addrs, &table2_addrs);
    let compiled_v0 = Message::compile(Version::V0, payer, lifetime, &ix_v0, &tables).unwrap();
    let signed_tx = Transaction::new(compiled_v0.clone()).sign(keypair).unwrap();
    let tx_sig = signed_tx.signatures()[0].unwrap();
    let tx_wire = signed_tx.encode(true).unwrap();

    TxFixtures {
        lifetime,
        ix_legacy,
        tables,
        ix_v0,
        compiled_v0,
        signed_tx,
        tx_sig,
        tx_wire,
    }
}

fn bench_base58_and_collation(fixtures: &CoreFixtures, report: &mut BenchReport) {
    report.latency_ns.insert(
        "core/address_parse".into(),
        bench_ns(WARMUP_FAST, ITERS_20K, || {
            let parsed: Address = black_box(&fixtures.addr_b58).parse().unwrap();
            black_box(parsed);
        }),
    );
    report.latency_ns.insert(
        "core/address_display".into(),
        bench_ns(WARMUP_FAST, ITERS_20K, || {
            let text = black_box(&fixtures.addr).to_string();
            black_box(text);
        }),
    );
    report.latency_ns.insert(
        "core/signature_parse".into(),
        bench_ns(WARMUP_FAST, ITERS_10K, || {
            let parsed: Signature = black_box(&fixtures.sig_b58).parse().unwrap();
            black_box(parsed);
        }),
    );
    report.latency_ns.insert(
        "core/signature_display".into(),
        bench_ns(WARMUP_FAST, ITERS_10K, || {
            let text = black_box(&fixtures.sig).to_string();
            black_box(text);
        }),
    );
    report.latency_ns.insert(
        "core/address_compare".into(),
        bench_ns(WARMUP_FAST, ITERS_20K, || {
            black_box(compare_addresses(
                black_box(&fixtures.addr),
                black_box(&fixtures.addr2),
            ));
        }),
    );
}

fn bench_tx_compile(payer: Address, tx_fx: &TxFixtures, report: &mut BenchReport) {
    report.latency_ns.insert(
        "core/tx_compile_legacy".into(),
        bench_ns(WARMUP_MEDIUM, ITERS_2K, || {
            let msg = Message::compile(
                Version::Legacy,
                payer,
                tx_fx.lifetime,
                black_box(&tx_fx.ix_legacy),
                &[],
            )
            .unwrap();
            black_box(msg);
        }),
    );
    report.latency_ns.insert(
        "core/tx_compile_v0_alt".into(),
        bench_ns(WARMUP_SLOW, ITERS_1K, || {
            let msg = Message::compile(
                Version::V0,
                payer,
                tx_fx.lifetime,
                black_box(&tx_fx.ix_v0),
                black_box(&tx_fx.tables),
            )
            .unwrap();
            black_box(msg);
        }),
    );
}

fn bench_tx_wire_and_decompile(tx_fx: &TxFixtures, report: &mut BenchReport) {
    report
        .wire_bytes
        .insert("wire/tx_v0_alt_bytes".into(), tx_fx.tx_wire.len() as u64);

    report.latency_ns.insert(
        "core/tx_wire_encode".into(),
        bench_ns(WARMUP_FAST, ITERS_10K, || {
            let wire = black_box(&tx_fx.signed_tx).encode(true).unwrap();
            black_box(wire);
        }),
    );
    report.latency_ns.insert(
        "core/tx_wire_decode".into(),
        bench_ns(WARMUP_FAST, ITERS_5K, || {
            let decoded = Transaction::decode(black_box(&tx_fx.tx_wire)).unwrap();
            black_box(decoded);
        }),
    );
    report.latency_ns.insert(
        "core/tx_decompile_v0".into(),
        bench_ns(WARMUP_MEDIUM, ITERS_5K, || {
            let decompiled = black_box(&tx_fx.compiled_v0)
                .decompile(black_box(&tx_fx.tables))
                .unwrap();
            black_box(decompiled);
        }),
    );
}

fn bench_crypto_and_pda(fixtures: &CoreFixtures, report: &mut BenchReport) {
    let sha_payload = [SHA_FILL; SHA_PAYLOAD_LEN];

    report.latency_ns.insert(
        "core/crypto_sha256_256b".into(),
        bench_ns(WARMUP_FAST, ITERS_20K, || {
            let digest = hash(&[b"prefix", black_box(&sha_payload), b"suffix"]);
            black_box(digest);
        }),
    );
    report.latency_ns.insert(
        "core/pda_find_program_address".into(),
        bench_ns(WARMUP_CRYPTO, ITERS_500, || {
            let pda = find_program_address(
                &[b"metadata", black_box(fixtures.addr.as_ref()), b"edition"],
                black_box(&fixtures.prog_v0),
            )
            .unwrap();
            black_box(pda);
        }),
    );
    report.latency_ns.insert(
        "core/crypto_ed25519_sign".into(),
        bench_ns(WARMUP_CRYPTO, ITERS_500, || {
            let signed = fixtures.keypair.sign(black_box(&sha_payload));
            black_box(signed);
        }),
    );

    let sig_for_verify = fixtures.keypair.sign(&sha_payload);
    report.latency_ns.insert(
        "core/crypto_ed25519_verify".into(),
        bench_ns(WARMUP_CRYPTO, ITERS_500, || {
            verify(&fixtures.payer, black_box(&sha_payload), &sig_for_verify).unwrap();
        }),
    );
}

fn bench_codecs(fixtures: &CoreFixtures, report: &mut BenchReport) {
    report.latency_ns.insert(
        "core/codec_base64_encode_4kb".into(),
        bench_ns(WARMUP_SLOW, ITERS_2K, || {
            let mut out = vec![0u8; RAW_4KB_LEN];
            let mut writer = Writer::new(&mut out);
            Base64Codec
                .write(black_box(&fixtures.b64_4kb), &mut writer)
                .unwrap();
            black_box(writer.position());
        }),
    );
    report.latency_ns.insert(
        "core/codec_base64_decode_4kb".into(),
        bench_ns(WARMUP_SLOW, ITERS_2K, || {
            let limits = CodecLimits::new(BASE64_DECODE_LIMIT, BASE64_DECODE_LIMIT);
            let (decoded, _) = Base64Codec
                .decode_prefix(black_box(&fixtures.raw_4kb), 0, limits)
                .unwrap();
            black_box(decoded);
        }),
    );
}

pub(crate) fn run_core_benchmarks(report: &mut BenchReport) -> CoreFixtures {
    let addr = Address::from_bytes(ADDR_SAMPLE_BYTES);
    let addr_b58 = addr.to_string();
    let addr2 = Address::from_bytes([ADDR2_FILL; 32]);
    let keypair = Keypair::from_seed(&[KEYPAIR_SEED_FILL; 32]);

    let payer = keypair.address();
    let sig = keypair.sign(b"solana-kit-benchmark-payload");
    let sig_b58 = sig.to_string();
    let blockhash = Hash::from_bytes([BLOCKHASH_FILL; 32]);
    let prog_v0 = Address::from_bytes([PROG_V0_FILL; 32]);

    let raw_4kb: Vec<u8> = (0..RAW_4KB_LEN)
        .map(|idx| (idx % RAW_4KB_MOD) as u8)
        .collect();
    let b64_4kb = STANDARD.encode(&raw_4kb);
    let raw_1kb: Vec<u8> = (0..RAW_1KB_LEN)
        .map(|idx| (idx % RAW_1KB_MOD) as u8)
        .collect();
    let b64_1kb = STANDARD.encode(&raw_1kb);
    let multi_addrs: Vec<Address> = (0..MULTI_ACCOUNT_COUNT)
        .map(|idx| Address::from_bytes([idx + 1; 32]))
        .collect();

    let tx_fx = build_tx_fixtures(&keypair, blockhash, prog_v0);
    let fixtures = CoreFixtures {
        addr,
        addr_b58,
        addr2,
        keypair,
        payer,
        sig,
        sig_b58,
        prog_v0,
        raw_4kb,
        b64_4kb,
        raw_1kb,
        b64_1kb,
        multi_addrs,
        tx_sig: tx_fx.tx_sig,
        tx_wire: tx_fx.tx_wire.clone(),
    };

    bench_base58_and_collation(&fixtures, report);
    bench_tx_compile(fixtures.payer, &tx_fx, report);
    bench_tx_wire_and_decompile(&tx_fx, report);
    bench_crypto_and_pda(&fixtures, report);
    bench_codecs(&fixtures, report);

    fixtures
}
