//! Exact positional account contracts from the pinned handwritten client.

use alloc::vec::Vec;
use solana_kit_core::{AccountMeta, AccountRole, Address, codecs::Error};

const CREATE_WITH_ARGS_LEN: usize = 7;
const CREATE_ROLES: [AccountRole; 6] = [
    AccountRole::WritableSigner,
    AccountRole::Writable,
    AccountRole::Readonly,
    AccountRole::Readonly,
    AccountRole::Readonly,
    AccountRole::Readonly,
];
const RECOVER_ROLES: [AccountRole; 7] = [
    AccountRole::Writable,
    AccountRole::Readonly,
    AccountRole::Writable,
    AccountRole::Readonly,
    AccountRole::Readonly,
    AccountRole::WritableSigner,
    AccountRole::Readonly,
];

fn metadata<const N: usize>(addresses: [Address; N], roles: [AccountRole; N]) -> [AccountMeta; N] {
    core::array::from_fn(|index| AccountMeta {
        address: addresses[index],
        role: roles[index],
    })
}

fn addresses<const N: usize>(
    accounts: &[AccountMeta],
    roles: [AccountRole; N],
) -> Result<[Address; N], Error> {
    if accounts.len() != N
        || accounts
            .iter()
            .zip(roles)
            .any(|(account, role)| account.role != role)
    {
        return Err(Error::InvalidValue);
    }

    Ok(core::array::from_fn(|index| accounts[index].address))
}

/// Ordered inputs shared by create and idempotent create.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CreateAccounts {
    /// Writable funding signer.
    pub payer: Address,
    /// Writable associated account to create.
    pub associated_token: Address,
    /// Readonly wallet owner.
    pub owner: Address,
    /// Readonly token mint.
    pub mint: Address,
    /// Readonly System program supplied by the caller.
    pub system_program: Address,
    /// Readonly token program. Both Token and Token-2022 are supported.
    pub token_program: Address,
}

impl CreateAccounts {
    /// Produces the exact six ordered account positions without deduplication.
    #[must_use]
    pub fn metadata(self) -> [AccountMeta; 6] {
        metadata(
            [
                self.payer,
                self.associated_token,
                self.owner,
                self.mint,
                self.system_program,
                self.token_program,
            ],
            CREATE_ROLES,
        )
    }

    pub(crate) fn parse(accounts: &[AccountMeta]) -> Result<Self, Error> {
        let [
            payer,
            associated_token,
            owner,
            mint,
            system_program,
            token_program,
        ] = addresses(accounts, CREATE_ROLES)?;
        Ok(Self {
            payer,
            associated_token,
            owner,
            mint,
            system_program,
            token_program,
        })
    }
}

/// Ordered inputs for nested account recovery.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoverNestedAccounts {
    /// Writable nested account to close.
    pub nested_associated_token: Address,
    /// Readonly mint held by the nested account.
    pub nested_mint: Address,
    /// Writable destination owned by the wallet.
    pub destination_associated_token: Address,
    /// Readonly associated account that incorrectly owns the nested account.
    pub owner_associated_token: Address,
    /// Readonly mint of the owner associated account.
    pub owner_mint: Address,
    /// Writable wallet signer receiving the recovered lamports.
    pub wallet: Address,
    /// Readonly token program.
    pub token_program: Address,
}

impl RecoverNestedAccounts {
    /// Produces the exact seven ordered account positions without deduplication.
    #[must_use]
    pub fn metadata(self) -> [AccountMeta; 7] {
        metadata(
            [
                self.nested_associated_token,
                self.nested_mint,
                self.destination_associated_token,
                self.owner_associated_token,
                self.owner_mint,
                self.wallet,
                self.token_program,
            ],
            RECOVER_ROLES,
        )
    }

    pub(crate) fn parse(accounts: &[AccountMeta]) -> Result<Self, Error> {
        let [
            nested_associated_token,
            nested_mint,
            destination_associated_token,
            owner_associated_token,
            owner_mint,
            wallet,
            token_program,
        ] = addresses(accounts, RECOVER_ROLES)?;
        Ok(Self {
            nested_associated_token,
            nested_mint,
            destination_associated_token,
            owner_associated_token,
            owner_mint,
            wallet,
            token_program,
        })
    }
}

/// Whether [`CreateWithArgs`] fails when the associated account already exists.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CreateMode {
    /// Fail when the associated account already exists.
    Always = 0,
    /// Succeed when the matching associated account already exists.
    Idempotent = 1,
}

/// SIMD-0567 create with optional bump and account-length hints.
///
/// The program address and the six create accounts stay the same. A trailing
/// readonly rent sysvar is optional. Both hints use zero on the wire for
/// "absent", so a real bump of zero cannot be hinted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CreateWithArgs {
    /// The six accounts shared with create.
    pub accounts: CreateAccounts,
    /// Optional trailing readonly rent sysvar.
    pub rent_sysvar: Option<Address>,
    /// Whether an existing account is an error.
    pub mode: CreateMode,
    /// PDA bump hint. `None` omits it. `Some(0)` is rejected.
    pub bump: Option<u8>,
    /// Account-length hint in bytes. `None` omits it. `Some(0)` is rejected.
    pub account_len: Option<u32>,
}

impl CreateWithArgs {
    pub(crate) fn data(self) -> Result<[u8; CREATE_WITH_ARGS_LEN], Error> {
        let mut data = [0; CREATE_WITH_ARGS_LEN];
        data[0] = 3;
        data[1] = mode_byte(self.mode);
        data[2] = hinted_byte(self.bump)?;
        let length = hinted_u32(self.account_len)?;
        data[3..].copy_from_slice(&length.to_le_bytes());
        Ok(data)
    }

    /// Produces the create accounts, plus the rent sysvar when one was supplied.
    #[must_use]
    pub fn metadata(self) -> Vec<AccountMeta> {
        let mut accounts = self.accounts.metadata().to_vec();

        if let Some(rent) = self.rent_sysvar {
            accounts.push(AccountMeta {
                address: rent,
                role: AccountRole::Readonly,
            });
        }

        accounts
    }

    pub(crate) fn parse(data: &[u8], accounts: &[AccountMeta]) -> Result<Self, Error> {
        if data.len() < CREATE_WITH_ARGS_LEN {
            return Err(Error::Truncated);
        }

        if data.len() > CREATE_WITH_ARGS_LEN {
            return Err(Error::TrailingBytes);
        }

        let mode = create_mode(data[1])?;
        let mut length = [0; 4];
        length.copy_from_slice(&data[3..CREATE_WITH_ARGS_LEN]);
        let (base, rent_sysvar) = split_rent(accounts)?;

        Ok(Self {
            accounts: CreateAccounts::parse(base)?,
            rent_sysvar,
            mode,
            bump: absent(data[2]),
            account_len: absent(u32::from_le_bytes(length)),
        })
    }
}

fn mode_byte(mode: CreateMode) -> u8 {
    match mode {
        CreateMode::Always => 0,
        CreateMode::Idempotent => 1,
    }
}

fn create_mode(byte: u8) -> Result<CreateMode, Error> {
    match byte {
        0 => Ok(CreateMode::Always),
        1 => Ok(CreateMode::Idempotent),
        _ => Err(Error::InvalidValue),
    }
}

fn hinted_byte(value: Option<u8>) -> Result<u8, Error> {
    match value {
        None => Ok(0),
        Some(0) => Err(Error::InvalidValue),
        Some(byte) => Ok(byte),
    }
}

fn hinted_u32(value: Option<u32>) -> Result<u32, Error> {
    match value {
        None => Ok(0),
        Some(0) => Err(Error::InvalidValue),
        Some(length) => Ok(length),
    }
}

fn absent<T>(value: T) -> Option<T>
where
    T: Default + PartialEq,
{
    (value != T::default()).then_some(value)
}

fn split_rent(accounts: &[AccountMeta]) -> Result<(&[AccountMeta], Option<Address>), Error> {
    let create_accounts = CREATE_ROLES.len();

    if accounts.len() == create_accounts {
        return Ok((accounts, None));
    }

    let Some(last) = accounts.len().checked_sub(1) else {
        return Err(Error::InvalidValue);
    };

    if last == create_accounts && accounts[last].role == AccountRole::Readonly {
        return Ok((&accounts[..last], Some(accounts[last].address)));
    }

    Err(Error::InvalidValue)
}
