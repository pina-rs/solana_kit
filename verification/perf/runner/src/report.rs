use crate::PerfSnapshot;
use std::fmt::Write as _;

const PERCENT_SCALE: f64 = 100.0;
const NS_PER_MS: f64 = 1_000_000.0;
const NS_PER_US: f64 = 1_000.0;

fn format_delta_u64(curr: u64, base: Option<u64>) -> String {
    let Some(base) = base else {
        return "-".into();
    };

    let diff = curr as i64 - base as i64;
    let pct = if base == 0 {
        0.0
    } else {
        (diff as f64 / base as f64) * PERCENT_SCALE
    };

    format!("{diff:+} ({pct:+.1}%)")
}

fn format_delta_f64(curr: f64, base: Option<f64>) -> String {
    let Some(base) = base else {
        return "-".into();
    };

    let pct = if base == 0.0 {
        0.0
    } else {
        ((curr - base) / base) * PERCENT_SCALE
    };

    format!("{pct:+.1}%")
}

fn format_human_latency(nanos: f64) -> String {
    if nanos >= NS_PER_MS {
        format!("{:.2} ms", nanos / NS_PER_MS)
    } else if nanos >= NS_PER_US {
        format!("{:.2} µs", nanos / NS_PER_US)
    } else {
        format!("{nanos:.1} ns")
    }
}

fn write_bundle_table(out: &mut String, snap: &PerfSnapshot, baseline: Option<&PerfSnapshot>) {
    let _ = writeln!(out, "## Bundle Sizes Across Ecosystems\n");
    let _ = writeln!(
        out,
        concat!(
            "| Probe | Ecosystem | Raw (B) | wasm-opt (B) | Gzip-9 (B) ",
            "| Brotli-11 (B) | Brotli Δ | Code (B) | Code Δ | Data (B) |",
        )
    );
    let _ = writeln!(out, "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|");

    for (id, metrics) in &snap.bundles {
        let base = baseline.and_then(|base_snap| base_snap.bundles.get(id));
        let base_br = base.map(|entry| entry.brotli_bytes);
        let base_code = base.and_then(|entry| entry.wasm_code_bytes);

        let opt_s = metrics
            .wasm_opt_bytes
            .map_or("-".into(), |val| val.to_string());
        let code_s = metrics
            .wasm_code_bytes
            .map_or("-".into(), |val| val.to_string());
        let code_delta = metrics
            .wasm_code_bytes
            .map_or("-".into(), |val| format_delta_u64(val, base_code));
        let data_s = metrics
            .wasm_data_bytes
            .map_or("-".into(), |val| val.to_string());

        let _ = writeln!(
            out,
            "| `{id}` | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            metrics.ecosystem,
            metrics.raw_bytes,
            opt_s,
            metrics.gzip_bytes,
            metrics.brotli_bytes,
            format_delta_u64(metrics.brotli_bytes, base_br),
            code_s,
            code_delta,
            data_s,
        );
    }
}

fn write_transfer_table(out: &mut String, snap: &PerfSnapshot, baseline: Option<&PerfSnapshot>) {
    if snap.wire_bytes.is_empty() {
        return;
    }

    let _ = writeln!(out, "\n## Bytes Transferred & Connection Counts\n");
    let _ = writeln!(out, "| Metric | Value | Δ vs Baseline |");
    let _ = writeln!(out, "|---|---:|---:|");

    for (key, value) in &snap.wire_bytes {
        let base = baseline
            .and_then(|base_snap| base_snap.wire_bytes.get(key))
            .copied();
        let _ = writeln!(
            out,
            "| `{key}` | {value} B | {} |",
            format_delta_u64(*value, base)
        );
    }

    for (key, value) in &snap.network_counts {
        let base = baseline
            .and_then(|base_snap| base_snap.network_counts.get(key))
            .copied();
        let _ = writeln!(
            out,
            "| `{key}` | {value} | {} |",
            format_delta_u64(*value, base)
        );
    }
}

fn write_latency_table(out: &mut String, snap: &PerfSnapshot, baseline: Option<&PerfSnapshot>) {
    if snap.latency_ns.is_empty() {
        return;
    }

    let _ = writeln!(out, "\n## Latency Benchmarks\n");
    let _ = writeln!(out, "| Benchmark | Latency | Δ vs Baseline |");
    let _ = writeln!(out, "|---|---:|---:|");

    for (key, value) in &snap.latency_ns {
        let base = baseline
            .and_then(|base_snap| base_snap.latency_ns.get(key))
            .copied();
        let human = format_human_latency(*value);
        let _ = writeln!(
            out,
            "| `{key}` | {human} | {} |",
            format_delta_f64(*value, base)
        );
    }
}

pub(crate) fn format_markdown(snap: &PerfSnapshot, baseline: Option<&PerfSnapshot>) -> String {
    let mut out = String::new();
    write_bundle_table(&mut out, snap, baseline);
    write_transfer_table(&mut out, snap, baseline);
    write_latency_table(&mut out, snap, baseline);

    out
}
