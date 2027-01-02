//! Filter and preflight caller inputs before any RPC capability is exercised.

use super::{SmartTransactionError, SmartTransactionInput, SmartTransactionOptions};
use crate::transactions::{
    MAX_SMART_TRANSACTION_COMPUTE_UNITS, ResolvedPriorityFee, buffer_compute_units,
};
use core::num::NonZeroU32;
use solana_kit_client::methods::BlockhashValue;
use solana_kit_compute_budget::{
    PROGRAM, RequestHeapFrame, SetComputeUnitLimit, SetComputeUnitPrice,
};
use solana_kit_core::{
    AccountRole, Address, Instruction,
    codecs::Limits,
    transaction::{Lifetime, LookupTable, Message, Transaction, Version},
};
use std::collections::BTreeSet;

const BUDGET_CODEC_LIMITS: Limits = Limits::new(9, 0);
const REQUEST_HEAP_FRAME_TAG: u8 = 1;
const PREFLIGHT_FEE: ResolvedPriorityFee = ResolvedPriorityFee {
    rate: 0,
    lamports: 0,
};

pub(super) struct Draft<'a> {
    payer: Address,
    heap_frame: Option<RequestHeapFrame>,
    instructions: Vec<Instruction>,
    lookup_tables: &'a [LookupTable],
    pub(super) explicit_units: Option<NonZeroU32>,
    pub(super) wire: Vec<u8>,
    pub(super) account_keys: Vec<Address>,
}

impl<'a> Draft<'a> {
    /// Owns bounded stripped instructions, an optional heap frame, simulation wire and fee keys.
    pub(super) fn new(
        mut input: SmartTransactionInput<'a>,
        options: SmartTransactionOptions<'_>,
    ) -> Result<Self, SmartTransactionError> {
        let (payer, explicit_units, heap_frame) = prepare_input(&mut input, options)?;
        apply_signers(&mut input.instructions, payer, input.signers);
        let wire = simulation_wire(payer, &input, heap_frame.as_ref())?;
        let account_keys = account_keys(payer, &input.instructions);
        let draft = Self {
            payer,
            heap_frame,
            instructions: input.instructions,
            lookup_tables: input.lookup_tables,
            explicit_units,
            wire,
            account_keys,
        };

        draft.preflight(input.simulation_lifetime)?;

        Ok(draft)
    }

    /// Prepends maintained price, limit and optional heap-frame builders before user order.
    pub(super) fn priced_message(
        &self,
        lifetime: &BlockhashValue,
        budget: (NonZeroU32, ResolvedPriorityFee),
    ) -> Result<Message, SmartTransactionError> {
        let mut instructions = budget_instructions(budget, self.heap_frame.as_ref())?;
        instructions.extend_from_slice(&self.instructions);
        compile_message(self.payer, lifetime, &instructions, self.lookup_tables)
    }

    /// Rejects a priced layout the caller's simulation lifetime cannot encode.
    fn preflight(&self, lifetime: &BlockhashValue) -> Result<(), SmartTransactionError> {
        // Budget instruction sizes are fixed; this catches final-layout failures
        // before spending RPC calls, using the caller's actual simulation lifetime.
        let units = self.explicit_units.unwrap_or(NonZeroU32::MIN);
        self.priced_message(lifetime, (units, PREFLIGHT_FEE))?;

        Ok(())
    }
}

/// Filters caller budget instructions, preserves one heap frame and resolves payer/budget policy.
fn prepare_input(
    input: &mut SmartTransactionInput<'_>,
    options: SmartTransactionOptions<'_>,
) -> Result<(Address, Option<NonZeroU32>, Option<RequestHeapFrame>), SmartTransactionError> {
    let heap_frame = filter_instructions(&mut input.instructions)?;
    let explicit_units = input
        .compute_unit_limit
        .map(|units| {
            NonZeroU32::new(units).ok_or(SmartTransactionError::NonPositiveComputeUnitLimit)
        })
        .transpose()?;
    let payer = input
        .fee_payer
        .or_else(|| input.signers.first().copied())
        .ok_or(SmartTransactionError::MissingFeePayer)?;

    if explicit_units.is_none() {
        buffer_compute_units(0, options.compute_buffer)?;
    }

    Ok((payer, explicit_units, heap_frame))
}

/// Keeps user instructions, extracts at most one `RequestHeapFrame` and strips other budget ops.
fn filter_instructions(
    instructions: &mut Vec<Instruction>,
) -> Result<Option<RequestHeapFrame>, SmartTransactionError> {
    let mut user_instructions = Vec::with_capacity(instructions.len());
    let mut heap_instruction = None;

    for instruction in instructions.drain(..) {
        if instruction.program_address != PROGRAM {
            user_instructions.push(instruction);
        } else if instruction.data.first() == Some(&REQUEST_HEAP_FRAME_TAG) {
            if heap_instruction.is_some() {
                return Err(SmartTransactionError::DuplicateRequestHeapFrame);
            }
            heap_instruction = Some(instruction);
        }
    }

    let heap_frame = heap_instruction
        .as_ref()
        .map(|instruction| RequestHeapFrame::parse(instruction, BUDGET_CODEC_LIMITS))
        .transpose()?;
    *instructions = user_instructions;

    Ok(heap_frame)
}

/// Promote only user account metas before either message selects lookup accounts.
fn apply_signers(instructions: &mut [Instruction], payer: Address, signers: &[Address]) {
    let mut addresses = BTreeSet::from([payer]);
    addresses.extend(signers);
    for account in instructions.iter_mut().flat_map(|ix| &mut ix.accounts) {
        if addresses.contains(&account.address) {
            account.role = account.role.merge(AccountRole::ReadonlySigner);
        }
    }
}

/// Compiles the exact simulation wire before fee identity collection.
///
/// The draft uses the same price, limit and optional heap-frame prefix as the
/// final message so the observed unit count matches execution. Simulation
/// prices at zero and requests the smart-transaction maximum, matching the
/// Helius 5.0.2 layout. Other caller Compute Budget instructions stay stripped.
fn simulation_wire(
    payer: Address,
    input: &SmartTransactionInput<'_>,
    heap_frame: Option<&RequestHeapFrame>,
) -> Result<Vec<u8>, SmartTransactionError> {
    let units = NonZeroU32::new(MAX_SMART_TRANSACTION_COMPUTE_UNITS)
        .expect("smart-transaction maximum is positive");
    let mut instructions = budget_instructions((units, PREFLIGHT_FEE), heap_frame)?;
    instructions.extend_from_slice(&input.instructions);
    let message = compile_message(
        payer,
        input.simulation_lifetime,
        &instructions,
        input.lookup_tables,
    )?;

    Ok(Transaction::new(message).encode(false)?)
}

/// Builds the maintained price, limit and optional heap-frame prefix.
fn budget_instructions(
    (units, fee): (NonZeroU32, ResolvedPriorityFee),
    heap_frame: Option<&RequestHeapFrame>,
) -> Result<Vec<Instruction>, SmartTransactionError> {
    let mut instructions = Vec::with_capacity(2 + usize::from(heap_frame.is_some()));
    instructions.push(
        SetComputeUnitPrice {
            micro_lamports: fee.rate,
        }
        .instruction(BUDGET_CODEC_LIMITS)?,
    );
    instructions.push(SetComputeUnitLimit { units: units.get() }.instruction(BUDGET_CODEC_LIMITS)?);

    if let Some(heap_frame) = heap_frame {
        instructions.push(heap_frame.instruction(BUDGET_CODEC_LIMITS)?);
    }

    Ok(instructions)
}

/// Compiles a v0 message against the caller's blockhash and lookup tables.
fn compile_message(
    payer: Address,
    lifetime: &BlockhashValue,
    instructions: &[Instruction],
    lookup_tables: &[LookupTable],
) -> Result<Message, SmartTransactionError> {
    Ok(Message::compile(
        Version::V0,
        payer,
        Lifetime::Blockhash {
            blockhash: lifetime.blockhash,
            last_valid_block_height: lifetime.last_valid_block_height,
        },
        instructions,
        lookup_tables,
    )?)
}

/// Keeps payer first and original account encounter order without adding program identities.
fn account_keys(payer: Address, instructions: &[Instruction]) -> Vec<Address> {
    let mut seen = BTreeSet::from([payer]);
    let mut keys = vec![payer];

    for account in instructions
        .iter()
        .flat_map(|instruction| &instruction.accounts)
    {
        if seen.insert(account.address) {
            keys.push(account.address);
        }
    }

    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_kit_core::AccountMeta;

    #[test]
    fn promotes_each_matching_meta_without_changing_other_accounts() {
        let payer = Address::from_bytes([1; 32]);
        let signer = Address::from_bytes([2; 32]);
        let other = Address::from_bytes([3; 32]);
        let meta = |address, role| AccountMeta { address, role };
        let original = Instruction {
            program_address: Address::from_bytes([4; 32]),
            accounts: vec![
                meta(payer, AccountRole::Readonly),
                meta(signer, AccountRole::Writable),
                meta(signer, AccountRole::Readonly),
                meta(other, AccountRole::Writable),
            ],
            data: vec![1],
        };
        let mut instructions = [original.clone(), original.clone()];
        apply_signers(&mut instructions, payer, &[signer, signer]);

        let mut expected = original;
        expected.accounts[0].role = AccountRole::ReadonlySigner;
        expected.accounts[1].role = AccountRole::WritableSigner;
        expected.accounts[2].role = AccountRole::ReadonlySigner;
        assert_eq!(instructions, [expected.clone(), expected]);
    }
}
