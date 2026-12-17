# Modern Rust `std` & Edition 2024 Idioms

## Principle
Use modern `std` primitives directly instead of pulling legacy helper crates (`lazy_static`, `once_cell`, `async-trait`) learned from outdated training data.

## Legacy Crate -> Modern `std` (Rust 1.80–1.85+ / Edition 2024)

| Legacy Pattern | Modern Native Replacement |
| :--- | :--- |
| `lazy_static!` / `once_cell::sync::Lazy` | `std::sync::LazyLock` (since 1.80) |
| `once_cell::sync::OnceCell` | `std::sync::OnceLock` (since 1.70) |
| `#[async_trait]` on internal traits | Native `async fn` in traits / RPITIT (since 1.75) |
| `#[allow(clippy::...)]` | `#[expect(clippy::..., reason = "...")]` (only if truly unavoidable) |
| Deep `match` / `if let` pyramids | `let ... else { return ...; };` (since 1.65) |
| `if let Some(x) = ... && x > 0` | `let`-chains in Edition 2024 (`if let Some(x) = ... && x > 0`) |

### Examples
```rust
use std::sync::LazyLock;

static DEFAULT_HEADERS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    vec!["content-type", "accept"]
});

fn parse_pair(raw: &str) -> Option<(&str, &str)> {
    let Some((k, v)) = raw.split_once('=') else {
        return None;
    };
    Some((k.trim(), v.trim()))
}
```

## Checklist
- Never add `lazy_static` or `once_cell` in `Cargo.toml`.
- Use `.is_some_and(|v| ...)` / `.is_none_or(|v| ...)` instead of `.map_or(false, ...)`.
- Prefer `std::io::IsTerminal` over external `atty` / `is-terminal` crates.
