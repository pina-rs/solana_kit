//! Independent raw Solana envelopes and Borsh bytes; no Kit compiler or metadata encoder.
use super::checks::{Outcome, require};
use alloc::{vec, vec::Vec};
use solana_kit_core::{
    Address, Hash, Signature,
    address_constants::{
        ASSOCIATED_TOKEN_PROGRAM, COMPUTE_BUDGET_PROGRAM, SYSTEM_PROGRAM, SYSVAR_INSTRUCTIONS,
        TOKEN_PROGRAM,
    },
    codecs::Limits,
    crypto::{Keypair, find_program_address},
    transaction::Version,
};
use solana_kit_dapp_publisher::{
    Error, ExpectedTransaction, PublicationPolicy, validate_prepared_transaction,
};
use solana_kit_mpl_token_metadata::{PROGRAM, find_master_edition, find_metadata};

pub const NAME: &str = "App";
pub const URI: &str = "ipfs://uri";
pub const METADATA_ITEMS: usize = NAME.len() + URI.len() + 1;
pub const LIMITS: Limits = Limits::new(4096, 16384);
pub const COLLECTION: Address = Address::from_bytes([7; 32]);
pub const BLOCKHASH: Hash = Hash::from_bytes([3; 32]);

pub fn assert_rejected(
    bytes: &[u8],
    policy: PublicationPolicy<'_>,
    limits: Limits,
    error: Error,
) -> Outcome {
    require(
        validate_prepared_transaction(bytes, policy, limits).err() == Some(error),
        "prepared transaction rejection mismatch",
    )
}

pub fn payer() -> Keypair {
    Keypair::from_seed(&[1; 32])
}

pub fn mint() -> Keypair {
    Keypair::from_seed(&[2; 32])
}

pub fn expected() -> ExpectedTransaction {
    ExpectedTransaction {
        blockhash: BLOCKHASH,
        payer: payer().address(),
        signer: payer().address(),
    }
}

pub fn release_policy() -> PublicationPolicy<'static> {
    PublicationPolicy::ReleaseMint {
        expected: expected(),
        name: NAME,
        metadata_uri: URI,
        mint: mint().address(),
        collection: COLLECTION,
    }
}

pub fn verification_policy(authority: Address) -> PublicationPolicy<'static> {
    PublicationPolicy::VerifyCollection {
        expected: expected(),
        nft_mint: mint().address(),
        collection: COLLECTION,
        authority,
    }
}

fn create_data() -> Vec<u8> {
    let mut bytes = vec![42, 0, 3, 0, 0, 0];
    bytes.extend_from_slice(b"App");
    bytes.extend_from_slice(&[0, 0, 0, 0, 10, 0, 0, 0]); // empty symbol and URI length
    bytes.extend_from_slice(b"ipfs://uri");
    bytes.extend_from_slice(&[0, 0, 1, 1, 0, 0, 0]); // zero fee, one creator
    bytes.extend_from_slice(payer().address().as_bytes());
    bytes.extend_from_slice(&[1, 100, 0, 1, 0, 1, 0]); // creator, sale, mutable NFT, collection
    bytes.extend_from_slice(COLLECTION.as_bytes());

    bytes.extend_from_slice(&[0, 0, 0, 0, 1, 0]); // no options except PrintSupply::Zero
    bytes
}

#[derive(Clone)]
pub struct Call {
    pub program: u8,
    pub accounts: Vec<u8>,
    pub data: Vec<u8>,
}

#[derive(Clone)]
pub struct RawTransaction {
    pub accounts: Vec<Address>,
    pub signers: u8,
    pub readonly_signers: u8,
    pub readonly: u8,
    pub calls: Vec<Call>,
    pub version: Version,
    pub lookup: bool,
}

impl RawTransaction {
    pub fn release() -> Result<Self, &'static str> {
        let publisher = payer().address();
        let mint = mint().address();
        let token = find_program_address(
            &[
                publisher.as_bytes(),
                TOKEN_PROGRAM.as_bytes(),
                mint.as_bytes(),
            ],
            &ASSOCIATED_TOKEN_PROGRAM,
        )
        .map_err(|_| "fixture ATA failed")?
        .address();
        Ok(Self {
            accounts: vec![
                publisher,
                mint,
                find_metadata(mint)
                    .map_err(|_| "fixture metadata failed")?
                    .address(),
                find_master_edition(mint)
                    .map_err(|_| "fixture edition failed")?
                    .address(),
                token,
                PROGRAM,
                SYSTEM_PROGRAM,
                SYSVAR_INSTRUCTIONS,
                TOKEN_PROGRAM,
                ASSOCIATED_TOKEN_PROGRAM,
            ],
            signers: 2,
            readonly_signers: 0,
            readonly: 5,
            calls: vec![
                Call {
                    program: 5,
                    accounts: vec![2, 3, 1, 0, 0, 0, 6, 7, 8],
                    data: create_data(),
                },
                Call {
                    program: 5,
                    accounts: vec![4, 0, 2, 3, 5, 1, 0, 5, 0, 6, 7, 8, 9, 5, 5],
                    data: vec![43, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0],
                },
            ],
            version: Version::Legacy,
            lookup: false,
        })
    }

    pub fn verification() -> Result<Self, &'static str> {
        Ok(Self {
            accounts: vec![
                payer().address(),
                find_metadata(mint().address())
                    .map_err(|_| "fixture metadata failed")?
                    .address(),
                find_metadata(COLLECTION)
                    .map_err(|_| "fixture collection metadata failed")?
                    .address(),
                PROGRAM,
                COLLECTION,
                find_master_edition(COLLECTION)
                    .map_err(|_| "fixture edition failed")?
                    .address(),
                SYSTEM_PROGRAM,
                SYSVAR_INSTRUCTIONS,
            ],
            signers: 1,
            readonly_signers: 0,
            readonly: 5,
            calls: vec![Call {
                program: 3,
                accounts: vec![0, 3, 1, 4, 2, 5, 6, 7],
                data: vec![52, 1],
            }],
            version: Version::Legacy,
            lookup: false,
        })
    }

    pub fn separate_authority(&mut self, authority: Address) {
        self.accounts.insert(1, authority);
        self.signers = 2;
        self.readonly_signers = 1;
        self.calls[0].program += 1;

        for account in &mut self.calls[0].accounts {
            *account += 1;
        }
    }

    pub fn budget(&mut self, instructions: Vec<Vec<u8>>) -> Outcome {
        let program = short(self.accounts.len())?;
        self.accounts.push(COMPUTE_BUDGET_PROGRAM);
        self.readonly += 1;
        self.calls.splice(
            ..0,
            instructions.into_iter().map(|data| Call {
                program,
                accounts: vec![],
                data,
            }),
        );
        Ok(())
    }

    pub fn message(&self) -> Result<Vec<u8>, &'static str> {
        let mut bytes = match self.version {
            Version::Legacy => Vec::new(),
            Version::V0 => vec![0x80],
            Version::V1 => vec![0x81],
        };

        bytes.extend_from_slice(&[self.signers, self.readonly_signers, self.readonly]);

        if self.version == Version::V1 {
            self.v1_body(&mut bytes)?;
        } else {
            self.legacy_body(&mut bytes)?;
        }

        if self.version == Version::V0 {
            self.lookups(&mut bytes);
        }

        Ok(bytes)
    }

    fn static_accounts(&self, bytes: &mut Vec<u8>) -> Outcome {
        bytes.push(short(self.accounts.len())?);

        for address in &self.accounts {
            bytes.extend_from_slice(address.as_bytes());
        }

        Ok(())
    }

    /// Legacy and v0 place each instruction's lengths inline with its payload.
    fn legacy_body(&self, bytes: &mut Vec<u8>) -> Outcome {
        self.static_accounts(bytes)?;
        bytes.extend_from_slice(BLOCKHASH.as_bytes());
        bytes.push(short(self.calls.len())?);

        for call in &self.calls {
            bytes.extend_from_slice(&[call.program, short(call.accounts.len())?]);
            bytes.extend_from_slice(&call.accounts);
            bytes.push(short(call.data.len())?);
            bytes.extend_from_slice(&call.data);
        }

        Ok(())
    }

    /// V1 groups all instruction headers before the account and data payloads.
    fn v1_body(&self, bytes: &mut Vec<u8>) -> Outcome {
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(BLOCKHASH.as_bytes());
        bytes.push(short(self.calls.len())?);
        self.static_accounts(bytes)?;

        for call in &self.calls {
            bytes.extend_from_slice(&[
                call.program,
                short(call.accounts.len())?,
                short(call.data.len())?,
                0,
            ]);
        }

        for call in &self.calls {
            bytes.extend_from_slice(&call.accounts);
            bytes.extend_from_slice(&call.data);
        }

        Ok(())
    }

    fn lookups(&self, bytes: &mut Vec<u8>) {
        bytes.push(u8::from(self.lookup));

        if self.lookup {
            bytes.extend_from_slice(&[9; 32]);
            bytes.extend_from_slice(&[1, 0, 0]); // one writable index, no readonly indices
        }
    }

    pub fn wire(&self, signatures: &[(usize, Signature)]) -> Result<Vec<u8>, &'static str> {
        let message = self.message()?;
        let mut bytes = Vec::new();

        if self.version == Version::V1 {
            bytes.extend_from_slice(&message);
        } else {
            bytes.push(self.signers);
        }

        for index in 0..usize::from(self.signers) {
            let signature = signatures
                .iter()
                .find(|(slot, _)| *slot == index)
                .map_or([0; 64], |(_, signature)| signature.to_bytes());
            bytes.extend_from_slice(&signature);
        }

        if self.version != Version::V1 {
            bytes.extend_from_slice(&message);
        }

        Ok(bytes)
    }

    pub fn signed_mint(&self) -> Result<Vec<u8>, &'static str> {
        self.wire(&[(1, mint().sign(&self.message()?))])
    }
}

fn short(value: usize) -> Result<u8, &'static str> {
    u8::try_from(value)
        .ok()
        .filter(|&v| v < 128)
        .ok_or("fixture exceeds one-byte short length")
}
