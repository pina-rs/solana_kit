//! Server-side constraints on preconfirmation streams.

use base64::{Engine, engine::general_purpose::STANDARD};
use solana_kit_core::codecs::{BaseX, Encoder};

/// A preconfirmation feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Transactions ingested by Helius.
    Helius,
    /// Transactions from BAM validators.
    Bam,
}

/// Encoding of the bytes in an instruction comparison.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemcmpEncoding {
    /// Solana base58, the provider default.
    #[default]
    Base58,
    /// Standard base64.
    Base64,
    /// Hexadecimal byte pairs.
    Hex,
}

request!(
    #[serde(deny_unknown_fields)]
    "Match 1–128 decoded bytes at the given offset in instruction data.",
    Memcmp { offset: u64 => "offset", bytes: String => "bytes" }
    optional { encoding: MemcmpEncoding => "encoding" }
);

request!(
    #[serde(deny_unknown_fields)]
    "A top-level instruction must match the program and all supplied data constraints.",
    InstructionFilter { program_id: String => "programId" }
    optional { memcmp: Vec<Memcmp> => "memcmp", data_size: u64 => "dataSize" }
);

request!(
    #[derive(Default)]
    #[serde(deny_unknown_fields)]
    "Server filters combine with AND. Use include_source or the deprecated include_bam exclusively.",
    Filter {} optional {
        include_source: Vec<Source> => "includeSource",
        include_bam: bool => "includeBam",
        failed: bool => "failed",
        region_include: Vec<String> => "regionInclude",
        account_include: Vec<String> => "accountInclude",
        account_exclude: Vec<String> => "accountExclude",
        account_required: Vec<String> => "accountRequired",
        signer_include: Vec<String> => "signerInclude",
        signer_exclude: Vec<String> => "signerExclude",
        signatures: Vec<String> => "signatures",
        instructions: Vec<InstructionFilter> => "instructions",
    }
);

impl Filter {
    /// Checks documented source exclusions and size limits before subscription.
    /// Region names remain open to additions by the server.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.include_source.is_some() && self.include_bam.is_some() {
            return Err("includeSource and includeBam are mutually exclusive");
        }

        for accounts in [
            &self.account_include,
            &self.account_exclude,
            &self.account_required,
            &self.signer_include,
            &self.signer_exclude,
        ] {
            limited(accounts, 10_000, "too many accounts or signers")?;
        }

        limited(&self.signatures, 1_000, "too many signatures")?;

        for instruction in limited(&self.instructions, 16, "too many instructions")? {
            instruction.validate()?;
        }

        Ok(())
    }
}

fn limited<'a, T>(
    values: &'a Option<Vec<T>>,
    maximum: usize,
    message: &'static str,
) -> Result<&'a [T], &'static str> {
    let values = values.as_deref().unwrap_or_default();

    if values.len() > maximum {
        return Err(message);
    }

    Ok(values)
}

impl InstructionFilter {
    fn validate(&self) -> Result<(), &'static str> {
        if self.data_size.is_some_and(|size| size > 4096) {
            return Err("instruction dataSize exceeds 4096");
        }

        for comparison in limited(&self.memcmp, 4, "too many instruction comparisons")? {
            if !comparison.valid_bytes() {
                return Err("memcmp needs 1 to 128 decoded bytes");
            }
        }

        Ok(())
    }
}

impl Memcmp {
    fn valid_bytes(&self) -> bool {
        const MAX_BYTES: usize = 128;
        let text = self.bytes.as_str();

        if text.is_empty() || text.len() > MAX_BYTES * 2 {
            return false;
        }

        match self.encoding.unwrap_or_default() {
            MemcmpEncoding::Base58 => BaseX::base58()
                .encoded_len(text)
                .is_ok_and(|len| len <= MAX_BYTES),
            MemcmpEncoding::Base64 => STANDARD.decode_slice(text, &mut [0; MAX_BYTES]).is_ok(),
            MemcmpEncoding::Hex => {
                text.len().is_multiple_of(2) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
            }
        }
    }
}
