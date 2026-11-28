# Crates hosted in Verdant

Cargo reads these crates from here instead of GitHub (`.cargo/config.toml` source replacement), so a build needs no GitHub account or access. `Cargo.lock` still names the same commits.

| Crates | Verdant-hosted repository | Capsule | Commit |
|---|---|---|---|
| uor-matmul, uor-matmul-codec, uor-matmul-core, uor-matmul-gemm, uor-matmul-kernels | UOR-Foundation/uor-matmul | `fed21010ac9f3f0e116f55eefc0df9cf0b04d7c9eb2f59abfa0b5ddc09706495` | `c00aa3bb34bdc7e8b0348879b5c32b4e842b1c4a` |
| uorc, uorc_compress, uorc_decompress, uorc_search | UOR-Foundation/compression | `fd7fec1fef86bd6fec928321eed8b3baee5d6460925c3e9eb02f2fccc6fb89f6` | `88bfaf1d7ff1709b65c923966a009c9078720665` |

Every source file here is byte-identical to the same path read from the capsule with `verdant vcs git-extract --commit <commit>`. Each `Cargo.toml` is `cargo vendor`'s normalized form, with the original kept as `Cargo.toml.orig`.

To refresh after a pin change: update `Cargo.lock`, run `cargo vendor --locked <tmp>`, and copy these crates from it after checking them against the Verdant extract.

The uor-matmul manifests name `readme = "../../README.md"`, their repository's root README. `vendor/README.md` is that file, read from the same capsule and commit (`--path README.md`), so `cargo package` finds it when the release republishes these crates. These crates stay out of the engine workspace (`workspace.exclude`), so `cargo package` reads each on its own.
