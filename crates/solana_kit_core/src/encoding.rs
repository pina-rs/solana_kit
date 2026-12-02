//! Bounded base58 parsing and stack encoding shared by fixed-byte public values.

use core::fmt;

const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
const BASE_58: u32 = 58;
const BASE_58_5: u64 = 58 * 58 * 58 * 58 * 58;
const POW58: [u64; 6] = [1, 58, 3_364, 195_112, 11_316_496, BASE_58_5];

const DECODE_TABLE: [u8; 128] = {
    let mut table = [0xff; 128];
    let mut index = 0;

    while index < 58 {
        table[ALPHABET[index] as usize] = index as u8;
        index += 1;
    }

    table
};

/// Domain that owns a fixed-byte parse failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueKind {
    /// Account or program address.
    Address,
    /// Hash or blockhash.
    Hash,
    /// Ed25519 signature.
    Signature,
}

/// A fixed-byte value could not be decoded from its external representation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParseError {
    /// The text contains a character outside the Bitcoin base58 alphabet.
    InvalidBase58 {
        /// Value boundary that rejected the alphabet.
        kind: ValueKind,
    },
    /// The decoded bytes do not have the required fixed length.
    WrongLength {
        /// Value boundary that rejected the decoded length.
        kind: ValueKind,
        /// Required number of bytes.
        expected: usize,
        /// Actual number of decoded bytes.
        actual: usize,
    },
    /// The text is longer than any encoding of this value can be.
    EncodedLengthExceeded {
        /// Value boundary that rejected the encoded length.
        kind: ValueKind,
        /// Maximum accepted number of UTF-8 bytes.
        maximum: usize,
        /// Actual number of UTF-8 bytes.
        actual: usize,
    },
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBase58 { .. } => formatter.write_str("invalid base58 character"),
            Self::WrongLength {
                expected, actual, ..
            } => {
                write!(formatter, "expected {expected} bytes, received {actual}")
            }
            Self::EncodedLengthExceeded {
                maximum, actual, ..
            } => {
                write!(
                    formatter,
                    "encoded length {actual} exceeds maximum {maximum}"
                )
            }
        }
    }
}

impl core::error::Error for ParseError {}

/// Encodes a 32-byte or 64-byte value into a caller-supplied stack buffer without allocating.
pub(crate) fn encode_fixed<const MAX_OUT: usize>(bytes: &[u8], out: &mut [u8; MAX_OUT]) -> usize {
    let leading_zeros = bytes.iter().take_while(|byte| **byte == 0).count();

    if leading_zeros == bytes.len() {
        out[..leading_zeros].fill(b'1');

        return leading_zeros;
    }

    let mut limbs = [0u32; 18];
    let len = bytes_to_base58_limbs(&bytes[(leading_zeros / 4) * 4..], &mut limbs);
    out[..leading_zeros].fill(b'1');

    write_base58_limbs(&limbs[..len], &mut out[leading_zeros..]) + leading_zeros
}

fn bytes_to_base58_limbs(words_bytes: &[u8], limbs: &mut [u32; 18]) -> usize {
    let mut len = 0usize;

    for &chunk in words_bytes.as_chunks::<4>().0 {
        let mut carry = u64::from(u32::from_be_bytes(chunk));

        for slot in &mut limbs[..len] {
            carry += u64::from(*slot) << 32;
            *slot = (carry % BASE_58_5) as u32;
            carry /= BASE_58_5;
        }

        while carry > 0 {
            limbs[len] = (carry % BASE_58_5) as u32;
            carry /= BASE_58_5;
            len += 1;
        }
    }

    len
}

fn write_base58_limbs(limbs: &[u32], out: &mut [u8]) -> usize {
    let mut pos = 0usize;

    if let Some((&top, rest)) = limbs.split_last() {
        let mut digits = [0u8; 5];
        let mut count = 0usize;
        let mut value = top;

        while value > 0 {
            digits[count] = ALPHABET[(value % BASE_58) as usize];
            value /= BASE_58;
            count += 1;
        }

        for index in (0..count).rev() {
            out[pos] = digits[index];
            pos += 1;
        }

        for &limb in rest.iter().rev() {
            let mut value = limb;

            for offset in (0..5).rev() {
                out[pos + offset] = ALPHABET[(value % BASE_58) as usize];
                value /= BASE_58;
            }

            pos += 5;
        }
    }

    pos
}

/// Decodes fixed-byte base58 text on the stack without allocating.
pub(crate) fn decode<const N: usize>(
    text: &str,
    maximum: usize,
    kind: ValueKind,
) -> Result<[u8; N], ParseError> {
    if text.len() > maximum {
        return Err(ParseError::EncodedLengthExceeded {
            kind,
            maximum,
            actual: text.len(),
        });
    }

    let raw = text.as_bytes();
    let leading_zeros = raw.iter().take_while(|byte| **byte == b'1').count();
    let mut words = [0u32; 17];
    let len = decode_chunks(&raw[leading_zeros..], &mut words, kind)?;
    let nonzero_bytes = if len == 0 {
        0
    } else {
        (len - 1) * 4 + (4 - (words[len - 1].leading_zeros() as usize / 8))
    };
    let actual = leading_zeros + nonzero_bytes;

    if actual != N {
        return Err(ParseError::WrongLength {
            kind,
            expected: N,
            actual,
        });
    }

    let mut out = [0u8; N];
    write_decoded_words(&words[..len], &mut out[leading_zeros..]);
    Ok(out)
}

fn decode_chunks(
    bytes: &[u8],
    words: &mut [u32; 17],
    kind: ValueKind,
) -> Result<usize, ParseError> {
    let mut len = 0usize;

    for chunk in bytes.chunks(5) {
        let mut val = 0u64;

        for &byte in chunk {
            let digit = usize::from(byte);

            if digit >= 128 || DECODE_TABLE[digit] == 0xff {
                return Err(ParseError::InvalidBase58 { kind });
            }

            val = val * u64::from(BASE_58) + u64::from(DECODE_TABLE[digit]);
        }

        let mult = POW58[chunk.len()];
        let mut carry = val;

        for slot in &mut words[..len] {
            carry += u64::from(*slot) * mult;
            *slot = carry as u32;
            carry >>= 32;
        }

        if carry > 0 {
            words[len] = carry as u32;
            len += 1;
        }
    }

    Ok(len)
}

fn write_decoded_words(words: &[u32], out: &mut [u8]) {
    let Some((&top, rest)) = words.split_last() else {
        return;
    };

    let top_bytes = top.to_be_bytes();
    let skip = top.leading_zeros() as usize / 8;
    let first_len = 4 - skip;
    out[..first_len].copy_from_slice(&top_bytes[skip..]);
    let mut offset = first_len;

    for &word in rest.iter().rev() {
        out[offset..offset + 4].copy_from_slice(&word.to_be_bytes());
        offset += 4;
    }
}

/// Rejects both truncated and trailing bytes at a fixed-value boundary.
pub(crate) fn from_slice<const N: usize>(
    bytes: &[u8],
    kind: ValueKind,
) -> Result<[u8; N], ParseError> {
    bytes.try_into().map_err(|_| ParseError::WrongLength {
        kind,
        expected: N,
        actual: bytes.len(),
    })
}
