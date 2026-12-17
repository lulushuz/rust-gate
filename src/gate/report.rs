//! Bounded `GateReport` builder, next-action generator, and human renderer.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::config::GateConfig;
use crate::gate::{CheckResult, CheckStatus, GateStatus, Severity, stall};

/// Counts of check outcomes across a gate run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateSummary {
    pub passed: usize,
    pub warned: usize,
    pub failed: usize,
    pub skipped: usize,
}

/// Complete report emitted by `rust-gate check` and `rust-gate deep`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateReport {
    pub status: GateStatus,
    pub mode: String,
    pub strict: bool,
    pub summary: GateSummary,
    pub checks: Vec<CheckResult>,
    pub stall_detected: bool,
    pub consecutive_same_failures: usize,
    pub next: String,
}

/// Truncate findings, evaluate strictness, update stall state, and compute `next`.
pub fn finalize_report(
    root: &Path,
    config: &GateConfig,
    mode: &str,
    strict: bool,
    mut checks: Vec<CheckResult>,
) -> Result<GateReport> {
    let limit = config.gate.max_findings_per_check.max(1);
    for check in &mut checks {
        check.findings.sort_by_key(|f| match f.severity {
            Severity::Error => 0u8,
            Severity::Warning => 1,
            Severity::Info => 2,
        });
        if check.findings.len() > limit {
            check.truncated = check.findings.len() - limit;
            check.findings.truncate(limit);
        }
    }

    let summary = GateSummary {
        passed: checks
            .iter()
            .filter(|c| c.status == CheckStatus::Pass)
            .count(),
        warned: checks
            .iter()
            .filter(|c| c.status == CheckStatus::Warn)
            .count(),
        failed: checks
            .iter()
            .filter(|c| c.status == CheckStatus::Fail)
            .count(),
        skipped: checks
            .iter()
            .filter(|c| c.status == CheckStatus::Skipped)
            .count(),
    };

    let status = if summary.failed > 0 || (strict && summary.skipped > 0) {
        GateStatus::Fail
    } else {
        GateStatus::Pass
    };

    let (stall_detected, consecutive_same_failures) =
        stall::update_stall(root, config, mode, strict, status, &checks)?;

    let next = build_next_action(
        mode,
        strict,
        status,
        &summary,
        &checks,
        stall_detected,
        consecutive_same_failures,
    );

    Ok(GateReport {
        status,
        mode: mode.to_owned(),
        strict,
        summary,
        checks,
        stall_detected,
        consecutive_same_failures,
        next,
    })
}

fn build_next_action(
    mode: &str,
    strict: bool,
    status: GateStatus,
    summary: &GateSummary,
    checks: &[CheckResult],
    stall_detected: bool,
    consecutive: usize,
) -> String {
    if stall_detected {
        let focus = checks
            .iter()
            .find(|c| c.status == CheckStatus::Fail || (strict && c.status == CheckStatus::Skipped))
            .map_or_else(
                || "repeated gate failure".to_owned(),
                |c| format!("`{}` ({})", c.name, c.summary),
            );
        return format!(
            "STALL DETECTED: Same failure repeated {consecutive} times. Stop editing and ask the user for guidance on {focus}."
        );
    }

    if let Some(fail) = checks.iter().find(|c| c.status == CheckStatus::Fail) {
        if let Some(first) = fail
            .findings
            .iter()
            .find(|f| f.severity == crate::gate::Severity::Error)
            .or_else(|| fail.findings.first())
        {
            let loc = match (&first.file, first.line) {
                (Some(f), Some(l)) => format!("{f}:{l}: "),
                (Some(f), None) => format!("{f}: "),
                _ => String::new(),
            };
            let hint = first
                .hint
                .as_deref()
                .map(|h| format!(" ({h})"))
                .unwrap_or_default();
            return format!(
                "Fix [{}] {loc}{}{hint}, then re-run `rust-gate {mode} --json`.",
                fail.name, first.message
            );
        }
        return format!(
            "Fix `{}` ({}) and re-run `rust-gate {mode} --json`.",
            fail.name, fail.summary
        );
    }

    if strict && let Some(skipped) = checks.iter().find(|c| c.status == CheckStatus::Skipped) {
        let install = skipped
            .install_hint
            .as_deref()
            .unwrap_or("install the missing tool");
        return format!(
            "Strict mode failed because `{}` was skipped ({}). Install via `{install}` and re-run `rust-gate {mode} --strict --json`.",
            skipped.name, skipped.summary
        );
    }

    if status == GateStatus::Pass {
        if mode == "check" {
            return if summary.warned > 0 {
                format!(
                    "Fast gate passed with {} warning(s). Review warnings and run `rust-gate deep --json` before finishing.",
                    summary.warned
                )
            } else {
                "Fast gate passed. Run `rust-gate deep --json` before reporting done.".to_owned()
            };
        }
        return if summary.warned > 0 || summary.skipped > 0 {
            format!(
                "Deep gate passed ({} warning(s), {} skipped). Review skipped/warning items before shipping.",
                summary.warned, summary.skipped
            )
        } else {
            "All deep gate checks passed. Ready to ship.".to_owned()
        };
    }

    format!("Re-run `rust-gate {mode} --json`.")
}

/// Format a concise human-readable report for terminal use.
pub fn render_report_human(report: &GateReport) -> String {
    let mut out = String::new();
    let verdict = match report.status {
        GateStatus::Pass => "PASS",
        GateStatus::Fail => "FAIL",
    };
    let _ = writeln!(
        out,
        "rust-gate {}: {verdict} (pass: {}, warn: {}, fail: {}, skipped: {})",
        report.mode,
        report.summary.passed,
        report.summary.warned,
        report.summary.failed,
        report.summary.skipped
    );

    for check in &report.checks {
        let tag = match check.status {
            CheckStatus::Pass => "PASS",
            CheckStatus::Warn => "WARN",
            CheckStatus::Fail => "FAIL",
            CheckStatus::Skipped => "SKIP",
        };
        let _ = writeln!(
            out,
            "  [{tag:<4}] {:<12} {} [{}ms]",
            check.name, check.summary, check.duration_ms
        );
        if let Some(hint) = &check.install_hint {
            let _ = writeln!(out, "         install: {hint}");
        }
        for f in &check.findings {
            let loc = match (&f.file, f.line) {
                (Some(file), Some(line)) => format!("{file}:{line}"),
                (Some(file), None) => file.clone(),
                _ => "-".to_owned(),
            };
            let _ = writeln!(out, "         - [{}] ({loc}) {}", f.rule, f.message);
        }
        if check.truncated > 0 {
            let _ = writeln!(
                out,
                "         ... {} more finding(s) truncated",
                check.truncated
            );
        }
    }

    if report.stall_detected {
        let _ = writeln!(
            out,
            "\nSTALL DETECTED ({} consecutive identical failures).",
            report.consecutive_same_failures
        );
    }
    let _ = writeln!(out, "\nNext: {}", report.next);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gate::{Finding, Severity};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rust-gate-report-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn truncates_findings_and_fails_skipped_in_strict_mode() {
        let dir = temp_dir("strict");
        let mut cfg = GateConfig::default();
        cfg.gate.max_findings_per_check = 2;

        let many: Vec<Finding> = (1..=5)
            .map(|i| Finding {
                rule: "r".to_owned(),
                severity: Severity::Warning,
                file: Some("src/lib.rs".to_owned()),
                line: Some(i),
                message: format!("w{i}"),
                hint: None,
            })
            .collect();

        let checks = vec![
            CheckResult::from_findings("scan", 5, "ok", many),
            CheckResult::skipped(
                "mutants",
                "missing cargo-mutants",
                "cargo install cargo-mutants",
            ),
        ];

        let non_strict = finalize_report(&dir, &cfg, "deep", false, checks.clone()).unwrap();
        assert_eq!(non_strict.status, GateStatus::Pass);
        assert_eq!(non_strict.checks[0].findings.len(), 2);
        assert_eq!(non_strict.checks[0].truncated, 3);
        assert_eq!(non_strict.summary.skipped, 1);

        let strict = finalize_report(&dir, &cfg, "deep", true, checks).unwrap();
        assert_eq!(strict.status, GateStatus::Fail);
        assert!(strict.next.contains("Strict mode failed"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prioritizes_errors_over_warnings_before_truncation() {
        let dir = temp_dir("severity_sort");
        let mut cfg = GateConfig::default();
        cfg.gate.max_findings_per_check = 5;

        let mut findings: Vec<Finding> = (1..=10)
            .map(|i| Finding {
                rule: "pedantic".to_owned(),
                severity: Severity::Warning,
                file: Some("src/lib.rs".to_owned()),
                line: Some(i),
                message: format!("warning {i}"),
                hint: None,
            })
            .collect();
        findings.push(Finding {
            rule: "E0308".to_owned(),
            severity: Severity::Error,
            file: Some("src/main.rs".to_owned()),
            line: Some(99),
            message: "mismatched types".to_owned(),
            hint: None,
        });

        let checks = vec![CheckResult::from_findings("clippy", 10, "ok", findings)];
        let report = finalize_report(&dir, &cfg, "check", false, checks).unwrap();
        assert_eq!(report.status, GateStatus::Fail);
        assert_eq!(report.checks[0].findings.len(), 5);
        assert_eq!(report.checks[0].truncated, 6);
        assert_eq!(report.checks[0].findings[0].severity, Severity::Error);
        assert_eq!(report.checks[0].findings[0].rule, "E0308");
        assert!(report.next.contains("mismatched types"));
        let _ = fs::remove_dir_all(&dir);
    }
}
