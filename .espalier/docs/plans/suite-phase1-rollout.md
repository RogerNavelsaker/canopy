# Canopy Phase 1 rollout and evidence

## Gates and order

1. Candidate Rhizome may be used for development. Before final verification of every canopy source slice and packaging, wait for coordinator `main-55b710` to record the actual merged 40-hex SHA and align canopy source `Cargo.toml` and `Cargo.lock` to it.
2. Complete lock migration seed `suite-phase1-local-plan-d7b875`. Run normal CLI `canopy list --robot --format json` against a symlinked `.canopy` root and symlinked `.canopy/write.lock`; each rejects with `Conflict` / exit 4 and does not touch the target. Verify lock timeout is `Conflict` / 4 and other I/O is `General` / 1. This seed gates guarded archive.
3. Complete stats seed `suite-phase1-local-plan-c43aeb` independently and in parallel with lock migration. Verify shared `--stats` behavior, including the existing `canopy stats` subcommand, success/failure, quiet, formats, parse errors and post-subcommand flag handling.
4. Complete guarded archive seed `suite-phase1-local-plan-3cb3f5` after lock migration only. Verify explicit input, Shared non-mutating plan snapshot, Exclusive token recheck and mutation under `.canopy/write.lock`; direct JSONL reads without `indexed()` or rebuild; normalization and acceptance error codes; stale-token refresh behavior; legacy single-name archive output; unchanged Unpin behavior.
5. After all three source slices are verified and pinned to the actual merged Rhizome SHA, complete packaging seed `suite-phase1-local-plan-6142ed`. Use exact nixpkg-canopy dependency `rhizome = { git = "https://github.com/RogerNavelsaker/rhizome", rev = "<merged SHA>", default-features = false, features = ["turso"] }`. Regenerate its Cargo.lock at that same SHA and resolve the `898e567` vs `d0acd6e` mismatch. Record package revision, cargoHash, lock changes, Nix command/result, and channel evidence.
6. Report source and packaging evidence to consumer coordinator `main-2b7200`; packaging contributes to global milestone `main-f33057`.
