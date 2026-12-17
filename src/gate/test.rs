//! Test execution (`cargo-nextest` with `cargo test` fallback + doc-tests).

use std::fs;
use std::path::Path;

use anyhow::Result;

use crate::gate::{CheckResult, Finding, Severity};
use crate::runner;

/// Run unit/integration tests (via `nextest` or `cargo test`) and doc-tests.
pub fn run_tests(root: &Path) -> Result<CheckResult> {
    let use_nextest = runner::command_exists("cargo", &["nextest", "--version"]).is_some();
    let main_out = if use_nextest {
        runner::run_cmd(
            "cargo",
            &["nextest", "run", "--no-fail-fast", "--no-tests=pass"],
            root,
        )?
    } else {
        runner::run_cmd("cargo", &["test", "--all-targets"], root)?
    };

    let mut total_ms = main_out.duration_ms;
    let mut findings = Vec::new();
    if !main_out.success {
        findings.extend(parse_failed_tests(&main_out.stdout, &main_out.stderr));
        if findings.is_empty() {
            findings.push(fallback_failure(
                "test-runner-error",
                &main_out.stderr,
                &main_out.stdout,
                if use_nextest {
                    "cargo nextest run failed"
                } else {
                    "cargo test failed"
                },
            ));
        }
    }

    let mut ran_doctests = false;
    if has_library_target(root) {
        let doc_out = runner::run_cmd("cargo", &["test", "--doc"], root)?;
        total_ms = total_ms.saturating_add(doc_out.duration_ms);
        if doc_out.stderr.contains("no library targets found") {
            ran_doctests = false;
        } else {
            ran_doctests = true;
            if !doc_out.success {
                let doc_fails = parse_failed_tests(&doc_out.stdout, &doc_out.stderr);
                if doc_fails.is_empty() {
                    findings.push(fallback_failure(
                        "doctest-failed",
                        &doc_out.stderr,
                        &doc_out.stdout,
                        "cargo test --doc failed",
                    ));
                } else {
                    findings.extend(doc_fails);
                }
            }
        }
    }

    let summary = format_pass_summary(use_nextest, ran_doctests);
    Ok(CheckResult::from_findings(
        "test", total_ms, summary, findings,
    ))
}

fn format_pass_summary(use_nextest: bool, ran_doctests: bool) -> &'static str {
    match (use_nextest, ran_doctests) {
        (true, true) => "all tests and doc-tests passed (nextest)",
        (true, false) => "all tests passed (nextest)",
        (false, true) => "all tests and doc-tests passed (cargo test fallback)",
        (false, false) => "all tests passed (cargo test fallback)",
    }
}

fn has_library_target(root: &Path) -> bool {
    if root.join("src/lib.rs").exists() {
        return true;
    }
    let Ok(raw) = fs::read_to_string(root.join("Cargo.toml")) else {
        return false;
    };
    let Ok(doc) = toml::from_str::<toml::Value>(&raw) else {
        return false;
    };
    doc.get("lib").is_some() || doc.get("workspace").is_some()
}

/// Extract failing test names from `cargo nextest` or `cargo test` output.
pub fn parse_failed_tests(stdout: &str, stderr: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    for line in stdout.lines().chain(stderr.lines()) {
        let trimmed = line.trim();
        if let Some(name) =
            parse_cargo_test_fail_line(trimmed).or_else(|| parse_nextest_fail_line(trimmed))
        {
            findings.push(Finding {
                rule: "test-failed".to_owned(),
                severity: Severity::Error,
                file: None,
                line: None,
                message: format!("Test failed: `{name}`"),
                hint: Some(format!(
                    "Re-run `cargo test {name} -- --nocapture` to debug."
                )),
            });
        }
    }
    findings
}

fn parse_cargo_test_fail_line(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("test ")?;
    let name = rest.strip_suffix(" ... FAILED")?.trim();
    if name.is_empty() { None } else { Some(name) }
}

fn parse_nextest_fail_line(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("FAIL")?;
    let bracket_end = rest.find(']')?;
    let after = rest[bracket_end + 1..].trim();
    if after.is_empty() {
        return None;
    }
    Some(
        after
            .rsplit_once(char::is_whitespace)
            .map_or(after, |(_, test_name)| test_name.trim()),
    )
}

fn fallback_failure(rule: &str, stderr: &str, stdout: &str, default_msg: &str) -> Finding {
    let msg = stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or(default_msg)
        .to_owned();
    Finding {
        rule: rule.to_owned(),
        severity: Severity::Error,
        file: None,
        line: None,
        message: msg,
        hint: Some("Run `cargo test` to inspect the full failure output.".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_cargo_test_and_nextest_failures() {
        let cargo_out = "\
running 2 tests
test math::adds ... ok
test math::subtracts ... FAILED
";
        let nextest_out = "\
        PASS [   0.002s] demo math::adds
        FAIL [   0.004s] demo::tests math::subtracts
";
        let f1 = parse_failed_tests(cargo_out, "");
        assert_eq!(f1.len(), 1);
        assert!(f1[0].message.contains("math::subtracts"));

        let f2 = parse_failed_tests("", nextest_out);
        assert_eq!(f2.len(), 1);
        assert!(f2[0].message.contains("math::subtracts"));
        assert_eq!(
            f2[0].hint.as_deref(),
            Some("Re-run `cargo test math::subtracts -- --nocapture` to debug.")
        );
    }

    #[test]
    fn pass_summary_omits_doctests_when_bin_only() {
        assert_eq!(
            format_pass_summary(true, false),
            "all tests passed (nextest)"
        );
        assert_eq!(
            format_pass_summary(false, true),
            "all tests and doc-tests passed (cargo test fallback)"
        );
    }
}
