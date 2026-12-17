# Dependency Hygiene & Supply-Chain Discipline

## Principle
Every crate added to `Cargo.toml` increases compile time, binary size, license surface, and security exposure. Prefer `std` first, disable unused default features, and enforce `deny.toml`.

## Avoid vs. Prefer

### Check `std` before adding a dependency
- Global lazy initialization -> `std::sync::LazyLock` / `OnceLock` (no `lazy_static`, `once_cell`)
- Terminal detection -> `std::io::IsTerminal` (no `atty`, `is-terminal`)
- Small inline hex/formatting -> `std::fmt::Write` (`write!("{b:02x}")`) when only hashing/displaying

### Minimize feature flags
```toml
# Avoid: pulls HTTP client, TLS, compression, or heavy runtime features needlessly
reqwest = "0.12"
tokio = { version = "1", features = ["full"] }

# Prefer: enable only the exact features you use
tokio = { version = "1", default-features = false, features = ["rt-multi-thread", "macros", "fs"] }
```

## Checklist
- Always commit `Cargo.lock` for binary crates so `cargo deny check` verifies exact resolved versions.
- Run `cargo deny check` (via `rust-gate deep`) to detect RUSTSEC advisories, duplicate crate versions, banned legacy crates, and incompatible licenses.
- Periodically prune unused entries with `cargo machete`.
