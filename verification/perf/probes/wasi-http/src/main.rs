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
    let address: Address = "11111111111111111111111111111111".parse().unwrap();
    let total = reactor.block_on(async {
        let balance = client.call(Balance(address, None)).await;
        let blockhash = client.call(LatestBlockhash(None)).await;

        balance.map_or(0, |reply| reply.value)
            + blockhash.map_or(0, |reply| reply.value.last_valid_block_height)
    });
    let _ = std::hint::black_box(total);
}

#[cfg(not(all(target_os = "wasi", target_env = "p2")))]
fn main() {}
