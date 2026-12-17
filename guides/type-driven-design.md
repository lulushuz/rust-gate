# Type-Driven Design & Making Invalid States Unrepresentable

## Principle
Encode domain invariants into Rust's type system at compile time instead of validating primitive strings/booleans repeatedly at runtime.

## Avoid vs. Prefer

### Enums over boolean flags
```rust
// Avoid: call sites read like `connect(true, false)`
fn connect(use_tls: bool, verify_cert: bool) { ... }

// Prefer: self-documenting and impossible to mix invalid pairs
enum TlsMode {
    Disabled,
    Enabled { verify_cert: bool },
}
fn connect(tls: TlsMode) { ... }
```

### Newtypes for validated domain IDs & units
```rust
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TenantId(String);

impl TenantId {
    pub fn parse(raw: &str) -> Result<Self, &'static str> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("tenant id cannot be empty");
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
```

### Typestate for multi-step protocols
Encode lifecycle phases (`Draft -> Validated -> Published`) as zero-sized marker types or distinct structs so invalid transitions fail compilation rather than panicking at runtime.

## Checklist
- Replace `(Option<A>, Option<B>)` pairs where exactly one must exist with an explicit `enum Choice { A(A), B(B) }`.
- Keep fields private on validated newtypes so invariants can never be bypassed by struct literals.
