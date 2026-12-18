//! Locates the devenv-provided Surfpool CLI without linking `surfpool-sdk`.
//!
//! [`locate`] only resolves an absolute executable. The process owner still
//! receives that path explicitly and does not search `PATH` itself.

use std::{
    env,
    ffi::OsStr,
    fmt, fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

/// Surfpool CLI release installed by this repository's devenv shell.
///
/// 1.10.0 serves TPU QUIC (`--tpu-quic-port`) for Agave 4.5 `solana program deploy`
/// and is the latest stable release with complete official release archives.
/// NixOS nixpkgs has no Surfpool package. devenv takes this release from
/// `ifiokjr/nixpkgs` commit `9f72df62aa05078267c9646e344ff364555e2b7f`.
pub const VERSION: &str = "1.10.0";

/// Environment variable that selects the Surfpool CLI executable.
///
/// A non-empty value disables the `PATH` search.
pub const OVERRIDE_ENV: &str = "SOLANA_KIT_SURFPOOL";

#[cfg(windows)]
const BINARY: &str = "surfpool.exe";
#[cfg(not(windows))]
const BINARY: &str = "surfpool";

/// Failure to resolve a Surfpool CLI executable.
#[derive(Debug)]
pub enum LocateError {
    /// No executable was found on `PATH`, and the override was unset.
    Missing,
    /// [`OVERRIDE_ENV`] was set, but it does not name an executable file.
    Unusable {
        /// The override path that was rejected.
        path: PathBuf,
    },
}

impl fmt::Display for LocateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => write!(
                formatter,
                "Surfpool CLI `{BINARY}` was not found on PATH. Enter `devenv shell` for \
                 Surfpool {VERSION}, or set {OVERRIDE_ENV} to the executable"
            ),
            Self::Unusable { path } => write!(
                formatter,
                "{OVERRIDE_ENV}={} is not an executable file. devenv installs Surfpool \
                 {VERSION} on PATH as `{BINARY}`",
                path.display()
            ),
        }
    }
}

impl std::error::Error for LocateError {}

/// Failure to read a Surfpool CLI version.
#[derive(Debug)]
pub enum VersionError {
    /// The executable could not be started.
    Run {
        /// Executable that was invoked.
        path: PathBuf,
        /// Original process error.
        cause: io::Error,
    },
    /// `--version` exited non-zero.
    Status {
        /// Executable that was invoked.
        path: PathBuf,
        /// Process status.
        status: ExitStatus,
    },
    /// The first line was not `surfpool <version>`.
    Unrecognized {
        /// Executable that was invoked.
        path: PathBuf,
        /// Bounded first-line snippet, with no further command output.
        output: String,
    },
}

impl fmt::Display for VersionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Run { path, .. } => write!(
                formatter,
                "could not run Surfpool CLI at {} for --version",
                path.display()
            ),
            Self::Status { path, status } => write!(
                formatter,
                "Surfpool CLI at {} exited {status} for --version",
                path.display()
            ),
            Self::Unrecognized { path, output } => write!(
                formatter,
                "Surfpool CLI at {} printed {output:?}, not `surfpool <version>`",
                path.display()
            ),
        }
    }
}

impl std::error::Error for VersionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Run { cause, .. } => Some(cause),
            Self::Status { .. } | Self::Unrecognized { .. } => None,
        }
    }
}

/// Resolves the Surfpool CLI to an absolute executable path.
///
/// [`OVERRIDE_ENV`], when set and non-empty, is the only candidate. Otherwise
/// the first executable named `surfpool` (`surfpool.exe` on Windows) on `PATH`
/// is used. This function does not spawn Surfpool. `devenv shell` from the
/// repository root puts Surfpool [`VERSION`] on `PATH`.
///
/// # Errors
/// Returns [`LocateError::Missing`] when no candidate exists, or
/// [`LocateError::Unusable`] when the override is not an executable file.
#[must_use = "the executable path is required to start Surfpool"]
pub fn locate() -> Result<PathBuf, LocateError> {
    locate_in(env::var_os(OVERRIDE_ENV), env::var_os("PATH"))
}

/// Runs `executable --version` and returns the version token.
///
/// The inherited environment is preserved so the dynamic linker can load the
/// CLI. This is not the cleared environment the process owner uses for
/// `start`. Compare the result with [`VERSION`].
///
/// # Errors
/// Returns [`VersionError`] when the command cannot run, exits non-zero, or
/// does not print `surfpool <version>` on its first line.
pub fn reported_version(executable: &Path) -> Result<String, VersionError> {
    let output = Command::new(executable)
        .arg("--version")
        .output()
        .map_err(|cause| VersionError::Run {
            path: executable.to_path_buf(),
            cause,
        })?;

    if !output.status.success() {
        return Err(VersionError::Status {
            path: executable.to_path_buf(),
            status: output.status,
        });
    }

    parse_version(&output.stdout).ok_or_else(|| VersionError::Unrecognized {
        path: executable.to_path_buf(),
        output: first_line_snippet(&output.stdout),
    })
}

fn locate_in(
    override_path: Option<std::ffi::OsString>,
    path: Option<std::ffi::OsString>,
) -> Result<PathBuf, LocateError> {
    if let Some(raw) = override_path.filter(|value| !value.is_empty()) {
        return resolve_override(Path::new(&raw));
    }

    search_path(path.as_deref())
}

fn resolve_override(candidate: &Path) -> Result<PathBuf, LocateError> {
    absolute_executable(candidate).ok_or_else(|| LocateError::Unusable {
        path: candidate.to_path_buf(),
    })
}

fn search_path(path: Option<&OsStr>) -> Result<PathBuf, LocateError> {
    let Some(path) = path else {
        return Err(LocateError::Missing);
    };

    for directory in env::split_paths(path) {
        if directory.as_os_str().is_empty() {
            continue;
        }

        if let Some(resolved) = absolute_executable(&directory.join(BINARY)) {
            return Ok(resolved);
        }
    }

    Err(LocateError::Missing)
}

fn absolute_executable(path: &Path) -> Option<PathBuf> {
    let metadata = fs::metadata(path).ok()?;

    if !metadata.is_file() || !is_executable(&metadata) {
        return None;
    }

    let resolved = fs::canonicalize(path).ok()?;
    resolved.is_absolute().then_some(resolved)
}

fn is_executable(metadata: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        true
    }
}

fn parse_version(stdout: &[u8]) -> Option<String> {
    let line = std::str::from_utf8(stdout).ok()?.lines().next()?.trim();
    let mut parts = line.split_whitespace();

    if parts.next()? != "surfpool" {
        return None;
    }

    let version = parts.next()?;

    if parts.next().is_some() || version.is_empty() {
        return None;
    }

    Some(version.to_owned())
}

fn first_line_snippet(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let line = text.lines().next().unwrap_or("").trim();
    let mut snippet: String = line.chars().take(60).collect();

    if line.chars().count() > 60 {
        snippet.push_str("...");
    }

    if snippet.is_empty() {
        snippet.push_str("(empty)");
    }

    snippet
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = env::temp_dir().join(format!(
                "solana-kit-surfpool-cli-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn place(directory: &Path, name: &str, bytes: &[u8], executable: bool) -> PathBuf {
        let path = directory.join(name);
        fs::write(&path, bytes).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if executable { 0o755 } else { 0o644 };
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        }
        #[cfg(not(unix))]
        let _ = executable;
        path
    }

    fn path_list(directories: &[PathBuf]) -> std::ffi::OsString {
        env::join_paths(directories).unwrap()
    }

    #[test]
    fn parse_version_accepts_the_cli_line() {
        assert_eq!(
            parse_version(b"surfpool 1.10.0\n").as_deref(),
            Some("1.10.0")
        );
    }

    #[test]
    fn parse_version_rejects_other_shapes() {
        assert!(parse_version(b"surfpool").is_none());
        assert!(parse_version(b"surfpool 1.10.0 extra\n").is_none());
        assert!(parse_version(b"other 1.10.0\n").is_none());
        assert!(parse_version(&[0xff]).is_none());
    }

    #[test]
    fn override_replaces_path() {
        let scratch = Scratch::new();
        let chosen = place(scratch.path(), "chosen", b"", true);
        let other = Scratch::new();
        place(other.path(), BINARY, b"", true);

        let resolved = locate_in(
            Some(chosen.as_os_str().to_owned()),
            Some(path_list(&[other.path().to_path_buf()])),
        )
        .unwrap();

        assert_eq!(resolved, fs::canonicalize(&chosen).unwrap());
    }

    #[test]
    fn broken_override_does_not_search_path() {
        let scratch = Scratch::new();
        place(scratch.path(), BINARY, b"", true);
        let missing = scratch.path().join("missing");

        let error = locate_in(
            Some(missing.as_os_str().to_owned()),
            Some(path_list(&[scratch.path().to_path_buf()])),
        )
        .unwrap_err();

        assert!(matches!(error, LocateError::Unusable { .. }));
        assert!(error.to_string().contains(OVERRIDE_ENV));
    }

    #[test]
    fn empty_override_searches_path() {
        let scratch = Scratch::new();
        let binary = place(scratch.path(), BINARY, b"", true);
        let resolved = locate_in(
            Some(std::ffi::OsString::new()),
            Some(path_list(&[scratch.path().to_path_buf()])),
        )
        .unwrap();

        assert_eq!(resolved, fs::canonicalize(binary).unwrap());
    }

    #[test]
    fn missing_path_is_a_devenv_hint() {
        let error = locate_in(None, None).unwrap_err();
        let message = error.to_string();

        assert!(matches!(error, LocateError::Missing));
        assert!(message.contains("devenv shell"));
        assert!(message.contains(VERSION));
        assert!(message.contains(OVERRIDE_ENV));
    }

    #[test]
    fn path_skips_empty_and_unusable_entries() {
        let skipped = Scratch::new();
        let found = Scratch::new();
        fs::create_dir(skipped.path().join(BINARY)).unwrap();
        let binary = place(found.path(), BINARY, b"", true);
        let entries = [
            PathBuf::new(),
            skipped.path().to_path_buf(),
            found.path().to_path_buf(),
        ];

        let resolved = locate_in(None, Some(path_list(&entries))).unwrap();

        assert_eq!(resolved, fs::canonicalize(binary).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn path_skips_a_non_executable_file() {
        let skipped = Scratch::new();
        let found = Scratch::new();
        place(skipped.path(), BINARY, b"", false);
        let binary = place(found.path(), BINARY, b"", true);
        let entries = [skipped.path().to_path_buf(), found.path().to_path_buf()];

        let resolved = locate_in(None, Some(path_list(&entries))).unwrap();

        assert_eq!(resolved, fs::canonicalize(binary).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn reported_version_reads_a_cli_line() {
        let scratch = Scratch::new();
        let executable = place(
            scratch.path(),
            "tool",
            b"#!/bin/sh\nprintf '%s\\n' 'surfpool 1.10.0'\n",
            true,
        );

        assert_eq!(reported_version(&executable).unwrap(), "1.10.0");
    }

    #[cfg(unix)]
    #[test]
    fn reported_version_rejects_unexpected_output() {
        let scratch = Scratch::new();
        let executable = place(
            scratch.path(),
            "tool",
            b"#!/bin/sh\nprintf '%s\\n' 'not-surfpool'\n",
            true,
        );
        let error = reported_version(&executable).unwrap_err();

        assert!(matches!(error, VersionError::Unrecognized { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn reported_version_rejects_a_failing_status() {
        let scratch = Scratch::new();
        let executable = place(scratch.path(), "tool", b"#!/bin/sh\nexit 3\n", true);
        let error = reported_version(&executable).unwrap_err();

        assert!(matches!(error, VersionError::Status { .. }));
    }
}
