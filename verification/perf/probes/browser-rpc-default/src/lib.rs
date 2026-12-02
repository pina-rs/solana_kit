#![cfg(all(target_arch = "wasm32", target_os = "unknown"))]

use solana_kit_browser::{BrowserHttp, HttpConfig};
use solana_kit_client::{
    Client, Limits,
    methods::{
        Balance, LatestBlockhash,
        accounts::{AccountConfig, AccountEncoding, AccountInfoWithConfig},
    },
};
use solana_kit_core::Address;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub async fn probe_browser_rpc(endpoint: String, addr_str: String) -> Result<u64, JsValue> {
    let address: Address = addr_str
        .parse()
        .map_err(|_| JsValue::from_str("bad addr"))?;
    let http = BrowserHttp::new(&endpoint, HttpConfig::default())
        .map_err(|_| JsValue::from_str("bad http"))?;
    let client = Client::new(http, Limits::default());
    let bal = client
        .call(Balance(address, None))
        .await
        .map_err(|_| JsValue::from_str("rpc"))?;
    let bh = client
        .call(LatestBlockhash(None))
        .await
        .map_err(|_| JsValue::from_str("rpc"))?;
    let acc = client
        .call(AccountInfoWithConfig(
            address,
            Some(AccountConfig {
                encoding: Some(AccountEncoding::Base64),
                ..AccountConfig::default()
            }),
        ))
        .await
        .map_err(|_| JsValue::from_str("rpc"))?;
    Ok(bal.value ^ bh.value.last_valid_block_height ^ acc.context.slot)
}
