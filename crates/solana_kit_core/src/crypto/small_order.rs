//! Ed25519 small-order encodings, including non-canonical y values.
//!
//! A public key of small order accepts a forged signature for any message, and a
//! signature whose R component is small order is malleable. Strict verifiers
//! reject both. This check matches the y-coordinate set used by `@solana/kit`
//! 8.5.0 so a non-canonical encoding of the same point is rejected too.

/// `2^255 - p`, the amount that separates a 255-bit integer from the field prime.
const FIELD_PRIME_GAP: u16 = 19;
/// Index of the high byte in a 32-byte little-endian field element.
const LAST_BYTE: usize = 31;
/// Width of one little-endian byte, used when a carry moves to the next byte.
const BYTE_BITS: u16 = 8;
/// Modulus of one byte. A borrow adds this before subtracting the remainder.
const BYTE_BASE: u16 = 256;

/// y = 0, one of the order-4 points.
const Y_ZERO: [u8; 32] = [0; 32];
/// y = 1, the identity.
const Y_ONE: [u8; 32] = [
    1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
/// y = p - 1, the point of order 2. Little-endian `2^255 - 20`.
const Y_ORDER_TWO: [u8; 32] = [
    0xec, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f,
];
/// One order-8 y-coordinate, little endian.
const Y_ORDER_EIGHT_A: [u8; 32] = [
    0x26, 0xe8, 0x95, 0x8f, 0xc2, 0xb2, 0x27, 0xb0, 0x45, 0xc3, 0xf4, 0x89, 0xf2, 0xef, 0x98, 0xf0,
    0xd5, 0xdf, 0xac, 0x05, 0xd3, 0xc6, 0x33, 0x39, 0xb1, 0x38, 0x02, 0x88, 0x6d, 0x53, 0xfc, 0x05,
];
/// The other order-8 y-coordinate, little endian.
const Y_ORDER_EIGHT_B: [u8; 32] = [
    0xc7, 0x17, 0x6a, 0x70, 0x3d, 0x4d, 0xd8, 0x4f, 0xba, 0x3c, 0x0b, 0x76, 0x0d, 0x10, 0x67, 0x0f,
    0x2a, 0x20, 0x53, 0xfa, 0x2c, 0x39, 0xcc, 0xc6, 0x4e, 0xc7, 0xfd, 0x77, 0x92, 0xac, 0x03, 0x7a,
];

/// Whether these 32 bytes encode a small-order Ed25519 point.
///
/// The top bit is the x sign and is ignored. y is reduced modulo `2^255 - 19`,
/// which also catches the non-canonical encodings `y = p` and `y = p + 1`.
pub(super) fn is_small_order_point(bytes: &[u8; 32]) -> bool {
    let mut y = *bytes;
    y[LAST_BYTE] &= 0x7f;
    reduce_below_prime(&mut y);
    y == Y_ZERO || y == Y_ONE || y == Y_ORDER_TWO || y == Y_ORDER_EIGHT_A || y == Y_ORDER_EIGHT_B
}

/// Reduces a 255-bit little-endian integer modulo `p = 2^255 - 19`.
///
/// The input is below `2^255`, so the remainder is the input or `input - p`.
fn reduce_below_prime(y: &mut [u8; 32]) {
    let overflowed = add_assign(y, FIELD_PRIME_GAP);

    if overflowed {
        y[LAST_BYTE] &= 0x7f;

        return;
    }

    sub_assign(y, FIELD_PRIME_GAP);
}

/// Adds `amount` into `y` and reports whether bit 255 was set.
fn add_assign(y: &mut [u8; 32], mut amount: u16) -> bool {
    for byte in y.iter_mut() {
        let sum = u16::from(*byte) + amount;
        *byte = sum as u8;
        amount = sum >> BYTE_BITS;
    }

    y[LAST_BYTE] & 0x80 != 0
}

/// Subtracts `amount` from `y`. The caller only uses this to undo an add of 19.
fn sub_assign(y: &mut [u8; 32], mut amount: u16) {
    for byte in y.iter_mut() {
        let value = u16::from(*byte);

        if value >= amount {
            *byte = (value - amount) as u8;

            return;
        }

        *byte = (value + BYTE_BASE - amount) as u8;
        amount = 1;
    }
}

#[cfg(test)]
mod tests {
    use super::is_small_order_point;

    fn hex_point(text: &str) -> [u8; 32] {
        let mut bytes = [0; 32];

        for (index, pair) in text.as_bytes().chunks(2).enumerate() {
            let pair = core::str::from_utf8(pair).expect("hex pair");
            bytes[index] = u8::from_str_radix(pair, 16).expect("hex byte");
        }

        bytes
    }

    #[test]
    fn canonical_and_noncanonical_small_order_encodings_match_the_kit_set() {
        for encoding in [
            "0100000000000000000000000000000000000000000000000000000000000000",
            "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000080",
            "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05",
            "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc85",
            "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
            "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03fa",
            "0100000000000000000000000000000000000000000000000000000000000080",
            "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            "edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
            "edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            "eeffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
            "eeffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        ] {
            assert!(
                is_small_order_point(&hex_point(encoding)),
                "{encoding} was not treated as small order"
            );
        }
    }

    #[test]
    fn ordinary_points_are_not_small_order() {
        for encoding in [
            "5866666666666666666666666666666666666666666666666666666666666666",
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
        ] {
            assert!(!is_small_order_point(&hex_point(encoding)));
        }
    }
}
