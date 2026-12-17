# `rust-gate`

**Deterministic verification, anti-cheat, mutation-testing, and Modern Rust guidance harness for greenfield Rust projects.**

When AI coding agents write Rust from scratch, standard `cargo test` is easy to game: agents add `#[allow(...)]`, `.unwrap()`, `#[ignore]`, weak smoke tests (`let _ = f(0);`), legacy crates like `lazy_static`, or 1,000-line monolith files. `rust-gate` closes those escape hatches with compiler-level lints, SHA-256 contract locks, zero-compile anti-cheat scans, smart mutation targeting for untracked files, and embedded Modern Rust 2024+ guides — all in one fast offline binary.

---

## Quickstart

```sh
cargo install --path .
rust-gate doctor
rust-gate init
rust-gate check --json
rust-gate deep --json
```

---

## Why `rust-gate`?

- **Two clear gates (`check` / `deep`), zero unnecessary complexity:**
  - `rust-gate check` runs in seconds during tight edit loops: `scan` + `fmt` + `clippy -D warnings` + `nextest`/`cargo test` + doc-tests.
  - `rust-gate deep` runs before shipping or in CI: `check` + `cargo-deny` + smart `cargo-mutants` + conditional `miri` (only when `unsafe` is present) + optional `cargo-machete`.
- **No `syn` re-implementation bloat:** `clippy` + `clippy.toml` already enforce `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `allow_attributes`, and `disallowed-methods` at the compiler level. `scan` focuses solely on what Clippy cannot check: `contracts.lock` integrity, `Cargo.toml` `[lints]` tampering, unjustified `#[ignore]`, and `.rs` file line limits (`warn = 400`, `fail = 600`).
- **Fixes the greenfield `cargo-mutants --in-diff` blind spot:** Brand-new untracked `src/**/*.rs` files are invisible to `git diff`. `rust-gate deep` collects both tracked diffs (`--in-diff`) and untracked source files (`--file`) so new greenfield code is always mutation-tested.
- **Honest reporting:** Missing optional tools (`cargo-mutants`, `cargo-deny`, `cargo-machete`, `miri`) are never silently treated as passing; they report `SKIPPED` with exact install commands and fail under `--strict`.
- **Stall protection:** `.rust-gate/state.json` hashes consecutive identical failures and raises `stall_detected: true` after 3 strikes so an agent stops looping and asks the developer.
- **Offline Modern Rust guides:** 10 concise, token-efficient Rust 2024+ guides compiled directly into the binary (`rust-gate guide search` / `get` / `list`).

---

## Commands

| Command | Purpose |
| :--- | :--- |
| `rust-gate init [--force]` | Scaffold `rust-gate.toml`, `clippy.toml`, `deny.toml`, `AGENTS.md`, CI workflow, `tests/contracts/`, `contracts.lock`, and strict `[lints]` in `Cargo.toml`. |
| `rust-gate doctor [--path <DIR>]` | Inspect required (`rustc`, `cargo`, `rustfmt`, `clippy`) and optional (`nextest`, `deny`, `mutants`, `machete`, `miri`) tools plus project readiness files. |
| `rust-gate lock [--check]` | Human approval step: hash `tests/contracts/` and protected configs (`rust-gate.toml`, `clippy.toml`, `deny.toml`) into `contracts.lock` (or verify with `--check`). |
| `rust-gate scan` | Zero-compile anti-cheat scan (contracts/config lock, lint guard, forbidden `#[allow]` / unjustified `#[ignore]`, file line limits). |
| `rust-gate check [--strict]` | Fast edit-loop verification gate (`scan` + `fmt` + `clippy` + `test`). |
| `rust-gate deep [--strict] [--all-mutants] [--base-ref <REF>]` | Shipping/CI verification gate (`check` + `deny` + smart `mutants` + conditional `miri` + `machete`). |
| `rust-gate guide <search \| get \| list>` | Query offline embedded Modern Rust 2024+ guidance. |

All commands support `--json` for concise agent consumption (bounded findings per check + single `next` action).

---

## Agent Skill & Contract Tests

- **Coding Agent Skill:** Copy [`skills/rust-gate/SKILL.md`](skills/rust-gate/SKILL.md) into your agent's skill directory so it automatically runs `doctor`, `guide`, `check`, and `deep`:
  - **Claude Code:** `~/.claude/skills/rust-gate/SKILL.md` (or `.claude/skills/rust-gate/SKILL.md`)
  - **Cursor / Codex / Antigravity:** `.agents/skills/rust-gate/SKILL.md` (or global `~/.agents/skills/rust-gate/SKILL.md`)
- **Contract Test Discovery:** Cargo only auto-runs `tests/*.rs` and `tests/<dir>/main.rs`. Put your locked contract test entry point at `tests/contracts/main.rs` and declare submodules via `mod <name>;` inside it, then ask a human to lock them with `rust-gate lock`.

---

## Architecture

```text
src/
├── main.rs                # clap CLI
├── config.rs              # rust-gate.toml schema & defaults
├── doctor.rs              # Toolchain readiness & project file prober
├── init.rs                # Project detection, templates & toml_edit lint injection
├── lock.rs                # Deterministic SHA-256 contracts.lock (contracts + configs)
├── runner.rs              # Subprocess runner
├── guide/mod.rs           # Embedded Modern Rust guides (include_str!) & search
└── gate/
    ├── mod.rs             # check & deep orchestrators
    ├── report.rs          # Bounded findings, --strict, next-action generator
    ├── stall.rs           # 3-strike identical failure detector
    ├── scan.rs            # Contract/config lock, attribute scan, and file-size scanner
    ├── attr_scan.rs       # Multiline #[allow]/#[expect]/#[ignore]/#[cfg(any())] scanner
    ├── lints_guard.rs     # Cargo.toml root & workspace member [lints] guard
    ├── rust_lex.rs        # Comment/string-aware Rust line lexer
    ├── fmt.rs             # rustfmt diff parser
    ├── clippy.rs          # clippy JSON diagnostic parser
    ├── test.rs            # cargo-nextest / cargo test + doc-test runner
    ├── deny.rs            # cargo-deny NDJSON parser
    ├── mutants.rs         # Smart tracked-diff + untracked-file cargo-mutants runner
    ├── mutants_targets.rs # Git merge-base diff & untracked source target discovery
    ├── mutants_parse.rs   # outcomes.json parser
    ├── unsafe_miri.rs     # Conditional unsafe scan & Miri runner
    └── optional.rs        # Optional cargo-machete runner
```

---

## License

MIT — see [LICENSE](LICENSE).
