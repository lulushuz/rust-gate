# Agent Constitution (`rust-gate`)

You are writing idiomatic, panic-free, verifiable Rust. Follow these rules strictly:

## 1. Non-Negotiable Anti-Cheat Rules
- NEVER add `#[allow(...)]` to silence Clippy or rustc warnings. Fix the code.
- NEVER weaken `[lints]` in `Cargo.toml` or relax thresholds in `rust-gate.toml` / `clippy.toml` / `deny.toml`.
- NEVER modify, delete, or weaken files under `tests/contracts/` to make failing code pass. Only a human runs `rust-gate lock`.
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
