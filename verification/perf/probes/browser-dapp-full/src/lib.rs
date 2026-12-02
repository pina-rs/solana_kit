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

#[wasm_bindgen]
pub async fn probe_browser_dapp(endpoint: String, dest_str: String) -> Result<String, JsValue> {
    let dest: Address = dest_str
        .parse()
        .map_err(|_| JsValue::from_str("bad addr"))?;
    let mut entropy = BrowserEntropy::new().map_err(|_| JsValue::from_str("entropy"))?;
    let mut seed = [0u8; 32];
    entropy
        .fill(&mut seed)
        .await
        .map_err(|_| JsValue::from_str("fill"))?;
    let kp = Keypair::from_seed(&seed);
    let _discovery =
        WalletDiscovery::start(WalletRegistry::new()).map_err(|_| JsValue::from_str("wallet"))?;
    let pda = find_program_address(&[b"user", kp.address().as_ref()], &dest)
        .map_err(|_| JsValue::from_str("pda"))?;
    let http = BrowserHttp::new(&endpoint, HttpConfig::default())
        .map_err(|_| JsValue::from_str("http"))?;
    let client = Client::new(http, Limits::default());
    let bal = client
        .call(Balance(kp.address(), None))
        .await
        .map_err(|_| JsValue::from_str("bal"))?;
    let bh = client
        .call(LatestBlockhash(None))
        .await
        .map_err(|_| JsValue::from_str("bh"))?;
    let ix = TransferSol {
        amount: bal.value.min(1000),
    }
    .instruction(
        TransferSolAccounts {
            source: kp.address(),
            destination: pda.address(),
        },
        CodecLimits::new(1024, 0),
    )
    .map_err(|_| JsValue::from_str("ix"))?;
    let msg = Message::compile(
        Version::V0,
        kp.address(),
        Lifetime::Blockhash {
            blockhash: bh.value.blockhash,
            last_valid_block_height: bh.value.last_valid_block_height,
        },
        &[ix],
        &[],
    )
    .map_err(|_| JsValue::from_str("compile"))?;
    let tx = Transaction::new(msg)
        .sign(&kp)
        .map_err(|_| JsValue::from_str("sign"))?;
    let wire_bytes = tx.encode(true).map_err(|_| JsValue::from_str("wire"))?;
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
