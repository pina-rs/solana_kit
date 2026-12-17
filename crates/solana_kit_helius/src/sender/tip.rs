//! Opt-in Sender tip selection. This module never submits, signs or creates a transfer.
//!
//! The caller owns the [Jito request](https://bundles.jito.wtf/api/v1/bundles/tip_floor),
//! status and size checks, clock, timeout and cache.
//! Helius v5 uses a two-second timeout and caches a result for 15 seconds on success
//! or three seconds on failure. Return `None` on failure or timeout.
//!
//! ```
//! use solana_kit_helius::sender::tip::{Tier, TipFloor, determine_tip_lamports};
//!
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! let body = br#"[{"landed_tips_75th_percentile":0.002}]"#;
//! let tip = determine_tip_lamports(Tier::Max, None, async || TipFloor::decode(body)).await?;
//! assert_eq!(tip, 2_000_000);
//! # Ok(())
//! # }
//! # futures::executor::block_on(example()).unwrap();
//! ```

use super::{LAMPORTS_PER_SOL, MIN_TIP_LAMPORTS_MAX, MIN_TIP_LAMPORTS_SWQOS};
use crate::{Decimal, service::Budgets};
use serde::Deserialize;
use serde_json::value::RawValue;

/// Default upper bound for an automatically selected tip (0.01 SOL).
pub const DEFAULT_MAX_TIP_LAMPORTS: u64 = 10_000_000;

/// The Sender tier the caller intends to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// Sender Max, with a minimum of [`MIN_TIP_LAMPORTS_MAX`].
    Max,
    /// SWQOS only, with a minimum of [`MIN_TIP_LAMPORTS_SWQOS`].
    SwqosOnly,
}

/// No tip can satisfy both bounds, expressed in lamports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidCeiling {
    /// Caller-supplied ceiling.
    pub ceiling: u64,
    /// Required minimum for the selected tier.
    pub minimum: u64,
}

impl core::fmt::Display for InvalidCeiling {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "tip ceiling {} below tier minimum {} lamports",
            self.ceiling, self.minimum
        )
    }
}

impl std::error::Error for InvalidCeiling {}

/// Selects a tip between the tier minimum and `ceiling` (default [`DEFAULT_MAX_TIP_LAMPORTS`]).
///
/// Returns [`InvalidCeiling`] before invoking `fetch_floor` if the ceiling is below the
/// minimum. Otherwise awaits the callback once and falls back to the minimum on `None`.
pub async fn determine_tip_lamports(
    tier: Tier,
    ceiling: Option<u64>,
    fetch_floor: impl AsyncFnOnce() -> Option<TipFloor>,
) -> Result<u64, InvalidCeiling> {
    let minimum = match tier {
        Tier::Max => MIN_TIP_LAMPORTS_MAX,
        Tier::SwqosOnly => MIN_TIP_LAMPORTS_SWQOS,
    };

    let ceiling = ceiling.unwrap_or(DEFAULT_MAX_TIP_LAMPORTS);

    if ceiling < minimum {
        return Err(InvalidCeiling { ceiling, minimum });
    }

    let floor = fetch_floor().await.map_or(minimum, TipFloor::lamports);
    Ok(floor.clamp(minimum, ceiling))
}

/// Jito's validated 75th percentile before applying Sender bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TipFloor(u64);

impl TipFloor {
    /// Reads only the first row of a successful Jito `tip_floor` response.
    ///
    /// Returns `None` for malformed JSON, duplicate keys, bodies outside the default
    /// [`Budgets`], or a missing or nonnumeric percentile. The exact decimal must lie
    /// in 0..=1 SOL before rounding to the nearest lamport, with half ties rounded up.
    pub fn decode(body: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        struct Row {
            landed_tips_75th_percentile: Decimal,
        }

        Budgets::default().validate_json(body).ok()?;
        let rows: Vec<&RawValue> = serde_json::from_slice(body).ok()?;
        let first = rows.first()?.get();

        // Serde also accepts positional arrays for structs. Jito requires an object.
        if !first.starts_with('{') {
            return None;
        }

        let row: Row = serde_json::from_str(first).ok()?;
        round_lamports(&row.landed_tips_75th_percentile).map(Self)
    }

    /// Returns the rounded floor in lamports, without a tier minimum or spending cap.
    pub const fn lamports(self) -> u64 {
        self.0
    }
}

fn round_lamports(sol: &Decimal) -> Option<u64> {
    const HALF_LAMPORT_IN_TENTHS: u64 = 5;

    let number = sol.number().as_str();

    if number.starts_with('-') {
        return None;
    }

    let (mantissa, exponent) = number.split_once(['e', 'E']).unwrap_or((number, "0"));
    let digits = mantissa.replace('.', "");
    let digits = digits.trim_start_matches('0');

    if digits.is_empty() {
        return Some(0);
    }

    // An exponent too large for i32 dominates every digit in a bounded response.
    let Ok(exponent) = exponent.parse::<i32>() else {
        return exponent.starts_with('-').then_some(0);
    };
    let fraction = mantissa.split_once('.').map_or(0, |(_, part)| part.len());
    let point = digits.len() as i64 - fraction as i64 + i64::from(exponent);

    if point > 0 {
        return (point == 1 && digits.trim_end_matches('0') == "1").then_some(LAMPORTS_PER_SOL);
    }

    // Keep nine SOL fractional digits plus one rounding digit, regardless of exponent.
    let tenths = digits
        .bytes()
        .chain(core::iter::repeat(b'0'))
        .take((10 + point).max(0) as usize)
        .fold(0_u64, |n, digit| n * 10 + u64::from(digit - b'0'));
    Some((tenths + HALF_LAMPORT_IN_TENTHS) / 10)
}
