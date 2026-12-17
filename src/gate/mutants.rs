//! Smart `cargo-mutants` orchestration targeting both tracked git diffs and untracked source files.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::config::GateConfig;
use crate::gate::mutants_parse::{self, MutantStats};
use crate::gate::{CheckResult, Finding, Severity};
use crate::runner;

/// Targets computed for a smart `cargo-mutants` run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MutationTargets {
    pub in_git: bool,
    pub diff_text: String,
    pub target_files: Vec<String>,
}

/// Run `cargo-mutants` using smart git diff + untracked-file targeting unless `all_mutants` is set.
pub fn run_mutants(root: &Path, config: &GateConfig, all_mutants: bool) -> Result<CheckResult> {
    if runner::command_exists("cargo", &["mutants", "--version"]).is_none() {
        return Ok(CheckResult::skipped(
            "mutants",
            "missing cargo-mutants",
            "cargo install --locked cargo-mutants",
        ));
    }

    let start = Instant::now();
    let scratch = create_scratch_dir()?;
    let result = run_mutants_in_scratch(root, config, all_mutants, &scratch, start);
    let _ = fs::remove_dir_all(&scratch);
    result
}

fn run_mutants_in_scratch(
    root: &Path,
    config: &GateConfig,
    all_mutants: bool,
    scratch: &Path,
    start: Instant,
) -> Result<CheckResult> {
    let mut combined = MutantStats::default();
    let mut errors = Vec::new();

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
        let targets = collect_targets(root, config)?;
        if !targets.in_git {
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
        } else {
            if targets.diff_text.trim().is_empty() && targets.target_files.is_empty() {
                let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
                return Ok(CheckResult::from_findings(
                    "mutants",
                    duration_ms,
                    "no modified or untracked Rust source files (use --all-mutants for full sweep)",
                    Vec::new(),
                ));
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

    if let Some(stats) = mutants_parse::parse_outcomes_dir(out_dir)? {
        combined.merge(stats);
        return Ok(());
    }

    // `cargo mutants` exits 0 when a diff touches no mutable functions (e.g., tests-only edits).
    if !out.success {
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
    Ok(())
}

/// Collect tracked `.rs` git diff and untracked `src/**/*.rs` files.
pub fn collect_targets(root: &Path, config: &GateConfig) -> Result<MutationTargets> {
    let Ok(inside) = runner::run_cmd("git", &["rev-parse", "--is-inside-work-tree"], root) else {
        return Ok(MutationTargets::default());
    };
    if !inside.success || inside.stdout.trim() != "true" {
        return Ok(MutationTargets::default());
    }

    let has_head = runner::run_cmd("git", &["rev-parse", "--verify", "HEAD"], root)
        .map(|o| o.success)
        .unwrap_or(false);

    let mut diff_text = String::new();
    let mut files = BTreeSet::new();

    if let Some(base_ref) = &config.mutants.base_ref {
        let out = runner::run_cmd("git", &["diff", base_ref, "--", "*.rs"], root)?;
        if out.success {
            diff_text = out.stdout;
        }
    } else if has_head {
        let out = runner::run_cmd("git", &["diff", "HEAD", "--", "*.rs"], root)?;
        if out.success {
            diff_text = out.stdout;
        }
    } else {
        let staged = runner::run_cmd("git", &["ls-files", "--", "*.rs"], root)?;
        if staged.success {
            for line in staged.stdout.lines().map(str::trim) {
                if is_mutable_src_path(line, &config.mutants.exclude) {
                    files.insert(line.to_owned());
                }
            }
        }
    }

    let untracked = runner::run_cmd(
        "git",
        &["ls-files", "--others", "--exclude-standard", "--", "*.rs"],
        root,
    )?;
    if untracked.success {
        for line in untracked.stdout.lines().map(str::trim) {
            if is_mutable_src_path(line, &config.mutants.exclude) {
                files.insert(line.to_owned());
            }
        }
    }

    Ok(MutationTargets {
        in_git: true,
        diff_text,
        target_files: files.into_iter().collect(),
    })
}

fn is_mutable_src_path(rel_path: &str, excludes: &[String]) -> bool {
    if rel_path.is_empty() {
        return false;
    }
    let is_src = rel_path.starts_with("src/") || rel_path.contains("/src/");
    if !is_src {
        return false;
    }
    !excludes.iter().any(|ex| ex == rel_path)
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

    #[test]
    fn collects_untracked_greenfield_src_files_and_respects_excludes() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rust-gate-mtargets-{nanos}"));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("tests")).unwrap();

        runner::run_cmd("git", &["init", "-b", "main"], &dir).unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(
            dir.join("src/math.rs"),
            "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
        )
        .unwrap();
        fs::write(dir.join("tests/smoke.rs"), "#[test] fn ok() {}\n").unwrap();

        let mut cfg = GateConfig::default();
        cfg.mutants.exclude = vec!["src/main.rs".to_owned()];

        let targets = collect_targets(&dir, &cfg).unwrap();
        assert!(targets.in_git);
        assert_eq!(targets.target_files, vec!["src/math.rs".to_owned()]);
        let _ = fs::remove_dir_all(&dir);
    }
}
