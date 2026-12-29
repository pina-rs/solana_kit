//! Concrete native adapters owned by the publisher CLI.

use solana_kit_client::{
    Reply, TransportError, TransportFailureKind,
    rest::{self, Transport},
    subscriptions::{Clock, ClockError},
};
use solana_kit_dapp_publisher::portal::{PortalService, UploadRequest, Uploader};
use solana_kit_dapp_publisher::workflow::{SourceReader, Storage};
use std::{
    fs::{File, OpenOptions},
    future::{Future, Ready},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    pin::Pin,
    task::{Context, Poll},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_TARGET_BYTES: usize = 16_384;
const PORTAL_TIMEOUT_SECONDS: u64 = 30;
const UPLOAD_TIMEOUT_SECONDS: u64 = 60;
const CHECKPOINT_ATTEMPTS: u8 = 16;

/// Blocking native portal transport with caller-owned origin and API key.
pub struct PortalTransport {
    origin: String,
    base_path: String,
    api_key: String,
    agent: ureq::Agent,
}

impl PortalTransport {
    /// Binds one HTTPS portal origin and its `/api` base path.
    pub fn new(api_base_url: &str, api_key: &str) -> Result<Self, String> {
        let uri = api_base_url
            .parse::<http::Uri>()
            .map_err(|_| "invalid portal API URL")?;
        let scheme = uri.scheme_str().ok_or("portal API URL requires a scheme")?;
        let authority = uri.authority().ok_or("portal API URL requires a host")?;
        let secure = scheme == "https"
            || (scheme == "http"
                && authority
                    .host()
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback()));

        if !secure {
            return Err("portal API URL requires HTTPS".into());
        }

        let origin = format!("{scheme}://{authority}");
        let path = uri.path().trim_end_matches('/').to_owned();
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(PORTAL_TIMEOUT_SECONDS)))
            .http_status_as_error(false)
            .max_redirects(0)
            .build()
            .new_agent();

        Ok(Self {
            origin,
            base_path: if path.is_empty() { "/".into() } else { path },
            api_key: api_key.to_owned(),
            agent,
        })
    }

    /// Sends one typed request without redirects, retries or implicit decoding.
    fn execute(&self, request: rest::Request<PortalService>) -> Result<Reply, TransportError> {
        let target = rest::request_target(
            &self.base_path,
            &request.path_segments,
            &request.query,
            MAX_TARGET_BYTES,
        )?;
        let url = format!("{}{target}", self.origin);
        let content_type = request.body.content_type();
        let body = request.body.into_bytes();
        let response = self
            .send(&request.method, &url, content_type, &body)
            .map_err(|error| TransportError::with_source(TransportFailureKind::Io, error))?;
        let status = response.status().as_u16();
        let body = response
            .into_body()
            .read_to_vec()
            .map_err(|error| TransportError::with_source(TransportFailureKind::Io, error))?;

        Ok(Reply { status, body })
    }

    fn send(
        &self,
        method: &rest::Method,
        url: &str,
        content_type: Option<&str>,
        body: &[u8],
    ) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        match method {
            rest::Method::Get => self
                .agent
                .get(url)
                .header("accept", "application/json")
                .header("x-api-key", &self.api_key)
                .call(),
            rest::Method::Delete => self
                .agent
                .delete(url)
                .header("accept", "application/json")
                .header("x-api-key", &self.api_key)
                .call(),
            rest::Method::Post | rest::Method::Put | rest::Method::Patch => {
                self.send_mutation(method, url, content_type, body)
            }
        }
    }

    fn send_mutation(
        &self,
        method: &rest::Method,
        url: &str,
        content_type: Option<&str>,
        body: &[u8],
    ) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        let builder = match method {
            rest::Method::Post => self.agent.post(url),
            rest::Method::Put => self.agent.put(url),
            rest::Method::Patch => self.agent.patch(url),
            rest::Method::Get | rest::Method::Delete => unreachable!(),
        };

        let builder = builder
            .header("accept", "application/json")
            .header("x-api-key", &self.api_key);

        let builder = match content_type {
            Some(content_type) => builder.header("content-type", content_type),
            None => builder,
        };

        builder.send(body)
    }
}

impl Transport<PortalService> for PortalTransport {
    type Exchange<'a> = Ready<Result<Reply, TransportError>>;

    fn exchange(&self, request: rest::Request<PortalService>) -> Self::Exchange<'_> {
        std::future::ready(self.execute(request))
    }
}

/// One presigned binary PUT through the same native HTTP stack.
pub struct HttpUploader {
    agent: ureq::Agent,
}

impl Default for HttpUploader {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpUploader {
    /// Creates a bounded HTTPS uploader with redirects disabled.
    #[must_use]
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(UPLOAD_TIMEOUT_SECONDS)))
            .http_status_as_error(false)
            .max_redirects(0)
            .build()
            .new_agent();

        Self { agent }
    }
}

impl Uploader for HttpUploader {
    type Upload<'a> = Ready<Result<(), TransportError>>;

    fn upload<'a>(&'a self, request: UploadRequest<'a>) -> Self::Upload<'a> {
        std::future::ready(self.send(&request))
    }
}

impl HttpUploader {
    fn send(&self, request: &UploadRequest<'_>) -> Result<(), TransportError> {
        approve_upload_target(&request.target.upload_url)?;
        let response = self
            .agent
            .put(request.target.upload_url.as_str())
            .header("content-type", request.content_type)
            .send(request.body)
            .map_err(|error| TransportError::with_source(TransportFailureKind::Io, error))?;
        let status = response.status().as_u16();
        let _ = response
            .into_body()
            .read_to_vec()
            .map_err(|error| TransportError::with_source(TransportFailureKind::Io, error))?;

        if (200..300).contains(&status) {
            return Ok(());
        }

        Err(TransportError::new(TransportFailureKind::InvalidResponse))
    }
}

fn approve_upload_target(url: &str) -> Result<(), TransportError> {
    let uri = url
        .parse::<http::Uri>()
        .map_err(|_| TransportError::new(TransportFailureKind::Denied))?;
    let scheme = uri
        .scheme_str()
        .ok_or(TransportError::new(TransportFailureKind::Denied))?;
    let authority = uri
        .authority()
        .ok_or(TransportError::new(TransportFailureKind::Denied))?;
    let local_http = scheme == "http"
        && authority
            .host()
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());

    if scheme == "https" || local_http {
        return Ok(());
    }

    Err(TransportError::new(TransportFailureKind::Denied))
}

/// One bounded file-backed checkpoint in the current working directory.
pub struct FileStorage {
    path: PathBuf,
}

impl FileStorage {
    /// Binds an explicit checkpoint path.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn strict_checkpoint(&self) -> Self {
        Self::new(self.path.with_file_name("strict.json"))
    }

    /// Keep a stable lock across atomic replacements of both checkpoint files.
    pub fn lock(&self) -> io::Result<File> {
        let directory = self.directory();
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(directory)?;
        #[cfg(unix)]
        File::open(
            directory
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
        )?
        .sync_all()?;
        let lock = private_file()
            .create(true)
            .open(directory.join("publisher.lock"))?;
        lock.try_lock()?;
        Ok(lock)
    }

    fn directory(&self) -> &Path {
        self.path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    }
}

fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

impl Storage for FileStorage {
    type Load<'a> = Ready<Result<Option<Vec<u8>>, TransportError>>;
    type Save<'a> = Ready<Result<(), TransportError>>;

    fn load<'a>(&'a self, _key: &'a str, maximum: usize) -> Self::Load<'a> {
        std::future::ready(self.read_checkpoint(maximum))
    }

    fn save<'a>(&'a mut self, _key: &'a str, bytes: &'a [u8], maximum: usize) -> Self::Save<'a> {
        std::future::ready(self.write_checkpoint(bytes, maximum))
    }
}

impl FileStorage {
    /// Reads at most one checkpoint; an absent file is `Ok(None)`, not an error.
    pub fn read_checkpoint(&self, maximum: usize) -> Result<Option<Vec<u8>>, TransportError> {
        let Some(metadata) = self.checkpoint_metadata()? else {
            return Ok(None);
        };

        if metadata.len() > maximum as u64 {
            return Err(TransportError::new(TransportFailureKind::BodyLimit));
        }

        std::fs::read(&self.path)
            .map(Some)
            .map_err(|error| TransportError::with_source(TransportFailureKind::Io, error))
    }

    /// Separates an absent checkpoint from other metadata failures.
    fn checkpoint_metadata(&self) -> Result<Option<std::fs::Metadata>, TransportError> {
        match std::fs::metadata(&self.path) {
            Ok(metadata) => Ok(Some(metadata)),
            Err(error) => metadata_error(error),
        }
    }

    pub fn write_checkpoint(&self, bytes: &[u8], maximum: usize) -> Result<(), TransportError> {
        if bytes.len() > maximum {
            return Err(TransportError::new(TransportFailureKind::BodyLimit));
        }

        self.replace(bytes)
            .map_err(|error| TransportError::with_source(TransportFailureKind::Io, error))
    }

    fn replace(&self, bytes: &[u8]) -> io::Result<()> {
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce).map_err(|error| io::Error::other(error.to_string()))?;
        self.replace_with_nonce(bytes, u128::from_ne_bytes(nonce))
    }

    fn replace_with_nonce(&self, bytes: &[u8], nonce: u128) -> io::Result<()> {
        let (temporary, mut file) = self.create_temporary(nonce)?;
        let result = (|| {
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&temporary, &self.path)
        })();

        if let Err(error) = result {
            let _ = std::fs::remove_file(temporary);

            return Err(error);
        }

        // After rename the temporary name is no longer ours to remove.
        #[cfg(unix)]
        File::open(self.directory())?.sync_all()?;
        Ok(())
    }

    fn create_temporary(&self, nonce: u128) -> io::Result<(PathBuf, File)> {
        for attempt in 0..CHECKPOINT_ATTEMPTS {
            let path = self.temporary_path(nonce, attempt);

            let error = match private_file().create_new(true).open(&path) {
                Ok(file) => return Ok((path, file)),
                Err(error) => error,
            };

            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error);
            }
        }

        Err(io::ErrorKind::AlreadyExists.into())
    }

    fn temporary_path(&self, nonce: u128, attempt: u8) -> PathBuf {
        self.path
            .with_extension(format!("{nonce:032x}.{attempt}.tmp"))
    }
}

fn metadata_error(error: io::Error) -> Result<Option<std::fs::Metadata>, TransportError> {
    if error.kind() != io::ErrorKind::NotFound {
        return Err(TransportError::with_source(TransportFailureKind::Io, error));
    }

    Ok(None)
}

/// Reads one bounded local APK through the caller-supplied path token.
pub struct FileSource;

impl SourceReader for FileSource {
    type Read<'a> = Ready<Result<Vec<u8>, TransportError>>;

    fn read<'a>(&'a self, token: &'a str, maximum: usize) -> Self::Read<'a> {
        let result = (|| {
            let io_error = |error| TransportError::with_source(TransportFailureKind::Io, error);
            let mut file = File::open(token).map_err(io_error)?;
            let length = file.metadata().map_err(io_error)?.len();

            if length > maximum as u64 {
                return Err(TransportError::new(TransportFailureKind::BodyLimit));
            }

            // Read from the same handle and probe for growth without enlarging the APK buffer.
            let mut bytes = vec![0; length as usize];
            file.read_exact(&mut bytes).map_err(io_error)?;

            if file.read(&mut [0]).map_err(io_error)? != 0 {
                return Err(TransportError::new(TransportFailureKind::BodyLimit));
            }

            Ok(bytes)
        })();

        std::future::ready(result)
    }
}

/// Monotonic milliseconds backed by the process clock.
#[derive(Clone, Copy)]
pub struct SystemClock {
    start: Instant,
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemClock {
    /// Starts one monotonic clock origin.
    #[must_use]
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Clock for SystemClock {
    type Sleep<'a> = Sleep;

    fn now(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn sleep_until(&self, deadline: u64) -> Self::Sleep<'_> {
        Sleep {
            deadline,
            clock: *self,
        }
    }
}

/// Blocking sleep future; the CLI has no executor or detached task.
pub struct Sleep {
    deadline: u64,
    clock: SystemClock,
}

impl Future for Sleep {
    type Output = Result<(), ClockError>;

    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        if self.clock.now() >= self.deadline {
            Poll::Ready(Ok(()))
        } else {
            std::thread::sleep(Duration::from_millis(1));
            Poll::Pending
        }
    }
}

/// Current UTC timestamp in the workflow's accepted ISO-8601 form.
pub fn utc_now() -> Result<String, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "system clock is before the Unix epoch")?;
    let datetime = time::OffsetDateTime::from_unix_timestamp_nanos(
        i128::try_from(now.as_nanos()).map_err(|_| "system time is out of range")?,
    )
    .map_err(|_| "invalid system time")?;
    datetime
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| "failed to format system time".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkpoint_in_new_dir() -> FileStorage {
        let name = format!("publisher-checkpoint-{:016x}", getrandom::u64().unwrap());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir(&dir).unwrap();
        FileStorage::new(dir.join("checkpoint.json"))
    }

    #[test]
    fn local_apk_read_accepts_the_limit_and_rejects_one_more_byte() {
        let path =
            std::env::temp_dir().join(format!("publisher-{:016x}.apk", getrandom::u64().unwrap()));
        let token = path.to_str().unwrap();
        std::fs::write(&path, b"apk").unwrap();
        assert_eq!(FileSource.read(token, 3).into_inner().unwrap(), b"apk");
        let error = FileSource.read(token, 2).into_inner().unwrap_err();
        assert_eq!(error.kind, TransportFailureKind::BodyLimit);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn checkpoint_recovers_without_removing_abandoned_pid_file() {
        let storage = checkpoint_in_new_dir();
        let stale = storage
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&storage.path, b"old").unwrap();
        std::fs::write(&stale, b"interrupted").unwrap();

        let replacement = b"new";
        storage
            .write_checkpoint(replacement, replacement.len())
            .unwrap();

        assert_eq!(std::fs::read(&storage.path).unwrap(), replacement);
        assert_eq!(std::fs::read(stale).unwrap(), b"interrupted");
        std::fs::remove_dir_all(storage.directory()).unwrap();
    }

    #[test]
    fn checkpoint_retries_collisions_without_touching_stale_entries() {
        let storage = checkpoint_in_new_dir();
        let stale = storage.temporary_path(0, 0);
        std::fs::write(&stale, b"abandoned").unwrap();
        #[cfg(unix)]
        let link = storage.temporary_path(0, 1);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&stale, &link).unwrap();

        storage.replace_with_nonce(b"saved", 0).unwrap();

        assert_eq!(std::fs::read(&storage.path).unwrap(), b"saved");
        #[cfg(unix)]
        assert_eq!(std::fs::read_link(link).unwrap(), stale);
        assert_eq!(std::fs::read(stale).unwrap(), b"abandoned");
        std::fs::remove_dir_all(storage.directory()).unwrap();
    }

    #[test]
    fn checkpoint_collision_limit_preserves_previous_contents() {
        let storage = checkpoint_in_new_dir();
        std::fs::write(&storage.path, b"saved").unwrap();

        for attempt in 0..CHECKPOINT_ATTEMPTS {
            let path = storage.temporary_path(0, attempt);
            std::fs::write(path, [attempt]).unwrap();
        }

        let error = storage.replace_with_nonce(b"new", 0).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&storage.path).unwrap(), b"saved");

        for attempt in 0..CHECKPOINT_ATTEMPTS {
            let path = storage.temporary_path(0, attempt);
            assert_eq!(std::fs::read(path).unwrap(), [attempt]);
        }

        std::fs::remove_dir_all(storage.directory()).unwrap();
    }

    #[test]
    fn failed_checkpoint_rename_removes_only_the_new_temporary() {
        let storage = checkpoint_in_new_dir();
        std::fs::create_dir(&storage.path).unwrap();
        let stale = storage.temporary_path(0, 0);
        std::fs::write(&stale, b"abandoned").unwrap();

        assert!(storage.replace_with_nonce(b"new", 0).is_err());
        assert!(storage.path.is_dir());
        assert_eq!(std::fs::read(stale).unwrap(), b"abandoned");
        assert_eq!(std::fs::read_dir(storage.directory()).unwrap().count(), 2);
        std::fs::remove_dir_all(storage.directory()).unwrap();
    }

    #[test]
    fn checkpoints_serialize_writers_and_replace_private_files() {
        let dir = std::env::temp_dir().join(format!("publisher-storage-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let checkpoint_dir = dir.join("publisher");
        let path = checkpoint_dir.join("checkpoint.json");
        let storage = FileStorage::new(path.clone());
        let lock = storage.lock().unwrap();
        assert!(storage.lock().is_err());
        storage.write_checkpoint(b"pending", 8).unwrap();
        assert!(storage.write_checkpoint(b"overflow!", 8).is_err());
        assert_eq!(storage.read_checkpoint(8).unwrap().unwrap(), b"pending");
        storage.write_checkpoint(b"saved", 8).unwrap();
        assert_eq!(storage.read_checkpoint(8).unwrap().unwrap(), b"saved");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(
                checkpoint_dir.metadata().unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        drop(lock);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
