use futures_util::SinkExt;
use std::{
    io::Write as _,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
};
use tokio_tungstenite::tungstenite::Message as WsMessage;

const DECIMAL_BASE: u64 = 10;
const HEADER_TERMINATOR_LEN: usize = 4;
const READ_CHUNK_BYTES: usize = 1024;
const BALANCE_BUF_BYTES: usize = 4096;
const LARGE_BUF_BYTES: usize = 8192;

pub(crate) struct HttpRequestInfo {
    pub(crate) total_bytes: usize,
    pub(crate) want_close: bool,
    pub(crate) id: u64,
    pub(crate) accepts_gzip: bool,
}

struct ParsedHeaders {
    content_len: usize,
    want_close: bool,
    accepts_gzip: bool,
}

pub(crate) fn extract_id(req: &[u8]) -> Option<u64> {
    let needle = b"\"id\":";
    let pos = req.windows(needle.len()).position(|win| win == needle)?;
    let rest = &req[pos + needle.len()..];
    let mut id = 0u64;
    let mut found = false;

    for &byte in rest {
        if !byte.is_ascii_digit() {
            break;
        }

        id = id * DECIMAL_BASE + u64::from(byte - b'0');
        found = true;
    }

    found.then_some(id)
}

pub(crate) fn gzip_bytes(input: &[u8]) -> Vec<u8> {
    let mut child = Command::new("gzip")
        .arg("-6")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("gzip binary available");
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());

    out.stdout
}

async fn read_until_header_end(socket: &mut TcpStream, buf: &mut Vec<u8>) -> Option<usize> {
    let mut chunk = [0u8; READ_CHUNK_BYTES];

    loop {
        let count = socket.read(&mut chunk).await.ok()?;

        if count == 0 {
            return None;
        }

        buf.extend_from_slice(&chunk[..count]);

        if let Some(pos) = buf
            .windows(HEADER_TERMINATOR_LEN)
            .position(|win| win == b"\r\n\r\n")
        {
            return Some(pos + HEADER_TERMINATOR_LEN);
        }
    }
}

fn apply_header_line(headers: &mut ParsedHeaders, line: &str) {
    let Some((name, val)) = line.split_once(':') else {
        return;
    };

    let lower_val = val.trim().to_ascii_lowercase();

    match name.trim().to_ascii_lowercase().as_str() {
        "content-length" => headers.content_len = lower_val.parse().unwrap_or(0),
        "connection" => headers.want_close |= lower_val.contains("close"),
        "accept-encoding" => headers.accepts_gzip |= lower_val.contains("gzip"),
        _ => {}
    }
}

fn parse_headers(head: &str) -> ParsedHeaders {
    let mut headers = ParsedHeaders {
        content_len: 0,
        want_close: false,
        accepts_gzip: false,
    };

    for line in head.lines() {
        apply_header_line(&mut headers, line);
    }

    headers
}

async fn read_remaining_body(
    socket: &mut TcpStream,
    buf: &mut Vec<u8>,
    target_len: usize,
) -> Option<()> {
    let mut chunk = [0u8; READ_CHUNK_BYTES];

    while buf.len() < target_len {
        let count = socket.read(&mut chunk).await.ok()?;

        if count == 0 {
            return None;
        }

        buf.extend_from_slice(&chunk[..count]);
    }

    Some(())
}

pub(crate) async fn read_http_request(
    socket: &mut TcpStream,
    buf: &mut Vec<u8>,
) -> Option<HttpRequestInfo> {
    buf.clear();
    let header_end = read_until_header_end(socket, buf).await?;
    let head = std::str::from_utf8(&buf[..header_end]).ok()?;
    let headers = parse_headers(head);
    let total_bytes = header_end + headers.content_len;
    read_remaining_body(socket, buf, total_bytes).await?;

    let body = &buf[header_end..total_bytes];
    let id = extract_id(body).unwrap_or(1);

    Some(HttpRequestInfo {
        total_bytes,
        want_close: headers.want_close,
        id,
        accepts_gzip: headers.accepts_gzip,
    })
}

async fn write_balance_response(
    socket: &mut TcpStream,
    req: &HttpRequestInfo,
    bytes_counter: &AtomicUsize,
) -> Option<()> {
    let body = format!(
        concat!(
            r#"{{"jsonrpc":"2.0","id":{id},"result":{{"#,
            r#""context":{{"slot":312345678}},"value":123456789}}}}"#,
        ),
        id = req.id,
    );
    let conn_hdr = if req.want_close {
        "close"
    } else {
        "keep-alive"
    };

    let resp = format!(
        concat!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n",
            "Connection: {conn_hdr}\r\nContent-Length: {len}\r\n\r\n{body}",
        ),
        conn_hdr = conn_hdr,
        len = body.len(),
        body = body,
    );

    bytes_counter.fetch_add(resp.len(), Ordering::Relaxed);
    socket.write_all(resp.as_bytes()).await.ok()?;

    Some(())
}

/// Serves sequential keep-alive balance requests on a single connection while counting bytes.
async fn serve_balance_connection(mut socket: TcpStream, bytes_counter: Arc<AtomicUsize>) {
    let mut buf = vec![0u8; BALANCE_BUF_BYTES];

    loop {
        let Some(req) = read_http_request(&mut socket, &mut buf).await else {
            break;
        };

        bytes_counter.fetch_add(req.total_bytes, Ordering::Relaxed);

        if write_balance_response(&mut socket, &req, &bytes_counter)
            .await
            .is_none()
        {
            break;
        }

        if req.want_close {
            break;
        }
    }
}

pub(crate) fn spawn_balance_server(
    listener: TcpListener,
    total_bytes: Arc<AtomicUsize>,
    total_conns: Arc<AtomicUsize>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                break;
            };

            let _ = socket.set_nodelay(true);
            total_conns.fetch_add(1, Ordering::Relaxed);
            tokio::spawn(serve_balance_connection(socket, total_bytes.clone()));
        }
    })
}

async fn write_large_response(
    socket: &mut TcpStream,
    req: &HttpRequestInfo,
    plain: &[Vec<u8>],
    gzip: &[Vec<u8>],
    resp_bytes: &AtomicUsize,
) -> Option<()> {
    let idx = (req.id as usize).min(plain.len() - 1);
    let (body, enc_hdr) = if req.accepts_gzip {
        (&gzip[idx][..], "Content-Encoding: gzip\r\n")
    } else {
        (&plain[idx][..], "")
    };

    let conn_hdr = if req.want_close {
        "close"
    } else {
        "keep-alive"
    };

    let head = format!(
        concat!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n",
            "{enc_hdr}Connection: {conn_hdr}\r\nContent-Length: {len}\r\n\r\n",
        ),
        enc_hdr = enc_hdr,
        conn_hdr = conn_hdr,
        len = body.len(),
    );

    resp_bytes.store(head.len() + body.len(), Ordering::Relaxed);
    socket.write_all(head.as_bytes()).await.ok()?;
    socket.write_all(body).await.ok()?;

    Some(())
}

/// Serves large plain or gzipped HTTP responses on a connection while recording wire size.
async fn serve_large_connection(
    mut socket: TcpStream,
    resp_bytes: Arc<AtomicUsize>,
    plain: Arc<Vec<Vec<u8>>>,
    gzip: Arc<Vec<Vec<u8>>>,
) {
    let mut buf = vec![0u8; LARGE_BUF_BYTES];

    loop {
        let Some(req) = read_http_request(&mut socket, &mut buf).await else {
            break;
        };

        if write_large_response(&mut socket, &req, &plain, &gzip, &resp_bytes)
            .await
            .is_none()
        {
            break;
        }

        if req.want_close {
            break;
        }
    }
}

pub(crate) fn spawn_large_response_server(
    listener: TcpListener,
    resp_bytes: Arc<AtomicUsize>,
    plain: Arc<Vec<Vec<u8>>>,
    gzip: Arc<Vec<Vec<u8>>>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                break;
            };

            let _ = socket.set_nodelay(true);
            tokio::spawn(serve_large_connection(
                socket,
                resp_bytes.clone(),
                plain.clone(),
                gzip.clone(),
            ));
        }
    })
}

async fn serve_ws_connection(stream: TcpStream, frame: String, count: usize) {
    let Ok(mut ws_stream) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };

    for _ in 0..count {
        let msg = WsMessage::Text(frame.clone().into());

        if ws_stream.send(msg).await.is_err() {
            break;
        }
    }

    let _ = ws_stream.close(None).await;
}

pub(crate) fn spawn_ws_server(
    listener: TcpListener,
    frame: String,
    count: usize,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };

            let _ = stream.set_nodelay(true);
            tokio::spawn(serve_ws_connection(stream, frame.clone(), count));
        }
    })
}
