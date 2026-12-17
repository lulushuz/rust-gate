# Zero-Cost Abstractions & Allocation Discipline

## Principle
Write clear iterator chains and pre-sized containers before reaching for micro-optimizations or `unsafe`. Avoid hidden heap allocations inside hot loops.

## Avoid vs. Prefer

### Pre-size collections when capacity is known
```rust
// Avoid: repeatedly reallocates and copies during growth
let mut out = Vec::new();
for item in items {
    out.push(transform(item));
}

// Prefer: single allocation (or `items.iter().map(transform).collect()` which uses size_hint)
let out: Vec<_> = items.iter().map(transform).collect();
```

### Avoid intermediate `collect()` between iterator stages
```rust
// Avoid: allocates a temporary Vec just to iterate again
let filtered: Vec<_> = items.iter().filter(|x| x.active).collect();
let sum: u64 = filtered.iter().map(|x| x.score).sum();

// Prefer: lazy fused iterator pipeline with zero heap allocations
let sum: u64 = items.iter().filter(|x| x.active).map(|x| x.score).sum();
```

### Avoid `format!` inside hot checks
- Use `std::fmt::Write` into a reusable `String`, or pass `&str` / `Display` wrappers instead of allocating temporary strings only to inspect prefixes/lengths.
- Remember: benchmark with `cargo bench` or `criterion` before introducing complexity (`SmallVec`, arenas, custom allocators).
