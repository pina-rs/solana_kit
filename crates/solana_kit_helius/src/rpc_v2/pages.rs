//! V2 pages preserve the provider cursor and optional RPC evaluation context.

use serde::{Deserialize, Deserializer, de::Error as _};
use serde_json::value::RawValue;
use solana_kit_client::methods::Contextual;
use std::collections::BTreeMap;

/// A provider page returned directly or together with RPC evaluation context.
#[derive(Debug, PartialEq)]
pub enum AccountPage {
    /// The method returned its page without a context wrapper.
    Plain(AccountPageData),
    /// The method included the evaluation context requested by the caller.
    WithContext(Contextual<AccountPageData>),
}

impl<'de> Deserialize<'de> for AccountPage {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let raw = Box::<RawValue>::deserialize(decoder)?;
        Self::decode(raw.get(), true).map_err(D::Error::custom)
    }
}

impl AccountPage {
    // Only token queries support a direct value array. Never fall back from a
    // malformed context or accept two competing account lists or cursors.
    pub(super) fn decode(raw: &str, allow_direct: bool) -> serde_json::Result<Self> {
        let fields: BTreeMap<String, &RawValue> = serde_json::from_str(raw)?;
        match (
            fields.get("context"),
            fields.contains_key("value"),
            fields.contains_key("accounts"),
        ) {
            (Some(context), true, false)
                if context.get().starts_with('{') && !fields.contains_key("paginationKey") =>
            {
                serde_json::from_str(raw).map(Self::WithContext)
            }
            (None, false, true) => serde_json::from_str(raw).map(Self::Plain),
            (None, true, false) if allow_direct => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Direct {
                    value: Vec<TokenAccountV2>,
                    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
                    pagination_key: Option<String>,
                    #[serde(default)]
                    total_results: crate::Field<u64>,
                }
                let page: Direct = serde_json::from_str(raw)?;
                Ok(Self::Plain(AccountPageData {
                    accounts: page.value,
                    pagination_key: page.pagination_key,
                    total_results: page.total_results,
                }))
            }
            _ => Err(serde_json::Error::custom("invalid account page envelope")),
        }
    }

    /// Borrows the page while leaving evaluation context available to callers.
    pub const fn page(&self) -> &AccountPageData {
        match self {
            Self::Plain(page) => page,
            Self::WithContext(contextual) => &contextual.value,
        }
    }

    /// Consumes the response when a collector needs only the records and cursor.
    pub fn into_page(self) -> AccountPageData {
        match self {
            Self::Plain(page) => page,
            Self::WithContext(contextual) => contextual.value,
        }
    }
}

model!(
    "A V2 account page. The cursor must be present, with null marking the last page.",
    AccountPageData {
        accounts: Vec<ProgramAccountV2> => "accounts",
        #[serde(deserialize_with = "serde::Deserialize::deserialize")]
        pagination_key: Option<String> => "paginationKey",
    } optional { total_results: u64 => "totalResults" }
);

model!(
    "An account record with typed metadata and its program-defined wire data.",
    ProgramAccountV2 {
        pubkey: String => "pubkey",
        account: AccountInfoV2 => "account",
    } optional {}
);

model!(
    "V2 account metadata; encoded or parsed data remains in its provider wire form.",
    AccountInfoV2 {
        lamports: u64 => "lamports",
        owner: String => "owner",
        data: serde_json::Value => "data",
        executable: bool => "executable",
        rent_epoch: u64 => "rentEpoch",
    } optional { space: u64 => "space" }
);

/// Token-account records have the same metadata contract as program-account records.
pub type TokenAccountV2 = ProgramAccountV2;
/// A program-account page, with or without evaluation context.
pub type GetProgramAccountsV2Response = AccountPage;
/// A token-account page, with or without evaluation context.
pub type GetTokenAccountsByOwnerV2Response = AccountPage;
