//! One owned socket and HTTP driver, polled in the exchange itself.
use crate::{NativeHttp, gzip};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{
    Version,
    body::{Body, Incoming},
    client::conn::http1,
    http::header,
};
use hyper_util::rt::TokioIo;
use solana_kit_client::{Reply, Request, TransportError, TransportFailureKind as Kind};
use std::borrow::Cow;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
    time::timeout,
};
use tokio_rustls::{TlsConnector, client::TlsStream, rustls::pki_types::ServerName};

const IDLE_TTL: Duration = Duration::from_secs(30);
const INITIAL_BODY_CAP_LIMIT: usize = 65_536;
const GZIP_WIRE_OVERHEAD_BYTES: usize = 4096;

enum HttpStream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for HttpStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_read(cx, buf),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for HttpStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write(cx, buf),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_flush(cx),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(cx),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_shutdown(cx),
        }
    }
}

pub(crate) struct IdleConnection {
    sender: http1::SendRequest<Full<Bytes>>,
    connection: http1::Connection<TokioIo<HttpStream>, Full<Bytes>>,
    returned_at: Instant,
}

impl IdleConnection {
    fn is_fresh(&self) -> bool {
        self.returned_at.elapsed() < IDLE_TTL && !self.sender.is_closed()
    }
}

pub(crate) async fn execute(
    adapter: &NativeHttp,
    request: Request,
) -> Result<Reply, TransportError> {
    execute_http(
        adapter,
        HttpRequest {
            method: "POST",
            target: Cow::Borrowed(&adapter.endpoint.path),
            body: request.body,
            content_type: Some("application/json"),
            max_reply_bytes: request.max_reply_bytes,
        },
    )
    .await
}

pub(crate) struct HttpRequest<'a> {
    pub(crate) method: &'static str,
    pub(crate) target: Cow<'a, str>,
    pub(crate) body: Vec<u8>,
    pub(crate) content_type: Option<&'static str>,
    pub(crate) max_reply_bytes: usize,
}

pub(crate) async fn execute_http(
    adapter: &NativeHttp,
    request: HttpRequest<'_>,
) -> Result<Reply, TransportError> {
    timeout(adapter.config.exchange_timeout, run(adapter, request))
        .await
        .map_err(|error| TransportError::with_source(Kind::Deadline, error))?
}

async fn run(adapter: &NativeHttp, request: HttpRequest<'_>) -> Result<Reply, TransportError> {
    let limit = request.max_reply_bytes;
    let outgoing = outgoing(adapter, request)?;

    let unsent = match take_live_idle(adapter).await {
        Some((sender, connection)) => {
            match try_drive_idle(adapter, sender, connection, outgoing, limit).await? {
                IdleSendOutcome::Reply(reply) => return Ok(reply),
                IdleSendOutcome::Unsent(request) => *request,
            }
        }
        None => outgoing,
    };

    let (sender, connection) = open_and_handshake(adapter).await?;
    drive_exchange(adapter, sender, connection, unsent, limit).await
}

enum IdleSendOutcome {
    Reply(Reply),
    Unsent(Box<hyper::Request<Full<Bytes>>>),
}

async fn open_and_handshake(
    adapter: &NativeHttp,
) -> Result<
    (
        http1::SendRequest<Full<Bytes>>,
        http1::Connection<TokioIo<HttpStream>, Full<Bytes>>,
    ),
    TransportError,
> {
    let stream = timeout(adapter.config.connect_timeout, open(adapter))
        .await
        .map_err(|error| TransportError::with_source(Kind::Deadline, error))??;
    handshake(adapter, stream).await
}

/// Attempts to reuse an idle connection, returning the unsent request if the peer closed first.
async fn try_drive_idle(
    adapter: &NativeHttp,
    mut sender: http1::SendRequest<Full<Bytes>>,
    mut connection: http1::Connection<TokioIo<HttpStream>, Full<Bytes>>,
    outgoing: hyper::Request<Full<Bytes>>,
    limit: usize,
) -> Result<IdleSendOutcome, TransportError> {
    let send = sender.try_send_request(outgoing);
    let send_future = async move {
        match send.await {
            Ok(response) => Ok(Ok(response)),
            Err(mut error) => match error.take_message() {
                Some(unsent) => Ok(Err(Box::new(unsent))),
                None => Err(http_error(error.into_error())),
            },
        }
    };
    let (send_result, connection_done) = poll_with_connection(send_future, &mut connection).await?;

    let response = match send_result {
        Ok(response) => response,
        Err(unsent) => return Ok(IdleSendOutcome::Unsent(unsent)),
    };

    let reply = finish_response(
        adapter,
        sender,
        connection,
        response,
        connection_done,
        limit,
    )
    .await?;
    Ok(IdleSendOutcome::Reply(reply))
}

async fn take_live_idle(
    adapter: &NativeHttp,
) -> Option<(
    http1::SendRequest<Full<Bytes>>,
    http1::Connection<TokioIo<HttpStream>, Full<Bytes>>,
)> {
    let mut idle = take_idle(adapter)?;

    if is_connection_alive(&mut idle.sender, &mut idle.connection).await {
        Some((idle.sender, idle.connection))
    } else {
        None
    }
}

/// Verifies an idle connection has not been closed by the peer before writing any bytes.
async fn is_connection_alive(
    sender: &mut http1::SendRequest<Full<Bytes>>,
    connection: &mut http1::Connection<TokioIo<HttpStream>, Full<Bytes>>,
) -> bool {
    if sender.is_closed() {
        return false;
    }

    let polled_closed = futures_util::future::poll_fn(|cx| {
        Poll::Ready(Pin::new(&mut *connection).poll(cx).is_ready())
    })
    .await;

    if polled_closed || sender.is_closed() {
        return false;
    }

    tokio::select! {
        ready = sender.ready() => ready.is_ok(),
        _ = &mut *connection => false,
    }
}

async fn open(adapter: &NativeHttp) -> Result<HttpStream, TransportError> {
    let endpoint = &adapter.endpoint;
    let socket = TcpStream::connect((endpoint.host.as_str(), endpoint.port))
        .await
        .map_err(|error| TransportError::with_source(Kind::Io, error))?;
    let _ = socket.set_nodelay(true);

    if !endpoint.secure {
        return Ok(HttpStream::Plain(socket));
    }

    let name = ServerName::try_from(endpoint.host.clone())
        .map_err(|error| TransportError::with_source(Kind::Denied, error))?;
    let stream = TlsConnector::from(adapter.tls.clone())
        .connect(name, socket)
        .await
        .map_err(|error| TransportError::with_source(Kind::Io, error))?;

    Ok(HttpStream::Tls(Box::new(stream)))
}

async fn handshake(
    adapter: &NativeHttp,
    stream: HttpStream,
) -> Result<
    (
        http1::SendRequest<Full<Bytes>>,
        http1::Connection<TokioIo<HttpStream>, Full<Bytes>>,
    ),
    TransportError,
> {
    let mut builder = http1::Builder::new();
    builder
        .max_headers(adapter.config.max_headers)
        .max_header_size(adapter.config.max_header_bytes)
        .max_buf_size(adapter.config.max_read_buffer);
    builder
        .handshake(TokioIo::new(stream))
        .await
        .map_err(http_error)
}

/// Drives request send and response collection alongside the owned HTTP/1 connection.
async fn drive_exchange(
    adapter: &NativeHttp,
    mut sender: http1::SendRequest<Full<Bytes>>,
    mut connection: http1::Connection<TokioIo<HttpStream>, Full<Bytes>>,
    outgoing: hyper::Request<Full<Bytes>>,
    limit: usize,
) -> Result<Reply, TransportError> {
    let send = sender.send_request(outgoing);
    let send_future = async move { send.await.map_err(http_error) };
    let (response, connection_done) = poll_with_connection(send_future, &mut connection).await?;
    finish_response(
        adapter,
        sender,
        connection,
        response,
        connection_done,
        limit,
    )
    .await
}

async fn finish_response(
    adapter: &NativeHttp,
    sender: http1::SendRequest<Full<Bytes>>,
    mut connection: http1::Connection<TokioIo<HttpStream>, Full<Bytes>>,
    response: hyper::Response<Incoming>,
    mut connection_done: bool,
    limit: usize,
) -> Result<Reply, TransportError> {
    let keep_alive = !connection_done && response_keep_alive(&response);

    let reply = if connection_done {
        collect(response, limit).await?
    } else {
        let (reply, finished) =
            poll_with_connection(collect(response, limit), &mut connection).await?;
        connection_done = finished;
        reply
    };

    if keep_alive && !connection_done && !sender.is_closed() {
        store_idle(
            adapter,
            IdleConnection {
                sender,
                connection,
                returned_at: Instant::now(),
            },
        );
    }

    Ok(reply)
}

/// Polls `operation` alongside the borrowed connection driver so cancellation closes the socket.
async fn poll_with_connection<F, T>(
    operation: F,
    connection: &mut http1::Connection<TokioIo<HttpStream>, Full<Bytes>>,
) -> Result<(T, bool), TransportError>
where
    F: Future<Output = Result<T, TransportError>>,
{
    tokio::pin!(operation);

    // The driver is borrowed here, never spawned; cancellation closes the socket.
    tokio::select! {
        biased;
        result = &mut operation => Ok((result?, false)),
        conn_result = &mut *connection => {
            let output = finish_after_connection_exit(operation, conn_result).await?;
            Ok((output, true))
        }
    }
}

async fn finish_after_connection_exit<F, T>(
    operation: Pin<&mut F>,
    conn_result: Result<(), hyper::Error>,
) -> Result<T, TransportError>
where
    F: Future<Output = Result<T, TransportError>>,
{
    match conn_result {
        Ok(()) => operation.await,
        Err(conn_err) => operation.await.map_err(|_| http_error(conn_err)),
    }
}

fn response_keep_alive(response: &hyper::Response<Incoming>) -> bool {
    let has_close = response
        .headers()
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| {
            value
                .split(',')
                .any(|token| token.trim().eq_ignore_ascii_case("close"))
        });

    if has_close {
        return false;
    }

    if response.version() == Version::HTTP_11 {
        return true;
    }

    response
        .headers()
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| {
            value
                .split(',')
                .any(|token| token.trim().eq_ignore_ascii_case("keep-alive"))
        })
}

fn take_idle(adapter: &NativeHttp) -> Option<IdleConnection> {
    let slot = adapter
        .idle
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()?;

    slot.is_fresh().then_some(slot)
}

fn store_idle(adapter: &NativeHttp, connection: IdleConnection) {
    let mut guard = adapter
        .idle
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = Some(connection);
}

/// Builds the caller method and target with default keep-alive and gzip advertisement.
fn outgoing(
    adapter: &NativeHttp,
    request: HttpRequest<'_>,
) -> Result<hyper::Request<Full<Bytes>>, TransportError> {
    let mut outgoing = hyper::Request::builder()
        .method(request.method)
        .uri(request.target.as_ref())
        .body(Full::new(Bytes::from(request.body)))
        .map_err(|error| TransportError::with_source(Kind::Denied, error))?;

    let headers = outgoing.headers_mut();
    *headers = adapter.config.headers.clone();
    headers.insert(header::HOST, adapter.host_header.clone());

    if let Some(content_type) = request.content_type {
        headers.insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static(content_type),
        );
    }

    if !headers.contains_key(header::ACCEPT_ENCODING) {
        headers.insert(
            header::ACCEPT_ENCODING,
            header::HeaderValue::from_static("gzip"),
        );
    }

    Ok(outgoing)
}

enum BodyEncoding {
    Plain,
    Gzip,
}

fn parse_content_encoding(
    response: &hyper::Response<Incoming>,
) -> Result<BodyEncoding, TransportError> {
    let mut encoding = BodyEncoding::Plain;

    for value in response.headers().get_all(header::CONTENT_ENCODING) {
        let text = value
            .to_str()
            .map_err(|_| TransportError::new(Kind::InvalidResponse))?;

        for token in text.split(',') {
            encoding = apply_encoding_token(encoding, token.trim())?;
        }
    }

    Ok(encoding)
}

fn apply_encoding_token(
    current: BodyEncoding,
    token: &str,
) -> Result<BodyEncoding, TransportError> {
    if token.is_empty() || token.eq_ignore_ascii_case("identity") {
        return Ok(current);
    }

    let is_gzip = token.eq_ignore_ascii_case("gzip") || token.eq_ignore_ascii_case("x-gzip");

    if is_gzip && matches!(current, BodyEncoding::Plain) {
        return Ok(BodyEncoding::Gzip);
    }

    Err(TransportError::new(Kind::InvalidResponse))
}

async fn collect(
    response: hyper::Response<Incoming>,
    limit: usize,
) -> Result<Reply, TransportError> {
    let status = response.status().as_u16();
    let encoding = parse_content_encoding(&response)?;
    let mut incoming = response.into_body();

    if matches!(encoding, BodyEncoding::Gzip) {
        return collect_gzip(status, incoming, limit).await;
    }

    let lower = incoming.size_hint().lower();

    if lower > u64::try_from(limit).unwrap_or(u64::MAX) {
        return Err(TransportError::new(Kind::BodyLimit));
    }

    let initial_cap = usize::try_from(lower)
        .unwrap_or(0)
        .min(INITIAL_BODY_CAP_LIMIT);
    let mut body = Vec::with_capacity(initial_cap);

    while let Some(frame) = incoming.frame().await {
        let frame = frame.map_err(http_error)?;

        if let Ok(bytes) = frame.into_data() {
            append(&mut body, &bytes, limit)?;
        }
    }

    Ok(Reply { status, body })
}

/// Collects a gzip-encoded HTTP response under bounded wire and output budgets.
#[inline(never)]
async fn collect_gzip(
    status: u16,
    mut incoming: Incoming,
    limit: usize,
) -> Result<Reply, TransportError> {
    // Bound raw compressed wire bytes as well as decompressed output bytes.
    let compressed_limit = limit
        .saturating_mul(2)
        .saturating_add(GZIP_WIRE_OVERHEAD_BYTES);
    let lower = incoming.size_hint().lower();

    if lower > u64::try_from(compressed_limit).unwrap_or(u64::MAX) {
        return Err(TransportError::new(Kind::BodyLimit));
    }

    let mut buffer = CompressedBuffer::new();

    while let Some(frame) = incoming.frame().await {
        let frame = frame.map_err(http_error)?;

        if let Ok(bytes) = frame.into_data() {
            buffer.push(bytes, compressed_limit)?;
        }
    }

    let body = buffer.decompress(status, limit)?;
    Ok(Reply { status, body })
}

/// Accumulates compressed HTTP frames without copying single-frame responses.
struct CompressedBuffer {
    first: Option<Bytes>,
    combined: Vec<u8>,
}

impl CompressedBuffer {
    fn new() -> Self {
        Self {
            first: None,
            combined: Vec::new(),
        }
    }

    fn push(&mut self, bytes: Bytes, limit: usize) -> Result<(), TransportError> {
        if bytes.is_empty() {
            return Ok(());
        }

        if !self.combined.is_empty() {
            return append(&mut self.combined, &bytes, limit);
        }

        if let Some(prev) = self.first.take() {
            return self.combine(prev, &bytes, limit);
        }

        if bytes.len() > limit {
            return Err(TransportError::new(Kind::BodyLimit));
        }

        self.first = Some(bytes);
        Ok(())
    }

    fn combine(&mut self, prev: Bytes, next: &[u8], limit: usize) -> Result<(), TransportError> {
        let needed = prev
            .len()
            .checked_add(next.len())
            .ok_or_else(|| TransportError::new(Kind::BodyLimit))?;

        if needed > limit {
            return Err(TransportError::new(Kind::BodyLimit));
        }

        self.combined
            .try_reserve(needed)
            .map_err(|error| TransportError::with_source(Kind::BodyLimit, error))?;
        self.combined.extend_from_slice(&prev);
        self.combined.extend_from_slice(next);
        Ok(())
    }

    fn decompress(self, status: u16, limit: usize) -> Result<Vec<u8>, TransportError> {
        if !self.combined.is_empty() {
            gzip::decompress(&self.combined, limit)
        } else if let Some(single) = self.first {
            gzip::decompress(&single, limit)
        } else if is_bodyless_status(status) {
            Ok(Vec::new())
        } else {
            Err(TransportError::new(Kind::InvalidResponse))
        }
    }
}

fn is_bodyless_status(status: u16) -> bool {
    const INFO_START: u16 = 100;
    const INFO_END: u16 = 200;
    const NO_CONTENT: u16 = 204;
    const NOT_MODIFIED: u16 = 304;

    (INFO_START..INFO_END).contains(&status) || status == NO_CONTENT || status == NOT_MODIFIED
}

/// Checks untrusted lengths before reserving or copying into the collected body.
fn append(body: &mut Vec<u8>, bytes: &[u8], limit: usize) -> Result<(), TransportError> {
    if bytes.len() > limit.saturating_sub(body.len()) {
        return Err(TransportError::new(Kind::BodyLimit));
    }

    body.try_reserve(bytes.len())
        .map_err(|error| TransportError::with_source(Kind::BodyLimit, error))?;
    body.extend_from_slice(bytes);

    Ok(())
}

fn http_error(error: hyper::Error) -> TransportError {
    let kind = if error.is_parse() && error.to_string() == "message head is too large" {
        Kind::HeaderLimit
    } else if error.is_parse() || error.is_incomplete_message() || error.is_body_write_aborted() {
        Kind::InvalidResponse
    } else {
        Kind::Io
    };

    TransportError::with_source(kind, error)
}
