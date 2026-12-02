#![cfg(all(target_arch = "wasm32", target_os = "unknown"))]

use solana_kit_browser::{BrowserHttp, HttpConfig, keys::BrowserEntropy, wallet::WalletDiscovery};
use solana_kit_client::{
    Client, Limits,
    methods::{
        Balance, LatestBlockhash,
        submission::{SendConfig, SendTransaction, SignedWire, WireEncoding},
    },
};
use solana_kit_core::{
    Address,
    codecs::Limits as CodecLimits,
    crypto::{Entropy, Keypair, find_program_address},
    transaction::{Lifetime, Message, Transaction, Version},
};
use solana_kit_system::{TransferSol, TransferSolAccounts};
use solana_kit_wallet::WalletRegistry;
use wasm_bindgen::prelude::*;

const MAX_TRANSFER_LAMPORTS: u64 = 1000;
const CODEC_BYTE_LIMIT: usize = 1024;

#[inline]
async fn generate_keypair() -> Result<Keypair, JsValue> {
    let mut entropy = BrowserEntropy::new().map_err(|_| JsValue::from_str("entropy"))?;
    let mut seed = [0u8; 32];
    entropy
        .fill(&mut seed)
        .await
        .map_err(|_| JsValue::from_str("fill"))?;

    Ok(Keypair::from_seed(&seed))
}

#[inline]
fn build_signed_wire(
    keypair: &Keypair,
    destination: Address,
    balance: u64,
    lifetime: Lifetime,
) -> Result<Vec<u8>, JsValue> {
    let instruction = TransferSol {
        amount: balance.min(MAX_TRANSFER_LAMPORTS),
    }
    .instruction(
        TransferSolAccounts {
            source: keypair.address(),
            destination,
        },
        CodecLimits::new(CODEC_BYTE_LIMIT, 0),
    )
    .map_err(|_| JsValue::from_str("ix"))?;

    let message = Message::compile(
        Version::V0,
        keypair.address(),
        lifetime,
        &[instruction],
        &[],
    )
    .map_err(|_| JsValue::from_str("compile"))?;
    let transaction = Transaction::new(message)
        .sign(keypair)
        .map_err(|_| JsValue::from_str("sign"))?;

    transaction
        .encode(true)
        .map_err(|_| JsValue::from_str("wire"))
}

#[wasm_bindgen]
pub async fn probe_browser_dapp(endpoint: String, dest_str: String) -> Result<String, JsValue> {
    let dest: Address = dest_str
        .parse()
        .map_err(|_| JsValue::from_str("bad addr"))?;
    let keypair = generate_keypair().await?;
    let _discovery =
        WalletDiscovery::start(WalletRegistry::new()).map_err(|_| JsValue::from_str("wallet"))?;
    let pda = find_program_address(&[b"user", keypair.address().as_ref()], &dest)
        .map_err(|_| JsValue::from_str("pda"))?;

    let http = BrowserHttp::new(&endpoint, HttpConfig::default())
        .map_err(|_| JsValue::from_str("http"))?;
    let client = Client::new(http, Limits::default());
    let balance = client
        .call(Balance(keypair.address(), None))
        .await
        .map_err(|_| JsValue::from_str("bal"))?;
    let blockhash = client
        .call(LatestBlockhash(None))
        .await
        .map_err(|_| JsValue::from_str("bh"))?;

    let lifetime = Lifetime::Blockhash {
        blockhash: blockhash.value.blockhash,
        last_valid_block_height: blockhash.value.last_valid_block_height,
    };
    let wire_bytes = build_signed_wire(&keypair, pda.address(), balance.value, lifetime)?;
    let signed_wire = SignedWire::new(&wire_bytes).map_err(|_| JsValue::from_str("signed"))?;
    let ack = client
        .call(SendTransaction {
            wire: signed_wire,
            encoding: WireEncoding::Base64,
            config: SendConfig::default(),
        })
        .await
        .map_err(|_| JsValue::from_str("send"))?;

    Ok(ack.to_string())
}
