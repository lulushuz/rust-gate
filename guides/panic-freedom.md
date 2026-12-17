# Panic-Free Production Rust

## Principle
Production code (`src/` outside `#[cfg(test)]`) must never crash via `.unwrap()`, `.expect()`, direct slice indexing `arr[i]`, or unchecked integer arithmetic overflow.

## Avoid vs. Prefer

### Option / Result extraction
```rust
// Avoid: panics in production
let first = items.first().unwrap();
let port: u16 = raw.parse().expect("valid port");

// Prefer: propagate errors or handle absence explicitly
let Some(first) = items.first() else {
    return Err(anyhow::anyhow!("items list cannot be empty"));
};
let port: u16 = raw.parse().context("invalid port number")?;
```

### Safe indexing & slicing
```rust
// Avoid: panics on out-of-bounds or mid-UTF-8 codepoint splits
let third = slice[2];
let head = &text[..10];

// Prefer: checked access
let third = slice.get(2).ok_or_else(|| anyhow::anyhow!("missing 3rd element"))?;
let head: String = text.chars().take(10).collect();
```

### Safe numeric casts & math
- Use `usize::try_from(val)` or `.checked_add()` / `.saturating_sub()` instead of `as` truncation on untrusted inputs.
- Never leave `todo!()` or `unimplemented!()` in committed production paths.

## Checklist
- Keep `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `todo = "deny"`, `unimplemented = "deny"` enabled in `Cargo.toml`.
- Configure `allow-unwrap-in-tests = true` and `allow-expect-in-tests = true` in `clippy.toml` so unit tests stay concise while `src/` remains panic-free.
