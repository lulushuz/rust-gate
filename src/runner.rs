//! Synchronous subprocess execution and binary probing utilities.

use std::path::Path;
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result};

/// Captured output and timing from running an external command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CmdOutput {
    pub status_code: Option<i32>,
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
}

/// Run a command in `cwd` and capture stdout, stderr, exit status, and duration.
pub fn run_cmd(program: &str, args: &[&str], cwd: &Path) -> Result<CmdOutput> {
    run_cmd_env(program, args, cwd, &[])
}

/// Run a command in `cwd` with extra environment variables.
pub fn run_cmd_env(
    program: &str,
    args: &[&str],
    cwd: &Path,
    envs: &[(&str, &str)],
) -> Result<CmdOutput> {
    let start = Instant::now();
    let mut cmd = build_command(program, args);
    cmd.current_dir(cwd);
    for &(key, val) in envs {
        cmd.env(key, val);
    }

    let output = cmd
        .output()
        .with_context(|| format!("failed to execute `{program} {}`", args.join(" ")))?;
    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);

    Ok(CmdOutput {
        status_code: output.status.code(),
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        duration_ms,
    })
}

/// Probe whether a command succeeds and return its first trimmed output line.
pub fn command_exists(program: &str, args: &[&str]) -> Option<String> {
    let output = build_command(program, args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    first_non_empty_line(&stdout).or_else(|| first_non_empty_line(&stderr))
}

fn build_command(program: &str, args: &[&str]) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args);
    if program == "cargo" {
        // Clear outer `cargo run` / `cargo test` package context so cargo subcommands
        // like `cargo-machete` properly detect `cargo <subcommand>` invocation.
        cmd.env_remove("CARGO_PKG_NAME");
    }
    cmd
}

fn first_non_empty_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(ToOwned::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_exists_detects_rustc_and_missing_binary() {
        let rustc = command_exists("rustc", &["--version"]);
        assert!(rustc.is_some(), "expected rustc to be installed");
        let missing = command_exists("definitely-nonexistent-rust-gate-bin-xyz", &["--version"]);
        assert!(missing.is_none());
    }

    #[test]
    fn run_cmd_captures_stdout_and_duration() {
        let cwd = std::env::current_dir().unwrap();
        let out = run_cmd("rustc", &["--version"], &cwd).unwrap();
        assert!(out.success);
        assert_eq!(out.status_code, Some(0));
        assert!(out.stdout.contains("rustc"));
    }

    #[test]
    fn run_cmd_missing_program_returns_error() {
        let cwd = std::env::current_dir().unwrap();
        let err = run_cmd("definitely-nonexistent-rust-gate-bin-xyz", &[], &cwd).unwrap_err();
        assert!(format!("{err:#}").contains("failed to execute"));
    }

    #[test]
    fn cargo_commands_clear_inherited_cargo_pkg_name() {
        let cargo_cmd = build_command("cargo", &["machete", "--version"]);
        assert!(
            cargo_cmd
                .get_envs()
                .any(|(k, v)| k == "CARGO_PKG_NAME" && v.is_none())
        );

        let other_cmd = build_command("rustc", &["--version"]);
        assert!(
            !other_cmd
                .get_envs()
                .any(|(k, v)| k == "CARGO_PKG_NAME" && v.is_none())
        );
    }
}
