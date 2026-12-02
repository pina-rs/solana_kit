//! A conservative explicit HTTP endpoint. Credentials never come from the URL.

/// Validated explicit HTTP(S) endpoint without URL credentials or fragments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub(crate) secure: bool,
    pub(crate) authority: String,
    pub(crate) path: String,
}

impl Endpoint {
    /// Parses a conservative ASCII endpoint with explicit scheme and host.
    ///
    /// # Errors
    /// Rejects credentials, fragments, whitespace, invalid ports and authorities.
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        validate_characters(text)?;
        let (secure, rest) = scheme(text)?;
        let split = rest
            .bytes()
            .position(|byte| matches!(byte, b'/' | b'?'))
            .unwrap_or(rest.len());
        let authority = &rest[..split];
        let suffix = &rest[split..];
        validate_authority(authority)?;

        let path = if suffix.is_empty() {
            "/".into()
        } else if suffix.starts_with('?') {
            let mut path = String::with_capacity(suffix.len() + 1);
            path.push('/');
            path.push_str(suffix);
            path
        } else {
            suffix.into()
        };

        Ok(Self {
            secure,
            authority: authority.into(),
            path,
        })
    }
}

/// Rejects URL syntax that could smuggle credentials or alter HTTP framing.
fn validate_characters(text: &str) -> Result<(), &'static str> {
    if text.bytes().any(|byte| {
        !byte.is_ascii() || byte <= b' ' || matches!(byte, b'\x7f' | b'#' | b'@' | b'\\')
    }) {
        return Err("invalid endpoint characters");
    }

    Ok(())
}

/// Requires an explicit transport instead of guessing a scheme from the host.
fn scheme(text: &str) -> Result<(bool, &str), &'static str> {
    if let Some(rest) = text.strip_prefix("https://") {
        return Ok((true, rest));
    }

    text.strip_prefix("http://")
        .map(|rest| (false, rest))
        .ok_or("explicit http or https scheme required")
}

/// Bracketed IPv6 and conservative DNS names share the same explicit port rules.
fn validate_authority(authority: &str) -> Result<(), &'static str> {
    let (host, port) = if authority.starts_with('[') {
        ipv6_authority(authority)?
    } else {
        let (host, port) = authority
            .split_once(':')
            .map_or((authority, None), |(host, port)| (host, Some(port)));

        if !host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
        {
            return Err("invalid DNS or IPv4 host");
        }

        (host, port)
    };

    if host.is_empty() {
        return Err("empty host");
    }

    if let Some(port) = port {
        validate_port(port)?;
    }

    Ok(())
}

/// Separates IPv6 colons from the optional port separator without losing brackets.
fn ipv6_authority(authority: &str) -> Result<(&str, Option<&str>), &'static str> {
    let end = authority
        .bytes()
        .position(|byte| byte == b']')
        .ok_or("invalid IPv6 authority")?;

    if !is_valid_ipv6(&authority[1..end]) {
        return Err("invalid IPv6");
    }

    let port = authority[end + 1..].strip_prefix(':');

    if end + 1 != authority.len() && port.is_none() {
        return Err("invalid IPv6 port separator");
    }

    Ok((&authority[..=end], port))
}

/// Compact RFC 4291 IPv6 literal validator avoiding `core::net::parser` code bloat in WASM.
fn is_valid_ipv6(text: &str) -> bool {
    if text.is_empty() || text.len() > 45 {
        return false;
    }

    let mut groups = 0usize;
    let mut saw_compress = false;
    let bytes = text.as_bytes();
    let mut pos = 0usize;

    if bytes.starts_with(b"::") {
        saw_compress = true;
        pos = 2;

        if pos == bytes.len() {
            return true;
        }
    } else if bytes[0] == b':' {
        return false;
    }

    while pos < bytes.len() {
        let start = pos;

        while pos < bytes.len() && bytes[pos] != b':' {
            pos += 1;
        }

        let part = &text[start..pos];

        if pos == bytes.len() && part.bytes().any(|b| b == b'.') {
            if !is_valid_ipv4(part) {
                return false;
            }

            groups += 2;
            break;
        }

        if part.is_empty() || part.len() > 4 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }

        groups += 1;

        if pos < bytes.len() {
            pos += 1;

            if pos == bytes.len() {
                return false;
            }

            if bytes[pos] == b':' {
                if saw_compress {
                    return false;
                }

                saw_compress = true;
                pos += 1;

                if pos == bytes.len() {
                    break;
                }
            }
        }
    }

    if saw_compress {
        groups < 8
    } else {
        groups == 8
    }
}

fn is_valid_ipv4(text: &str) -> bool {
    let mut octets = 0usize;

    for part in text.split('.') {
        if part.is_empty()
            || (part.len() > 1 && part.starts_with('0'))
            || !part.bytes().all(|b| b.is_ascii_digit())
            || part.parse::<u8>().is_err()
        {
            return false;
        }

        octets += 1;
    }

    octets == 4
}

/// Rejects signs and empty ports even when the integer parser would accept them.
fn validate_port(port: &str) -> Result<(), &'static str> {
    if port.is_empty()
        || !port.bytes().all(|byte| byte.is_ascii_digit())
        || port.parse::<u16>().is_err()
    {
        return Err("invalid port");
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Endpoint;

    #[test]
    fn explicit_endpoints_and_ports_are_validated() {
        for endpoint in [
            "http://localhost",
            "https://node.example/rpc?q=7",
            "http://[::1]:8899/rpc",
            "http://127.0.0.1:0?x=y",
        ] {
            assert!(Endpoint::parse(endpoint).is_ok(), "{endpoint}");
        }

        for endpoint in [
            "localhost",
            "ftp://host",
            "http://",
            "http://user:pass@host",
            "http://host#fragment",
            "http://host/path\r\nx: y",
            "http://host:+80",
            "http://host:",
            "http://host:65536",
            "http://[::1]junk",
            "http://[invalid]",
            "http://x\\evil",
            "http://x:8:9",
            "https://nonascii-☃/",
        ] {
            assert!(Endpoint::parse(endpoint).is_err(), "{endpoint}");
        }

        for port in ["0", "1", "80", "443", "65535"] {
            assert!(Endpoint::parse(&format!("http://host:{port}/")).is_ok());
            assert!(Endpoint::parse(&format!("http://host:+{port}/")).is_err());
            assert!(Endpoint::parse(&format!("http://[::1]:+{port}/")).is_err());
        }
    }
}
