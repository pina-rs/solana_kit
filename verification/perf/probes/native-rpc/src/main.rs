use solana_kit_client::{
    Client, Limits,
    methods::{
        Balance, LatestBlockhash,
        accounts::{AccountConfig, AccountEncoding, AccountInfoWithConfig},
    },
};
use solana_kit_core::Address;
use solana_kit_native::{HttpConfig, NativeHttp};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let endpoint = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "http://127.0.0.1:8899".to_string());
    let http = NativeHttp::new(&endpoint, HttpConfig::default()).unwrap();
    let client = Client::new(http, Limits::default());
    let addr: Address = "11111111111111111111111111111111".parse().unwrap();
    let _ = client.call(Balance(addr, None)).await;
    let _ = client.call(LatestBlockhash(None)).await;
    let _ = client
        .call(AccountInfoWithConfig(
            addr,
            Some(AccountConfig {
                encoding: Some(AccountEncoding::Base64),
                ..AccountConfig::default()
            }),
        ))
        .await;
}
