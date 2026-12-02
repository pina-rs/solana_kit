use crate::{BundleMetrics, manifest_path, target_dir};
use anyhow::{Context, Result, bail};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use wasmparser::{Parser, Payload};

pub(crate) struct ProbeSpec {
    pub(crate) id: &'static str,
    pub(crate) ecosystem: &'static str,
    pub(crate) package: &'static str,
    pub(crate) target: Option<&'static str>,
    pub(crate) artifact_rel: &'static str,
    pub(crate) is_wasm: bool,
    pub(crate) wasm_opt_supported: bool,
}

pub(crate) const PROBES: &[ProbeSpec] = &[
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

pub(crate) fn find_probe(probe_id: &str) -> Result<&'static ProbeSpec> {
    PROBES
        .iter()
        .find(|spec| spec.id == probe_id)
        .with_context(|| format!("unknown probe: {probe_id}"))
}

pub(crate) fn run_build(spec: &ProbeSpec, profile: &str) -> Result<PathBuf> {
    let mut command = Command::new("cargo");
    command
        .arg("build")
        .arg("--manifest-path")
        .arg(manifest_path())
        .arg("--profile")
        .arg(profile)
        .arg("-p")
        .arg(spec.package);

    let dir = target_dir();
    command.arg("--target-dir").arg(&dir);

    if let Some(target) = spec.target {
        command.args(["--target", target]);
    }

    let status = command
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
    let out = std::thread::scope(|scope| -> Result<std::process::Output> {
        let writer = scope.spawn(move || {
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

fn measure_single_bundle(spec: &ProbeSpec) -> Result<BundleMetrics> {
    eprintln!("[perf] building bundle probe: {}", spec.id);
    let path = run_build(spec, "wasm-size")?;
    let raw = fs::read(&path)?;
    let raw_bytes = raw.len() as u64;

    let opt_bytes_vec = if spec.is_wasm && spec.wasm_opt_supported {
        run_wasm_opt(&path)
    } else {
        None
    };

    let wasm_opt_bytes = opt_bytes_vec.as_ref().map(|bytes| bytes.len() as u64);
    let effective = opt_bytes_vec.as_deref().unwrap_or(&raw);
    let gzip_bytes = compress_size("gzip", &["-9", "-c"], effective)?;
    let brotli_bytes = compress_size("brotli", &["-q", "11", "-c"], effective)?;

    let (wasm_code_bytes, wasm_data_bytes, wasm_functions) = if spec.is_wasm {
        let (code, data, funcs) = inspect_wasm_sections(effective);
        (Some(code), Some(data), Some(funcs))
    } else {
        (None, None, None)
    };

    Ok(BundleMetrics {
        ecosystem: spec.ecosystem.to_string(),
        target: spec.target.unwrap_or("native").to_string(),
        raw_bytes,
        wasm_opt_bytes,
        gzip_bytes,
        brotli_bytes,
        wasm_code_bytes,
        wasm_data_bytes,
        wasm_functions,
    })
}

pub(crate) fn measure_bundles(
    only_probes: Option<&[String]>,
) -> Result<BTreeMap<String, BundleMetrics>> {
    let mut results = BTreeMap::new();

    for spec in PROBES {
        if let Some(filter) = only_probes
            && !filter.iter().any(|name| name == spec.id)
        {
            continue;
        }

        let metrics = measure_single_bundle(spec)?;
        results.insert(spec.id.to_string(), metrics);
    }

    Ok(results)
}
