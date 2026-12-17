//! Starts the devenv Surfpool CLI when it is installed and skips when it is not.
#![cfg(all(feature = "surfpool", any(unix, windows)))]

use solana_kit_client::{
    Limits,
    methods::{AccountInfo, Balance, Commitment, ReadConfig, node::GetEpochInfo},
};
use solana_kit_core::{Address, Hash, accounts::MaybeAccount, crypto::Keypair};
use solana_kit_native::{
    HttpConfig,
    surfpool::{
        cli::{self, LocateError},
        process::{ClosePolicy, OwnedSurfpool, ProcessOptions},
    },
};
use solana_kit_surfpool::{
    builders::SetAccount,
    cheatcodes::{PauseClock, ResumeClock, TimeTravel},
    config::{Ports, SurfnetConfig},
    types::TimeTarget,
};
use std::{
    collections::HashSet,
    fs, io,
    net::TcpListener,
    num::NonZeroU16,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

const READY_TIMEOUT: Duration = Duration::from_secs(20);
const RPC_LIMIT_BYTES: usize = 65_536;
const RPC_LIMIT_DEPTH: usize = 32;
const CLOSE_BUDGET: Duration = Duration::from_secs(5);
const TEST_BALANCE: u64 = 20_000_000;
const TEST_ACCOUNT_DATA: &[u8] = &[1, 3, 5, 7];
const RUNTIME_ATTEMPTS: usize = 32;

static NEXT_RUNTIME: AtomicU64 = AtomicU64::new(0);

#[tokio::test]
async fn devenv_surfpool_cli_reaches_ready() {
    let Some(executable) = locate_expected_cli() else {
        return;
    };

    let (runtime, payer, mut owner) = spawn_instance(&executable);
    let ready = owner.wait_rpc_ready(READY_TIMEOUT).await;
    let smoke = if ready.is_ok() {
        Some(exercise_cheatcodes(&owner, payer).await)
    } else {
        None
    };
    let closed = owner.close(close_policy()).await;
    drop(runtime);

    ready.unwrap_or_else(|error| panic!("Surfpool RPC did not become ready: {error}"));
    smoke
        .expect("smoke runs once ready")
        .unwrap_or_else(|error| panic!("Surfpool cheatcode smoke failed: {error}"));
    assert_clean_close(closed);
}

#[tokio::test]
async fn concurrent_surfpool_cli_instances_isolate_tpu_quic_ports() {
    let Some(executable) = locate_expected_cli() else {
        return;
    };

    let (first_runtime, _, mut first) = spawn_instance(&executable);
    let (second_runtime, _, mut second) = spawn_instance(&executable);
    let first_ready = first.wait_rpc_ready(READY_TIMEOUT).await;
    let second_ready = second.wait_rpc_ready(READY_TIMEOUT).await;
    let first_closed = first.close(close_policy()).await;
    let second_closed = second.close(close_policy()).await;
    drop(second_runtime);
    drop(first_runtime);

    first_ready.unwrap_or_else(|error| panic!("first Surfpool did not become ready: {error}"));
    second_ready.unwrap_or_else(|error| panic!("second Surfpool did not become ready: {error}"));
    assert_clean_close(first_closed);
    assert_clean_close(second_closed);
}

#[test]
fn runtime_allocations_are_unique_private_and_independently_cleaned() {
    let mut runtimes: Vec<Runtime> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| (0..4).map(|_| Runtime::new()).collect::<Vec<_>>()))
            .collect();

        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("runtime allocation thread panicked"))
            .collect()
    });

    let paths: Vec<PathBuf> = runtimes
        .iter()
        .map(|runtime| runtime.path().to_path_buf())
        .collect();
    let unique: HashSet<&PathBuf> = paths.iter().collect();
    assert_eq!(unique.len(), paths.len());

    for path in &paths {
        assert_private_runtime_layout(path);
    }

    let duplicate = create_private_dir(&paths[0]).unwrap_err();
    assert_eq!(duplicate.kind(), io::ErrorKind::AlreadyExists);

    let first = runtimes.remove(0);
    let first_path = first.path().to_path_buf();
    drop(first);
    assert!(!first_path.exists());

    for path in &paths[1..] {
        assert!(path.is_dir());
    }

    drop(runtimes);

    for path in &paths[1..] {
        assert!(!path.exists());
    }
}

fn locate_expected_cli() -> Option<PathBuf> {
    let executable = match cli::locate() {
        Ok(path) => path,
        Err(error @ LocateError::Missing) => {
            eprintln!("skipping live Surfpool CLI test: {error}");
            return None;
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

    Some(executable)
}

fn spawn_instance(executable: &Path) -> (Runtime, Address, OwnedSurfpool) {
    let runtime = Runtime::new();
    let (payer, keypair_path) = write_payer(runtime.path());
    let owner = OwnedSurfpool::spawn(
        Command::new(executable),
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

    (runtime, payer, owner)
}

async fn exercise_cheatcodes(owner: &OwnedSurfpool, payer: Address) -> Result<(), String> {
    exercise_account(owner, payer).await?;
    exercise_clock(owner).await
}

async fn exercise_account(owner: &OwnedSurfpool, payer: Address) -> Result<(), String> {
    let surfnet = owner.surfnet();
    let initial = surfnet
        .rpc()
        .call(Balance(payer, None))
        .await
        .map_err(|error| format!("balance failed: {error}"))?;

    if initial.value == 0 {
        return Err("startup payer was not funded".into());
    }

    surfnet
        .execute(
            SetAccount::new(payer)
                .with_lamports(TEST_BALANCE)
                .with_data(TEST_ACCOUNT_DATA.to_vec()),
        )
        .await
        .map_err(|error| format!("setAccount failed: {error}"))?;
    let snapshot = surfnet
        .rpc()
        .call(AccountInfo(payer, ReadConfig::default()))
        .await
        .map_err(|error| format!("accountInfo failed: {error}"))?;
    let MaybeAccount::Present(account) = snapshot.value else {
        return Err("mutated payer account missing".into());
    };

    if account.lamports != TEST_BALANCE || account.data != TEST_ACCOUNT_DATA {
        return Err("mutated account readback mismatch".into());
    }

    Ok(())
}

async fn exercise_clock(owner: &OwnedSurfpool) -> Result<(), String> {
    let surfnet = owner.surfnet();
    let paused = surfnet
        .execute(PauseClock)
        .await
        .map_err(|error| format!("pauseClock failed: {error}"))?;
    let target = u64::try_from(paused.value.absolute_slot)
        .ok()
        .and_then(|slot| slot.checked_add(10))
        .ok_or_else(|| "invalid paused clock slot".to_owned())?;
    let travelled = surfnet
        .execute(TimeTravel(TimeTarget::AbsoluteSlot(target)))
        .await
        .map_err(|error| format!("timeTravel failed: {error}"))?;

    if travelled.value.absolute_slot != i128::from(target) {
        return Err("timeTravel slot mismatch".into());
    }

    let epoch = surfnet
        .rpc()
        .call(GetEpochInfo(Some(ReadConfig {
            commitment: Some(Commitment::Processed),
            ..ReadConfig::default()
        })))
        .await
        .map_err(|error| format!("getEpochInfo failed: {error}"))?;

    if epoch.absolute_slot != target {
        return Err("processed epoch slot mismatch".into());
    }

    surfnet
        .execute(ResumeClock)
        .await
        .map_err(|error| format!("resumeClock failed: {error}"))?;

    Ok(())
}

fn assert_clean_close(
    closed: Result<
        &solana_kit_native::surfpool::process::CloseReceipt,
        solana_kit_native::surfpool::process::CloseError,
    >,
) {
    let receipt = closed.unwrap_or_else(|error| panic!("Surfpool close failed: {error}"));
    assert!(receipt.status.success(), "exit status {}", receipt.status);
    assert!(!receipt.forced, "Surfpool was force-killed during close");
}

struct Runtime(PathBuf);

impl Runtime {
    fn new() -> Self {
        let parent = std::env::temp_dir();

        for _ in 0..RUNTIME_ATTEMPTS {
            let sequence = NEXT_RUNTIME.fetch_add(1, Ordering::Relaxed);
            let directory = parent.join(format!(
                "solana-kit-surfpool-live-{}-{sequence}-{:016x}",
                std::process::id(),
                random_u64(),
            ));

            match create_private_dir(&directory) {
                Ok(()) => {
                    let runtime = Self(directory);

                    for name in ["config", "tmp", "logs"] {
                        create_private_dir(&runtime.path().join(name)).unwrap();
                    }

                    return runtime;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!(
                    "failed to create private runtime directory {}: {error}",
                    directory.display()
                ),
            }
        }

        panic!(
            "failed to allocate unique runtime directory in {}",
            parent.display()
        );
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    {
        fs::DirBuilder::new().create(path)
    }
}

fn random_u64() -> u64 {
    let mut bytes = [0u8; 8];
    tokio_rustls::rustls::crypto::ring::default_provider()
        .secure_random
        .fill(&mut bytes)
        .unwrap();
    u64::from_ne_bytes(bytes)
}

fn assert_private_runtime_layout(directory: &Path) {
    assert!(directory.is_dir());
    assert_private_permissions(directory);

    for name in ["config", "tmp", "logs"] {
        let child = directory.join(name);
        assert!(child.is_dir());
        assert_private_permissions(&child);
    }
}

fn assert_private_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "expected 0700 for {}", path.display());
    }
    #[cfg(not(unix))]
    let _ = path;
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
