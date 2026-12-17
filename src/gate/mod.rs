//! Verification gate checks, shared diagnostic types, and report orchestration.

pub mod attr_scan;
pub mod clippy;
pub mod deny;
pub mod fmt;
pub mod lints_guard;
pub mod mutants;
pub mod mutants_parse;
pub mod mutants_targets;
pub mod optional;
pub mod report;
pub mod rust_lex;
pub mod scan;
pub mod stall;
pub mod test;
pub mod unsafe_miri;

pub use report::{GateReport, GateSummary, finalize_report, render_report_human};

use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::config::GateConfig;

/// Run the fast verification gate (`scan` -> `fmt` -> `clippy` -> `test`).
pub fn run_check(root: &Path, config: &GateConfig, strict: bool) -> Result<GateReport> {
    let checks = vec![
        scan::run_scan(root, config)?,
        fmt::run_fmt(root)?,
        clippy::run_clippy(root)?,
        test::run_tests(root)?,
    ];
    finalize_report(root, config, "check", strict, checks)
}

/// Run the deep verification gate (`check` + `deny` + `mutants` + `miri` + `machete`).
pub fn run_deep(
    root: &Path,
    config: &GateConfig,
    strict: bool,
    all_mutants: bool,
    base_ref: Option<&str>,
) -> Result<GateReport> {
    let scan_res = scan::run_scan(root, config)?;
    let fmt_res = fmt::run_fmt(root)?;
    let clippy_res = clippy::run_clippy(root)?;
    let test_res = test::run_tests(root)?;
    let deny_res = deny::run_deny(root)?;

    let baseline_broken =
        clippy_res.status == CheckStatus::Fail || test_res.status == CheckStatus::Fail;
    let mutants_res = if baseline_broken {
        CheckResult::from_findings(
            "mutants",
            0,
            "skipped",
            vec![Finding {
                rule: "mutants-blocked".to_owned(),
                severity: Severity::Error,
                file: None,
                line: None,
                message: "Mutation testing blocked because clippy/test baseline failed".to_owned(),
                hint: Some(
                    "Fix clippy and test failures first, then re-run `rust-gate deep --json`."
                        .to_owned(),
                ),
            }],
        )
    } else {
        mutants::run_mutants(root, config, all_mutants, base_ref)?
    };

    let miri_res = unsafe_miri::run_unsafe_miri(root)?;
    let machete_res = optional::run_machete(root)?;

    let checks = vec![
        scan_res,
        fmt_res,
        clippy_res,
        test_res,
        deny_res,
        mutants_res,
        miri_res,
        machete_res,
    ];
    finalize_report(root, config, "deep", strict, checks)
}

/// Overall gate verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateStatus {
    Pass,
    Fail,
}

/// Status of an individual verification check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
    Skipped,
}

/// Diagnostic severity level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// Actionable diagnostic finding produced by a gate check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub rule: String,
    pub severity: Severity,
    pub file: Option<String>,
    pub line: Option<usize>,
    pub message: String,
    pub hint: Option<String>,
}

/// Output of a single verification check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    pub name: String,
    pub status: CheckStatus,
    pub duration_ms: u64,
    pub summary: String,
    pub findings: Vec<Finding>,
    pub truncated: usize,
    pub install_hint: Option<String>,
}

impl CheckResult {
    /// Construct a `CheckResult` deriving status from findings when not skipped.
    pub fn from_findings(
        name: impl Into<String>,
        duration_ms: u64,
        pass_summary: impl Into<String>,
        findings: Vec<Finding>,
    ) -> Self {
        let has_error = findings.iter().any(|f| f.severity == Severity::Error);
        let has_warn = findings.iter().any(|f| f.severity == Severity::Warning);
        let status = if has_error {
            CheckStatus::Fail
        } else if has_warn {
            CheckStatus::Warn
        } else {
            CheckStatus::Pass
        };
        let summary = if findings.is_empty() {
            pass_summary.into()
        } else {
            let err_count = findings
                .iter()
                .filter(|f| f.severity == Severity::Error)
                .count();
            let warn_count = findings
                .iter()
                .filter(|f| f.severity == Severity::Warning)
                .count();
            format!("{err_count} error(s), {warn_count} warning(s)")
        };

        Self {
            name: name.into(),
            status,
            duration_ms,
            summary,
            findings,
            truncated: 0,
            install_hint: None,
        }
    }

    /// Construct a `Skipped` result with honest install instructions.
    pub fn skipped(
        name: impl Into<String>,
        reason: impl Into<String>,
        install_hint: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            status: CheckStatus::Skipped,
            duration_ms: 0,
            summary: reason.into(),
            findings: Vec::new(),
            truncated: 0,
            install_hint: Some(install_hint.into()),
        }
    }
}
