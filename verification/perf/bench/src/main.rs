mod client_benches;
mod core_benches;
mod http_server;
mod native_benches;

use serde::Serialize;
use std::{collections::BTreeMap, time::Instant};

const BENCH_SAMPLES: usize = 9;
const WORKER_THREADS: usize = 2;

#[derive(Default, Serialize)]
pub(crate) struct BenchReport {
    pub(crate) latency_ns: BTreeMap<String, f64>,
    pub(crate) wire_bytes: BTreeMap<String, u64>,
    pub(crate) network_counts: BTreeMap<String, u64>,
}

pub(crate) fn median_f64(samples: &mut [f64]) -> f64 {
    samples.sort_by(|left, right| left.total_cmp(right));
    samples[samples.len() / 2]
}

pub(crate) fn bench_ns<F: FnMut()>(warmup_iters: usize, sample_iters: usize, mut func: F) -> f64 {
    for _ in 0..warmup_iters {
        func();
    }

    let mut samples = Vec::with_capacity(BENCH_SAMPLES);

    for _ in 0..BENCH_SAMPLES {
        let start = Instant::now();

        for _ in 0..sample_iters {
            func();
        }

        let elapsed = start.elapsed().as_nanos() as f64 / sample_iters as f64;
        samples.push(elapsed);
    }

    median_f64(&mut samples)
}

pub(crate) fn make_account_json(owner: &str, data_b64: &str, space: usize) -> String {
    format!(
        concat!(
            r#"{{"executable":false,"lamports":1234567890,"owner":"{owner}","#,
            r#""rentEpoch":0,"space":{space},"data":["{data_b64}","base64"]}}"#,
        ),
        owner = owner,
        space = space,
        data_b64 = data_b64,
    )
}

fn main() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WORKER_THREADS)
        .enable_all()
        .build()
        .unwrap();
    let mut report = BenchReport::default();

    let fixtures = core_benches::run_core_benchmarks(&mut report);
    let note_frame = client_benches::run_client_benchmarks(&fixtures, &mut report);
    native_benches::run_native_benchmarks(
        &runtime,
        fixtures.addr,
        &fixtures.multi_addrs,
        &fixtures.addr_b58,
        &note_frame,
        &mut report,
    );

    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
