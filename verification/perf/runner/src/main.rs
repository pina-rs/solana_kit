mod anatomy;
mod bundles;
mod check;
mod report;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

const DEFAULT_LATENCY_TOLERANCE_PCT: f64 = 35.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct BundleMetrics {
    pub(crate) ecosystem: String,
    pub(crate) target: String,
    pub(crate) raw_bytes: u64,
    pub(crate) wasm_opt_bytes: Option<u64>,
    pub(crate) gzip_bytes: u64,
    pub(crate) brotli_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) wasm_code_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) wasm_data_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) wasm_functions: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BenchReport {
    latency_ns: BTreeMap<String, f64>,
    wire_bytes: BTreeMap<String, u64>,
    network_counts: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PerfSnapshot {
    pub(crate) bundles: BTreeMap<String, BundleMetrics>,
    pub(crate) latency_ns: BTreeMap<String, f64>,
    pub(crate) wire_bytes: BTreeMap<String, u64>,
    pub(crate) network_counts: BTreeMap<String, u64>,
}

pub(crate) struct CliOptions {
    pub(crate) bundles_only: bool,
    pub(crate) bench_only: bool,
    pub(crate) write_baseline: bool,
    pub(crate) check: bool,
    pub(crate) latency_tolerance: f64,
    pub(crate) baseline_path: PathBuf,
    pub(crate) summary_path: Option<PathBuf>,
    pub(crate) only_probes: Option<Vec<String>>,
}

pub(crate) fn perf_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("verification/perf")
        .to_path_buf()
}

pub(crate) fn target_dir() -> PathBuf {
    perf_root().join("target")
}

pub(crate) fn manifest_path() -> PathBuf {
    perf_root().join("Cargo.toml")
}

fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| arg == flag)
        .and_then(|idx| args.get(idx + 1))
        .map(String::as_str)
}

/// Parses and validates CLI flags, rejecting conflicting modes and unknown probe IDs.
fn parse_cli_options(args: &[String]) -> Result<CliOptions> {
    let latency_tolerance = flag_value(args, "--latency-tolerance-pct")
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_LATENCY_TOLERANCE_PCT);
    let baseline_path = flag_value(args, "--baseline")
        .map(PathBuf::from)
        .unwrap_or_else(|| perf_root().join("baseline.json"));
    let summary_path = flag_value(args, "--summary-file")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("GITHUB_STEP_SUMMARY").map(PathBuf::from));
    let only_probes: Option<Vec<String>> =
        flag_value(args, "--probes").map(|csv| csv.split(',').map(str::to_string).collect());
    let bundles_only = args.iter().any(|arg| arg == "--bundles-only");
    let bench_only = args.iter().any(|arg| arg == "--bench-only");

    if bundles_only && bench_only {
        bail!("--bundles-only and --bench-only cannot be combined");
    }

    if let Some(probes) = only_probes.as_deref() {
        for probe in probes {
            bundles::find_probe(probe)?;
        }
    }

    Ok(CliOptions {
        bundles_only,
        bench_only,
        write_baseline: args.iter().any(|arg| arg == "--write-baseline"),
        check: args.iter().any(|arg| arg == "--check"),
        latency_tolerance,
        baseline_path,
        summary_path,
        only_probes,
    })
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

fn collect_snapshot(options: &CliOptions) -> Result<PerfSnapshot> {
    let bundles = if options.bench_only {
        BTreeMap::new()
    } else {
        bundles::measure_bundles(options.only_probes.as_deref())?
    };

    let bench = if options.bundles_only {
        BenchReport {
            latency_ns: BTreeMap::new(),
            wire_bytes: BTreeMap::new(),
            network_counts: BTreeMap::new(),
        }
    } else {
        run_benchmarks()?
    };

    Ok(PerfSnapshot {
        bundles,
        latency_ns: bench.latency_ns,
        wire_bytes: bench.wire_bytes,
        network_counts: bench.network_counts,
    })
}

fn load_baseline(path: &Path) -> Result<Option<PerfSnapshot>> {
    if !path.exists() {
        return Ok(None);
    }

    let contents = fs::read_to_string(path)?;
    let baseline = serde_json::from_str(&contents)?;

    Ok(Some(baseline))
}

fn append_summary(path: &Path, markdown: &str) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("failed to open summary file {}", path.display()))?;
    file.write_all(markdown.as_bytes())?;

    Ok(())
}

/// Merges partial `--write-baseline` updates into the existing baseline.
fn merge_baseline(
    snap: &PerfSnapshot,
    existing: Option<&PerfSnapshot>,
    options: &CliOptions,
) -> PerfSnapshot {
    let is_partial = options.bundles_only || options.bench_only || options.only_probes.is_some();

    let Some(base) = existing.filter(|_| is_partial) else {
        return snap.clone();
    };

    let mut merged = base.clone();

    if !options.bench_only {
        if options.only_probes.is_some() {
            for (id, metrics) in &snap.bundles {
                merged.bundles.insert(id.clone(), metrics.clone());
            }
        } else {
            merged.bundles = snap.bundles.clone();
        }
    }

    if !options.bundles_only {
        merged.latency_ns = snap.latency_ns.clone();
        merged.wire_bytes = snap.wire_bytes.clone();
        merged.network_counts = snap.network_counts.clone();
    }

    merged
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if let Some(pos) = args.iter().position(|arg| arg == "--analyze") {
        let probe = args.get(pos + 1).context("--analyze requires a probe id")?;

        return anatomy::analyze_probe(probe);
    }

    let options = parse_cli_options(&args)?;
    let snap = collect_snapshot(&options)?;
    let baseline = load_baseline(&options.baseline_path)?;

    let markdown = report::format_markdown(&snap, baseline.as_ref());
    print!("{markdown}");

    if let Some(path) = options.summary_path.as_deref() {
        append_summary(path, &markdown)?;
    }

    if options.write_baseline {
        let to_write = merge_baseline(&snap, baseline.as_ref(), &options);
        fs::write(
            &options.baseline_path,
            serde_json::to_string_pretty(&to_write)? + "\n",
        )?;
        eprintln!(
            "[perf] wrote baseline to {}",
            options.baseline_path.display()
        );
    }

    if options.check {
        let base = baseline.context("baseline.json is required for --check")?;
        check::check_regressions(&snap, &base, &options)?;
        eprintln!("[perf] all regression checks PASSED");
    }

    Ok(())
}
