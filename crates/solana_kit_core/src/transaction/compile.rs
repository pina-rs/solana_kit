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
const INITIAL_ACCOUNT_CAPACITY: usize = 16;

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
    validate_inputs(version, lifetime, instructions, tables)?;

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
    sort_entries(payer, &mut static_entries, &mut loaded);

    let header = header(&static_entries)?;
    let (static_accounts, ordered) = collect_ordered_accounts(&static_entries, &loaded);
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

fn validate_inputs<A: Copy + Into<InstructionAccount>>(
    version: Version,
    lifetime: Lifetime,
    instructions: &[InstructionWithAccounts<A>],
    tables: &[LookupTable],
) -> Result<(), Error> {
    validate_lifetime(lifetime, instructions)?;

    if instructions.len() > PACKET_SIZE || tables.len() > MAX_ACCOUNTS {
        return Err(Error::PacketTooLarge);
    }

    if version == Version::V1 && instructions.len() > super::v1::MAX_INSTRUCTIONS {
        return Err(Error::InvalidV1Limits);
    }

    Ok(())
}

fn validate_lifetime<A: Copy + Into<InstructionAccount>>(
    lifetime: Lifetime,
    instructions: &[InstructionWithAccounts<A>],
) -> Result<(), Error> {
    match lifetime {
        Lifetime::Unresolved(_) => Err(Error::UnresolvedLifetime),
        Lifetime::DurableNonce(nonce) => {
            if instructions
                .first()
                .and_then(super::NonceAdvance::recognize_accounts)
                != Some(nonce.advance())
            {
                return Err(Error::InvalidNonceAdvance);
            }

            Ok(())
        }
        Lifetime::Blockhash { .. } => Ok(()),
    }
}

fn sort_entries(payer: Address, static_entries: &mut [StaticEntry], loaded: &mut [LoadedEntry]) {
    compact_sort(static_entries, |left, right| {
        (left.address != payer)
            .cmp(&(right.address != payer))
            .then_with(|| (!left.role.is_signer()).cmp(&(!right.role.is_signer())))
            .then_with(|| (!left.role.is_writable()).cmp(&(!right.role.is_writable())))
            .then_with(|| left.key.cmp(&right.key))
    });
    compact_sort(loaded, |left, right| {
        (!left.role.is_writable())
            .cmp(&(!right.role.is_writable()))
            .then_with(|| left.table_pos.cmp(&right.table_pos))
            .then_with(|| left.key.cmp(&right.key))
    });
}

fn collect_ordered_accounts(
    static_entries: &[StaticEntry],
    loaded: &[LoadedEntry],
) -> (Vec<Address>, Vec<Address>) {
    let mut static_accounts = Vec::with_capacity(static_entries.len());

    for entry in static_entries {
        static_accounts.push(entry.address);
    }

    let mut ordered = Vec::with_capacity(static_accounts.len() + loaded.len());
    ordered.extend_from_slice(&static_accounts);

    for entry in loaded {
        ordered.push(entry.address);
    }

    (static_accounts, ordered)
}

fn sort_tables(version: Version, tables: &[LookupTable]) -> Result<Vec<&LookupTable>, Error> {
    if tables.is_empty() {
        return Ok(Vec::new());
    }

    if version != Version::V0 {
        return Err(Error::InvalidLookup);
    }

    if tables
        .iter()
        .any(|table| table.addresses.len() > MAX_ACCOUNTS)
    {
        return Err(Error::InvalidLookup);
    }

    let mut keyed: Vec<(&LookupTable, CollationKey)> = tables
        .iter()
        .map(|table| (table, address_key(table.address)))
        .collect();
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
        let selected = select_lookup(address, entry, version, tables)?;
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

fn select_lookup(
    address: Address,
    entry: Entry,
    version: Version,
    tables: &[&LookupTable],
) -> Result<Option<(usize, u8)>, Error> {
    if let Some(origin) = entry.origin {
        return validate_origin(address, entry, version, origin, tables).map(Some);
    }

    if tables.is_empty() {
        return Ok(None);
    }

    Ok(lookup(address, entry, tables))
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
    let mut accounts = Vec::with_capacity(INITIAL_ACCOUNT_CAPACITY);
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
            let origin = account_origin(account);
            insert(&mut accounts, meta.address, meta.role, false, origin)?;
        }
    }

    Ok(accounts)
}

#[inline]
fn account_origin(account: InstructionAccount) -> Option<(Address, u8)> {
    match account {
        InstructionAccount::Account(_) => None,
        InstructionAccount::Lookup(lookup) => {
            Some((lookup.lookup_table_address, lookup.address_index))
        }
    }
}

fn insert(
    accounts: &mut Vec<(Address, Entry)>,
    address: Address,
    role: AccountRole,
    invoked: bool,
    origin: Option<(Address, u8)>,
) -> Result<(), Error> {
    if let Some((_, entry)) = accounts.iter_mut().find(|(addr, _)| *addr == address) {
        return merge_entry(entry, role, invoked, origin);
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

fn merge_entry(
    entry: &mut Entry,
    role: AccountRole,
    invoked: bool,
    origin: Option<(Address, u8)>,
) -> Result<(), Error> {
    if origin.is_some() && entry.origin.is_some() && origin != entry.origin {
        return Err(Error::InvalidLookup);
    }

    entry.origin = entry.origin.or(origin);
    entry.role = entry.role.merge(role);
    entry.invoked |= invoked;

    if entry.invoked && entry.role.is_writable() {
        return Err(Error::WritableProgram);
    }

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
        match (entry.role.is_signer(), entry.role.is_writable()) {
            (true, true) => required_signatures += 1,
            (true, false) => {
                required_signatures += 1;
                readonly_signers += 1;
            }
            (false, false) => readonly_unsigned += 1,
            (false, true) => {}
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
        if let Some(lookup) = compile_table_lookup(loaded, table_pos, table.address) {
            lookups.push(lookup);
        }
    }

    lookups
}

fn compile_table_lookup(
    loaded: &[LoadedEntry],
    table_pos: usize,
    address: Address,
) -> Option<Lookup> {
    let mut writable = Vec::new();
    let mut readonly = Vec::new();

    for entry in loaded.iter().filter(|entry| entry.table_pos == table_pos) {
        if entry.role.is_writable() {
            writable.push(entry.index);
        } else {
            readonly.push(entry.index);
        }
    }

    if writable.is_empty() && readonly.is_empty() {
        return None;
    }

    Some(Lookup {
        address,
        writable,
        readonly,
    })
}
