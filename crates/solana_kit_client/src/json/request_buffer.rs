//! Single-pass bounded JSON-RPC request serialization with inline container and depth checks.

use std::io::{self, Write};

use serde::Serialize;

use crate::{Error, Limits};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Root {
    Unknown,
    Container,
    Scalar,
}

impl Root {
    fn observe(&mut self, bytes: &[u8]) {
        if *self != Self::Unknown {
            return;
        }

        *self = match bytes.first() {
            Some(b'[' | b'{') => Self::Container,
            Some(_) => Self::Scalar,
            None => Self::Unknown,
        };
    }
}

#[derive(Clone, Copy)]
enum ScanState {
    Outside,
    String,
    Escape,
}

struct RequestBuffer {
    bytes: Vec<u8>,
    limit: usize,
    max_depth: usize,
    depth: usize,
    state: ScanState,
    root: Root,
    prefix_exceeded: bool,
    exceeded: bool,
    depth_exceeded: bool,
}

impl RequestBuffer {
    #[inline(never)]
    fn new(id: u64, method_name: &'static str, limits: Limits) -> Self {
        let mut id_buf = [0u8; 20];
        let id_bytes = format_u64(id, &mut id_buf);
        let prefix_len = 22 + id_bytes.len() + 11 + method_name.len() + 11;
        let prefix_exceeded = prefix_len.saturating_add(1) > limits.bytes;

        let bytes = if prefix_exceeded {
            Vec::new()
        } else {
            let mut buf = Vec::with_capacity(limits.bytes.min(prefix_len + 128));
            buf.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":");
            buf.extend_from_slice(id_bytes);
            buf.extend_from_slice(b",\"method\":\"");
            buf.extend_from_slice(method_name.as_bytes());
            buf.extend_from_slice(b"\",\"params\":");
            buf
        };

        Self {
            bytes,
            limit: limits.bytes,
            max_depth: limits.depth,
            depth: 1,
            state: ScanState::Outside,
            root: Root::Unknown,
            prefix_exceeded,
            exceeded: false,
            depth_exceeded: false,
        }
    }

    #[inline(never)]
    fn finish(mut self, result: serde_json::Result<()>) -> Result<Vec<u8>, Error> {
        if self.exceeded {
            return Err(Error::BodyLimit);
        }

        result?;

        if self.root != Root::Container {
            return Err(Error::Envelope);
        }

        if self.prefix_exceeded || self.bytes.len() >= self.limit {
            return Err(Error::BodyLimit);
        }

        if self.depth_exceeded || self.max_depth == 0 {
            return Err(Error::DepthLimit);
        }

        self.bytes.push(b'}');
        Ok(self.bytes)
    }
}

impl Write for RequestBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.root.observe(bytes);

        // Invalid scalar output needs no buffer. Let the producer finish so its
        // own serialization error still precedes the client's envelope error.
        if self.root != Root::Container {
            return Ok(bytes.len());
        }

        // Reserve 1 byte for the closing '}' of the outer JSON-RPC object.
        let budget = self.limit.saturating_sub(1);

        if self.prefix_exceeded
            || self.exceeded
            || bytes.len() > budget.saturating_sub(self.bytes.len())
        {
            self.exceeded = true;

            return Err(io::Error::other("request byte budget exceeded"));
        }

        for &byte in bytes {
            match (self.state, byte) {
                (ScanState::Outside, b'{' | b'[') => {
                    self.depth += 1;

                    if self.depth > self.max_depth {
                        self.depth_exceeded = true;
                    }
                }
                (ScanState::Outside, b'}' | b']') => {
                    self.depth = self.depth.saturating_sub(1);
                }
                (ScanState::Outside, b'"') | (ScanState::Escape, _) => {
                    self.state = ScanState::String;
                }
                (ScanState::String, b'\\') => self.state = ScanState::Escape,
                (ScanState::String, b'"') => self.state = ScanState::Outside,
                _ => {}
            }
        }

        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Serializes a complete JSON-RPC 2.0 request envelope in one pass without intermediate buffers.
pub(super) fn encode_request(
    id: u64,
    method_name: &'static str,
    params: &impl Serialize,
    limits: Limits,
) -> Result<Vec<u8>, Error> {
    let mut buffer = RequestBuffer::new(id, method_name, limits);
    let result = serde_json::to_writer(&mut buffer, params);
    buffer.finish(result)
}

fn format_u64(mut value: u64, buf: &mut [u8; 20]) -> &[u8] {
    let mut index = buf.len();

    loop {
        index -= 1;
        buf[index] = b'0' + (value % 10) as u8;
        value /= 10;

        if value == 0 {
            break;
        }
    }

    &buf[index..]
}
