---
solana_kit_helius: patch
---

# Reserve signature slots for smart transaction signers

`create_smart_transaction` now requires a signature for each supplied signer
referenced by a user instruction. Simulation and the final unsigned transaction
use the same signer accounts. Duplicate addresses share a slot, and unused
signers add no accounts.
