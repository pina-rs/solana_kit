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
const RECOVER_MULTISIG_ROLES: [AccountRole; 7] = [
    AccountRole::Writable,
    AccountRole::Readonly,
    AccountRole::Writable,
    AccountRole::Readonly,
    AccountRole::Readonly,
    AccountRole::Writable,
    AccountRole::Readonly,
];
const RECOVER_WALLET_INDEX: usize = 5;
pub(crate) const RECOVER_WITH_PROGRAM_ACCOUNTS: usize = RECOVER_ROLES.len() + 1;

/// Maximum signer accounts in a Token or Token-2022 multisig.
pub const MAX_MULTISIG_SIGNERS: usize = 11;

const EMPTY_SIGNER_SLOT: Address = Address::from_bytes([0; 32]);
const EMPTY_SIGNER_SLOTS: [Address; MAX_MULTISIG_SIGNERS] =
    [EMPTY_SIGNER_SLOT; MAX_MULTISIG_SIGNERS];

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

    /// Adds the optional readonly eighth nested token program account.
    ///
    /// Use this when the nested mint belongs to a different token program than
    /// the owner mint, for example Token for the owner and Token-2022 for the
    /// nested account. The returned form always carries eight accounts, even
    /// when `nested_token_program` equals `token_program`.
    #[must_use]
    pub const fn with_nested_token_program(
        self,
        nested_token_program: Address,
    ) -> RecoverNestedWithProgramAccounts {
        RecoverNestedWithProgramAccounts {
            accounts: self,
            nested_token_program,
        }
    }

    /// Builds multisig recovery with ordered readonly signer accounts.
    ///
    /// The wallet is emitted as a writable non-signer. The readonly nested token
    /// program is required at index seven and defaults to `token_program`; use
    /// [`RecoverNestedMultisigAccounts::with_nested_token_program`] to override it.
    ///
    /// # Errors
    /// Rejects an empty signer list or more than [`MAX_MULTISIG_SIGNERS`] signers.
    pub fn with_multisig_signers(
        self,
        signers: &[Address],
    ) -> Result<RecoverNestedMultisigAccounts, Error> {
        RecoverNestedMultisigAccounts::new(self, signers)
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

/// Ordered inputs for nested account recovery with an explicit nested token program.
///
/// The first seven accounts and the one-byte tag remain those of
/// [`RecoverNestedAccounts`]. The optional eighth account is readonly and
/// carries the token program that owns the nested mint and nested account.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoverNestedWithProgramAccounts {
    /// The seven canonical recovery accounts.
    pub accounts: RecoverNestedAccounts,
    /// Readonly token program for the nested mint and nested account.
    pub nested_token_program: Address,
}

impl RecoverNestedWithProgramAccounts {
    /// Produces the exact eight ordered account positions without deduplication.
    #[must_use]
    pub fn metadata(self) -> [AccountMeta; RECOVER_WITH_PROGRAM_ACCOUNTS] {
        let mut accounts = [AccountMeta {
            address: self.nested_token_program,
            role: AccountRole::Readonly,
        }; RECOVER_WITH_PROGRAM_ACCOUNTS];
        accounts[..RECOVER_ROLES.len()].copy_from_slice(&self.accounts.metadata());
        accounts
    }

    pub(crate) fn parse(accounts: &[AccountMeta]) -> Result<Self, Error> {
        let Some((nested_token_program, base)) = accounts.split_last() else {
            return Err(Error::InvalidValue);
        };

        if nested_token_program.role != AccountRole::Readonly {
            return Err(Error::InvalidValue);
        }

        Ok(Self {
            accounts: RecoverNestedAccounts::parse(base)?,
            nested_token_program: nested_token_program.address,
        })
    }
}

/// Ordered inputs for nested account recovery authorized by a multisig wallet.
///
/// The first seven accounts follow [`RecoverNestedAccounts`], except `wallet`
/// is emitted as a writable non-signer. The required eighth account is the
/// readonly nested token program, defaulting to the owner `token_program`.
/// Ordered readonly signers follow at index eight.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoverNestedMultisigAccounts {
    /// The seven canonical recovery accounts; `wallet` is a writable non-signer.
    pub accounts: RecoverNestedAccounts,
    /// Readonly nested token program at index seven.
    pub nested_token_program: Address,
    signers: [Address; MAX_MULTISIG_SIGNERS],
    signer_count: usize,
}

impl RecoverNestedMultisigAccounts {
    /// Builds multisig recovery from canonical accounts and ordered signer addresses.
    ///
    /// The nested token program defaults to `accounts.token_program`.
    ///
    /// # Errors
    /// Rejects an empty signer list or more than [`MAX_MULTISIG_SIGNERS`] signers.
    pub fn new(accounts: RecoverNestedAccounts, signers: &[Address]) -> Result<Self, Error> {
        if signers.is_empty() || signers.len() > MAX_MULTISIG_SIGNERS {
            return Err(Error::InvalidValue);
        }

        let mut stored = EMPTY_SIGNER_SLOTS;
        stored[..signers.len()].copy_from_slice(signers);
        Ok(Self {
            accounts,
            nested_token_program: accounts.token_program,
            signers: stored,
            signer_count: signers.len(),
        })
    }

    /// Replaces the readonly nested token program at index seven.
    #[must_use]
    pub const fn with_nested_token_program(mut self, nested_token_program: Address) -> Self {
        self.nested_token_program = nested_token_program;
        self
    }

    /// Ordered readonly signer addresses appended after the nested token program.
    #[must_use]
    pub fn signers(&self) -> &[Address] {
        &self.signers[..self.signer_count]
    }

    /// Produces ordered multisig accounts without deduplication.
    #[must_use]
    pub fn metadata(self) -> Vec<AccountMeta> {
        let mut accounts = Vec::with_capacity(RECOVER_ROLES.len() + 1 + self.signer_count);
        accounts.extend(self.accounts.metadata());
        accounts[RECOVER_WALLET_INDEX].role = AccountRole::Writable;
        accounts.push(AccountMeta {
            address: self.nested_token_program,
            role: AccountRole::Readonly,
        });
        accounts.extend(self.signers().iter().map(|address| AccountMeta {
            address: *address,
            role: AccountRole::ReadonlySigner,
        }));
        accounts
    }

    /// Parses the fixed multisig wire layout.
    ///
    /// Account five is a writable non-signer wallet, account seven is the
    /// readonly nested token program, and one to eleven readonly signer accounts
    /// follow at index eight. Every other length or role is rejected.
    pub(crate) fn parse(accounts: &[AccountMeta]) -> Result<Self, Error> {
        let prefix_len = RECOVER_ROLES.len() + 1;
        let Some(signer_count) = accounts.len().checked_sub(prefix_len) else {
            return Err(Error::InvalidValue);
        };

        if signer_count == 0 || signer_count > MAX_MULTISIG_SIGNERS {
            return Err(Error::InvalidValue);
        }

        let (base, rest) = accounts.split_at(RECOVER_ROLES.len());
        let [
            nested_associated_token,
            nested_mint,
            destination_associated_token,
            owner_associated_token,
            owner_mint,
            wallet,
            token_program,
        ] = addresses(base, RECOVER_MULTISIG_ROLES)?;
        let Some((nested_token_program, signer_accounts)) = rest.split_first() else {
            return Err(Error::InvalidValue);
        };

        if nested_token_program.role != AccountRole::Readonly
            || signer_accounts
                .iter()
                .any(|account| account.role != AccountRole::ReadonlySigner)
        {
            return Err(Error::InvalidValue);
        }

        let mut signers = EMPTY_SIGNER_SLOTS;

        for (stored, account) in signers.iter_mut().zip(signer_accounts) {
            *stored = account.address;
        }

        Ok(Self {
            accounts: RecoverNestedAccounts {
                nested_associated_token,
                nested_mint,
                destination_associated_token,
                owner_associated_token,
                owner_mint,
                wallet,
                token_program,
            },
            nested_token_program: nested_token_program.address,
            signers,
            signer_count,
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
