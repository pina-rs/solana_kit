//! Exact portal templates, with privileges merged across instruction positions.

use super::{PublicationPolicy, budget, validate::signer_set};
use crate::Error;
use solana_kit_core::{
    Address,
    address_constants::{
        ASSOCIATED_TOKEN_PROGRAM, COMPUTE_BUDGET_PROGRAM, SYSTEM_PROGRAM, SYSVAR_INSTRUCTIONS,
        TOKEN_PROGRAM,
    },
    codecs::{Decoder, Limits},
    crypto::find_program_address,
    transaction::{CompiledInstruction, Message, Transaction},
};
use solana_kit_mpl_token_metadata::{
    AssetData, Collection, CreateArgs, CreateCodec, Creator, MintArgs, MintCodec, PROGRAM,
    PrintSupply, TokenStandard, VerificationArgs, VerifyCodec, find_master_edition, find_metadata,
};

/// Match the entire suffix after the optional budget prefix before exposing a seal.
pub(super) fn validate(
    transaction: &Transaction,
    policy: PublicationPolicy<'_>,
    limits: Limits,
) -> Result<(), Error> {
    let message = transaction.message();
    let calls = budget::metadata(message)?;
    let payer = policy.expected().payer;

    match policy {
        PublicationPolicy::ReleaseMint {
            expected,
            mint,
            collection,
            name,
            metadata_uri,
        } => {
            signer_set(message.signers(), [payer, mint])?;

            if expected.signer != payer || mint == payer || mint == collection {
                return Err(Error::IntentMismatch);
            }

            if transaction.signatures()[1].is_none() {
                return Err(Error::MissingMintSignature);
            }

            let [create, issue] = calls else {
                return Err(Error::IntentMismatch);
            };
            release_accounts(message, create, issue, payer, mint)?;
            create_data(create, payer, collection, name, metadata_uri, limits)?;
            mint_one(issue, limits)?;
        }
        PublicationPolicy::VerifyCollection {
            nft_mint,
            collection,
            authority,
            ..
        } => {
            signer_set(message.signers(), [payer, authority])?;
            let [verify] = calls else {
                return Err(Error::IntentMismatch);
            };
            verification(message, verify, nft_mint, collection, authority, limits)?;
        }
    }

    Ok(())
}

/// A plain mint has no variable-sized authorization data. Leave the entire
/// nested allocation allowance to Create.
fn mint_one(instruction: &CompiledInstruction, limits: Limits) -> Result<(), Error> {
    let decoded = MintCodec
        .decode(instruction.data(), Limits::new(limits.max_bytes, 0))
        .map_err(Error::Codec)?;
    let MintArgs::V1(args) = decoded.mint_args;

    if args.amount != 1 || args.authorization_data.is_some() {
        return Err(Error::IntentMismatch);
    }

    Ok(())
}

fn create_data(
    instruction: &CompiledInstruction,
    publisher: Address,
    collection: Address,
    name: &str,
    metadata_uri: &str,
    limits: Limits,
) -> Result<(), Error> {
    let decoded = CreateCodec
        .decode(instruction.data(), limits)
        .map_err(Error::Codec)?;
    let CreateArgs::V1(args) = decoded.create_args;

    if args.decimals.is_some() || args.print_supply != Some(PrintSupply::Zero) {
        return Err(Error::IntentMismatch);
    }

    release_asset(args.asset_data, publisher, collection, name, metadata_uri)
}

fn release_asset(
    asset: AssetData,
    publisher: Address,
    collection: Address,
    name: &str,
    metadata_uri: &str,
) -> Result<(), Error> {
    let AssetData {
        name: actual_name,
        symbol,
        uri,
        seller_fee_basis_points: 0,
        creators,
        primary_sale_happened: false,
        is_mutable: true,
        token_standard: TokenStandard::NonFungible,
        collection: actual_collection,
        uses: None,
        collection_details: None,
        rule_set: None,
    } = asset
    else {
        return Err(Error::IntentMismatch);
    };

    if actual_collection
        != Some(Collection {
            key: collection,
            verified: false,
        })
    {
        return Err(Error::CollectionMismatch);
    }

    let creator = Creator {
        address: publisher,
        verified: true,
        share: 100,
    };

    if actual_name != name
        || uri != metadata_uri
        || !symbol.is_empty()
        || creators.as_deref() != Some(&[creator])
    {
        return Err(Error::IntentMismatch);
    }
    Ok(())
}

fn associated_token(publisher: Address, mint: Address) -> Result<Address, Error> {
    Ok(find_program_address(
        &[
            publisher.as_bytes(),
            TOKEN_PROGRAM.as_bytes(),
            mint.as_bytes(),
        ],
        &ASSOCIATED_TOKEN_PROGRAM,
    )
    .map_err(Error::Pda)?
    .address())
}

fn release_accounts(
    message: &Message,
    create: &CompiledInstruction,
    issue: &CompiledInstruction,
    publisher: Address,
    mint: Address,
) -> Result<(), Error> {
    let metadata = find_metadata(mint).map_err(Error::Pda)?.address();
    let edition = find_master_edition(mint).map_err(Error::Pda)?.address();
    let token = associated_token(publisher, mint)?;

    layout(
        message,
        0,
        &[metadata, edition, token],
        &[
            PROGRAM,
            SYSTEM_PROGRAM,
            SYSVAR_INSTRUCTIONS,
            TOKEN_PROGRAM,
            ASSOCIATED_TOKEN_PROGRAM,
        ],
    )?;
    positions(
        message,
        create,
        &[
            metadata,
            edition,
            mint,
            publisher,
            publisher,
            publisher,
            SYSTEM_PROGRAM,
            SYSVAR_INSTRUCTIONS,
            TOKEN_PROGRAM,
        ],
    )?;
    positions(
        message,
        issue,
        &[
            token,
            publisher,
            metadata,
            edition,
            PROGRAM,
            mint,
            publisher,
            PROGRAM,
            publisher,
            SYSTEM_PROGRAM,
            SYSVAR_INSTRUCTIONS,
            TOKEN_PROGRAM,
            ASSOCIATED_TOKEN_PROGRAM,
            PROGRAM,
            PROGRAM,
        ],
    )
}

fn verification(
    message: &Message,
    verify: &CompiledInstruction,
    mint: Address,
    collection: Address,
    authority: Address,
    limits: Limits,
) -> Result<(), Error> {
    let decoded = VerifyCodec
        .decode(verify.data(), limits)
        .map_err(Error::Codec)?;

    if decoded.verification_args != VerificationArgs::CollectionV1 || mint == collection {
        return Err(Error::IntentMismatch);
    }

    let metadata = find_metadata(mint).map_err(Error::Pda)?.address();
    let collection_metadata = find_metadata(collection).map_err(Error::Pda)?.address();
    let edition = find_master_edition(collection)
        .map_err(Error::Pda)?
        .address();
    layout(
        message,
        u8::from(authority != message.signers()[0]),
        &[metadata, collection_metadata],
        &[
            PROGRAM,
            collection,
            edition,
            SYSTEM_PROGRAM,
            SYSVAR_INSTRUCTIONS,
        ],
    )?;
    positions(
        message,
        verify,
        &[
            authority,
            PROGRAM,
            metadata,
            collection,
            collection_metadata,
            edition,
            SYSTEM_PROGRAM,
            SYSVAR_INSTRUCTIONS,
        ],
    )
}

/// Static ordering is compiler-specific within a role. Require each expected key
/// exactly once in its partition, including the optional read-only budget program.
fn layout(
    message: &Message,
    readonly_signers: u8,
    writable: &[Address],
    readonly: &[Address],
) -> Result<(), Error> {
    let accounts = message.static_accounts();
    let unsigned = &accounts[message.signers().len()..];
    let budget = message
        .instructions()
        .first()
        .filter(|ix| accounts[usize::from(ix.program_index())] == COMPUTE_BUDGET_PROGRAM)
        .map(|_| &COMPUTE_BUDGET_PROGRAM);
    let readonly_count = readonly.len() + usize::from(budget.is_some());

    if message.header().readonly_signers != readonly_signers
        || usize::from(message.header().readonly_unsigned) != readonly_count
        || unsigned.len() != writable.len() + readonly_count
        || accounts
            .iter()
            .enumerate()
            .any(|(i, key)| accounts[..i].contains(key))
    {
        return Err(Error::IntentMismatch);
    }
    let (writes, reads) = unsigned.split_at(writable.len());

    partition(writes, writable.iter())?;
    partition(reads, readonly.iter().chain(budget))
}

/// Both directions matter when a supplied address aliases a fixed account.
fn partition<'a>(
    actual: &[Address],
    expected: impl Iterator<Item = &'a Address> + Clone,
) -> Result<(), Error> {
    for key in expected.clone() {
        if !actual.contains(key) {
            return Err(Error::MissingAccount(*key));
        }
    }

    if actual
        .iter()
        .any(|key| !expected.clone().any(|item| item == key))
    {
        return Err(Error::IntentMismatch);
    }

    Ok(())
}

fn positions(
    message: &Message,
    instruction: &CompiledInstruction,
    expected: &[Address],
) -> Result<(), Error> {
    let actual = instruction
        .accounts()
        .iter()
        .map(|&index| message.static_accounts()[usize::from(index)]);

    if actual.ne(expected.iter().copied()) {
        return Err(Error::IntentMismatch);
    }

    Ok(())
}
