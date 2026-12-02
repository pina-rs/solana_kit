//! Starts the devenv Surfpool CLI when it is installed and skips when it is not.
#![cfg(all(feature = "surfpool", any(unix, windows)))]

use solana_kit_client::Limits;
use solana_kit_core::{Address, Hash, crypto::Keypair};
use solana_kit_native::{
    HttpConfig,
    surfpool::{
        cli::{self, LocateError},
        process::{ClosePolicy, OwnedSurfpool, ProcessOptions},
    },
};
use solana_kit_surfpool::config::{Ports, SurfnetConfig};
use std::{
    fs,
    net::TcpListener,
    num::NonZeroU16,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const READY_TIMEOUT: Duration = Duration::from_secs(20);
const RPC_LIMIT_BYTES: usize = 65_536;
const RPC_LIMIT_DEPTH: usize = 32;
const CLOSE_BUDGET: Duration = Duration::from_secs(5);

#[tokio::test]
async fn devenv_surfpool_cli_reaches_ready() {
    let executable = match cli::locate() {
        Ok(path) => path,
        Err(error @ LocateError::Missing) => {
            eprintln!("skipping devenv_surfpool_cli_reaches_ready: {error}");
            return;
        }
        Err(error) => panic!("{error}"),
    };

    let reported = cli::reported_version(&executable).unwrap_or_else(|error| {
        panic!(
            "surfpool --version failed for {}: {error}",
            executable.display()
        )
    });
    assert_eq!(
        reported,
        cli::VERSION,
        "expected Surfpool {}. Enter `devenv shell` or point {env} at that release",
        cli::VERSION,
        env = cli::OVERRIDE_ENV,
    );

    let runtime = Runtime::new();
    let (payer, keypair_path) = write_payer(runtime.path());
    let mut owner = OwnedSurfpool::spawn(
        Command::new(&executable),
        ProcessOptions {
            config: SurfnetConfig::default(),
            ports: reserve_ports(),
            payer,
            keypair_path,
            genesis: fresh_genesis(),
            runtime_directory: runtime.path().to_path_buf(),
            environment: child_environment(),
            http: HttpConfig::default(),
            limits: Limits {
                bytes: RPC_LIMIT_BYTES,
                depth: RPC_LIMIT_DEPTH,
            },
        },
    )
    .unwrap_or_else(|error| panic!("spawn failed: {error}"));

    let ready = owner.wait_rpc_ready(READY_TIMEOUT).await;
    let closed = owner.close(close_policy()).await;
    ready.unwrap_or_else(|error| panic!("Surfpool RPC did not become ready: {error}"));
    let receipt = closed.unwrap_or_else(|error| panic!("Surfpool close failed: {error}"));
    assert!(receipt.status.success(), "exit status {}", receipt.status);
    assert!(!receipt.forced, "Surfpool was force-killed during close");
}

struct Runtime(PathBuf);

impl Runtime {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!(
            "solana-kit-surfpool-live-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        ));
        fs::create_dir_all(&directory).unwrap();

        for name in ["config", "tmp", "logs"] {
            fs::create_dir(directory.join(name)).unwrap();
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self(directory)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_payer(directory: &Path) -> (Address, PathBuf) {
    let seed = [7u8; 32];
    let address = Keypair::from_seed(&seed).address();
    let encoded = payer_json(&seed, &address);
    let path = directory.join("payer.json");
    fs::write(&path, &encoded).unwrap();
    restrict_keypair(&path);
    (address, path)
}

fn payer_json(seed: &[u8; 32], address: &Address) -> Vec<u8> {
    let mut material = [0u8; 64];
    material[..32].copy_from_slice(seed);
    material[32..].copy_from_slice(address.as_bytes());
    let encoded = serde_json::to_vec(&material[..]).unwrap();
    material.fill(0);
    encoded
}

fn restrict_keypair(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn fresh_genesis() -> Hash {
    let mut bytes = [0u8; 32];
    tokio_rustls::rustls::crypto::ring::default_provider()
        .secure_random
        .fill(&mut bytes)
        .unwrap();
    Hash::from_bytes(bytes)
}

fn reserve_ports() -> Ports {
    for _ in 0..32 {
        if let Some(ports) = ephemeral_ports() {
            return ports;
        }
    }

    panic!("no three distinct loopback ports");
}

fn ephemeral_ports() -> Option<Ports> {
    let listeners = (0..3)
        .map(|_| TcpListener::bind(("127.0.0.1", 0)))
        .collect::<std::io::Result<Vec<_>>>()
        .unwrap();
    let numbers: Vec<u16> = listeners
        .iter()
        .map(|listener| listener.local_addr().unwrap().port())
        .collect();
    drop(listeners);

    let rpc = NonZeroU16::new(numbers[0])?;
    let websocket = NonZeroU16::new(numbers[1])?;
    let studio = NonZeroU16::new(numbers[2])?;
    Ports::new(rpc, websocket, studio).ok()
}

fn child_environment() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    #[cfg(windows)]
    {
        if let Some(root) = std::env::var_os("SystemRoot") {
            return vec![("SystemRoot".into(), root)];
        }
    }
    Vec::new()
}

fn close_policy() -> ClosePolicy {
    ClosePolicy {
        request_timeout: CLOSE_BUDGET,
        graceful_timeout: CLOSE_BUDGET,
        reap_timeout: CLOSE_BUDGET,
    }
}
