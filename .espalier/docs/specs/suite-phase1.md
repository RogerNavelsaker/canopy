# Canopy Phase 1 implementation contract

Implement shared output stats, symlink safe store locking, and guarded multi name archive in canopy, then package the verified source with nixpkg-canopy.

## References and evidence gate

The global contract is pinned at [suite-phase1-spec.md](https://github.com/RogerNavelsaker/home/blob/e7e96af220b406279a1c0c968d5a28e836cbb476/docs/plans/suite-phase1-spec.md), with global Espalier spec `suite-phase1`, rollout `suite-phase1-rollout`, consumer coordinator seed `main-2b7200`, and epic `main-96eb41`. Candidate Rhizome revisions are allowed for development. Final verification of every canopy source slice and packaging requires the actual merged 40-hex Rhizome SHA recorded by `main-55b710`.

## Source slices

- `suite-phase1-local-plan-c43aeb`: wire shared Rhizome `--stats` for success, failure, `--quiet`, table/json/toon and parse errors. Keep the existing `canopy stats` subcommand distinct from `--stats`. Verify `canopy --help`, `canopy stats`, representative post-subcommand `--stats` commands, and `Cli::command().debug_assert()`. This slice has no dependency on lock migration and may proceed in parallel.
- `suite-phase1-local-plan-d7b875`: migrate canopy store lock acquisition to `FileLock::acquire_nofollow` using `.canopy/write.lock`, preserving Unpin behavior. Normal CLI command `canopy list --robot --format json` must reject a symlinked `.canopy` store root and a symlinked `.canopy/write.lock`, fail closed without following or mutating the symlink target, and report `Conflict` / exit 4. A real lock timeout maps to `Conflict` / 4; other lock I/O failures map to `General` / 1.
- `suite-phase1-local-plan-3cb3f5`: explicit `canopy archive <names...> [--plan | --apply <token>]`, split Archive from Unpin, preserve legacy single-name archive behavior and all unpin behavior. `--plan` takes Shared lock and reads the JSONL directly without `indexed()` or an index rebuild. `--apply` takes Exclusive lock and mutates through a lock-free atomic JSONL helper under that same guard. Normalize and sort names; empty input is Usage / 2, missing input is NotFound / 3, stale token or already archived is Conflict / 4 with fresh token. Preserve single-name JSON output and return `archived: Vec<String>` for multi-name.

## Package lane

After all source slices are verified against and pinned to the merged Rhizome SHA from `main-55b710`, package via seed `suite-phase1-local-plan-6142ed`. Set the nixpkg-canopy Rhizome dependency to the exact merged SHA with `default-features = false` and `features = ["turso"]`; regenerate `nixpkg-canopy/main/Cargo.lock` against the same SHA and resolve the existing `898e567` vs `d0acd6e` TOML/lock mismatch. Record package revision, cargoHash, lock changes, Nix command/result, and channel evidence.
