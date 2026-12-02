use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use wasmparser::{Name, NameSectionReader, Parser, Payload};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BundleMetrics {
    ecosystem: String,
    target: String,
    raw_bytes: u64,
    wasm_opt_bytes: Option<u64>,
    gzip_bytes: u64,
    brotli_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    wasm_code_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    wasm_data_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    wasm_functions: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BenchReport {
    latency_ns: BTreeMap<String, f64>,
    wire_bytes: BTreeMap<String, u64>,
    network_counts: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PerfSnapshot {
    bundles: BTreeMap<String, BundleMetrics>,
    latency_ns: BTreeMap<String, f64>,
    wire_bytes: BTreeMap<String, u64>,
    network_counts: BTreeMap<String, u64>,
}

struct ProbeSpec {
    id: &'static str,
    ecosystem: &'static str,
    package: &'static str,
    target: Option<&'static str>,
    artifact_rel: &'static str,
    is_wasm: bool,
    wasm_opt_supported: bool,
}

const PROBES: &[ProbeSpec] = &[
    ProbeSpec {
        id: "core_portable",
        ecosystem: "portable-wasm",
        package: "perf_probe_core_portable",
        target: Some("wasm32-unknown-unknown"),
        artifact_rel: "wasm32-unknown-unknown/wasm-size/perf_probe_core_portable.wasm",
        is_wasm: true,
        wasm_opt_supported: true,
    },
    ProbeSpec {
        id: "core_crypto",
        ecosystem: "portable-wasm",
        package: "perf_probe_core_crypto",
        target: Some("wasm32-unknown-unknown"),
        artifact_rel: "wasm32-unknown-unknown/wasm-size/perf_probe_core_crypto.wasm",
        is_wasm: true,
        wasm_opt_supported: true,
    },
    ProbeSpec {
        id: "browser_rpc_min",
        ecosystem: "browser-wasm",
        package: "perf_probe_browser_rpc_min",
        target: Some("wasm32-unknown-unknown"),
        artifact_rel: "wasm32-unknown-unknown/wasm-size/perf_probe_browser_rpc_min.wasm",
        is_wasm: true,
        wasm_opt_supported: true,
    },
    ProbeSpec {
        id: "browser_rpc_default",
        ecosystem: "browser-wasm",
        package: "perf_probe_browser_rpc_default",
        target: Some("wasm32-unknown-unknown"),
        artifact_rel: "wasm32-unknown-unknown/wasm-size/perf_probe_browser_rpc_default.wasm",
        is_wasm: true,
        wasm_opt_supported: true,
    },
    ProbeSpec {
        id: "browser_dapp_full",
        ecosystem: "browser-wasm",
        package: "perf_probe_browser_dapp_full",
        target: Some("wasm32-unknown-unknown"),
        artifact_rel: "wasm32-unknown-unknown/wasm-size/perf_probe_browser_dapp_full.wasm",
        is_wasm: true,
        wasm_opt_supported: true,
    },
    ProbeSpec {
        id: "browser_ws",
        ecosystem: "browser-wasm",
        package: "perf_probe_browser_ws",
        target: Some("wasm32-unknown-unknown"),
        artifact_rel: "wasm32-unknown-unknown/wasm-size/perf_probe_browser_ws.wasm",
        is_wasm: true,
        wasm_opt_supported: true,
    },
    ProbeSpec {
        id: "wasi_http",
        ecosystem: "wasi-p2",
        package: "perf_probe_wasi_http",
        target: Some("wasm32-wasip2"),
        artifact_rel: "wasm32-wasip2/wasm-size/perf_probe_wasi_http.wasm",
        is_wasm: true,
        wasm_opt_supported: false,
    },
    ProbeSpec {
        id: "native_rpc",
        ecosystem: "native",
        package: "perf_probe_native_rpc",
        target: None,
        artifact_rel: "wasm-size/perf_probe_native_rpc",
        is_wasm: false,
        wasm_opt_supported: false,
    },
];

fn perf_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("verification/perf")
        .to_path_buf()
}

fn target_dir() -> PathBuf {
    perf_root().join("target")
}

fn manifest_path() -> PathBuf {
    perf_root().join("Cargo.toml")
}

fn run_build(spec: &ProbeSpec, profile: &str) -> Result<PathBuf> {
    let mut cmd = Command::new("cargo");
    cmd.arg("build")
        .arg("--manifest-path")
        .arg(manifest_path())
        .arg("--profile")
        .arg(profile)
        .arg("-p")
        .arg(spec.package);
    if let Some(target) = spec.target {
        cmd.args(["--target", target]);
    }
    let status = cmd
        .status()
        .with_context(|| format!("failed to spawn cargo build for {}", spec.id))?;
    if !status.success() {
        bail!("cargo build failed for {}", spec.id);
    }
    let rel = spec
        .artifact_rel
        .replace("/wasm-size/", &format!("/{profile}/"));
    let rel = rel.replacen("wasm-size/", &format!("{profile}/"), 1);
    Ok(target_dir().join(rel))
}

fn compress_size(tool: &str, args: &[&str], bytes: &[u8]) -> Result<u64> {
    let mut child = Command::new(tool)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("failed to run {tool}"))?;
    let mut stdin = child.stdin.take().unwrap();
    let out = std::thread::scope(|s| -> Result<std::process::Output> {
        let writer = s.spawn(move || {
            let _ = stdin.write_all(bytes);
        });
        let output = child.wait_with_output()?;
        let _ = writer.join();
        Ok(output)
    })?;
    if !out.status.success() {
        bail!("{tool} failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(out.stdout.len() as u64)
}

fn run_wasm_opt(input: &Path) -> Option<Vec<u8>> {
    let out_path = input.with_extension("opt.wasm");
    let status = Command::new("wasm-opt")
        .args([
            "-Oz",
            "--enable-bulk-memory",
            "--enable-nontrapping-float-to-int",
            "--enable-sign-ext",
            "--enable-mutable-globals",
            "--enable-reference-types",
        ])
        .arg(input)
        .arg("-o")
        .arg(&out_path)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    if !status.success() {
        return None;
    }
    let bytes = fs::read(&out_path).ok()?;
    let _ = fs::remove_file(&out_path);
    Some(bytes)
}

fn inspect_wasm_sections(bytes: &[u8]) -> (u64, u64, u64) {
    let mut code_bytes = 0u64;
    let mut data_bytes = 0u64;
    let mut functions = 0u64;
    for payload in Parser::new(0).parse_all(bytes) {
        let Ok(payload) = payload else { break };
        match payload {
            Payload::CodeSectionStart { size, count, .. } => {
                code_bytes += u64::from(size);
                functions += u64::from(count);
            }
            Payload::DataSection(reader) => {
                data_bytes += reader.range().len() as u64;
            }
            _ => {}
        }
    }
    (code_bytes, data_bytes, functions)
}

fn analyze_probe(probe_id: &str) -> Result<()> {
    let spec = PROBES
        .iter()
        .find(|p| p.id == probe_id)
        .with_context(|| format!("unknown probe: {probe_id}"))?;
    if !spec.is_wasm {
        bail!("--analyze only supports WASM probes");
    }
    let path = run_build(spec, "wasm-inspect")?;
    let bytes = fs::read(&path)?;
    let mut num_imported_funcs = 0u32;
    let mut func_sizes: Vec<(u32, usize)> = Vec::new();
    let mut names: BTreeMap<u32, String> = BTreeMap::new();
    let mut data_segments: Vec<(usize, usize, String)> = Vec::new();
    let mut section_sizes: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut func_idx = 0u32;

    for payload in Parser::new(0).parse_all(&bytes) {
        let Ok(payload) = payload else { break };
        match payload {
            Payload::ImportSection(reader) => {
                *section_sizes.entry("Import").or_default() += reader.range().len();
                for imp in reader {
                    if let Ok(imp) = imp
                        && matches!(imp.ty, wasmparser::TypeRef::Func(_))
                    {
                        num_imported_funcs += 1;
                    }
                }
            }
            Payload::TypeSection(r) => {
                *section_sizes.entry("Type").or_default() += r.range().len();
            }
            Payload::FunctionSection(r) => {
                *section_sizes.entry("Function").or_default() += r.range().len();
            }
            Payload::TableSection(r) => {
                *section_sizes.entry("Table").or_default() += r.range().len();
            }
            Payload::MemorySection(r) => {
                *section_sizes.entry("Memory").or_default() += r.range().len();
            }
            Payload::GlobalSection(r) => {
                *section_sizes.entry("Global").or_default() += r.range().len();
            }
            Payload::ExportSection(r) => {
                *section_sizes.entry("Export").or_default() += r.range().len();
            }
            Payload::ElementSection(r) => {
                *section_sizes.entry("Element").or_default() += r.range().len();
            }
            Payload::CodeSectionStart { size, .. } => {
                *section_sizes.entry("Code").or_default() += size as usize;
                func_idx = num_imported_funcs;
            }
            Payload::CodeSectionEntry(body) => {
                func_sizes.push((func_idx, body.range().len()));
                func_idx += 1;
            }
            Payload::DataSection(reader) => {
                *section_sizes.entry("Data").or_default() += reader.range().len();
                for (i, seg) in reader.into_iter().enumerate() {
                    if let Ok(seg) = seg {
                        let preview: String = seg
                            .data
                            .iter()
                            .take(60)
                            .map(|&b| {
                                if b.is_ascii_graphic() || b == b' ' {
                                    b as char
                                } else {
                                    '.'
                                }
                            })
                            .collect();
                        data_segments.push((i, seg.data.len(), preview));
                    }
                }
            }
            Payload::CustomSection(reader) => {
                *section_sizes.entry("Custom").or_default() += reader.data().len();
                if reader.name() == "name" {
                    let name_reader = NameSectionReader::new(wasmparser::BinaryReader::new(
                        reader.data(),
                        reader.data_offset(),
                    ));
                    for item in name_reader {
                        if let Ok(Name::Function(map)) = item {
                            for naming in map.into_iter().flatten() {
                                names.insert(naming.index, naming.name.to_string());
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    println!(
        "=== WASM Anatomy: {probe_id} ({} bytes unstripped) ===",
        bytes.len()
    );
    println!("Sections:");
    for (sec, sz) in &section_sizes {
        println!("  {sec:<10}: {sz:>9} bytes");
    }
    println!("\nData segments ({}):", data_segments.len());
    data_segments.sort_by_key(|a| std::cmp::Reverse(a.1));
    for (idx, sz, preview) in data_segments.iter().take(15) {
        println!("  seg[{idx:>2}]: {sz:>8} bytes | {preview}");
    }
    func_sizes.sort_by_key(|a| std::cmp::Reverse(a.1));
    let total_code: usize = func_sizes.iter().map(|(_, s)| *s).sum();
    println!(
        "\nTop 35 functions by code size (total {} funcs, {} code bytes):",
        func_sizes.len(),
        total_code
    );
    for (idx, sz) in func_sizes.iter().take(35) {
        let name = names.get(idx).map_or("<unnamed>", String::as_str);
        let pct = (*sz as f64 / total_code.max(1) as f64) * 100.0;
        let short = if name.len() > 95 { &name[..95] } else { name };
        println!("  {sz:>7} B ({pct:>5.2}%) | {short}");
    }
    Ok(())
}

fn measure_bundles(only_probes: Option<&[String]>) -> Result<BTreeMap<String, BundleMetrics>> {
    let mut results = BTreeMap::new();
    for spec in PROBES {
        if let Some(filter) = only_probes
            && !filter.iter().any(|f| f == spec.id)
        {
            continue;
        }
        eprintln!("[perf] building bundle probe: {}", spec.id);
        let path = run_build(spec, "wasm-size")?;
        let raw = fs::read(&path)?;
        let raw_bytes = raw.len() as u64;
        let opt_bytes_vec = if spec.is_wasm && spec.wasm_opt_supported {
            run_wasm_opt(&path)
        } else {
            None
        };
        let wasm_opt_bytes = opt_bytes_vec.as_ref().map(|v| v.len() as u64);
        let effective = opt_bytes_vec.as_deref().unwrap_or(&raw);
        let gzip_bytes = compress_size("gzip", &["-9", "-c"], effective)?;
        let brotli_bytes = compress_size("brotli", &["-q", "11", "-c"], effective)?;
        let (wasm_code_bytes, wasm_data_bytes, wasm_functions) = if spec.is_wasm {
            let (c, d, f) = inspect_wasm_sections(effective);
            (Some(c), Some(d), Some(f))
        } else {
            (None, None, None)
        };
        results.insert(
            spec.id.to_string(),
            BundleMetrics {
                ecosystem: spec.ecosystem.to_string(),
                target: spec.target.unwrap_or("native").to_string(),
                raw_bytes,
                wasm_opt_bytes,
                gzip_bytes,
                brotli_bytes,
                wasm_code_bytes,
                wasm_data_bytes,
                wasm_functions,
            },
        );
    }
    Ok(results)
}

fn run_benchmarks() -> Result<BenchReport> {
    eprintln!("[perf] running perf_bench...");
    let out = Command::new("cargo")
        .args([
            "run",
            "--release",
            "--manifest-path",
            manifest_path().to_str().unwrap(),
            "-p",
            "perf_bench",
        ])
        .output()
        .context("failed to run perf_bench")?;
    if !out.status.success() {
        bail!(
            "perf_bench failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let report: BenchReport = serde_json::from_slice(&out.stdout).with_context(|| {
        format!(
            "invalid bench JSON: {}",
            String::from_utf8_lossy(&out.stdout)
        )
    })?;
    Ok(report)
}

fn format_delta_u64(curr: u64, base: Option<u64>) -> String {
    let Some(base) = base else {
        return "-".into();
    };
    let diff = curr as i64 - base as i64;
    let pct = if base == 0 {
        0.0
    } else {
        (diff as f64 / base as f64) * 100.0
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
        ((curr - base) / base) * 100.0
    };
    format!("{pct:+.1}%")
}

fn format_markdown(snap: &PerfSnapshot, baseline: Option<&PerfSnapshot>) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(out, "## Bundle Sizes Across Ecosystems\n");
    let _ = writeln!(
        out,
        "| Probe | Ecosystem | Raw (B) | wasm-opt (B) | Gzip-9 (B) | Brotli-11 (B) | Brotli Δ | Code (B) | Code Δ | Data (B) |"
    );
    let _ = writeln!(out, "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|");
    for (id, m) in &snap.bundles {
        let base = baseline.and_then(|b| b.bundles.get(id));
        let base_br = base.map(|x| x.brotli_bytes);
        let base_code = base.and_then(|x| x.wasm_code_bytes);
        let opt_s = m.wasm_opt_bytes.map_or("-".into(), |v| v.to_string());
        let code_s = m.wasm_code_bytes.map_or("-".into(), |v| v.to_string());
        let code_delta = m
            .wasm_code_bytes
            .map_or("-".into(), |v| format_delta_u64(v, base_code));
        let data_s = m.wasm_data_bytes.map_or("-".into(), |v| v.to_string());
        let _ = writeln!(
            out,
            "| `{id}` | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            m.ecosystem,
            m.raw_bytes,
            opt_s,
            m.gzip_bytes,
            m.brotli_bytes,
            format_delta_u64(m.brotli_bytes, base_br),
            code_s,
            code_delta,
            data_s,
        );
    }

    if !snap.wire_bytes.is_empty() {
        let _ = writeln!(out, "\n## Bytes Transferred & Connection Counts\n");
        let _ = writeln!(out, "| Metric | Value | Δ vs Baseline |");
        let _ = writeln!(out, "|---|---:|---:|");
        for (k, v) in &snap.wire_bytes {
            let base = baseline.and_then(|b| b.wire_bytes.get(k)).copied();
            let _ = writeln!(out, "| `{k}` | {v} B | {} |", format_delta_u64(*v, base));
        }
        for (k, v) in &snap.network_counts {
            let base = baseline.and_then(|b| b.network_counts.get(k)).copied();
            let _ = writeln!(out, "| `{k}` | {v} | {} |", format_delta_u64(*v, base));
        }
    }

    if !snap.latency_ns.is_empty() {
        let _ = writeln!(out, "\n## Latency Benchmarks\n");
        let _ = writeln!(out, "| Benchmark | Latency | Δ vs Baseline |");
        let _ = writeln!(out, "|---|---:|---:|");
        for (k, v) in &snap.latency_ns {
            let base = baseline.and_then(|b| b.latency_ns.get(k)).copied();
            let human = if *v >= 1_000_000.0 {
                format!("{:.2} ms", v / 1_000_000.0)
            } else if *v >= 1_000.0 {
                format!("{:.2} µs", v / 1_000.0)
            } else {
                format!("{:.1} ns", v)
            };
            let _ = writeln!(out, "| `{k}` | {human} | {} |", format_delta_f64(*v, base));
        }
    }
    out
}

fn check_regressions(
    snap: &PerfSnapshot,
    baseline: &PerfSnapshot,
    latency_tolerance: f64,
) -> Result<()> {
    let mut failures = Vec::new();
    // Strict bundle size guard: max +2% or +512 bytes over baseline (including WASM code section)
    for (id, curr) in &snap.bundles {
        if let Some(base) = baseline.bundles.get(id) {
            let raw_limit = (base.raw_bytes as f64 * 1.02) as u64 + 512;
            let br_limit = (base.brotli_bytes as f64 * 1.02) as u64 + 256;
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
            if let (Some(curr_opt), Some(base_opt)) = (curr.wasm_opt_bytes, base.wasm_opt_bytes) {
                let opt_limit = (base_opt as f64 * 1.02) as u64 + 512;
                if curr_opt > opt_limit {
                    failures.push(format!(
                        "bundle {id} wasm-opt bytes regressed: {curr_opt} > budget {opt_limit} (baseline {base_opt})"
                    ));
                }
            }
            if let (Some(curr_code), Some(base_code)) = (curr.wasm_code_bytes, base.wasm_code_bytes)
            {
                let code_limit = (base_code as f64 * 1.02) as u64 + 512;
                if curr_code > code_limit {
                    failures.push(format!(
                        "bundle {id} WASM code bytes regressed: {curr_code} > budget {code_limit} (baseline {base_code})"
                    ));
                }
            }
        }
    }
    // Strict wire bytes guard: 0% regression allowed on deterministic wire metrics (+1% for gzip variance)
    for (k, &curr) in &snap.wire_bytes {
        if let Some(&base) = baseline.wire_bytes.get(k) {
            let limit = (base as f64 * 1.01) as u64 + 16;
            if curr > limit {
                failures.push(format!(
                    "wire metric {k} regressed: {curr} > budget {limit} (baseline {base})"
                ));
            }
        }
    }
    for (k, &curr) in &snap.network_counts {
        if let Some(&base) = baseline.network_counts.get(k)
            && curr > base
        {
            failures.push(format!(
                "network count {k} regressed: {curr} > baseline {base}"
            ));
        }
    }
    // Latency guard with configurable tolerance for shared CI runners.
    let mult = 1.0 + (latency_tolerance / 100.0);
    for (k, &curr) in &snap.latency_ns {
        if let Some(&base) = baseline.latency_ns.get(k) {
            let limit = base * mult + 50.0;
            if curr > limit {
                failures.push(format!(
                    "latency {k} regressed: {curr:.1}ns > budget {limit:.1}ns (baseline {base:.1}ns)"
                ));
            }
        }
    }
    if !failures.is_empty() {
        for f in &failures {
            eprintln!("REGRESSION: {f}");
        }
        bail!("{} performance regression(s) detected", failures.len());
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(pos) = args.iter().position(|a| a == "--analyze") {
        let probe = args.get(pos + 1).context("--analyze requires a probe id")?;
        return analyze_probe(probe);
    }

    let bundles_only = args.iter().any(|a| a == "--bundles-only");
    let bench_only = args.iter().any(|a| a == "--bench-only");
    let write_baseline = args.iter().any(|a| a == "--write-baseline");
    let check = args.iter().any(|a| a == "--check");
    let latency_tolerance: f64 = args
        .iter()
        .position(|a| a == "--latency-tolerance-pct")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(35.0);
    let baseline_path = args
        .iter()
        .position(|a| a == "--baseline")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .unwrap_or_else(|| perf_root().join("baseline.json"));
    let summary_path = args
        .iter()
        .position(|a| a == "--summary-file")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("GITHUB_STEP_SUMMARY").map(PathBuf::from));
    let only_probes: Option<Vec<String>> = args
        .iter()
        .position(|a| a == "--probes")
        .and_then(|i| args.get(i + 1))
        .map(|s| s.split(',').map(str::to_string).collect());

    let bundles = if bench_only {
        BTreeMap::new()
    } else {
        measure_bundles(only_probes.as_deref())?
    };

    let bench = if bundles_only {
        BenchReport {
            latency_ns: BTreeMap::new(),
            wire_bytes: BTreeMap::new(),
            network_counts: BTreeMap::new(),
        }
    } else {
        run_benchmarks()?
    };

    let snap = PerfSnapshot {
        bundles,
        latency_ns: bench.latency_ns,
        wire_bytes: bench.wire_bytes,
        network_counts: bench.network_counts,
    };

    let baseline: Option<PerfSnapshot> = if baseline_path.exists() {
        Some(serde_json::from_str(&fs::read_to_string(&baseline_path)?)?)
    } else {
        None
    };

    let markdown = format_markdown(&snap, baseline.as_ref());
    print!("{markdown}");

    if let Some(path) = summary_path {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("failed to open summary file {}", path.display()))?;
        file.write_all(markdown.as_bytes())?;
    }

    if write_baseline {
        fs::write(&baseline_path, serde_json::to_string_pretty(&snap)? + "\n")?;
        eprintln!("[perf] wrote baseline to {}", baseline_path.display());
    }

    if check {
        let base = baseline.context("baseline.json is required for --check")?;
        check_regressions(&snap, &base, latency_tolerance)?;
        eprintln!("[perf] all regression checks PASSED");
    }

    Ok(())
}
