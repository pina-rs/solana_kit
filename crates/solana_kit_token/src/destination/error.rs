use super::TokenTransferDestination;
use alloc::{boxed::Box, format};
use core::fmt;
use solana_kit_core::{Address, crypto::PdaError};

/// Upstream rejection reasons in check order, with the observed addresses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InvalidTokenTransferDestinationReason {
    /// The recipient belongs to another program.
    UnexpectedOwner {
        /// Observed program owner.
        owner: Address,
    },
    /// No recipient account exists.
    UnfundedRecipient,
    /// The recipient is off the Ed25519 curve.
    OffCurve,
    /// The destination differs from the derived ATA.
    AtaMismatch,
    /// The destination must already exist.
    MissingTokenAccount,
    /// Wrong program, malformed layout or uninitialized state.
    NotTokenAccount,
    /// The token account holds another mint.
    MintMismatch {
        /// Observed mint.
        mint: Address,
    },
    /// The token account is controlled by someone else.
    TokenOwnerMismatch {
        /// Observed token authority.
        token_owner: Address,
    },
    /// The account is frozen.
    Frozen,
}

impl InvalidTokenTransferDestinationReason {
    /// Stable reason string from the upstream Token client.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnexpectedOwner { .. } => "unexpected-owner",
            Self::UnfundedRecipient => "unfunded-recipient",
            Self::OffCurve => "off-curve",
            Self::AtaMismatch => "ata-mismatch",
            Self::MissingTokenAccount => "missing-token-account",
            Self::NotTokenAccount => "not-token-account",
            Self::MintMismatch { .. } => "mint-mismatch",
            Self::TokenOwnerMismatch { .. } => "token-owner-mismatch",
            Self::Frozen => "frozen",
        }
    }
}

/// Snapshot and derivation failures are distinct from destination rejections.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TokenTransferDestinationError {
    /// A present or missing snapshot names a different address.
    SnapshotMismatch {
        /// Requested address.
        expected: Address,
        /// Address supplied by the caller.
        actual: Address,
    },
    /// Associated address derivation failed.
    Pda(PdaError),
    /// The first failed upstream check.
    Invalid {
        /// Proposed destination account.
        destination: Address,
        /// Intended recipient.
        recipient: Address,
        /// Machine-readable failure and observed values.
        reason: InvalidTokenTransferDestinationReason,
        /// Original Token client diagnostic, including its option names.
        message: Box<str>,
    },
}

impl fmt::Display for TokenTransferDestinationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SnapshotMismatch { expected, actual } => {
                write!(
                    f,
                    "expected account snapshot for {expected}, received {actual}"
                )
            }
            Self::Pda(error) => write!(f, "token destination address error: {error}"),
            Self::Invalid { message, .. } => f.write_str(message),
        }
    }
}

impl core::error::Error for TokenTransferDestinationError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Pda(error) => Some(error),
            _ => None,
        }
    }
}

impl TokenTransferDestination {
    pub(super) fn rejection(
        self,
        reason: InvalidTokenTransferDestinationReason,
        ata: Address,
        program_owner: Address,
    ) -> TokenTransferDestinationError {
        use InvalidTokenTransferDestinationReason::*;
        let Self {
            recipient,
            destination,
            mint,
        } = self;

        let message = match reason {
            UnexpectedOwner { owner } => format!(
                "Refusing to transfer tokens to {recipient}: it is owned by program \
                 {owner}, not the expected program ({program_owner})."
            ),
            UnfundedRecipient => format!(
                "Refusing to transfer tokens to {recipient}: it has no account on-chain \
                 yet, which often means the address is mistyped. If you intend to send to a \
                 new wallet, pass {{ allowUnfundedRecipient: true }}."
            ),
            OffCurve => format!(
                "Refusing to transfer tokens to {recipient}: it is an off-curve \
                 (program-derived) address, which no keypair controls. It may be a \
                 program-controlled account such as a multisig or smart wallet; to allow \
                 it, pass {{ allowOffCurve: true }}."
            ),
            AtaMismatch => format!(
                "Refusing to transfer tokens to {destination}: it is not the associated \
                 token account of {recipient} for mint {mint} (ATA is: {ata}). To send to \
                 another token account owned by the recipient, pass {{ \
                 allowNonAssociatedTokenAccount: true }}."
            ),
            MissingTokenAccount if destination == ata => format!(
                "Refusing to transfer tokens to {destination}: the associated token account \
                 has no account on-chain yet. To create it as part of the transfer, pass {{ \
                 allowMissingAssociatedTokenAccount: true }}."
            ),
            MissingTokenAccount => format!(
                "Refusing to transfer tokens to {destination}: it has no account on-chain, \
                 and only an associated token account can be created as part of the \
                 transfer."
            ),
            NotTokenAccount => format!(
                "Refusing to transfer tokens to {destination}: it is not an initialized \
                 token account."
            ),
            MintMismatch { mint: actual } => format!(
                "Refusing to transfer tokens to {destination}: it holds mint {actual}, not \
                 the expected mint ({mint})."
            ),
            TokenOwnerMismatch { token_owner } => format!(
                "Refusing to transfer tokens to {destination}: it is owned by \
                 {token_owner}, not the recipient {recipient}."
            ),
            Frozen => format!(
                "Refusing to transfer tokens to {destination}: the token account is frozen, \
                 so the transfer would fail."
            ),
        };

        TokenTransferDestinationError::Invalid {
            destination,
            recipient,
            reason,
            message: message.into_boxed_str(),
        }
    }
}
