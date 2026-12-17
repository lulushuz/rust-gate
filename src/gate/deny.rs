//! Dependency advisory, license, ban, and source verification (`cargo-deny`).

use std::path::Path;

use anyhow::Result;
use serde::Deserialize;

use crate::gate::{CheckResult, Finding, Severity};
use crate::runner;

#[derive(Debug, Deserialize)]
struct DenyEvent {
    #[serde(rename = "type")]
    kind: String,
    fields: Option<DenyFields>,
}

#[derive(Debug, Deserialize)]
struct DenyFields {
    code: Option<String>,
    message: String,
    severity: String,
    #[serde(default)]
    labels: Vec<DenyLabel>,
}

#[derive(Debug, Deserialize)]
struct DenyLabel {
    line: Option<usize>,
    message: Option<String>,
    span: Option<String>,
}

/// Run `cargo deny --format json check`, returning `Skipped` if `cargo-deny` is missing.
pub fn run_deny(root: &Path) -> Result<CheckResult> {
    if runner::command_exists("cargo", &["deny", "--version"]).is_none() {
        return Ok(CheckResult::skipped(
            "deny",
            "missing cargo-deny",
            "cargo install --locked cargo-deny",
        ));
    }

    if !root.join("deny.toml").exists() {
        return Ok(CheckResult::from_findings(
            "deny",
            0,
            "ok",
            vec![Finding {
                rule: "deny-config-missing".to_owned(),
                severity: Severity::Error,
                file: Some("deny.toml".to_owned()),
                line: None,
                message: "deny.toml not found in project root".to_owned(),
                hint: Some("Run `rust-gate init` to create deny.toml.".to_owned()),
            }],
        ));
    }

    let out = runner::run_cmd("cargo", &["deny", "--format", "json", "check"], root)?;
    let mut findings = parse_deny_ndjson(&out.stderr);
    findings.extend(parse_deny_ndjson(&out.stdout));

    if !out.success && !findings.iter().any(|f| f.severity == Severity::Error) {
        let msg = out
            .stderr
            .lines()
            .chain(out.stdout.lines())
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('{'))
            .unwrap_or("cargo deny check failed")
            .to_owned();
        findings.push(Finding {
            rule: "cargo-deny-error".to_owned(),
            severity: Severity::Error,
            file: Some("deny.toml".to_owned()),
            line: None,
            message: msg,
            hint: Some("Run `cargo deny check` to inspect dependency issues.".to_owned()),
        });
    }

    Ok(CheckResult::from_findings(
        "deny",
        out.duration_ms,
        "advisories, bans, licenses, and sources clean",
        findings,
    ))
}

/// Parse NDJSON diagnostic events produced by `cargo deny --format json check`.
pub fn parse_deny_ndjson(output: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(event) = serde_json::from_str::<DenyEvent>(trimmed) else {
            continue;
        };
        if event.kind != "diagnostic" {
            continue;
        }
        let Some(fields) = event.fields else {
            continue;
        };

        let code = fields.code.unwrap_or_else(|| "cargo-deny".to_owned());
        if code == "license-not-encountered" {
            continue;
        }

        let severity = match fields.severity.as_str() {
            "error" => Severity::Error,
            "warning" => Severity::Warning,
            _ => continue,
        };

        let first_label = fields.labels.first();
        let detail = first_label
            .and_then(|l| l.span.as_deref())
            .filter(|s| !s.is_empty())
            .map(|s| format!(" ({s})"))
            .unwrap_or_default();
        let hint = first_label
            .and_then(|l| l.message.as_deref())
            .filter(|m| !m.is_empty())
            .map(ToOwned::to_owned);

        findings.push(Finding {
            rule: format!("deny::{code}"),
            severity,
            file: Some("Cargo.lock".to_owned()),
            line: first_label.and_then(|l| l.line),
            message: format!("{}{detail}", fields.message),
            hint,
        });
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cargo_deny_ndjson_and_filters_unmatched_license_noise() {
        let sample = r#"
{"fields":{"code":"license-not-encountered","graphs":[],"labels":[{"column":6,"line":12,"message":"unmatched license allowance","span":"Zlib"}],"message":"license was not encountered","severity":"warning"},"type":"diagnostic"}
{"fields":{"code":"duplicate","graphs":[],"labels":[{"column":1,"line":50,"message":"lock entry","span":"windows-sys 0.61.2"}],"message":"found 2 duplicate entries for crate 'windows-sys'","severity":"warning"},"type":"diagnostic"}
{"fields":{"code":"banned","graphs":[],"labels":[{"column":1,"line":10,"message":"banned crate","span":"lazy_static 1.5.0"}],"message":"crate 'lazy_static = 1.5.0' is explicitly banned","severity":"error"},"type":"diagnostic"}
"#;
        let findings = parse_deny_ndjson(sample);
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].rule, "deny::duplicate");
        assert_eq!(findings[0].severity, Severity::Warning);
        assert_eq!(findings[1].rule, "deny::banned");
        assert_eq!(findings[1].severity, Severity::Error);
        assert!(findings[1].message.contains("lazy_static"));
    }
}
