# Ownership, Borrowing & Zero-Copy APIs

## Principle
Accept the most general borrowed slice/str in parameters; return owned values only when transferring ownership or allocating new data. Never call `.clone()` merely to satisfy the borrow checker without measuring ownership flow first.

## Avoid vs. Prefer

### Parameters: Borrow slices instead of owned collections
```rust
// Avoid: forces callers to allocate a String/Vec
fn count_errors(lines: Vec<String>, prefix: String) -> usize { ... }

// Prefer: accepts &[&str], &[String], slices, arrays, string literals
fn count_errors(lines: &[&str], prefix: &str) -> usize {
    lines.iter().filter(|l| l.starts_with(prefix)).count()
}
```

### Conditional allocation with `Cow<'_, str>`
```rust
use std::borrow::Cow;

fn normalize_ws(input: &str) -> Cow<'_, str> {
    if !input.contains('\t') {
        return Cow::Borrowed(input); // zero allocations on common path
    }
    Cow::Owned(input.replace('\t', "    "))
}
```

### Reuse buffers across loops
```rust
// Avoid: allocates a new String on every iteration
for item in items {
    let mut buf = String::new();
    format_into(&mut buf, item);
}

// Prefer: clear() keeps capacity across iterations
let mut buf = String::with_capacity(256);
for item in items {
    buf.clear();
    format_into(&mut buf, item);
}
```

## Checklist
- Prefer `&str` / `&[T]` / `&Path` over `String` / `Vec<T>` / `PathBuf` in function parameters.
- Prefer passing `&mut T` or returning an updated value over wrapping in `Arc<Mutex<T>>` when single-threaded ownership suffices.
- Use `std::mem::take` or `std::mem::replace` to move fields out of `&mut self` without cloning.
