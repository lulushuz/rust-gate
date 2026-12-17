//! Zero-compile anti-cheat and source-bloat scanner (`rust-gate scan`).

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result};
use walkdir::WalkDir;

use crate::config::GateConfig;
use crate::gate::rust_lex::{LexState, lex_rust_line};
use crate::gate::{CheckResult, CheckStatus, Finding, Severity, lints_guard};
use crate::lock::{self, ContractMismatch};

/// Run all zero-compile anti-cheat checks and return a `CheckResult`.
pub fn run_scan(root: &Path, config: &GateConfig) -> Result<CheckResult> {
    let start = Instant::now();
    let mut findings = Vec::new();

    check_contracts(root, config, &mut findings)?;
    findings.extend(lints_guard::check_manifest_lints(root, config));
    check_rs_files(root, config, &mut findings)?;

    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(CheckResult::from_findings(
        "scan",
        duration_ms,
        "contracts, lints, ignores, and file sizes clean",
        findings,
    ))
}

fn check_contracts(root: &Path, config: &GateConfig, findings: &mut Vec<Finding>) -> Result<()> {
    for mismatch in lock::verify_lockfile(root, config)? {
        let finding = match mismatch {
            ContractMismatch::MissingLockfile {
                lockfile,
                file_count,
            } => Finding {
                rule: "contract-lock-missing".to_owned(),
                severity: Severity::Error,
                file: Some(lockfile.clone()),
                line: None,
                message: format!(
                    "{file_count} contract file(s) exist in `{}` without `{lockfile}`",
                    config.contracts.dir
                ),
                hint: Some("Ask a human to run `rust-gate lock`.".to_owned()),
            },
            ContractMismatch::Modified { path, .. } => Finding {
                rule: "contract-modified".to_owned(),
                severity: Severity::Error,
                file: Some(path),
                line: None,
                message: "Contract file hash mismatch with contracts.lock".to_owned(),
                hint: Some(
                    "Revert changes to locked contract tests and fix src/, or ask a human to run `rust-gate lock`."
                        .to_owned(),
                ),
            },
            ContractMismatch::Deleted { path } => Finding {
                rule: "contract-deleted".to_owned(),
                severity: Severity::Error,
                file: Some(path),
                line: None,
                message: "Locked contract file was deleted".to_owned(),
                hint: Some(
                    "Restore the contract file or ask a human to run `rust-gate lock`.".to_owned(),
                ),
            },
            ContractMismatch::Unlocked { path } => Finding {
                rule: "contract-unlocked".to_owned(),
                severity: Severity::Error,
                file: Some(path),
                line: None,
                message: "New contract file is not recorded in contracts.lock".to_owned(),
                hint: Some("Ask a human to review and run `rust-gate lock`.".to_owned()),
            },
        };
        findings.push(finding);
    }
    Ok(())
}

fn check_rs_files(root: &Path, config: &GateConfig, findings: &mut Vec<Finding>) -> Result<()> {
    let walker = WalkDir::new(root)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| !is_ignored_dir(root, entry.path()));

    for entry in walker {
        let entry = entry.with_context(|| format!("failed to walk {}", root.display()))?;
        if !entry.file_type().is_file() {
            continue;
        }
        if entry.path().extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }

        let rel = entry
            .path()
            .strip_prefix(root)
            .with_context(|| format!("failed to strip prefix {}", root.display()))?;
        let rel_str = normalize_rel(rel);

        let content = fs::read_to_string(entry.path())
            .with_context(|| format!("failed to read {}", entry.path().display()))?;

        if config.scan.forbid_unjustified_ignore
            && (rel_str.starts_with("src/")
                || rel_str.starts_with("tests/")
                || rel_str.contains("/src/")
                || rel_str.contains("/tests/"))
        {
            scan_unjustified_ignores(&rel_str, &content, &config.scan.ignore_marker, findings);
        }

        let is_src_file = rel_str.starts_with("src/") || rel_str.contains("/src/");
        if is_src_file && !is_exempt(&rel_str, &config.files.exempt) {
            check_line_limit(&rel_str, &content, config, findings);
        }
    }

    Ok(())
}

fn check_line_limit(
    rel_str: &str,
    content: &str,
    config: &GateConfig,
    findings: &mut Vec<Finding>,
) {
    let lines = content.lines().count();
    if lines > config.files.fail_lines {
        findings.push(Finding {
            rule: "file-too-long".to_owned(),
            severity: Severity::Error,
            file: Some(rel_str.to_owned()),
            line: Some(lines),
            message: format!(
                "Source file has {lines} lines (fail threshold: {})",
                config.files.fail_lines
            ),
            hint: Some("Split this file into focused modules under 400 lines.".to_owned()),
        });
    } else if lines > config.files.warn_lines {
        findings.push(Finding {
            rule: "file-bloat-warning".to_owned(),
            severity: Severity::Warning,
            file: Some(rel_str.to_owned()),
            line: Some(lines),
            message: format!(
                "Source file has {lines} lines (warn threshold: {})",
                config.files.warn_lines
            ),
            hint: Some("Consider splitting before reaching the 600-line hard limit.".to_owned()),
        });
    }
}

fn is_ignored_dir(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    let Some(first) = rel.components().next() else {
        return false;
    };
    let name = first.as_os_str().to_string_lossy();
    if matches!(
        name.as_ref(),
        "target" | ".git" | ".rust-gate" | "mutants.out" | "repos"
    ) {
        return true;
    }
    let rel_str = normalize_rel(rel);
    rel_str == "tests/fixtures" || rel_str.starts_with("tests/fixtures/")
}

fn is_exempt(rel_path: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|pat| {
        if let Some(prefix) = pat.strip_suffix('*') {
            rel_path.starts_with(prefix)
        } else if let Some(suffix) = pat.strip_prefix('*') {
            rel_path.ends_with(suffix)
        } else {
            rel_path == pat
        }
    })
}

fn scan_unjustified_ignores(
    rel_path: &str,
    content: &str,
    marker: &str,
    findings: &mut Vec<Finding>,
) {
    let mut state = LexState::default();
    let mut prev_non_empty_line = String::new();

    for (idx, raw_line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let (code, comment) = lex_rust_line(raw_line, &mut state);

        if has_ignore_attr(&code) {
            let justified_here = comment.contains(marker);
            let justified_prev = prev_non_empty_line.contains(marker);
            if !justified_here && !justified_prev {
                findings.push(Finding {
                    rule: "unjustified-ignore".to_owned(),
                    severity: Severity::Error,
                    file: Some(rel_path.to_owned()),
                    line: Some(line_no),
                    message: format!(
                        "`#[ignore]` used without `{marker} <reason>` justification comment"
                    ),
                    hint: Some(format!(
                        "Remove `#[ignore]` and fix the test, or document approval with `// {marker} <reason>`."
                    )),
                });
            }
        }

        if !raw_line.trim().is_empty() {
            raw_line.clone_into(&mut prev_non_empty_line);
        }
    }
}

fn has_ignore_attr(code: &str) -> bool {
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    compact.contains("#[ignore]") || compact.contains("#[ignore=")
}

fn normalize_rel(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Format a human-readable summary for standalone `rust-gate scan`.
pub fn render_human(result: &CheckResult) -> String {
    let mut out = String::new();
    let label = match result.status {
        CheckStatus::Pass => "PASS",
        CheckStatus::Warn => "WARN",
        CheckStatus::Fail => "FAIL",
        CheckStatus::Skipped => "SKIPPED",
    };
    let _ = writeln!(
        out,
        "rust-gate scan: {label} ({}) [{}ms]",
        result.summary, result.duration_ms
    );
    for f in &result.findings {
        let loc = match (&f.file, f.line) {
            (Some(file), Some(line)) => format!("{file}:{line}"),
            (Some(file), None) => file.clone(),
            _ => "-".to_owned(),
        };
        let sev = match f.severity {
            Severity::Error => "error",
            Severity::Warning => "warn",
            Severity::Info => "info",
        };
        let _ = writeln!(out, "  [{}] {sev} ({loc}): {}", f.rule, f.message);
        if let Some(hint) = &f.hint {
            let _ = writeln!(out, "      hint: {hint}");
        }
    }
    out
}
