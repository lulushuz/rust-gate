//! Smart `cargo-mutants` orchestration targeting both tracked git diffs and untracked source files.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::config::GateConfig;
use crate::gate::mutants_parse::{self, MutantStats};
pub use crate::gate::mutants_targets::{
    MutationTargets, collect_targets, collect_targets_with_base,
};
use crate::gate::{CheckResult, Finding, Severity};
use crate::runner;

/// Run `cargo-mutants` using smart git diff + untracked-file targeting unless `all_mutants` is set.
pub fn run_mutants(
    root: &Path,
    config: &GateConfig,
    all_mutants: bool,
    cli_base_ref: Option<&str>,
) -> Result<CheckResult> {
    if runner::command_exists("cargo", &["mutants", "--version"]).is_none() {
        return Ok(CheckResult::skipped(
            "mutants",
            "missing cargo-mutants",
            "cargo install --locked cargo-mutants",
        ));
    }

    let start = Instant::now();
    let scratch = create_scratch_dir()?;
    let result = run_mutants_in_scratch(root, config, all_mutants, cli_base_ref, &scratch, start);
    let _ = fs::remove_dir_all(&scratch);
    result
}

fn run_mutants_in_scratch(
    root: &Path,
    config: &GateConfig,
    all_mutants: bool,
    cli_base_ref: Option<&str>,
    scratch: &Path,
    start: Instant,
) -> Result<CheckResult> {
    let mut combined = MutantStats::default();
    let mut errors = Vec::new();
    let effective_base = cli_base_ref.or(config.mutants.base_ref.as_deref());

    if all_mutants {
        let out_dir = scratch.join("all");
        run_mutants_pass(
            root,
            config,
            &out_dir,
            None,
            &[],
            &mut combined,
            &mut errors,
        )?;
    } else {
        let targets = collect_targets_with_base(root, config, effective_base)?;
        if let Some(ref_err) = targets.base_ref_error {
            let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
            return Ok(CheckResult::from_findings(
                "mutants",
                duration_ms,
                "invalid base ref",
                vec![Finding {
                    rule: "mutants-invalid-base-ref".to_owned(),
                    severity: Severity::Error,
                    file: None,
                    line: None,
                    message: ref_err,
                    hint: Some(
                        "Pass a valid git ref to `--base-ref <ref>` or fix `[mutants].base_ref` in rust-gate.toml."
                            .to_owned(),
                    ),
                }],
            ));
        }

        if targets.in_git {
            if targets.diff_text.trim().is_empty() && targets.target_files.is_empty() {
                let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
                return Ok(zero_targets_warning(duration_ms, effective_base));
            }
            if !targets.diff_text.trim().is_empty() {
                let diff_path = scratch.join("tracked.diff");
                fs::write(&diff_path, &targets.diff_text)
                    .with_context(|| format!("failed to write {}", diff_path.display()))?;
                let out_dir = scratch.join("diff");
                run_mutants_pass(
                    root,
                    config,
                    &out_dir,
                    Some(&diff_path),
                    &[],
                    &mut combined,
                    &mut errors,
                )?;
            }
            if !targets.target_files.is_empty() {
                let out_dir = scratch.join("files");
                run_mutants_pass(
                    root,
                    config,
                    &out_dir,
                    None,
                    &targets.target_files,
                    &mut combined,
                    &mut errors,
                )?;
            }
        } else {
            let out_dir = scratch.join("nogit");
            run_mutants_pass(
                root,
                config,
                &out_dir,
                None,
                &[],
                &mut combined,
                &mut errors,
            )?;
        }
    }

    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut findings = combined.findings.clone();
    findings.extend(errors);

    let pass_summary = if combined.caught + combined.unviable == 0 && findings.is_empty() {
        "0 mutants in targeted changes".to_owned()
    } else {
        combined.summary_line()
    };

    let mut check = CheckResult::from_findings("mutants", duration_ms, pass_summary, findings);
    if !combined.findings.is_empty() {
        check.summary = combined.summary_line();
    }
    Ok(check)
}

fn zero_targets_warning(duration_ms: u64, base_ref: Option<&str>) -> CheckResult {
    let msg = match base_ref {
        Some(base) => format!("0 mutants ran: no Rust source changes detected against `{base}`"),
        None => "0 mutants ran because the working tree has no uncommitted Rust changes".to_owned(),
    };
    CheckResult::from_findings(
        "mutants",
        duration_ms,
        "ok",
        vec![Finding {
            rule: "mutants-zero-targets".to_owned(),
            severity: Severity::Warning,
            file: None,
            line: None,
            message: msg,
            hint: Some(
                "Pass `--all-mutants` or `--base-ref <ref>` (e.g. `origin/main`) before final shipping or CI."
                    .to_owned(),
            ),
        }],
    )
}

fn run_mutants_pass(
    root: &Path,
    config: &GateConfig,
    out_dir: &Path,
    diff_path: Option<&Path>,
    files: &[String],
    combined: &mut MutantStats,
    errors: &mut Vec<Finding>,
) -> Result<()> {
    fs::create_dir_all(out_dir)
        .with_context(|| format!("failed to create {}", out_dir.display()))?;

    let mut owned_args = vec![
        "mutants".to_owned(),
        "--no-shuffle".to_owned(),
        "--output".to_owned(),
        out_dir.to_string_lossy().into_owned(),
    ];
    if let Some(secs) = config.mutants.timeout_secs {
        owned_args.push("--timeout".to_owned());
        owned_args.push(secs.to_string());
    }
    for ex in &config.mutants.exclude {
        owned_args.push("--exclude".to_owned());
        owned_args.push(ex.clone());
    }
    if let Some(diff) = diff_path {
        owned_args.push("--in-diff".to_owned());
        owned_args.push(diff.to_string_lossy().into_owned());
    }
    for file in files {
        owned_args.push("--file".to_owned());
        owned_args.push(file.clone());
    }

    let arg_refs: Vec<&str> = owned_args.iter().map(String::as_str).collect();
    let out = runner::run_cmd("cargo", &arg_refs, root)?;

    let parsed = mutants_parse::parse_outcomes_dir(out_dir)?;
    record_pass_result(parsed, &out, combined, errors);
    Ok(())
}

fn record_pass_result(
    parsed: Option<MutantStats>,
    out: &runner::CmdOutput,
    combined: &mut MutantStats,
    errors: &mut Vec<Finding>,
) {
    let has_findings = if let Some(stats) = parsed {
        let found = !stats.findings.is_empty();
        combined.merge(stats);
        found
    } else {
        false
    };

    if !out.success && !has_findings {
        let msg = out
            .stderr
            .lines()
            .chain(out.stdout.lines())
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("cargo mutants execution failed")
            .to_owned();
        errors.push(Finding {
            rule: "mutants-error".to_owned(),
            severity: Severity::Error,
            file: None,
            line: None,
            message: msg,
            hint: Some(
                "Ensure `cargo test` passes baseline before running `rust-gate deep`.".to_owned(),
            ),
        });
    }
}

fn create_scratch_dir() -> Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir =
        std::env::temp_dir().join(format!("rust-gate-mutants-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir)
        .with_context(|| format!("failed to create scratch directory {}", dir.display()))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gate::CheckStatus;

    #[test]
    fn zero_targets_emits_explicit_warning_instead_of_silent_pass() {
        let res = zero_targets_warning(5, None);
        assert_eq!(res.status, CheckStatus::Warn);
        assert_eq!(res.findings.len(), 1);
        assert_eq!(res.findings[0].rule, "mutants-zero-targets");
        assert!(
            res.findings[0]
                .hint
                .as_deref()
                .unwrap()
                .contains("--all-mutants")
        );
    }

    #[test]
    fn record_pass_result_reports_nonzero_exit_without_findings_and_avoids_duplicates() {
        let ok_out = runner::CmdOutput {
            status_code: Some(0),
            success: true,
            stdout: String::new(),
            stderr: String::new(),
            duration_ms: 1,
        };
        let mut combined_ok = MutantStats::default();
        let mut errors_ok = Vec::new();
        record_pass_result(
            Some(MutantStats {
                caught: 2,
                ..MutantStats::default()
            }),
            &ok_out,
            &mut combined_ok,
            &mut errors_ok,
        );
        assert_eq!(combined_ok.caught, 2);
        assert_eq!(errors_ok, Vec::new());

        let fail_out = runner::CmdOutput {
            status_code: Some(1),
            success: false,
            stdout: String::new(),
            stderr: "baseline build failed".to_owned(),
            duration_ms: 1,
        };
        let mut combined_empty = MutantStats::default();
        let mut errors_empty = Vec::new();
        record_pass_result(
            Some(MutantStats::default()),
            &fail_out,
            &mut combined_empty,
            &mut errors_empty,
        );
        assert_eq!(errors_empty.len(), 1);
        assert_eq!(errors_empty[0].rule, "mutants-error");
        assert_eq!(errors_empty[0].message, "baseline build failed");

        let mut combined_finding = MutantStats::default();
        let mut errors_finding = Vec::new();
        record_pass_result(
            Some(MutantStats {
                findings: vec![Finding {
                    rule: "mutants-baseline-failed".to_owned(),
                    severity: Severity::Error,
                    file: None,
                    line: None,
                    message: "baseline failed".to_owned(),
                    hint: None,
                }],
                ..MutantStats::default()
            }),
            &fail_out,
            &mut combined_finding,
            &mut errors_finding,
        );
        assert_eq!(combined_finding.findings.len(), 1);
        assert_eq!(errors_finding, Vec::new());

        let quiet_fail = runner::CmdOutput {
            status_code: Some(1),
            success: false,
            stdout: String::new(),
            stderr: String::new(),
            duration_ms: 1,
        };
        let mut combined_none = MutantStats::default();
        let mut errors_none = Vec::new();
        record_pass_result(None, &quiet_fail, &mut combined_none, &mut errors_none);
        assert_eq!(errors_none.len(), 1);
        assert_eq!(errors_none[0].rule, "mutants-error");
        assert_eq!(errors_none[0].message, "cargo mutants execution failed");
    }
}
