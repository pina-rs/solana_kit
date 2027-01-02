//! Proofless public withdrawal (`public_withdraw`, tag 24).
//!
//! Withdraws one default-ring UTXO natively on-chain without a Groth16 proof,
//! prover, cosigner, or forester.
//!
//! # Deployment availability
//!
//! Tag 24 is enabled on devnet (`shielded-pool-devnet-v1.2.0`) and is
//! feature-disabled on mainnet `shielded-pool-v1.1.0`
//! (`PublicWithdrawDisabled`, error `7092`).
//!
//! # Privacy and security warning
//!
//! Calling `public_withdraw` permanently publishes on-chain the withdrawn
//! UTXO's amount and asset and the owner's wallet-wide `nullifier_secret`.
//! Because a wallet's `nullifier_pubkey` never rotates, disclosing
//! `nullifier_secret` allows observers who know a UTXO's blinding to compute
//! its nullifier and allows force-merging or policy-ring authority actions that
//! depend on the nullifier secret. Retire the owner key after using
//! `public_withdraw`.

use solana_kit_core::{AccountMeta, AccountRole, Address, Instruction};

use crate::Error;
use crate::address::{
    CPI_AUTHORITY, NULLIFIER_TREE_HEIGHT, PUBLIC_WITHDRAW_TAG, SHIELDED_POOL_PROGRAM,
    SOL_INTERFACE, STATE_TREE_HEIGHT,
};
use crate::encode::Writer;
use crate::transact::SplWithdrawalAccounts;

/// Wire tag for native SOL in `PublicWithdrawAsset` (`DepositAssetKind::Sol`).
const ASSET_SOL_TAG: u8 = 0;

/// Wire tag for SPL in `PublicWithdrawAsset` (`DepositAssetKind::Spl`).
const ASSET_SPL_TAG: u8 = 1;

/// Revealed UTXO preimage spent by [`PublicWithdraw`].
#[derive(Clone, PartialEq, Eq)]
pub struct PublicWithdrawUtxo {
    /// Withdrawn amount in lamports or token base units. Must be nonzero.
    pub amount: u64,
    /// Application data hash committed into the UTXO. Zero when absent.
    pub data_hash: [u8; 32],
    /// Note blinding committed into the UTXO.
    pub blinding: [u8; 32],
    /// Owner's wallet-wide nullifier secret.
    pub nullifier_secret: [u8; 32],
}

impl std::fmt::Debug for PublicWithdrawUtxo {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Security: blinding and nullifier_secret are spend secrets, so Debug
        // omits them and prints only the public amount.
        formatter
            .debug_struct("PublicWithdrawUtxo")
            .field("amount", &self.amount)
            .finish_non_exhaustive()
    }
}

/// Merkle inclusion proof showing the UTXO hash sits in the state tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UtxoInclusionProof {
    /// Leaf position in the state tree.
    pub leaf_index: u32,
    /// Root history slot in the state tree account.
    pub root_index: u16,
    /// 32 sibling hashes from leaf to root.
    pub path: [[u8; 32]; STATE_TREE_HEIGHT],
}

/// Indexed-tree non-inclusion proof showing the nullifier is absent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NullifierNonInclusionProof {
    /// Low bounding element value in the indexed nullifier tree.
    pub low_value: [u8; 32],
    /// High bounding element (`next_value`) linked from `low_value`.
    pub next_value: [u8; 32],
    /// Leaf index of `low_value` in the nullifier tree.
    pub low_leaf_index: u64,
    /// Root history slot in the nullifier tree.
    pub root_index: u16,
    /// 40 sibling hashes from `low_value` leaf to root.
    pub low_path: [[u8; 32]; NULLIFIER_TREE_HEIGHT],
}

/// Revealed note and Merkle proofs for [`PublicWithdraw`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicWithdrawInputs {
    /// Revealed UTXO fields.
    pub utxo: PublicWithdrawUtxo,
    /// State-tree inclusion proof.
    pub utxo_inclusion: UtxoInclusionProof,
    /// Nullifier-tree non-inclusion proof.
    pub nullifier_non_inclusion: NullifierNonInclusionProof,
}

/// Settlement target for [`PublicWithdraw`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublicWithdrawSettlement {
    /// Settle native SOL from [`SOL_INTERFACE`] to `recipient`.
    Sol {
        /// System account that receives the withdrawn lamports.
        recipient: Address,
    },
    /// Settle an SPL or Token-2022 mint from its SPL interface PDA.
    Spl {
        /// Withdrawal mint, interface PDA, destination token account, and token program.
        accounts: SplWithdrawalAccounts,
        /// Canonical bump of `accounts.interface`.
        interface_bump: u8,
    },
}

/// Builder for the proofless `public_withdraw` instruction (tag 24).
///
/// Enabled on devnet (`shielded-pool-devnet-v1.2.0`); feature-disabled on
/// mainnet `shielded-pool-v1.1.0` (`PublicWithdrawDisabled`, error `7092`).
/// Both `payer` and `owner` must sign; this crate never signs or sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicWithdraw {
    /// Fee payer that pays `fee_per_tree`. Must sign.
    pub payer: Address,
    /// UTXO owner. Must sign.
    pub owner: Address,
    /// State and nullifier pool tree PDA.
    pub tree: Address,
    /// Canonical nullifier PDA (`["nullifier", tree, nullifier]`).
    pub nullifier_account: Address,
    /// Public settlement target (SOL or SPL).
    pub settlement: PublicWithdrawSettlement,
    /// Revealed note and inclusion/non-inclusion proofs.
    pub inputs: PublicWithdrawInputs,
}

impl PublicWithdraw {
    /// Encodes the `PublicWithdrawIxData` payload without the leading tag byte.
    ///
    /// Matches `wincode` 0.5 layout (`2489` bytes for SOL, `2490` bytes for SPL).
    ///
    /// # Errors
    /// Rejects a zero withdrawal amount.
    pub fn encode_payload(&self) -> Result<Vec<u8>, Error> {
        if self.inputs.utxo.amount == 0 {
            return Err(Error::ZeroAmount);
        }

        let mut writer = Writer::new();
        write_asset(self.settlement, &mut writer);
        write_inputs(&self.inputs, &mut writer);
        Ok(writer.finish())
    }

    /// Builds the `public_withdraw` instruction (tag 24).
    ///
    /// # Errors
    /// Rejects a zero withdrawal amount.
    pub fn instruction(&self) -> Result<Instruction, Error> {
        let payload = self.encode_payload()?;
        let mut data = Vec::with_capacity(1 + payload.len());
        data.push(PUBLIC_WITHDRAW_TAG);
        data.extend_from_slice(&payload);

        Ok(Instruction {
            program_address: SHIELDED_POOL_PROGRAM,
            accounts: self.accounts(),
            data,
        })
    }

    fn accounts(&self) -> Vec<AccountMeta> {
        let mut accounts = vec![
            meta(self.payer, AccountRole::WritableSigner),
            meta(self.owner, AccountRole::ReadonlySigner),
            meta(self.tree, AccountRole::Writable),
            meta(self.nullifier_account, AccountRole::Writable),
            meta(SHIELDED_POOL_PROGRAM, AccountRole::Readonly),
            meta(
                solana_kit_core::address_constants::SYSTEM_PROGRAM,
                AccountRole::Readonly,
            ),
        ];

        match self.settlement {
            PublicWithdrawSettlement::Sol { recipient } => {
                accounts.push(meta(SOL_INTERFACE, AccountRole::Writable));
                accounts.push(meta(recipient, AccountRole::Writable));
            }
            PublicWithdrawSettlement::Spl { accounts: spl, .. } => {
                accounts.extend([
                    meta(CPI_AUTHORITY, AccountRole::Readonly),
                    meta(spl.mint, AccountRole::Readonly),
                    meta(spl.interface, AccountRole::Writable),
                    meta(spl.user_token, AccountRole::Writable),
                    meta(spl.token_program, AccountRole::Readonly),
                ]);
            }
        }

        accounts
    }
}

fn write_asset(settlement: PublicWithdrawSettlement, writer: &mut Writer) {
    match settlement {
        PublicWithdrawSettlement::Sol { .. } => writer.u8(ASSET_SOL_TAG),
        PublicWithdrawSettlement::Spl { interface_bump, .. } => {
            writer.u8(ASSET_SPL_TAG);
            writer.u8(interface_bump);
        }
    }
}

fn write_inputs(inputs: &PublicWithdrawInputs, writer: &mut Writer) {
    writer.u64(inputs.utxo.amount);
    writer.raw(&inputs.utxo.data_hash);
    writer.raw(&inputs.utxo.blinding);
    writer.raw(&inputs.utxo.nullifier_secret);

    writer.u32(inputs.utxo_inclusion.leaf_index);
    writer.u16(inputs.utxo_inclusion.root_index);

    for node in &inputs.utxo_inclusion.path {
        writer.raw(node);
    }

    writer.raw(&inputs.nullifier_non_inclusion.low_value);
    writer.raw(&inputs.nullifier_non_inclusion.next_value);
    writer.u64(inputs.nullifier_non_inclusion.low_leaf_index);
    writer.u16(inputs.nullifier_non_inclusion.root_index);

    for node in &inputs.nullifier_non_inclusion.low_path {
        writer.raw(node);
    }
}

fn meta(address: Address, role: AccountRole) -> AccountMeta {
    AccountMeta { address, role }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};
    use solana_kit_core::address_constants::{SYSTEM_PROGRAM, TOKEN_PROGRAM};

    use super::*;
    use crate::prover::hex_encode;

    // Exact fields and digests from upstream `test-vectors/public_withdraw_encoding.json` (718cdda468).
    const VECTOR_AMOUNT: u64 = 72_623_859_790_382_856;
    const DATA_HASH_FILL: u8 = 1;
    const BLINDING_FILL: u8 = 2;
    const NULLIFIER_SECRET_FILL: u8 = 3;
    const UTXO_LEAF_INDEX: u32 = 287_454_020;
    const UTXO_TREE_ROOT_INDEX: u16 = 1_286;
    const UTXO_PATH_FILL_START: u8 = 16;
    const NULLIFIER_LOW_VALUE_FILL: u8 = 4;
    const NULLIFIER_NEXT_VALUE_FILL: u8 = 5;
    const NULLIFIER_LOW_PATH_INDEX: u64 = 72_057_594_037_927_945;
    const NULLIFIER_TREE_ROOT_INDEX: u16 = 1_800;
    const NULLIFIER_LOW_PATH_FILL_START: u8 = 64;
    const SPL_INTERFACE_BUMP: u8 = 253;
    const SOL_PAYLOAD_LEN: usize = 2_489;
    const SPL_PAYLOAD_LEN: usize = 2_490;
    const SOL_PAYLOAD_SHA256: &str =
        "7d04e65d2d747cc55a79e9a0098c8f531edfeba4c002589f803e30b398ca1fb2";
    const SPL_PAYLOAD_SHA256: &str =
        "05aff8df5d59d6901fb3594a392c20eb80ffd583d0e3c3689644c05ffd476a3b";

    const ADDR_PAYER: u8 = 1;
    const ADDR_OWNER: u8 = 2;
    const ADDR_TREE: u8 = 3;
    const ADDR_NULLIFIER: u8 = 4;
    const ADDR_RECIPIENT: u8 = 5;
    const ADDR_MINT: u8 = 6;
    const ADDR_INTERFACE: u8 = 7;
    const ADDR_USER_TOKEN: u8 = 8;

    fn address(byte: u8) -> Address {
        Address::from_bytes([byte; 32])
    }

    fn filled_path<const N: usize>(start: u8) -> [[u8; 32]; N] {
        std::array::from_fn(|level| [start + u8::try_from(level).expect("path level"); 32])
    }

    fn vector_inputs() -> PublicWithdrawInputs {
        PublicWithdrawInputs {
            utxo: PublicWithdrawUtxo {
                amount: VECTOR_AMOUNT,
                data_hash: [DATA_HASH_FILL; 32],
                blinding: [BLINDING_FILL; 32],
                nullifier_secret: [NULLIFIER_SECRET_FILL; 32],
            },
            utxo_inclusion: UtxoInclusionProof {
                leaf_index: UTXO_LEAF_INDEX,
                root_index: UTXO_TREE_ROOT_INDEX,
                path: filled_path(UTXO_PATH_FILL_START),
            },
            nullifier_non_inclusion: NullifierNonInclusionProof {
                low_value: [NULLIFIER_LOW_VALUE_FILL; 32],
                next_value: [NULLIFIER_NEXT_VALUE_FILL; 32],
                low_leaf_index: NULLIFIER_LOW_PATH_INDEX,
                root_index: NULLIFIER_TREE_ROOT_INDEX,
                low_path: filled_path(NULLIFIER_LOW_PATH_FILL_START),
            },
        }
    }

    fn sample_withdraw(settlement: PublicWithdrawSettlement) -> PublicWithdraw {
        PublicWithdraw {
            payer: address(ADDR_PAYER),
            owner: address(ADDR_OWNER),
            tree: address(ADDR_TREE),
            nullifier_account: address(ADDR_NULLIFIER),
            settlement,
            inputs: vector_inputs(),
        }
    }

    #[test]
    fn public_withdraw_sol_matches_upstream_encoding_vector() {
        let sol = sample_withdraw(PublicWithdrawSettlement::Sol {
            recipient: address(ADDR_RECIPIENT),
        });
        let sol_ix = sol.instruction().expect("sol public withdraw");
        assert_eq!(sol_ix.program_address, SHIELDED_POOL_PROGRAM);
        assert_eq!(sol_ix.data[0], PUBLIC_WITHDRAW_TAG);

        let sol_payload = &sol_ix.data[1..];
        assert_eq!(sol_payload.len(), SOL_PAYLOAD_LEN);
        assert_eq!(hex_encode(&Sha256::digest(sol_payload)), SOL_PAYLOAD_SHA256);
        assert_eq!(
            sol_ix
                .accounts
                .iter()
                .map(|meta| (meta.address, meta.role))
                .collect::<Vec<_>>(),
            vec![
                (address(ADDR_PAYER), AccountRole::WritableSigner),
                (address(ADDR_OWNER), AccountRole::ReadonlySigner),
                (address(ADDR_TREE), AccountRole::Writable),
                (address(ADDR_NULLIFIER), AccountRole::Writable),
                (SHIELDED_POOL_PROGRAM, AccountRole::Readonly),
                (SYSTEM_PROGRAM, AccountRole::Readonly),
                (SOL_INTERFACE, AccountRole::Writable),
                (address(ADDR_RECIPIENT), AccountRole::Writable),
            ]
        );
    }

    #[test]
    fn public_withdraw_spl_matches_upstream_encoding_vector() {
        let spl = sample_withdraw(PublicWithdrawSettlement::Spl {
            accounts: SplWithdrawalAccounts {
                mint: address(ADDR_MINT),
                interface: address(ADDR_INTERFACE),
                user_token: address(ADDR_USER_TOKEN),
                token_program: TOKEN_PROGRAM,
            },
            interface_bump: SPL_INTERFACE_BUMP,
        });
        let spl_ix = spl.instruction().expect("spl public withdraw");
        assert_eq!(spl_ix.program_address, SHIELDED_POOL_PROGRAM);
        assert_eq!(spl_ix.data[0], PUBLIC_WITHDRAW_TAG);

        let spl_payload = &spl_ix.data[1..];
        assert_eq!(spl_payload.len(), SPL_PAYLOAD_LEN);
        assert_eq!(hex_encode(&Sha256::digest(spl_payload)), SPL_PAYLOAD_SHA256);
        assert_eq!(
            spl_ix
                .accounts
                .iter()
                .map(|meta| (meta.address, meta.role))
                .collect::<Vec<_>>(),
            vec![
                (address(ADDR_PAYER), AccountRole::WritableSigner),
                (address(ADDR_OWNER), AccountRole::ReadonlySigner),
                (address(ADDR_TREE), AccountRole::Writable),
                (address(ADDR_NULLIFIER), AccountRole::Writable),
                (SHIELDED_POOL_PROGRAM, AccountRole::Readonly),
                (SYSTEM_PROGRAM, AccountRole::Readonly),
                (CPI_AUTHORITY, AccountRole::Readonly),
                (address(ADDR_MINT), AccountRole::Readonly),
                (address(ADDR_INTERFACE), AccountRole::Writable),
                (address(ADDR_USER_TOKEN), AccountRole::Writable),
                (TOKEN_PROGRAM, AccountRole::Readonly),
            ]
        );
    }

    #[test]
    fn public_withdraw_rejects_zero_amount_and_redacts_secrets_in_debug() {
        let mut withdraw = sample_withdraw(PublicWithdrawSettlement::Sol {
            recipient: address(ADDR_RECIPIENT),
        });
        let rendered = format!("{:?}", withdraw.inputs.utxo);
        assert!(rendered.contains("PublicWithdrawUtxo"));
        assert!(rendered.contains(&VECTOR_AMOUNT.to_string()));
        assert!(!rendered.contains("nullifier_secret"));
        assert!(!rendered.contains("blinding"));

        withdraw.inputs.utxo.amount = 0;
        assert!(matches!(withdraw.encode_payload(), Err(Error::ZeroAmount)));
        assert!(matches!(withdraw.instruction(), Err(Error::ZeroAmount)));
    }
}
