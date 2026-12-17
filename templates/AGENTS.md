# Agent Constitution (`rust-gate`)

You are writing idiomatic, panic-free, verifiable Rust. Follow these rules strictly:

## 1. Non-Negotiable Anti-Cheat Rules
- NEVER add `#[allow(...)]` or use `#[expect(...)]` on safety/anti-cheat lints (`unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `unsafe_code`), and never use `#[cfg(any())]` / `#[cfg_attr(..., ignore)]` to bypass checks.
- NEVER weaken `[lints]` in `Cargo.toml` or edit locked config files (`rust-gate.toml`, `clippy.toml`, `deny.toml` — all SHA-256 locked in `contracts.lock`). Every workspace member crate MUST inherit `[lints] workspace = true`.
- NEVER modify, delete, or weaken files under `tests/contracts/` (nor create symlinks). Only a human runs `rust-gate lock`. Note: Cargo only auto-runs `tests/*.rs` and `tests/<dir>/main.rs` — any additional contract test file under `tests/contracts/<name>.rs` MUST be declared via `mod <name>;` in `tests/contracts/main.rs`.
- NEVER add `#[ignore]` to tests without an explicit `// gate-allow: <reason>` comment approved by the user.
- Keep every `.rs` file modular and focused (warn at 400 lines, fail at 600 lines).

## 2. Guidance First
- Before non-trivial ownership, error-handling, async, type-design, or `unsafe` decisions, query embedded Modern Rust guidance:
  `rust-gate guide search "<topic>"` and `rust-gate guide get "<id>"`.

## 3. Verification Loop
1. After edits, run the fast gate:
   `rust-gate check --json`
2. Fix the highest-priority finding (`next` field) and repeat.
3. If `stall_detected` is `true` (3 identical consecutive failures), STOP editing immediately and ask the user for guidance.
4. Before reporting a task complete, run the deep gate:
   `rust-gate deep --json`
   Write targeted unit/boundary tests for any surviving mutants (`mutant-survived`).
