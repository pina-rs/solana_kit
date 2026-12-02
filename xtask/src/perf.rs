//! Performance, wire-byte, and cross-ecosystem WASM bundle size checks.

use crate::process::{cargo, success};
use anyhow::Result;

const MANIFEST: &str = "verification/perf/Cargo.toml";

/// Runs the full bundle-size and latency report against `verification/perf/baseline.json`.
pub(crate) fn report() -> Result<()> {
    run(&[])
}

/// Fails on bundle-size, wire-byte, TCP-connection, or latency regressions vs baseline.
pub(crate) fn check() -> Result<()> {
    run(&["--check"])
}

/// Regenerates `verification/perf/baseline.json` from a fresh measurement run.
pub(crate) fn update_baseline() -> Result<()> {
    run(&["--write-baseline"])
}

fn run(extra: &[&str]) -> Result<()> {
    let mut command = cargo();
    command.args([
        "run",
        "--release",
        "--manifest-path",
        MANIFEST,
        "-p",
        "perf_runner",
        "--",
    ]);
    command.args(extra);
    success(&mut command, "perf")?;
    Ok(())
}
