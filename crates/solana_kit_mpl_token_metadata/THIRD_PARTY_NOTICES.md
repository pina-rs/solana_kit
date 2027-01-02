# Source provenance

The base client model, PDA recipes and literal fixtures derive from the
MIT-licensed Dart package `solana_kit_mpl_token_metadata` at revision
`0138bb956d2d81ccc0c56edc602401c0df2f2b46` of
`https://github.com/openbudgetfun/solana_kit`. Its complete notice is `DART-LICENSE`.
Original Rust additions use the Unlicense in `LICENSE`.

The upstream Metaplex repository at revision
`99fe7d181c73bb659d24002945cf4f01a6a5b216` (mainnet immutability branch sync)
remains a private independent schema oracle, contributing post-Dart error `203`
(`MasterEditionIsNotMutable`). Its repository license is the Metaplex NFT Open
Source License, with hash
`18f025513b3ad665d57ab359e11ab593f240ecd46b59eb5092ef03418f1bf0f7`. No primary IDL
or implementation bytes are distributed by this crate. A package manifest license
string does not resolve that separate distribution boundary.

Fixed account key framing, strict privilege parsing, explicit allocation tails,
ordered payload pairs, explicit program variants and checked public helper limits
are original Rust API choices. They do not establish full Dart API or validator
parity. The exact canonical declaration table preserves its original pending status.
