#[cfg(all(target_os = "wasi", target_env = "p2"))]
fn main() {
    use solana_kit_client::{
        Client, Limits,
        methods::{Balance, LatestBlockhash},
    };
    use solana_kit_core::Address;
    use solana_kit_wasi::{Reactor, WasiHttp};
    use std::time::Duration;

    let reactor = Reactor::default();
    let http = WasiHttp::new(
        reactor.clone(),
        "https://api.mainnet-beta.solana.com",
        Duration::from_secs(10),
        Vec::new(),
    )
    .unwrap();
    let client = Client::new(http, Limits::default());
    let addr: Address = "11111111111111111111111111111111".parse().unwrap();
    let _bal = client.call(Balance(addr, None));
    let _bh = client.call(LatestBlockhash(None));
    let _ = reactor.drive();
}

#[cfg(not(all(target_os = "wasi", target_env = "p2")))]
fn main() {}
