---
solana_kit_browser: patch
solana_kit_native: patch
---

# Allow compatible transport dependency updates

Keep the existing minimum versions for the native HTTP dependencies and the
browser WebAssembly bindings. Compatible constraints let downstream workspaces
such as LeptosKit use one version of each dependency across their crates.
