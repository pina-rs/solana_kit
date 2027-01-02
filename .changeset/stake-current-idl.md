---
solana_kit_stake: major
solana_kit_helius: patch
---

# Emit current Stake IDL account lists

Stake instruction builders now follow the current Stake JS IDL. Clock,
StakeHistory, Rent, and `STAKE_CONFIG` accounts are no longer fields on the
public `…Accounts` structs, so callers stop supplying those sysvars when they
build initialize, authorize, delegate, withdraw, deactivate, or merge
instructions. Parsers still decode instruction data from older invocations
that listed those extra accounts.

Helius staking helpers emit the same current lists.

## Migration

Remove `rent_sysvar`, `clock_sysvar`, `stake_history`, and `unused` from Stake
account constructors. `InitializeAccounts` now takes only `stake`.
`DelegateStakeAccounts` now takes `stake`, `vote`, and `stake_authority`.
