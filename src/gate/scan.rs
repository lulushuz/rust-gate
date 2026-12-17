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
            ContractMismatch::ConfigModified { path, .. } => Finding {
                rule: "config-tampered".to_owned(),
                severity: Severity::Error,
                file: Some(path),
                line: None,
                message: "Protected gate config hash mismatch with contracts.lock".to_owned(),
                hint: Some(
                    "Revert unauthorized gate config edits or ask a human to run `rust-gate lock`."
                        .to_owned(),
                ),
            },
            ContractMismatch::ConfigDeleted { path } => Finding {
                rule: "config-deleted".to_owned(),
                severity: Severity::Error,
                file: Some(path),
                line: None,
                message: "Protected gate config was deleted".to_owned(),
                hint: Some("Restore the config file or ask a human to run `rust-gate lock`.".to_owned()),
            },
            ContractMismatch::ConfigUnlocked { path } => Finding {
                rule: "config-unlocked".to_owned(),
                severity: Severity::Error,
                file: Some(path),
                line: None,
                message: "Protected gate config is not recorded in contracts.lock".to_owned(),
                hint: Some("Ask a human to review and run `rust-gate lock`.".to_owned()),
            },
            ContractMismatch::SymlinkForbidden { path } => Finding {
                rule: "contract-symlink-forbidden".to_owned(),
                severity: Severity::Error,
                file: Some(path),
                line: None,
                message: "Symlinks are forbidden for contracts and protected gate configs".to_owned(),
                hint: Some("Replace the symlink with a regular file.".to_owned()),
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
    let lines: Vec<&str> = content.lines().collect();
    let mut state = LexState::default();
    let mut parsed = Vec::with_capacity(lines.len());
    for raw in &lines {
        parsed.push(lex_rust_line(raw, &mut state));
    }

    for (idx, (code, comment)) in parsed.iter().enumerate() {
        if !has_ignore_attr(code) {
            continue;
        }
        let justified_here = comment.contains(marker);
        let justified_above = has_marker_in_item_header(&lines, &parsed, idx, marker);
        if !justified_here && !justified_above {
            findings.push(Finding {
                rule: "unjustified-ignore".to_owned(),
                severity: Severity::Error,
                file: Some(rel_path.to_owned()),
                line: Some(idx + 1),
                message: format!(
                    "`#[ignore]` used without `{marker} <reason>` justification comment"
                ),
                hint: Some(format!(
                    "Remove `#[ignore]` and fix the test, or document approval with `// {marker} <reason>`."
                )),
            });
        }
    }
}

fn has_marker_in_item_header(
    raw_lines: &[&str],
    parsed: &[(String, String)],
    idx: usize,
    marker: &str,
) -> bool {
    let mut j = idx;
    while j > 0 {
        j -= 1;
        let trimmed_raw = raw_lines[j].trim();
        if trimmed_raw.is_empty() {
            continue;
        }
        let (code, comment) = &parsed[j];
        if comment.contains(marker) {
            return true;
        }
        let trimmed_code = code.trim();
        if trimmed_code.is_empty() || trimmed_code.starts_with("#[") {
            continue;
        }
        break;
    }
    false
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::init;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_init_crate(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rust-gate-scan-{label}-{nanos}"));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        init::run_init(&dir, false).unwrap();
        dir
    }

    #[test]
    fn clean_project_passes_scan_even_with_ignore_in_comments_and_strings() {
        let dir = temp_init_crate("clean");
        fs::write(
            dir.join("src/lib.rs"),
            "// #[ignore] in comment\npub fn sample() -> &'static str { \"#[ignore]\" }\n",
        )
        .unwrap();
        let cfg = GateConfig::load(&dir).unwrap();
        let res = run_scan(&dir, &cfg).unwrap();
        assert_eq!(
            res.status,
            CheckStatus::Pass,
            "findings: {:?}",
            res.findings
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_catches_tampered_contract_weakened_lints_unjustified_ignore_and_bloat() {
        let dir = temp_init_crate("violations");
        fs::create_dir_all(dir.join("tests/contracts")).unwrap();
        fs::write(dir.join("tests/contracts/c.rs"), "#[test] fn ok() {}\n").unwrap();
        let mut cfg = GateConfig::load(&dir).unwrap();
        lock::write_lockfile(&dir, &cfg).unwrap();

        // 1. Tamper contract
        fs::write(
            dir.join("tests/contracts/c.rs"),
            "#[test] fn tampered() {}\n",
        )
        .unwrap();
        // 2. Weaken Cargo.toml lints
        let manifest = fs::read_to_string(dir.join("Cargo.toml"))
            .unwrap()
            .replace("unwrap_used = \"deny\"", "unwrap_used = \"allow\"");
        fs::write(dir.join("Cargo.toml"), manifest).unwrap();
        // 3. Add unjustified #[ignore] and justified #[ignore]
        fs::create_dir_all(dir.join("tests")).unwrap();
        fs::write(
            dir.join("tests/t.rs"),
            "#[test]\n#[ignore]\nfn bad() {}\n// gate-allow: needs docker\n#[test]\n#[ignore]\nfn ok() {}\n",
        )
        .unwrap();
        // 4. Add bloated file (using lower thresholds for fast test)
        cfg.files.warn_lines = 5;
        cfg.files.fail_lines = 10;
        let big = "pub fn x() {}\n".repeat(12);
        fs::write(dir.join("src/big.rs"), &big).unwrap();
        fs::write(dir.join("src/exempt_big.rs"), &big).unwrap();
        cfg.files.exempt = vec!["src/exempt_*".to_owned()];

        let res = run_scan(&dir, &cfg).unwrap();
        assert_eq!(res.status, CheckStatus::Fail);
        let rules: Vec<&str> = res.findings.iter().map(|f| f.rule.as_str()).collect();
        assert!(rules.contains(&"contract-modified"), "{rules:?}");
        assert!(rules.contains(&"lints-weakened"), "{rules:?}");
        assert!(rules.contains(&"file-too-long"), "{rules:?}");
        assert_eq!(
            res.findings
                .iter()
                .filter(|f| f.rule == "unjustified-ignore")
                .count(),
            1
        );
        assert!(
            !res.findings
                .iter()
                .any(|f| f.file.as_deref() == Some("src/exempt_big.rs"))
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
