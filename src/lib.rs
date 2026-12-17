//! `rust-gate`: deterministic verification and anti-cheat harness for greenfield Rust projects.

pub mod config;
pub mod doctor;
pub mod gate;
pub mod guide;
pub mod init;
pub mod lock;
pub mod runner;

use std::path::PathBuf;

/// Resolve the project root path, defaulting to the current working directory.
pub fn resolve_root(path: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    match path {
        Some(p) => Ok(p),
        None => Ok(std::env::current_dir()?),
    }
}
