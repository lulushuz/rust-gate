# Async Hygiene, Non-Blocking I/O & Cancellation Safety

## Principle
An `async fn` must never block the executor thread, hold a synchronous `std::sync::Mutex` across `.await`, or leak background tasks silently without structured join handles.

## Avoid vs. Prefer

### Never call blocking `std` I/O or sleep inside `async fn`
```rust
// Avoid: starves the async runtime worker thread
async fn load_cfg(path: &Path) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

// Prefer: async I/O or offload CPU/blocking work explicitly
async fn load_cfg(path: &Path) -> std::io::Result<String> {
    tokio::fs::read_to_string(path).await
}
```

### Never hold `std::sync::MutexGuard` across `.await`
```rust
// Avoid: deadlocks or fails `Send` bounds
let guard = state.lock().map_err(|_| ...)?;
remote_call(&guard).await;

// Prefer: clone/extract data and drop the sync lock BEFORE `.await`,
// or use an async-aware lock only when the lock truly spans I/O
let snapshot = {
    let guard = state.lock().map_err(|_| ...)?;
    guard.snapshot()
};
remote_call(&snapshot).await;
```

## Cancellation Safety
- `tokio::select!` drops unselected futures at any `.await`. Never read partial state from a non-cancellation-safe future (e.g. half-written buffers) unless the operation is atomic or split cleanly.
- Do not spawn detached background tasks (`let _ = tokio::spawn(...)`) without a shutdown token or `JoinSet` when task failures matter.
