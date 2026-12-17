# Source provenance

Attestation field ordering, publication signer-set checks, canonical outer
program policy, collection checks and prepared-transaction contracts derive
from the MIT-licensed Dart `solana_kit_dapp_publisher_cli` package at immutable
commit `0138bb956d2d81ccc0c56edc602401c0df2f2b46` in
<https://github.com/openbudgetfun/solana_kit>.

The complete publication templates, release name and URI binding, message
restrictions and priority fee limits follow the MIT-licensed
`publication_signer.dart` and `publication_workflow.dart` at
[revision 44594801](https://github.com/openbudgetfun/solana_kit/commit/4459480176305b1d1f7cd4366f6e4f4d7f146add).

The optional portal protocol also derives its fixed procedure/input names,
envelope selection, explicit ingestion retry schedule and raw backend field
catalog from the original revision's `portal_client.dart`, `portal_workflow_client.dart`,
`workflow_client.dart`, `portal_types.dart` and `portal_translators.dart`.
The portal protocol itself performs no backend normalization, media hydration,
session caching or CLI orchestration.

The optional ingestion/hydration coordinator derives its create/resume/poll and
explicit cleanup behavior from `publication_workflow.dart` and `workflow_state.dart`;
metadata schema, media ordering, MIME fallbacks and header-dimension algorithms
derive from `release_metadata.dart`, `files.dart` and `publication_models.dart`.
Persistent caller-owned checkpoints and pending-effect arbitration are original
Rust boundary refinements. Complete transaction workflow execution, full model
normalization and native CLI remain outside this slice. Kit provides SHA-256 and
text codecs; no Dart handwritten cryptography implementation is copied.

The original MIT notice is retained in `MIT-DART.txt`. New original Rust code
uses the Unlicense. No upstream HTTP adapter, secret, CLI, handwritten cryptography
or platform implementation is bundled. Test fixtures independently express the
documented JSON/Borsh/Solana wire formats; no Dart test bodies are copied.

Prepared-message parsing, Ed25519, Base64 and Token Metadata/PDA operations reuse
existing Kit crates and their retained third-party notices. Their upstream
dependencies do not grant any portal or publishing authorization.
