//! Optional deep checks such as unused dependency detection (`cargo-machete`).

use std::path::Path;

use anyhow::Result;

use crate::gate::{CheckResult, Finding, Severity};
use crate::runner;

/// Run `cargo machete` if installed, or report `Skipped` honestly.
pub fn run_machete(root: &Path) -> Result<CheckResult> {
    if runner::command_exists("cargo", &["machete", "--version"]).is_none() {
        return Ok(CheckResult::skipped(
            "machete",
            "missing cargo-machete",
            "cargo install cargo-machete",
        ));
    }

    let out = runner::run_cmd("cargo", &["machete"], root)?;
    if out.success {
        return Ok(CheckResult::from_findings(
            "machete",
            out.duration_ms,
            "no unused dependencies detected",
            Vec::new(),
        ));
    }

    let mut findings = parse_machete_output(&out.stdout, &out.stderr);
    if findings.is_empty() {
        findings.push(Finding {
            rule: "unused-dependency".to_owned(),
            severity: Severity::Error,
            file: Some("Cargo.toml".to_owned()),
            line: None,
            message: "cargo machete reported unused dependencies or failed".to_owned(),
            hint: Some("Run `cargo machete` to inspect unused crates.".to_owned()),
        });
    }

    Ok(CheckResult::from_findings(
        "machete",
        out.duration_ms,
        "no unused dependencies detected",
        findings,
    ))
}

/// Parse indented unused crate names from `cargo machete` output.
pub fn parse_machete_output(stdout: &str, stderr: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut in_crate_list = false;
    for line in stdout.lines().chain(stderr.lines()) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            in_crate_list = false;
            continue;
        }
        if trimmed.ends_with(':') && trimmed.contains("unused dependencies") {
            in_crate_list = true;
            continue;
        }
        if (line.starts_with('\t') || line.starts_with("    "))
            && in_crate_list
            && !trimmed.starts_with("cargo machete")
        {
            findings.push(Finding {
                rule: "unused-dependency".to_owned(),
                severity: Severity::Error,
                file: Some("Cargo.toml".to_owned()),
                line: None,
                message: format!("Unused dependency detected: `{trimmed}`"),
                hint: Some(format!("Remove `{trimmed}` from Cargo.toml if unneeded.")),
            });
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unused_dependencies_from_machete_stdout() {
        let sample = "\
cargo machete found the following unused dependencies in ./Cargo.toml:
        serde_yaml
        lazy_static
";
        let findings = parse_machete_output(sample, "");
        assert_eq!(findings.len(), 2);
        assert!(findings[0].message.contains("serde_yaml"));
        assert!(findings[1].message.contains("lazy_static"));
    }
}
