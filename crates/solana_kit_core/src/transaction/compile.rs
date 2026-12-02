//! Deterministic local construction; protocol decoding has a separate path.

use alloc::vec::Vec;
use core::cmp::Ordering;

use crate::{
    AccountRole, Address, InstructionAccount, InstructionWithAccounts, address_order::CollationKey,
};

use super::{
    CompiledInstruction, Error, Header, Lifetime, Lookup, LookupTable, Message, PACKET_SIZE,
    V1Config, Version, wire,
};

mod collation;
use collation::address_key;

pub(super) const MAX_ACCOUNTS: usize = 256;

#[derive(Clone, Copy)]
struct Entry {
    role: AccountRole,
    invoked: bool,
    origin: Option<(Address, u8)>,
}

struct StaticEntry {
    address: Address,
    role: AccountRole,
    key: CollationKey,
}

struct LoadedEntry {
    address: Address,
    role: AccountRole,
    table_pos: usize,
    index: u8,
    key: CollationKey,
}

/// Compact in-place shell sort (Ciura gaps) tuned for <= 256 unique accounts.
/// Avoids pulling multiple multi-kilobyte `drift::sort` monomorphizations into WASM.
fn compact_sort<T, F: Fn(&T, &T) -> Ordering>(slice: &mut [T], compare: F) {
    const GAPS: [usize; 6] = [132, 57, 23, 10, 4, 1];
    let len = slice.len();

    if len < 2 {
        return;
    }

    for gap in GAPS {
        if gap >= len {
            continue;
        }

        for index in gap..len {
            let mut cursor = index;

            while cursor >= gap && compare(&slice[cursor], &slice[cursor - gap]) == Ordering::Less {
                slice.swap(cursor, cursor - gap);
                cursor -= gap;
            }
        }
    }
}

// Compilation merges privileges before selecting lookups so signers and invoked
// programs cannot accidentally move out of the static account partition.
pub(super) fn compile<A: Copy + Into<InstructionAccount>>(
    version: Version,
    payer: Address,
    lifetime: Lifetime,
    instructions: &[InstructionWithAccounts<A>],
    tables: &[LookupTable],
    config: Option<V1Config>,
) -> Result<Message, Error> {
    match lifetime {
        Lifetime::Unresolved(_) => return Err(Error::UnresolvedLifetime),
        Lifetime::DurableNonce(nonce) => {
            if instructions
                .first()
                .and_then(super::NonceAdvance::recognize_accounts)
                != Some(nonce.advance())
            {
                return Err(Error::InvalidNonceAdvance);
            }
        }
        Lifetime::Blockhash { .. } => {}
    }

    if instructions.len() > PACKET_SIZE || tables.len() > MAX_ACCOUNTS {
        return Err(Error::PacketTooLarge);
    }

    if version == Version::V1 && instructions.len() > super::v1::MAX_INSTRUCTIONS {
        return Err(Error::InvalidV1Limits);
    }

    let accounts = collect_accounts(payer, instructions, version)?;
    let sorted_tables = sort_tables(version, tables)?;
    let mut static_entries = Vec::with_capacity(accounts.len());
    let mut loaded = Vec::new();

    partition(
        accounts,
        version,
        &sorted_tables,
        &mut static_entries,
        &mut loaded,
    )?;

    compact_sort(&mut static_entries, |left, right| {
        (left.address != payer)
            .cmp(&(right.address != payer))
            .then_with(|| (!left.role.is_signer()).cmp(&(!right.role.is_signer())))
            .then_with(|| (!left.role.is_writable()).cmp(&(!right.role.is_writable())))
            .then_with(|| left.key.cmp(&right.key))
    });
    compact_sort(&mut loaded, |left, right| {
        (!left.role.is_writable())
            .cmp(&(!right.role.is_writable()))
            .then_with(|| left.table_pos.cmp(&right.table_pos))
            .then_with(|| left.key.cmp(&right.key))
    });

    let header = header(&static_entries)?;
    let mut static_accounts = Vec::with_capacity(static_entries.len());

    for entry in &static_entries {
        static_accounts.push(entry.address);
    }

    let mut ordered = Vec::with_capacity(static_accounts.len() + loaded.len());
    ordered.extend_from_slice(&static_accounts);

    for entry in &loaded {
        ordered.push(entry.address);
    }

    let instructions = compile_instructions(instructions, &ordered)?;
    let lookups = compile_lookups(&loaded, &sorted_tables);
    let mut message = Message {
        version,
        header,
        static_accounts,
        instructions,
        lookups,
        lifetime,
        config,
        bytes: Vec::new(),
    };
    message.bytes = wire::encode_message(&message)?;
    wire::validate(&message)?;

    Ok(message)
}

fn sort_tables(version: Version, tables: &[LookupTable]) -> Result<Vec<&LookupTable>, Error> {
    if tables.is_empty() {
        return Ok(Vec::new());
    }

    if version != Version::V0 {
        return Err(Error::InvalidLookup);
    }

    let mut keyed: Vec<(&LookupTable, CollationKey)> = Vec::with_capacity(tables.len());

    for table in tables {
        if table.addresses.len() > MAX_ACCOUNTS {
            return Err(Error::InvalidLookup);
        }

        keyed.push((table, address_key(table.address)));
    }

    compact_sort(&mut keyed, |left, right| left.1.cmp(&right.1));

    if keyed
        .windows(2)
        .any(|pair| pair[0].0.address == pair[1].0.address)
    {
        return Err(Error::InvalidLookup);
    }

    Ok(keyed.into_iter().map(|(table, _)| table).collect())
}

fn partition(
    accounts: Vec<(Address, Entry)>,
    version: Version,
    tables: &[&LookupTable],
    static_entries: &mut Vec<StaticEntry>,
    loaded: &mut Vec<LoadedEntry>,
) -> Result<(), Error> {
    for (address, entry) in accounts {
        let selected = match entry.origin {
            Some(origin) => Some(validate_origin(address, entry, version, origin, tables)?),
            None if !tables.is_empty() => lookup(address, entry, tables),
            None => None,
        };
        let key = address_key(address);

        if let Some((table_pos, index)) = selected {
            loaded.push(LoadedEntry {
                address,
                role: entry.role,
                table_pos,
                index,
                key,
            });
        } else {
            static_entries.push(StaticEntry {
                address,
                role: entry.role,
                key,
            });
        }
    }

    Ok(())
}

fn validate_origin(
    address: Address,
    entry: Entry,
    version: Version,
    origin: (Address, u8),
    tables: &[&LookupTable],
) -> Result<(usize, u8), Error> {
    if version != Version::V0 || entry.role.is_signer() || entry.invoked {
        return Err(Error::InvalidLookup);
    }

    let (table_pos, table) = tables
        .iter()
        .enumerate()
        .find(|(_, table)| table.address == origin.0)
        .ok_or(Error::InvalidLookup)?;

    if table.addresses.get(usize::from(origin.1)) != Some(&address) {
        return Err(Error::InvalidLookup);
    }

    Ok((table_pos, origin.1))
}

// Privileges merge before partitioning so a later signer/writable use cannot
// accidentally remain a readonly lookup entry. Bound input before cloning data.
fn collect_accounts<A: Copy + Into<InstructionAccount>>(
    payer: Address,
    instructions: &[InstructionWithAccounts<A>],
    version: Version,
) -> Result<Vec<(Address, Entry)>, Error> {
    let mut accounts = Vec::with_capacity(16);
    insert(
        &mut accounts,
        payer,
        AccountRole::WritableSigner,
        false,
        None,
    )?;

    for instruction in instructions {
        if instruction.data.len() > wire::packet_limit(version)
            || instruction.accounts.len() > PACKET_SIZE
        {
            return Err(Error::PacketTooLarge);
        }

        insert(
            &mut accounts,
            instruction.program_address,
            AccountRole::Readonly,
            true,
            None,
        )?;

        for account in &instruction.accounts {
            let account = (*account).into();
            let meta = account.account_meta();
            let origin = match account {
                InstructionAccount::Account(_) => None,
                InstructionAccount::Lookup(lookup) => {
                    Some((lookup.lookup_table_address, lookup.address_index))
                }
            };
            insert(&mut accounts, meta.address, meta.role, false, origin)?;
        }
    }

    Ok(accounts)
}

fn insert(
    accounts: &mut Vec<(Address, Entry)>,
    address: Address,
    role: AccountRole,
    invoked: bool,
    origin: Option<(Address, u8)>,
) -> Result<(), Error> {
    if let Some((_, entry)) = accounts.iter_mut().find(|(addr, _)| *addr == address) {
        if origin.is_some() && entry.origin.is_some() && origin != entry.origin {
            return Err(Error::InvalidLookup);
        }

        entry.origin = entry.origin.or(origin);
        entry.role = entry.role.merge(role);
        entry.invoked |= invoked;

        if entry.invoked && entry.role.is_writable() {
            return Err(Error::WritableProgram);
        }

        return Ok(());
    }

    if accounts.len() >= MAX_ACCOUNTS {
        return Err(Error::InvalidIndex);
    }

    if invoked && role.is_writable() {
        return Err(Error::WritableProgram);
    }

    accounts.push((
        address,
        Entry {
            role,
            invoked,
            origin,
        },
    ));

    Ok(())
}

fn lookup(address: Address, entry: Entry, tables: &[&LookupTable]) -> Option<(usize, u8)> {
    if entry.role.is_signer() || entry.invoked {
        return None;
    }

    tables.iter().enumerate().find_map(|(table_pos, table)| {
        let index = table
            .addresses
            .iter()
            .position(|candidate| *candidate == address)?;
        u8::try_from(index).ok().map(|index| (table_pos, index))
    })
}

fn header(entries: &[StaticEntry]) -> Result<Header, Error> {
    let mut required_signatures = 0usize;
    let mut readonly_signers = 0usize;
    let mut readonly_unsigned = 0usize;

    for entry in entries {
        if entry.role.is_signer() {
            required_signatures += 1;

            if !entry.role.is_writable() {
                readonly_signers += 1;
            }
        } else if !entry.role.is_writable() {
            readonly_unsigned += 1;
        }
    }

    Ok(Header {
        required_signatures: u8::try_from(required_signatures).map_err(|_| Error::InvalidHeader)?,
        readonly_signers: u8::try_from(readonly_signers).map_err(|_| Error::InvalidHeader)?,
        readonly_unsigned: u8::try_from(readonly_unsigned).map_err(|_| Error::InvalidHeader)?,
    })
}

fn compile_instructions<A: Copy + Into<InstructionAccount>>(
    instructions: &[InstructionWithAccounts<A>],
    ordered: &[Address],
) -> Result<Vec<CompiledInstruction>, Error> {
    let index = |address: Address| {
        ordered
            .iter()
            .position(|candidate| *candidate == address)
            .and_then(|index| u8::try_from(index).ok())
            .ok_or(Error::InvalidIndex)
    };
    let mut compiled = Vec::with_capacity(instructions.len());

    for instruction in instructions {
        let mut accounts = Vec::with_capacity(instruction.accounts.len());

        for account in &instruction.accounts {
            accounts.push(index((*account).into().account_meta().address)?);
        }

        compiled.push(CompiledInstruction {
            program_index: index(instruction.program_address)?,
            accounts,
            data: instruction.data.clone(),
        });
    }

    Ok(compiled)
}

// Descriptor order follows table address; each privilege partition follows the
// same address ordering as the loaded account indices used by instructions.
fn compile_lookups(loaded: &[LoadedEntry], tables: &[&LookupTable]) -> Vec<Lookup> {
    if loaded.is_empty() {
        return Vec::new();
    }

    let mut lookups = Vec::with_capacity(tables.len());

    for (table_pos, table) in tables.iter().enumerate() {
        let mut writable = Vec::new();
        let mut readonly = Vec::new();

        for entry in loaded {
            if entry.table_pos != table_pos {
                continue;
            }

            if entry.role.is_writable() {
                writable.push(entry.index);
            } else {
                readonly.push(entry.index);
            }
        }

        if !writable.is_empty() || !readonly.is_empty() {
            lookups.push(Lookup {
                address: table.address,
                writable,
                readonly,
            });
        }
    }

    lookups
}
