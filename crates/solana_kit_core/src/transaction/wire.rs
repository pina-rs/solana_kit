//! Private bounded legacy/v0 wire operations using the shared compact codec.

use alloc::vec::Vec;

use crate::codecs::{self, Decoder, Encoder, Limits, ShortU16, Writer};
use crate::{Address, Hash, Signature};

use super::{
    CompiledInstruction, Error, Header, Lifetime, Lookup, Message, PACKET_SIZE, Transaction,
    V1_PACKET_SIZE, Version, v1,
};

const VERSION_MASK: u8 = 128;
const SHORT_MASK: u8 = VERSION_MASK - 1;
const MAX_ACCOUNTS: usize = 256;
const SIGNATURE_SIZE: usize = 64;
const MESSAGE_OVERHEAD_ESTIMATE: usize = 40;
const ADDRESS_SIZE: usize = 32;
const INSTRUCTION_SIZE_ESTIMATE: usize = 16;

// Bound the entire input first, then parse only complete fields. Validation is
// deliberately separate from the local compiler's privilege restrictions.
pub(super) fn decode(bytes: &[u8]) -> Result<Message, Error> {
    if bytes.first() == Some(&0x81) {
        let (message, offset) = v1::decode_prefix(bytes)?;

        if offset != bytes.len() {
            return Err(Error::TrailingBytes);
        }

        return Ok(message);
    }

    if bytes.len() > PACKET_SIZE {
        return Err(Error::PacketTooLarge);
    }

    let mut reader = Reader { bytes, offset: 0 };
    let (version, header) = reader.header()?;
    let static_accounts = reader.static_accounts()?;
    let lifetime = Lifetime::Unresolved(Hash::from_bytes(reader.array()?));
    let instructions = reader.instructions()?;

    let lookups = if version == Version::V0 {
        reader.lookups()?
    } else {
        Vec::new()
    };

    if reader.offset != bytes.len() {
        return Err(Error::TrailingBytes);
    }

    let message = Message {
        version,
        header,
        static_accounts,
        instructions,
        lookups,
        lifetime,
        config: None,
        bytes: bytes.to_vec(),
    };
    validate(&message)?;

    Ok(message)
}

pub(super) fn validate(message: &Message) -> Result<(), Error> {
    validate_header(message)?;
    let static_count = message.static_accounts.len();
    let total = total_accounts(message)?;

    for instruction in &message.instructions {
        validate_instruction(instruction, static_count, total)?;
    }

    if message.version == Version::V1 {
        v1::validate(message)?;
    }

    packet_size(
        message.version,
        message.bytes.len(),
        message.signers().len(),
    )?;

    Ok(())
}

// The payer must be writable and signed; unsigned readonly accounts cannot
// overlap the initial signer partition. These are wire protocol constraints.
fn validate_header(message: &Message) -> Result<(), Error> {
    let header = message.header;
    let required = usize::from(header.required_signatures);
    let static_count = message.static_accounts.len();

    if required == 0
        || usize::from(header.readonly_signers) >= required
        || required + usize::from(header.readonly_unsigned) > static_count
        || (message.version == Version::Legacy && required >= usize::from(VERSION_MASK))
    {
        return Err(Error::InvalidHeader);
    }

    let signers = &message.static_accounts[..required];
    let duplicate = signers
        .iter()
        .enumerate()
        .any(|(index, address)| signers[..index].contains(address));

    if duplicate && message.version != Version::V1 {
        return Err(Error::InvalidHeader);
    }

    Ok(())
}

fn total_accounts(message: &Message) -> Result<usize, Error> {
    let mut total = message.static_accounts.len();

    for lookup in &message.lookups {
        let loaded = lookup.writable.len() + lookup.readonly.len();

        if loaded == 0 {
            return Err(Error::InvalidLookup);
        }

        total += loaded;
    }

    if total > MAX_ACCOUNTS {
        return Err(Error::InvalidIndex);
    }

    Ok(total)
}

fn validate_instruction(
    instruction: &CompiledInstruction,
    static_count: usize,
    total: usize,
) -> Result<(), Error> {
    if instruction.program_index == 0
        || usize::from(instruction.program_index) >= static_count
        || instruction
            .accounts
            .iter()
            .any(|index| usize::from(*index) >= total)
    {
        return Err(Error::InvalidIndex);
    }

    Ok(())
}

// Legacy omits the version byte and lookup section; v0 includes both even when
// there are no lookups. Every variable-length field uses canonical short-u16.
pub(super) fn encode_message(message: &Message) -> Result<Vec<u8>, Error> {
    if message.version == Version::V1 {
        return v1::encode_message(message);
    }

    let estimated = (MESSAGE_OVERHEAD_ESTIMATE
        + message.static_accounts.len() * ADDRESS_SIZE
        + message.instructions.len() * INSTRUCTION_SIZE_ESTIMATE)
        .min(PACKET_SIZE);
    let mut bytes = Vec::with_capacity(estimated);

    if message.version == Version::V0 {
        bytes.push(VERSION_MASK);
    }

    bytes.extend_from_slice(&[
        message.header.required_signatures,
        message.header.readonly_signers,
        message.header.readonly_unsigned,
    ]);
    length(&mut bytes, message.static_accounts.len())?;

    for address in &message.static_accounts {
        bytes.extend_from_slice(address.as_bytes());
    }

    bytes.extend_from_slice(message.lifetime.token().as_bytes());
    encode_instructions(&mut bytes, &message.instructions)?;

    if message.version == Version::V0 {
        encode_lookups(&mut bytes, &message.lookups)?;
    }

    packet_size(message.version, bytes.len(), message.signers().len())?;

    Ok(bytes)
}

fn encode_instructions(
    bytes: &mut Vec<u8>,
    instructions: &[CompiledInstruction],
) -> Result<(), Error> {
    length(bytes, instructions.len())?;

    for instruction in instructions {
        bytes.push(instruction.program_index);
        sequence(bytes, &instruction.accounts)?;
        sequence(bytes, &instruction.data)?;
    }

    Ok(())
}

fn encode_lookups(bytes: &mut Vec<u8>, lookups: &[Lookup]) -> Result<(), Error> {
    length(bytes, lookups.len())?;

    for lookup in lookups {
        bytes.extend_from_slice(lookup.address.as_bytes());
        sequence(bytes, &lookup.writable)?;
        sequence(bytes, &lookup.readonly)?;
    }

    Ok(())
}

pub(super) fn decode_transaction(bytes: &[u8]) -> Result<Transaction, Error> {
    if bytes.first() == Some(&0x81) {
        return v1::decode_transaction(bytes);
    }

    if bytes.len() > PACKET_SIZE {
        return Err(Error::PacketTooLarge);
    }

    let mut reader = Reader { bytes, offset: 0 };
    let signatures = reader.signatures()?;
    let message = decode(reader.take(bytes.len() - reader.offset)?)?;

    if message.signers().len() != signatures.len() {
        return Err(Error::InvalidHeader);
    }

    Ok(Transaction {
        message,
        signatures,
    })
}

pub(super) fn encode_transaction(
    transaction: &Transaction,
    require_all: bool,
) -> Result<Vec<u8>, Error> {
    packet_size(
        transaction.message.version,
        transaction.message.bytes.len(),
        transaction.signatures.len(),
    )?;
    let total = transaction.message.bytes.len() + transaction.signatures.len() * SIGNATURE_SIZE + 3;
    let mut bytes = Vec::with_capacity(total);

    if transaction.message.version == Version::V1 {
        bytes.extend_from_slice(&transaction.message.bytes);
    } else {
        length(&mut bytes, transaction.signatures.len())?;
    }

    encode_signatures(&mut bytes, &transaction.signatures, require_all)?;

    if transaction.message.version != Version::V1 {
        bytes.extend_from_slice(&transaction.message.bytes);
    }

    Ok(bytes)
}

fn encode_signatures(
    bytes: &mut Vec<u8>,
    signatures: &[Option<Signature>],
    require_all: bool,
) -> Result<(), Error> {
    for signature in signatures {
        if require_all && signature.is_none() {
            return Err(Error::MissingSignature);
        }

        bytes.extend_from_slice(&signature.map_or([0; SIGNATURE_SIZE], Signature::to_bytes));
    }

    Ok(())
}

pub(super) fn packet_limit(version: Version) -> usize {
    if version == Version::V1 {
        V1_PACKET_SIZE
    } else {
        PACKET_SIZE
    }
}

pub(super) fn packet_size(
    version: Version,
    message: usize,
    signatures: usize,
) -> Result<(), Error> {
    let count = u16::try_from(signatures).map_err(|_| Error::InvalidLength)?;
    let prefix = if version == Version::V1 {
        0
    } else {
        ShortU16.encoded_len(&count).map_err(length_error)?
    };

    if message + signatures * SIGNATURE_SIZE + prefix > packet_limit(version) {
        return Err(Error::PacketTooLarge);
    }

    Ok(())
}

fn sequence(bytes: &mut Vec<u8>, value: &[u8]) -> Result<(), Error> {
    length(bytes, value.len())?;
    bytes.extend(value);

    if bytes.len() > PACKET_SIZE {
        return Err(Error::PacketTooLarge);
    }

    Ok(())
}

// A stack buffer avoids allocating a separate vector for each compact count.
fn length(bytes: &mut Vec<u8>, value: usize) -> Result<(), Error> {
    let value = u16::try_from(value).map_err(|_| Error::InvalidLength)?;
    let mut buffer = [0; 3];
    let mut writer = Writer::new(&mut buffer);
    ShortU16.write(&value, &mut writer).map_err(length_error)?;
    let count = writer.position();
    bytes.extend_from_slice(&buffer[..count]);

    Ok(())
}

// Preserve the transaction error contract while delegating canonicality checks.
fn length_error(error: codecs::Error) -> Error {
    match error {
        codecs::Error::Truncated => Error::Truncated,
        _ => Error::InvalidLength,
    }
}

pub(super) struct Reader<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) offset: usize,
}

impl<'a> Reader<'a> {
    fn header(&mut self) -> Result<(Version, Header), Error> {
        let first = self.byte()?;

        let version = match first {
            0..=SHORT_MASK => Version::Legacy,
            VERSION_MASK => Version::V0,
            _ => return Err(Error::UnsupportedVersion),
        };

        let required_signatures = if version == Version::Legacy {
            first
        } else {
            self.byte()?
        };

        Ok((
            version,
            Header {
                required_signatures,
                readonly_signers: self.byte()?,
                readonly_unsigned: self.byte()?,
            },
        ))
    }

    fn static_accounts(&mut self) -> Result<Vec<Address>, Error> {
        let count = self.length()?;

        if count > MAX_ACCOUNTS {
            return Err(Error::InvalidIndex);
        }

        let mut accounts = Vec::with_capacity(count);

        for _ in 0..count {
            accounts.push(Address::from_bytes(self.array()?));
        }

        Ok(accounts)
    }

    fn signatures(&mut self) -> Result<Vec<Option<Signature>>, Error> {
        let count = self.length()?;

        if count > PACKET_SIZE / SIGNATURE_SIZE {
            return Err(Error::InvalidLength);
        }

        let mut signatures = Vec::with_capacity(count);

        for _ in 0..count {
            let bytes = self.array()?;
            signatures.push((bytes != [0; SIGNATURE_SIZE]).then(|| Signature::from_bytes(bytes)));
        }

        Ok(signatures)
    }

    pub(super) fn take(&mut self, count: usize) -> Result<&'a [u8], Error> {
        let end = self.offset.checked_add(count).ok_or(Error::InvalidLength)?;
        let value = self.bytes.get(self.offset..end).ok_or(Error::Truncated)?;
        self.offset = end;

        Ok(value)
    }

    pub(super) fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        self.take(N)?.try_into().map_err(|_| Error::Truncated)
    }

    pub(super) fn byte(&mut self) -> Result<u8, Error> {
        Ok(self.array::<1>()?[0])
    }

    // Counts allocate nothing; the shared codec rejects aliases and overflow.
    fn length(&mut self) -> Result<usize, Error> {
        let (value, offset) = ShortU16
            .decode_prefix(self.bytes, self.offset, Limits::new(PACKET_SIZE, 0))
            .map_err(length_error)?;
        self.offset = offset;

        Ok(usize::from(value))
    }

    fn sequence(&mut self) -> Result<Vec<u8>, Error> {
        let count = self.length()?;
        Ok(self.take(count)?.to_vec())
    }

    fn instructions(&mut self) -> Result<Vec<CompiledInstruction>, Error> {
        let count = self.length()?;
        let mut instructions = Vec::new();

        for _ in 0..count {
            instructions.push(CompiledInstruction {
                program_index: self.byte()?,
                accounts: self.sequence()?,
                data: self.sequence()?,
            });
        }

        Ok(instructions)
    }

    fn lookups(&mut self) -> Result<Vec<Lookup>, Error> {
        let count = self.length()?;
        let mut lookups = Vec::new();

        for _ in 0..count {
            lookups.push(Lookup {
                address: Address::from_bytes(self.array()?),
                writable: self.sequence()?,
                readonly: self.sequence()?,
            });
        }

        Ok(lookups)
    }
}
