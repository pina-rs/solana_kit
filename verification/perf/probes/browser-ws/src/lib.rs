#![cfg(all(target_arch = "wasm32", target_os = "unknown"))]

use solana_kit_browser::{BrowserSubscriptionSocket, BrowserWebSocket, WsConfig};
use solana_kit_client::subscriptions::{Account, Budget, Drain, Session};
use solana_kit_core::Address;
use wasm_bindgen::prelude::*;

const SUBSCRIPTION_DEADLINE_MS: u64 = 5_000;

#[wasm_bindgen]
pub async fn probe_browser_ws(endpoint: String, addr_str: String) -> Result<u64, JsValue> {
    let address: Address = addr_str
        .parse()
        .map_err(|_| JsValue::from_str("bad addr"))?;
    let socket = BrowserWebSocket::connect(&endpoint, WsConfig::default())
        .await
        .map_err(|_| JsValue::from_str("ws connect"))?;
    let mut session = Session::new(
        BrowserSubscriptionSocket::from(socket),
        1,
        Budget::default(),
    );

    let sub = session
        .subscribe(Account(address, None), SUBSCRIPTION_DEADLINE_MS)
        .map_err(|_| JsValue::from_str("sub"))?;
    let slot = std::future::poll_fn(|cx| session.poll_next(&sub, cx, 0, SUBSCRIPTION_DEADLINE_MS))
        .await
        .map_err(|_| JsValue::from_str("next"))?;

    let value = match slot {
        Drain::Notification(note) => note.context.slot,
        _ => 0,
    };

    let _ = std::future::poll_fn(|cx| session.poll_shutdown(cx)).await;
    Ok(value)
}
