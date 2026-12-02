---
solana_kit_client: minor
solana_kit_core: minor
solana_kit_associated_token_account: minor
---

# Read Agave 4.5 reward, v1 account, and ATA fields

`getBlock` rewards accept `BlockRevenueSharing`, `DeactivatedStake`, and `VATDebit`, and can list more than one entry for the same stake account. The original four reward names still accept their lowercase spellings. `getInflationReward` keeps `amount` as the combined total and adds `blockRewardAmount`.

Version-one transactions may lock 96 accounts. The 4096-byte packet limit is unchanged. Legacy and version-zero validator locks stay at 64.

`CreateWithArgs` builds and parses the seven-byte associated-token payload, including optional bump and account-length hints and an optional rent sysvar. The existing create, idempotent create, and nested recovery instructions are unchanged.
