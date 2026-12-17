---
name: rust-gate
description: Deterministic verification, anti-cheat, mutation-testing, and Modern Rust guidance harness for greenfield Rust projects. Use when initializing, developing, testing, or verifying any Rust crate or workspace from scratch so code is idiomatic, panic-free, dependency-clean, and mutation-tested.
---

# `rust-gate` — Agent Verification & Modern Rust Workflow

`rust-gate` enforces idiomatic, panic-free, verifiable Rust. It stops you from using `#[allow(...)]` escape hatches, weakening contract tests, writing shallow smoke tests that miss mutants, or bloating source files.

## 1. Setup & Readiness
1. Check host tools:
   ```sh
   rust-gate doctor --json
   ```
   If required tools (`rustc`, `cargo`, `rustfmt`, `clippy`) are missing, stop and ask the user to install them. Optional tools (`cargo-nextest`, `cargo-deny`, `cargo-mutants`, `cargo-machete`, `miri`) are reported as `skipped` honestly when absent.
2. In a new Rust project without `rust-gate.toml`, run:
   ```sh
   rust-gate init
   ```
   This scaffolds `rust-gate.toml`, `clippy.toml`, `deny.toml`, `AGENTS.md`, `.github/workflows/rust-gate.yml`, `tests/contracts/`, `contracts.lock`, and strict `[lints]` in `Cargo.toml`.

## 2. Query Modern Rust Guidance First
Before making non-trivial architectural choices (ownership/borrowing, library vs. app error handling, typestate, `LazyLock`/`OnceLock`, async locking, or `unsafe`), look up the embedded offline guides:
```sh
rust-gate guide list
rust-gate guide search "<2-5 keywords>"
rust-gate guide get <id>[,<id2>]
```

## 3. Fast Development Loop (`check`)
After every code edit, run:
```sh
rust-gate check --json
```
- Fix the issue described in `next` and repeat.
- `check` runs `scan` (contract lock, lint guard, `#[ignore]` guard, 400/600 line limits) + `fmt` + `clippy -D warnings` + `nextest`/`cargo test` + doc-tests.
- **Stall Guard:** If `stall_detected` is `true` (3 consecutive identical failures), **STOP editing immediately** and ask the user for guidance.

## 4. Deep Verification Before Finishing (`deep`)
Before reporting a task done, run:
```sh
rust-gate deep --json
```
- Runs `check` + `cargo deny check` + smart `cargo-mutants` (automatically targeting both tracked git diffs and brand-new untracked `src/**/*.rs` files!) + conditional `miri` (when `unsafe` is found) + optional `cargo-machete`.
- When changes are already committed (e.g., on a PR branch or clean working tree), pass `--base-ref <REF>` (such as `rust-gate deep --base-ref origin/main --json`, which diffs against `git merge-base <REF> HEAD`) or `--all-mutants` for a full-crate sweep in CI; without them, a clean working tree emits a `mutants-zero-targets` warning instead of claiming coverage.
- If `mutants` reports `mutant-survived`, write targeted unit/boundary assertion tests covering that behavior instead of smoke tests.

## 5. Non-Negotiable Anti-Cheat Rules
- **NEVER** add `#[allow(...)]`, use `#[expect(...)]` on protected safety/anti-cheat lints (`unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `allow_attributes`, `unsafe_code`), or bypass checks with `#[cfg(any())]` / `#[cfg_attr(..., ignore)]`.
- **NEVER** edit `tests/contracts/` or protected gate configs (`rust-gate.toml`, `clippy.toml`, `deny.toml` — all SHA-256 locked in `contracts.lock`), and **NEVER** run `rust-gate lock` yourself — only a human approves and locks contracts/configs.
- **NEVER** add `#[ignore]` without human approval and a `// gate-allow: <reason>` comment.
- **NEVER** weaken root `[lints]` in `Cargo.toml`, and ensure every workspace member crate inherits `[lints] workspace = true`.
