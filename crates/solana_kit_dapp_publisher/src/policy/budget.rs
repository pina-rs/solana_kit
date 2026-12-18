//! Publication transactions may prefix their metadata calls with a limit and/or price.

use crate::Error;
use solana_kit_core::{
    address_constants::COMPUTE_BUDGET_PROGRAM,
    transaction::{CompiledInstruction, Message},
};

const SET_LIMIT: u8 = 2;
const SET_PRICE: u8 = 3;
const MAX_UNITS: u32 = 1_400_000;
const MAX_PRIORITY_FEE_LAMPORTS: u128 = 100_000;
const MICRO_LAMPORTS_PER_LAMPORT: u128 = 1_000_000;

/// A missing limit charges the price against the maximum. Use a wide product
/// so even a maximal u64 price cannot overflow before the comparison.
pub(super) fn metadata(message: &Message) -> Result<&[CompiledInstruction], Error> {
    let is_budget = |ix: &CompiledInstruction| {
        message.static_accounts()[usize::from(ix.program_index())] == COMPUTE_BUDGET_PROGRAM
    };
    let calls = message.instructions();
    let count = calls.iter().take_while(|ix| is_budget(ix)).count();
    let (prefix, metadata) = calls.split_at(count);

    if metadata.iter().any(is_budget) || prefix.iter().any(|ix| !ix.accounts().is_empty()) {
        return Err(Error::InvalidComputeBudget);
    }

    let (units, price) = match prefix {
        [] => (MAX_UNITS, 0),

        [one] if one.data().first() == Some(&SET_LIMIT) => (limit(one)?, 0),
        [one] => (MAX_UNITS, unit_price(one)?),
        [first, second] => (limit(first)?, unit_price(second)?),
        _ => return Err(Error::InvalidComputeBudget),
    };

    let total = u128::from(units) * u128::from(price);

    if total > MAX_PRIORITY_FEE_LAMPORTS * MICRO_LAMPORTS_PER_LAMPORT {
        return Err(Error::InvalidComputeBudget);
    }

    Ok(metadata)
}

fn limit(instruction: &CompiledInstruction) -> Result<u32, Error> {
    let [SET_LIMIT, bytes @ ..] = instruction.data() else {
        return Err(Error::InvalidComputeBudget);
    };
    let units = u32::from_le_bytes(bytes.try_into().map_err(|_| Error::InvalidComputeBudget)?);

    if !(1..=MAX_UNITS).contains(&units) {
        return Err(Error::InvalidComputeBudget);
    }

    Ok(units)
}

fn unit_price(instruction: &CompiledInstruction) -> Result<u64, Error> {
    let [SET_PRICE, bytes @ ..] = instruction.data() else {
        return Err(Error::InvalidComputeBudget);
    };
    Ok(u64::from_le_bytes(
        bytes.try_into().map_err(|_| Error::InvalidComputeBudget)?,
    ))
}
