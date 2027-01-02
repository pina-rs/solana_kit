//! Unsigned v0 preparation with sequential or concurrent RPC reads.

mod draft;
mod errors;
mod models;
mod observations;

pub use errors::{SmartTransactionBuildError, SmartTransactionError, SmartTransactionStage};
pub use models::{PreparedSmartTransaction, SmartTransactionInput, SmartTransactionOptions};

use super::{
    ResolvePriorityFeeInput, ResolvedPriorityFee, buffer_compute_units, get_compute_units,
    resolve_priority_fee,
};
use crate::Decimal;
use core::{future::poll_fn, num::NonZeroU32, pin::pin, task::Poll};
use draft::Draft;
use observations::{recommended_fee, refreshed_blockhash};
use solana_kit_client::{
    Client, Transport,
    methods::{BlockhashValue, Contextual},
};
use solana_kit_core::transaction::Transaction;

/// Prepares an unsigned v0 transaction; the caller signs and submits it separately.
///
/// Validates inputs before I/O, preserving at most one `RequestHeapFrame`,
/// rejecting duplicates and stripping other caller Compute Budget instructions.
/// One simulation of the price, limit and optional heap-frame draft precedes
/// recommended account-key pricing, then the final blockhash refresh. Caller
/// lookup snapshots are reused without discovery. The final message encodes the
/// resolved price, limit and optional heap frame and retains the refreshed
/// blockhash's real expiry.
/// Dropping this future drops its active exchange; preparation creates no task or retry.
pub async fn create_smart_transaction<T: Transport>(
    client: &Client<T>,
    input: SmartTransactionInput<'_>,
    options: SmartTransactionOptions<'_>,
) -> Result<PreparedSmartTransaction, SmartTransactionError> {
    let draft = Draft::new(input, options)?;
    let (simulation, units) = simulate(client, &draft, options).await?;
    let estimate = recommended_fee(client, &draft.account_keys).await?;
    let fee = price(&estimate, units, options)?;
    let blockhash = refreshed_blockhash(client, options.read).await?;
    finish(draft, simulation, units, fee, blockhash)
}

/// Prepares the same unsigned v0 transaction as [`create_smart_transaction`] with overlapping reads.
///
/// After preflight, polls simulation, account-key pricing and the fresh blockhash
/// together. A failed simulation can still cost all three calls, and the blockhash
/// can be observed before simulation completes. An error or cancellation drops
/// outstanding exchanges without spawning tasks or retrying.
pub async fn create_smart_transaction_concurrent<T: Transport>(
    client: &Client<T>,
    input: SmartTransactionInput<'_>,
    options: SmartTransactionOptions<'_>,
) -> Result<PreparedSmartTransaction, SmartTransactionError> {
    let draft = Draft::new(input, options)?;
    let budget = async {
        let ((simulation, units), estimate) = try_both(
            simulate(client, &draft, options),
            recommended_fee(client, &draft.account_keys),
        )
        .await?;
        let fee = price(&estimate, units, options)?;
        Ok((simulation, units, fee))
    };
    let ((simulation, units, fee), blockhash) =
        try_both(budget, refreshed_blockhash(client, options.read)).await?;
    finish(draft, simulation, units, fee, blockhash)
}

async fn simulate<T: Transport>(
    client: &Client<T>,
    draft: &Draft<'_>,
    options: SmartTransactionOptions<'_>,
) -> Result<(Contextual<u64>, NonZeroU32), SmartTransactionError> {
    let simulation = get_compute_units(client, &draft.wire, options.read).await?;

    let units = match draft.explicit_units {
        Some(units) => units,
        None => buffer_compute_units(simulation.value, options.compute_buffer)?,
    };

    Ok((simulation, units))
}

fn price(
    estimate: &Decimal,
    units: NonZeroU32,
    options: SmartTransactionOptions<'_>,
) -> Result<ResolvedPriorityFee, SmartTransactionError> {
    Ok(resolve_priority_fee(ResolvePriorityFeeInput {
        estimate,
        units: u64::from(units.get()),
        rate_cap: options.rate_cap,
        lamports_cap: options.lamports_cap,
    })?)
}

fn finish(
    draft: Draft<'_>,
    simulation: Contextual<u64>,
    compute_units: NonZeroU32,
    priority_fee: ResolvedPriorityFee,
    blockhash: Contextual<BlockhashValue>,
) -> Result<PreparedSmartTransaction, SmartTransactionError> {
    let message = draft.priced_message(&blockhash.value, (compute_units, priority_fee))?;
    Ok(PreparedSmartTransaction {
        transaction: Transaction::new(message),
        compute_units,
        priority_fee,
        account_keys: draft.account_keys,
        simulation,
        blockhash_context: blockhash.context,
    })
}

/// Poll both reads until either completes, then await only the unfinished read.
/// Check both outcomes before waiting so a failure always cancels its peer.
async fn try_both<A, B>(
    first: impl Future<Output = Result<A, SmartTransactionError>>,
    second: impl Future<Output = Result<B, SmartTransactionError>>,
) -> Result<(A, B), SmartTransactionError> {
    let mut first = pin!(first);
    let mut second = pin!(second);
    let (left, right) = poll_fn(
        |cx| match (first.as_mut().poll(cx), second.as_mut().poll(cx)) {
            (Poll::Pending, Poll::Pending) => Poll::Pending,
            pair => Poll::Ready(pair),
        },
    )
    .await;
    let left = left?;
    let right = right?;

    let a = match left {
        Poll::Ready(value) => value,
        Poll::Pending => first.await?,
    };

    let b = match right {
        Poll::Ready(value) => value,
        Poll::Pending => second.await?,
    };

    Ok((a, b))
}
