#![doc(
    html_logo_url = "https://raw.githubusercontent.com/pina-rs/solana_kit/main/assets/brand/solana-kit-mark.png"
)]
#![doc(
    html_favicon_url = "https://raw.githubusercontent.com/pina-rs/solana_kit/main/assets/brand/solana-kit-favicon-32.png"
)]
#![no_std]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![doc = include_str!("../README.md")]

extern crate alloc;

mod accounts;
mod program;

#[cfg(feature = "crypto")]
mod pda;

pub use accounts::*;
pub use program::*;

#[cfg(feature = "crypto")]
pub use pda::*;

use alloc::vec::Vec;
use solana_kit_core::{
    AccountMeta, Instruction,
    codecs::{Error, Limits},
};

const RECOVER_WITH_PROGRAM_ACCOUNTS: usize = 8;

/// Canonical Associated Token Account invocations.
// Fixed-capacity multisig storage keeps the additive enum `Copy`; boxing would break that API.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AssociatedTokenInstruction {
    /// Creates an account and fails if it exists.
    Create(CreateAccounts),
    /// Creates an account or succeeds when the matching account already exists.
    CreateIdempotent(CreateAccounts),
    /// Recovers tokens and lamports from a nested associated account.
    RecoverNested(RecoverNestedAccounts),
    /// Recovers tokens and lamports with an explicit readonly nested token program.
    RecoverNestedWithProgram(RecoverNestedWithProgramAccounts),
    /// Recovers tokens and lamports for a multisig wallet.
    RecoverNestedMultisig(RecoverNestedMultisigAccounts),
    /// Creates an account with optional bump and length hints.
    CreateWithArgs(CreateWithArgs),
}

impl AssociatedTokenInstruction {
    /// Builds exact ordered metadata and the canonical instruction data.
    ///
    /// Create, idempotent create, and all nested recovery forms stay one byte.
    /// `CreateWithArgs` is the seven-byte SIMD-0567 payload.
    ///
    /// # Errors
    /// Rejects byte or account-count budgets that cannot contain this invocation.
    /// `CreateWithArgs` also rejects a bump or account-length hint of zero.
    pub fn instruction(self, limits: Limits) -> Result<Instruction, Error> {
        let (data, accounts) = self.payload()?;

        if data.len() > limits.max_bytes || accounts.len() > limits.max_items {
            return Err(Error::LimitExceeded);
        }

        Ok(Instruction {
            program_address: PROGRAM,
            accounts,
            data,
        })
    }

    fn payload(self) -> Result<(Vec<u8>, Vec<AccountMeta>), Error> {
        match self {
            Self::Create(accounts) => Ok((Vec::from([0]), accounts.metadata().to_vec())),
            Self::CreateIdempotent(accounts) => Ok((Vec::from([1]), accounts.metadata().to_vec())),
            Self::RecoverNested(accounts) => Ok((Vec::from([2]), accounts.metadata().to_vec())),
            Self::RecoverNestedWithProgram(accounts) => {
                Ok((Vec::from([2]), accounts.metadata().to_vec()))
            }
            Self::RecoverNestedMultisig(accounts) => Ok((Vec::from([2]), accounts.metadata())),
            Self::CreateWithArgs(value) => Ok((value.data()?.to_vec(), value.metadata())),
        }
    }
}

/// Fully parses a canonical instruction with exact roles and account counts.
///
/// `CreateWithArgs` accepts the six create accounts, or seven when the last is a
/// readonly rent sysvar. Nested recovery accepts seven accounts, eight with a
/// readonly nested token program, or nine to nineteen for a multisig wallet
/// with one to eleven readonly signer accounts.
///
/// # Errors
/// Rejects foreign programs, wrong counts or roles, unknown tags, truncated or
/// trailing data, and exceeded caller budgets. Account identities remain caller-owned.
pub fn parse_instruction(
    instruction: &Instruction,
    limits: Limits,
) -> Result<AssociatedTokenInstruction, Error> {
    if instruction.program_address != PROGRAM {
        return Err(Error::InvalidValue);
    }

    if instruction.data.len() > limits.max_bytes || instruction.accounts.len() > limits.max_items {
        return Err(Error::LimitExceeded);
    }

    match instruction.data.first().copied() {
        Some(0..=2) => parse_single_byte(instruction),
        Some(3) => Ok(AssociatedTokenInstruction::CreateWithArgs(
            CreateWithArgs::parse(&instruction.data, &instruction.accounts)?,
        )),
        Some(_) => Err(Error::InvalidDiscriminator),
        None => Err(Error::Truncated),
    }
}

fn parse_single_byte(instruction: &Instruction) -> Result<AssociatedTokenInstruction, Error> {
    if instruction.data.len() != 1 {
        return Err(Error::TrailingBytes);
    }

    let accounts = &instruction.accounts;

    match instruction.data[0] {
        0 => Ok(AssociatedTokenInstruction::Create(CreateAccounts::parse(
            accounts,
        )?)),
        1 => Ok(AssociatedTokenInstruction::CreateIdempotent(
            CreateAccounts::parse(accounts)?,
        )),
        2 => parse_recover_nested(accounts),
        _ => Err(Error::InvalidDiscriminator),
    }
}

fn parse_recover_nested(accounts: &[AccountMeta]) -> Result<AssociatedTokenInstruction, Error> {
    if accounts.len() > RECOVER_WITH_PROGRAM_ACCOUNTS {
        return Ok(AssociatedTokenInstruction::RecoverNestedMultisig(
            RecoverNestedMultisigAccounts::parse(accounts)?,
        ));
    }

    if accounts.len() == RECOVER_WITH_PROGRAM_ACCOUNTS {
        return Ok(AssociatedTokenInstruction::RecoverNestedWithProgram(
            RecoverNestedWithProgramAccounts::parse(accounts)?,
        ));
    }

    Ok(AssociatedTokenInstruction::RecoverNested(
        RecoverNestedAccounts::parse(accounts)?,
    ))
}

/// Source error code for an owner that disagrees with address derivation.
pub const ERROR_INVALID_OWNER: u32 = 0;

/// Returns the pinned error message, or None for an unknown program error.
#[must_use]
pub const fn error_message(code: u32) -> Option<&'static str> {
    match code {
        ERROR_INVALID_OWNER => {
            Some("Associated token account owner does not match address derivation")
        }
        _ => None,
    }
}
