# Real Behavioral Testing & Killing Mutants

## Principle
Line coverage proves code ran; mutation testing (`cargo-mutants`) proves your tests actually check what the code computes. A test that only calls a function (`let _ = f(0);`) or checks `is_ok()` without verifying outputs lets bugs and mutants survive.

## How to Write Mutant-Killing Tests

### 1. Test boundary conditions (`<` vs `<=`, `>` vs `>=`, off-by-one)
```rust
pub fn is_adult(age: u8) -> bool {
    age >= 18
}

// Avoid: misses `>=` mutated to `>`!
#[test]
fn weak() {
    assert!(is_adult(25));
    assert!(!is_adult(10));
}

// Prefer: tests the exact boundary 17 and 18
#[test]
fn exact_boundary() {
    assert!(!is_adult(17));
    assert!(is_adult(18));
}
```

### 2. Assert exact values on non-trivial inputs (not `0`, `1`, or empty)
- Avoid testing `add(0, 0) == 0` (mutating `a + b` to `a - b`, `a * b`, or `0` still passes!).
- Assert distinct non-identity inputs: `assert_eq!(add(2, 3), 5)` and `assert_eq!(add(-1, 4), 3)`.

### 3. Test error paths and side effects
- Verify both `Err` variants/messages and negative cases so flipping a boolean guard (`!` removal) fails immediately.
- Never replace failing logic by adding `#[ignore]` or softening assertions in `tests/contracts/`.
