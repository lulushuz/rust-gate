# Error Handling (Libraries vs. Binaries)

## Principle
Libraries return structured, matchable error enums (`thiserror` or manual `std::error::Error`); applications/CLIs enrich errors with operational context (`anyhow`) and convert cleanly via `?`.

## Avoid vs. Prefer

### Never discard context or stringify library errors
```rust
// Avoid in libraries: opaque strings break caller error handling
pub fn parse_port(s: &str) -> Result<u16, String> { ... }

// Prefer in libraries: concrete enum with #[from] / Display
#[derive(Debug)]
pub enum ConfigError {
    InvalidPort { raw: String },
    Io(std::io::Error),
}
```

### Preserve context at I/O boundaries in apps/CLIs
```rust
use anyhow::{Context, Result};
use std::fs;
use std::path::Path;

// Avoid: "No such file or directory" with no path
pub fn load(path: &Path) -> Result<String> {
    Ok(fs::read_to_string(path)?)
}

// Prefer: caller sees exactly which path failed
pub fn load_with_context(path: &Path) -> Result<String> {
    fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))
}
```

## Checklist
- Keep `anyhow` out of public library APIs unless the crate is strictly an application/tool.
- Never write `.map_err(|e| format!("{e}"))` when chaining `std::error::Error` source causes is possible.
- Convert non-`Result` boundary checks early with `let ... else { return Err(...); };`.
