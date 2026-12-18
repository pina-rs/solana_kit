//! Explicit transfer checks over caller-supplied account snapshots.

use crate::{AccountState, PROGRAM, Token, TokenAccountKind, TokenCodec, identify_account};
use solana_kit_associated_token_account::{AssociatedTokenSeeds, PROGRAM as ATA_PROGRAM};
use solana_kit_core::{
    Address,
    accounts::{EncodedAccount, MaybeEncodedAccount},
    codecs::{Decoder, Limits},
    crypto::is_on_curve,
};
use solana_kit_system::SYSTEM_PROGRAM;

mod error;
use InvalidTokenTransferDestinationReason as Reason;
pub use error::{InvalidTokenTransferDestinationReason, TokenTransferDestinationError};

const TOKEN_SIZE: usize = 165;
const TOKEN_2022_ACCOUNT_TYPE: u8 = 2;

/// Addresses intended for the transfer, independent of the supplied snapshots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TokenTransferDestination {
    /// Mint to transfer.
    pub mint: Address,
    /// Wallet or program-derived recipient.
    pub recipient: Address,
    /// Token account that would receive the transfer.
    pub destination: Address,
}

/// Policy for [`assert_valid_token_transfer_destination`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TokenTransferDestinationConfig {
    /// Permit a missing recipient. Defaults to false.
    pub allow_unfunded_recipient: bool,
    /// Permit program-derived recipients, including missing ones. Defaults to true.
    pub allow_off_curve: bool,
    /// Required program owner of a present recipient. Defaults to System.
    pub program_owner: Address,
    /// Permit an existing non-ATA for the same mint and recipient. Defaults to false.
    pub allow_non_associated_token_account: bool,
    /// Permit a missing ATA for creation during the transfer. Defaults to true.
    pub allow_missing_associated_token_account: bool,
    /// Destination program owner and ATA seed. Defaults to SPL Token.
    pub token_program: Address,
    /// Program under which to derive the ATA. Defaults to Associated Token.
    pub associated_token_program: Address,
}

impl Default for TokenTransferDestinationConfig {
    fn default() -> Self {
        Self {
            allow_unfunded_recipient: false,
            allow_off_curve: true,
            program_owner: SYSTEM_PROGRAM,
            allow_non_associated_token_account: false,
            allow_missing_associated_token_account: true,
            token_program: PROGRAM,
            associated_token_program: ATA_PROGRAM,
        }
    }
}

/// Checks a proposed transfer against two complete, address-bound snapshots.
///
/// Supply the recipient first and the destination second. Use
/// [`MaybeEncodedAccount::Missing`] only for a confirmed absence. The caller
/// selects the token program for the mint and is responsible for freshness.
/// This performs no RPC, creates no accounts and leaves plan construction separate.
///
/// # Example
/// Permit a first transfer when both the wallet and its ATA are confirmed absent.
/// ```
/// use solana_kit_core::{Address, accounts::MaybeEncodedAccount};
/// use solana_kit_token::{
///     TokenTransferDestination, TokenTransferDestinationConfig,
///     assert_valid_token_transfer_destination,
/// };
///
/// let input = TokenTransferDestination {
///     mint: Address::from_bytes([4; 32]),
///     recipient: Address::from_bytes([3; 32]),
///     destination: "CxX9kqQpBX4PczGhFTxU4WmHjknEgpNtUAR9LbJCSw8u".parse()?,
/// };
/// let config = TokenTransferDestinationConfig {
///     allow_unfunded_recipient: true,
///     ..Default::default()
/// };
/// assert_valid_token_transfer_destination(
///     input,
///     &MaybeEncodedAccount::Missing(input.recipient),
///     &MaybeEncodedAccount::Missing(input.destination),
///     config,
/// )?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
/// Returns a snapshot or derivation error before applying the ordered checks
/// in [`InvalidTokenTransferDestinationReason`]. Only the first rejection is returned.
pub fn assert_valid_token_transfer_destination(
    input: TokenTransferDestination,
    recipient: &MaybeEncodedAccount,
    destination: &MaybeEncodedAccount,
    config: TokenTransferDestinationConfig,
) -> Result<(), TokenTransferDestinationError> {
    check_address(input.recipient, recipient.address())?;
    check_address(input.destination, destination.address())?;
    let ata = AssociatedTokenSeeds {
        owner: input.recipient,
        mint: input.mint,
        token_program: config.token_program,
    }
    .find_with_program(config.associated_token_program)
    .map_err(TokenTransferDestinationError::Pda)?
    .address();

    check_recipient(recipient, &config)
        .and_then(|()| check_destination(input, destination, ata, &config))
        .map_err(|reason| input.rejection(reason, ata, config.program_owner))
}

fn check_address(expected: Address, actual: Address) -> Result<(), TokenTransferDestinationError> {
    if expected != actual {
        return Err(TokenTransferDestinationError::SnapshotMismatch { expected, actual });
    }

    Ok(())
}

/// Check ownership or absence first, then apply the curve rule in either case.
fn check_recipient(
    recipient: &MaybeEncodedAccount,
    config: &TokenTransferDestinationConfig,
) -> Result<(), Reason> {
    match recipient {
        MaybeEncodedAccount::Present(account) if account.owner != config.program_owner => {
            Err(Reason::UnexpectedOwner {
                owner: account.owner,
            })
        }

        MaybeEncodedAccount::Missing(_) if !config.allow_unfunded_recipient => {
            Err(Reason::UnfundedRecipient)
        }

        _ if !config.allow_off_curve && !is_on_curve(&recipient.address()) => Err(Reason::OffCurve),
        _ => Ok(()),
    }
}

fn check_destination(
    input: TokenTransferDestination,
    destination: &MaybeEncodedAccount,
    ata: Address,
    config: &TokenTransferDestinationConfig,
) -> Result<(), Reason> {
    let associated = input.destination == ata;

    if !associated && !config.allow_non_associated_token_account {
        return Err(Reason::AtaMismatch);
    }

    let can_create = associated && config.allow_missing_associated_token_account;

    match destination {
        MaybeEncodedAccount::Missing(_) if can_create => Ok(()),
        MaybeEncodedAccount::Missing(_) => Err(Reason::MissingTokenAccount),
        MaybeEncodedAccount::Present(account) => {
            let token =
                decode_token(account, config.token_program).ok_or(Reason::NotTokenAccount)?;
            input.check_token(token)
        }
    }
}

fn decode_token(account: &EncodedAccount, program: Address) -> Option<Token> {
    if account.owner != program {
        return None;
    }

    let data = &account.data;

    let base = match identify_account(data) {
        Ok(TokenAccountKind::Token) => data.as_slice(),
        Ok(TokenAccountKind::Mint | TokenAccountKind::Multisig) => return None,

        Err(_) if program != PROGRAM && data.get(TOKEN_SIZE) == Some(&TOKEN_2022_ACCOUNT_TYPE) => {
            &data[..TOKEN_SIZE]
        }
        Err(_) => return None,
    };

    TokenCodec.decode(base, Limits::new(TOKEN_SIZE, 0)).ok()
}

impl TokenTransferDestination {
    fn check_token(self, token: Token) -> Result<(), Reason> {
        if token.state == AccountState::Uninitialized {
            return Err(Reason::NotTokenAccount);
        }

        if token.mint != self.mint {
            return Err(Reason::MintMismatch { mint: token.mint });
        }

        if token.owner != self.recipient {
            return Err(Reason::TokenOwnerMismatch {
                token_owner: token.owner,
            });
        }

        if token.state == AccountState::Frozen {
            return Err(Reason::Frozen);
        }

        Ok(())
    }
}
