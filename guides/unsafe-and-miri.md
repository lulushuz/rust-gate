# `unsafe` Discipline & Miri Verification

## Principle
Default to `unsafe_code = "forbid"` in `Cargo.toml`. Only opt into `unsafe` in isolated, tiny, thoroughly documented FFI or low-level crates — never to work around the borrow checker.

## Rules When `unsafe` Is Truly Unavoidable

### 1. Write explicit `// SAFETY:` invariants on every `unsafe` block
```rust
// Avoid: unexplained unsafe
unsafe { *ptr }

// Prefer: state why every precondition holds right at the call site
// SAFETY: `ptr` was non-null, aligned, and initialized for `'a` by `Header::parse` above,
// and no mutable alias exists for the duration of this borrow.
let header = unsafe { &*ptr };
```

### 2. Encapsulate `unsafe` behind a safe module boundary
- Keep `unsafe` blocks as small as possible inside private helper functions whose safe public API guarantees all invariants.
- Document `# Safety` preconditions on every `pub unsafe fn` (enforced by `clippy::missing_safety_doc`).

### 3. Verify with Miri
- Run `cargo +nightly miri test` (triggered automatically by `rust-gate deep` when `unsafe` is detected) to catch out-of-bounds reads, use-after-free, unaligned accesses, and Stacked Borrows / Tree Borrows aliasing UB.
- Never write `std::mem::transmute` when safe `.to_ne_bytes()` / `from_ne_bytes()` or `bytemuck` exists.
