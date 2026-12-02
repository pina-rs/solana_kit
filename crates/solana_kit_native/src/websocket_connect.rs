//! One handshake future owns DNS, TCP and TLS until the caller receives the socket.
use crate::{ConfigError, WsConfig, WsError, endpoint::Endpoint};
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};
use tokio_rustls::{TlsConnector, client::TlsStream, rustls::pki_types::ServerName};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        client::IntoClientRequest,
        http::{HeaderMap, HeaderValue, Request},
    },
};

pub(crate) enum WsStream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for WsStream {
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

impl AsyncWrite for WsStream {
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

pub(crate) type Socket = WebSocketStream<WsStream>;

pub(crate) fn endpoint(value: &str) -> Result<Endpoint, ConfigError> {
    let mapped = if let Some(suffix) = value.strip_prefix("wss://") {
        format!("https://{suffix}")
    } else if let Some(suffix) = value.strip_prefix("ws://") {
        format!("http://{suffix}")
    } else {
        return Err(ConfigError("endpoint must use ws or wss"));
    };

    Endpoint::parse(&mapped)
}

pub(crate) async fn open(
    value: &str,
    endpoint: Endpoint,
    config: &WsConfig,
) -> Result<Socket, WsError> {
    open_selected(value, endpoint, config, None)
        .await
        .map(|(socket, _)| socket)
}

/// Performs one explicit upgrade, optionally offering WebSocket subprotocols.
pub(crate) async fn open_selected(
    value: &str,
    endpoint: Endpoint,
    config: &WsConfig,
    protocols: Option<&[&str]>,
) -> Result<(Socket, Vec<String>), WsError> {
    let tls = config.tls.build_arc().map_err(WsError::Config)?;
    let stream = connect_stream(&endpoint, tls).await?;
    let request = client_request(value, config, protocols)?;
    let (socket, response) =
        tokio_tungstenite::client_async_with_config(request, stream, Some(config.protocol()))
            .await
            .map_err(super::websocket::socket_error)?;
    ensure_no_extensions(response.headers())?;
    let protocols = match protocols {
        Some(_) => response_protocols(response.headers())?,
        None => Vec::new(),
    };

    Ok((socket, protocols))
}

async fn connect_stream(
    endpoint: &Endpoint,
    tls: Arc<tokio_rustls::rustls::ClientConfig>,
) -> Result<WsStream, WsError> {
    let tcp = TcpStream::connect((endpoint.host.as_str(), endpoint.port))
        .await
        .map_err(|_| WsError::Io)?;
    let _ = tcp.set_nodelay(true);

    if !endpoint.secure {
        return Ok(WsStream::Plain(tcp));
    }

    let name = ServerName::try_from(endpoint.host.clone()).map_err(|_| WsError::Tls)?;
    let stream = TlsConnector::from(tls)
        .connect(name, tcp)
        .await
        .map_err(|_| WsError::Tls)?;

    Ok(WsStream::Tls(Box::new(stream)))
}

fn client_request(
    value: &str,
    config: &WsConfig,
    protocols: Option<&[&str]>,
) -> Result<Request<()>, WsError> {
    let mut request = value
        .into_client_request()
        .map_err(|_| WsError::Handshake)?;
    request.headers_mut().extend(config.headers.clone());

    if let Some(protocols) = protocols {
        let joined = HeaderValue::from_str(&protocols.join(", "))
            .map_err(|_| WsError::Config(ConfigError("invalid WebSocket subprotocol")))?;
        request
            .headers_mut()
            .insert("sec-websocket-protocol", joined);
    }

    for value in request.headers_mut().values_mut() {
        value.set_sensitive(true);
    }

    Ok(request)
}

fn response_protocols(headers: &HeaderMap) -> Result<Vec<String>, WsError> {
    headers
        .get_all("sec-websocket-protocol")
        .iter()
        .map(|value| value.to_str().map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| WsError::Handshake)
}

fn ensure_no_extensions(headers: &HeaderMap) -> Result<(), WsError> {
    // Tungstenite 0.29 does not reject unsolicited extension headers itself.
    if headers.contains_key("sec-websocket-extensions") {
        return Err(WsError::Handshake);
    }

    Ok(())
}
