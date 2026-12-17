//! Clippy JSON diagnostics runner and parser.

use std::path::Path;

use anyhow::Result;
use serde::Deserialize;

use crate::gate::{CheckResult, Finding, Severity};
use crate::runner;

#[derive(Debug, Deserialize)]
struct CargoMessageEnvelope {
    reason: String,
    message: Option<CompilerMessage>,
}

#[derive(Debug, Deserialize)]
struct CompilerMessage {
    message: String,
    level: String,
    code: Option<DiagnosticCode>,
    #[serde(default)]
    spans: Vec<DiagnosticSpan>,
}

#[derive(Debug, Deserialize)]
struct DiagnosticCode {
    code: String,
}

#[derive(Debug, Deserialize)]
struct DiagnosticSpan {
    file_name: String,
    line_start: usize,
    is_primary: bool,
    suggested_replacement: Option<String>,
}

/// Run `cargo clippy --all-targets --message-format=json -- -D warnings`.
pub fn run_clippy(root: &Path) -> Result<CheckResult> {
    if runner::command_exists("cargo", &["clippy", "--version"]).is_none() {
        return Ok(CheckResult::skipped(
            "clippy",
            "clippy not installed",
            "rustup component add clippy",
        ));
    }

    let out = runner::run_cmd(
        "cargo",
        &[
            "clippy",
            "--all-targets",
            "--message-format=json",
            "--",
            "-D",
            "warnings",
        ],
        root,
    )?;

    let mut findings = parse_clippy_json(&out.stdout);
    if !out.success && findings.is_empty() {
        let msg = out
            .stderr
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("cargo clippy failed")
            .to_owned();
        findings.push(Finding {
            rule: "clippy-error".to_owned(),
            severity: Severity::Error,
            file: None,
            line: None,
            message: msg,
            hint: Some("Run `cargo clippy --all-targets` to inspect compiler errors.".to_owned()),
        });
    }

    Ok(CheckResult::from_findings(
        "clippy",
        out.duration_ms,
        "zero compiler or clippy warnings",
        findings,
    ))
}

/// Parse NDJSON lines emitted by `cargo clippy --message-format=json`.
pub fn parse_clippy_json(stdout: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(env) = serde_json::from_str::<CargoMessageEnvelope>(trimmed) else {
            continue;
        };
        if env.reason != "compiler-message" {
            continue;
        }
        let Some(msg) = env.message else {
            continue;
        };
        if !matches!(msg.level.as_str(), "error" | "warning") {
            continue;
        }
        if is_noise_summary(&msg.message) {
            continue;
        }

        let primary = msg
            .spans
            .iter()
            .find(|s| s.is_primary)
            .or_else(|| msg.spans.first());

        let rule = msg.code.map_or_else(|| "rustc".to_owned(), |c| c.code);
        let severity = if msg.level == "error" {
            Severity::Error
        } else {
            Severity::Warning
        };
        let hint = primary
            .and_then(|s| s.suggested_replacement.as_deref())
            .filter(|s| !s.is_empty() && !s.contains('\n'))
            .map(|s| format!("Suggested replacement: `{s}`"));

        findings.push(Finding {
            rule,
            severity,
            file: primary.map(|s| s.file_name.replace('\\', "/")),
            line: primary.map(|s| s.line_start),
            message: msg.message,
            hint,
        });
    }
    findings
}

fn is_noise_summary(msg: &str) -> bool {
    msg.starts_with("aborting due to ")
        || msg.ends_with("warning emitted")
        || msg.ends_with("warnings emitted")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clippy_json_errors_and_ignores_abort_summary() {
        let ndjson = r#"
{"reason":"compiler-artifact","package_id":"demo 0.1.0"}
{"reason":"compiler-message","message":{"message":"used `unwrap()` on an `Option` value","code":{"code":"clippy::unwrap_used"},"level":"error","spans":[{"file_name":"src/lib.rs","line_start":14,"is_primary":true,"suggested_replacement":"?"}]}}
{"reason":"compiler-message","message":{"message":"aborting due to 1 previous error","code":null,"level":"error","spans":[]}}
"#;
        let findings = parse_clippy_json(ndjson);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule, "clippy::unwrap_used");
        assert_eq!(findings[0].severity, Severity::Error);
        assert_eq!(findings[0].file.as_deref(), Some("src/lib.rs"));
        assert_eq!(findings[0].line, Some(14));
        assert!(findings[0].hint.as_deref().unwrap().contains('?'));
    }
}
