# Kernel store, hosted in Verdant

These files are the inputs that the offline Holo v6 re-proof needs (VE-80). They are kept here so that the re-proof reads them from Verdant's own hosted history, not from GitHub. Every consumer still admits each file only when its bytes carry the pinned label.

| File | Where it comes from | Label checked by prism-code |
|---|---|---|
| `lean-kernel.mjs` | Verdant-hosted `UOR-Foundation/prismpm` (capsule `f97457b0afe8cb56d2de64186e214d8f904a36eb56bad81ab9e17717d3c5800e`), commit `67ba3a17656fae808cfa9e6b7419591e35c977c6`, `sdk/npm/lean-prover/kernel-path/kernel/lean-kernel.mjs` | `MODEL_KERNEL_FILES` |
| `lean-kernel.wasm.gz` | same commit, `sdk/npm/lean-prover/kernel-path/kernel/lean-kernel.wasm.gz` | `MODEL_KERNEL_FILES` |
| `base.ndjson.gz` | same commit, `sdk/npm/lean-prover/kernel-path/library/base.ndjson.gz` | `MODEL_KERNEL_FILES` |
| `lexlean-9ba600d.wasm.gz` | the `wasm-snapshot-9ba600d` pre-release of `UOR-Foundation/lexlean`, sha256 `5c5c600d2f1c919a2301d75cc6053b5cfa68ea9c1d69d213d752bdb007c95d32`. It is a reproducible build of commit `9ba600d071b2bfa6ca990fd38d92a4c47fa9d39c`, which is in the Verdant-hosted lexlean capsule `c684c1e36314d5fc2a67674db46707c130e50fd65d0eeba2f8cb8dffdc061155` | `LEXLEAN_WASM` |

To read the prismpm files again from Verdant:

```
verdant vcs git-extract --pin UOR-Foundation-prismpm.pin.json --shards <dir> \
  --commit 67ba3a17656fae808cfa9e6b7419591e35c977c6 \
  --path sdk/npm/lean-prover/kernel-path --out <out>
```

`scripts/build-holo-v6.mjs` uses this directory when `PRISM_MODEL_KERNEL_DIR` and `PRISM_LEXLEAN_WASM` are not set, and then fetches nothing.
