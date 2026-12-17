//! Sender tips use caller-supplied data and never require a live feed.

use futures::executor::block_on;
use solana_kit_helius::{
    sender::{
        LAMPORTS_PER_SOL, MIN_TIP_LAMPORTS_MAX, MIN_TIP_LAMPORTS_SWQOS,
        tip::{DEFAULT_MAX_TIP_LAMPORTS, InvalidCeiling, Tier, TipFloor, determine_tip_lamports},
    },
    service::Budgets,
};

const TIERS: [(Tier, u64); 2] = [
    (Tier::Max, MIN_TIP_LAMPORTS_MAX),
    (Tier::SwqosOnly, MIN_TIP_LAMPORTS_SWQOS),
];

fn floor(value: &str) -> Option<TipFloor> {
    let body = format!(r#"[{{"landed_tips_75th_percentile":{value}}}]"#);
    TipFloor::decode(body.as_bytes())
}

#[test]
fn impossible_ceiling_fails_before_feed_access() {
    for (tier, minimum) in TIERS {
        let ceiling = minimum - 1;
        let result = block_on(determine_tip_lamports(tier, Some(ceiling), async || {
            panic!("invalid ceiling must skip the feed")
        }));
        assert_eq!(result, Err(InvalidCeiling { ceiling, minimum }));
    }
}

#[test]
fn unavailable_invalid_and_low_floors_use_the_tier_minimum() {
    for (tier, minimum) in TIERS {
        for sample in [None, floor("1.01"), floor("0.000000001")] {
            let result = block_on(determine_tip_lamports(tier, None, async || sample));
            assert_eq!(result, Ok(minimum));
        }
    }
}

#[test]
fn both_tiers_honor_default_and_explicit_bounds() {
    assert_eq!(DEFAULT_MAX_TIP_LAMPORTS, 10_000_000);

    for (tier, minimum) in TIERS {
        let select = |ceiling| block_on(determine_tip_lamports(tier, ceiling, async || floor("1")));
        assert_eq!(select(None), Ok(DEFAULT_MAX_TIP_LAMPORTS));
        assert_eq!(select(Some(minimum)), Ok(minimum));
        assert_eq!(select(Some(minimum + 1)), Ok(minimum + 1));
        assert_eq!(select(Some(u64::MAX)), Ok(LAMPORTS_PER_SOL));
    }
}

#[test]
fn first_row_alone_sets_the_floor() {
    let body = br#"[
        {"landed_tips_50th_percentile":0.1,"landed_tips_75th_percentile":0.002},
        {"landed_tips_75th_percentile":1}
    ]"#;
    let result = block_on(determine_tip_lamports(Tier::Max, None, async || {
        TipFloor::decode(body)
    }));
    assert_eq!(result, Ok(2_000_000));
}

#[test]
fn exact_decimal_rounding_includes_exponents_and_half_lamports() {
    for (value, expected) in [
        ("0", 0),
        ("1e-999999999999", 0),
        ("4.99999999999999999e-10", 0),
        ("5e-10", 1),
        ("0.00100000049999999999999", MIN_TIP_LAMPORTS_MAX),
        ("0.0010000005", MIN_TIP_LAMPORTS_MAX + 1),
        ("0.9999999999", LAMPORTS_PER_SOL),
        ("0.0100E+2", LAMPORTS_PER_SOL),
    ] {
        assert_eq!(
            floor(value).map(TipFloor::lamports),
            Some(expected),
            "{value}"
        );
    }
}

#[test]
fn rejects_unsafe_values_before_rounding() {
    for value in [
        "null",
        "true",
        "[]",
        "{}",
        r#""0.002""#,
        "NaN",
        "Infinity",
        "-Infinity",
        "-1e-9999",
        "1.00000000000000000001",
        "1e999999999999",
        r#"{"$serde_json::private::Number":"0.002"}"#,
    ] {
        assert_eq!(floor(value), None, "{value}");
    }
}

#[test]
fn rejects_bad_shapes_duplicate_keys_trailing_data_and_over_budget_bodies() {
    for body in [
        "",
        "[]",
        "{}",
        "[null]",
        "[[0.002]]",
        r#"[{},{"landed_tips_75th_percentile":0.002}]"#,
        r#"[{"landed_tips_75th_percentile":0,"landed_tips_75th_percentile":1}]"#,
        r#"[{"landed_tips_75th_percentile":1}] null"#,
    ] {
        assert_eq!(TipFloor::decode(body.as_bytes()), None, "{body}");
    }

    let mut oversized = br#"[{"landed_tips_75th_percentile":0.002}]"#.to_vec();
    oversized.resize(Budgets::default().bytes + 1, b' ');
    assert_eq!(TipFloor::decode(&oversized), None);
}
