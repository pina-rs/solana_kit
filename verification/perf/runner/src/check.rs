use crate::{BundleMetrics, PerfSnapshot};
use anyhow::{Result, bail};

const BUNDLE_GROWTH_FACTOR: f64 = 1.02;
const BUNDLE_EXTRA_BYTES: u64 = 512;
const BROTLI_EXTRA_BYTES: u64 = 256;
const WIRE_GROWTH_FACTOR: f64 = 1.01;
const WIRE_EXTRA_BYTES: u64 = 16;
const LATENCY_FLOOR_NS: f64 = 50.0;
const PERCENT_SCALE: f64 = 100.0;

fn byte_budget(base: u64, growth_factor: f64, extra_bytes: u64) -> u64 {
    (base as f64 * growth_factor) as u64 + extra_bytes
}

fn check_optional_bundle_metric(
    id: &str,
    label: &str,
    curr: Option<u64>,
    base: Option<u64>,
    failures: &mut Vec<String>,
) {
    let (Some(curr_val), Some(base_val)) = (curr, base) else {
        return;
    };

    let limit = byte_budget(base_val, BUNDLE_GROWTH_FACTOR, BUNDLE_EXTRA_BYTES);

    if curr_val > limit {
        failures.push(format!(
            "bundle {id} {label} regressed: {curr_val} > budget {limit} (baseline {base_val})"
        ));
    }
}

fn check_bundle_entry(
    id: &str,
    curr: &BundleMetrics,
    base: &BundleMetrics,
    failures: &mut Vec<String>,
) {
    let raw_limit = byte_budget(base.raw_bytes, BUNDLE_GROWTH_FACTOR, BUNDLE_EXTRA_BYTES);
    let br_limit = byte_budget(base.brotli_bytes, BUNDLE_GROWTH_FACTOR, BROTLI_EXTRA_BYTES);

    if curr.raw_bytes > raw_limit {
        failures.push(format!(
            "bundle {id} raw bytes regressed: {} > budget {} (baseline {})",
            curr.raw_bytes, raw_limit, base.raw_bytes
        ));
    }

    if curr.brotli_bytes > br_limit {
        failures.push(format!(
            "bundle {id} brotli bytes regressed: {} > budget {} (baseline {})",
            curr.brotli_bytes, br_limit, base.brotli_bytes
        ));
    }

    check_optional_bundle_metric(
        id,
        "wasm-opt bytes",
        curr.wasm_opt_bytes,
        base.wasm_opt_bytes,
        failures,
    );
    check_optional_bundle_metric(
        id,
        "WASM code bytes",
        curr.wasm_code_bytes,
        base.wasm_code_bytes,
        failures,
    );
}

fn check_bundle_regressions(
    snap: &PerfSnapshot,
    baseline: &PerfSnapshot,
    only_probes: Option<&[String]>,
    failures: &mut Vec<String>,
) {
    // Strict bundle size guard: max +2% or +512 bytes over baseline (including WASM code section)
    for (id, base) in &baseline.bundles {
        if let Some(selected) = only_probes
            && !selected.iter().any(|probe| probe == id)
        {
            continue;
        }

        let Some(curr) = snap.bundles.get(id) else {
            failures.push(format!("bundle {id} missing from current snapshot"));

            continue;
        };

        check_bundle_entry(id, curr, base, failures);
    }
}

fn check_wire_regressions(
    snap: &PerfSnapshot,
    baseline: &PerfSnapshot,
    failures: &mut Vec<String>,
) {
    // Strict wire bytes guard: 0% regression allowed on deterministic wire metrics
    // (+1% for gzip variance)
    for (key, &base) in &baseline.wire_bytes {
        let Some(&curr) = snap.wire_bytes.get(key) else {
            failures.push(format!("wire metric {key} missing from current snapshot"));

            continue;
        };

        let limit = byte_budget(base, WIRE_GROWTH_FACTOR, WIRE_EXTRA_BYTES);

        if curr > limit {
            failures.push(format!(
                "wire metric {key} regressed: {curr} > budget {limit} (baseline {base})"
            ));
        }
    }
}

fn check_network_regressions(
    snap: &PerfSnapshot,
    baseline: &PerfSnapshot,
    failures: &mut Vec<String>,
) {
    for (key, &base) in &baseline.network_counts {
        let Some(&curr) = snap.network_counts.get(key) else {
            failures.push(format!("network count {key} missing from current snapshot"));

            continue;
        };

        if curr > base {
            failures.push(format!(
                "network count {key} regressed: {curr} > baseline {base}"
            ));
        }
    }
}

fn check_latency_regressions(
    snap: &PerfSnapshot,
    baseline: &PerfSnapshot,
    latency_tolerance: f64,
    failures: &mut Vec<String>,
) {
    // Latency guard with configurable tolerance for shared CI runners.
    let mult = 1.0 + (latency_tolerance / PERCENT_SCALE);

    for (key, &base) in &baseline.latency_ns {
        let Some(&curr) = snap.latency_ns.get(key) else {
            failures.push(format!("latency {key} missing from current snapshot"));

            continue;
        };

        let limit = base * mult + LATENCY_FLOOR_NS;

        if curr > limit {
            failures.push(format!(
                "latency {key} regressed: {curr:.1}ns > budget {limit:.1}ns (baseline {base:.1}ns)"
            ));
        }
    }
}

pub(crate) fn check_regressions(
    snap: &PerfSnapshot,
    baseline: &PerfSnapshot,
    options: &crate::CliOptions,
) -> Result<()> {
    let mut failures = Vec::new();

    if !options.bench_only {
        check_bundle_regressions(
            snap,
            baseline,
            options.only_probes.as_deref(),
            &mut failures,
        );
    }

    if !options.bundles_only {
        check_wire_regressions(snap, baseline, &mut failures);
        check_network_regressions(snap, baseline, &mut failures);
        check_latency_regressions(snap, baseline, options.latency_tolerance, &mut failures);
    }

    if failures.is_empty() {
        return Ok(());
    }

    for failure in &failures {
        eprintln!("REGRESSION: {failure}");
    }

    bail!("{} performance regression(s) detected", failures.len());
}
