//! Git diff and untracked source-file target discovery for `cargo-mutants`.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::Result;

use crate::config::GateConfig;
use crate::runner;

/// Targets computed for a smart `cargo-mutants` run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MutationTargets {
    pub in_git: bool,
    pub diff_text: String,
    pub target_files: Vec<String>,
    pub base_ref_error: Option<String>,
}

/// Collect tracked `.rs` git diff and untracked `src/**/*.rs` files using configured `base_ref`.
pub fn collect_targets(root: &Path, config: &GateConfig) -> Result<MutationTargets> {
    collect_targets_with_base(root, config, config.mutants.base_ref.as_deref())
}

/// Collect tracked `.rs` git diff and untracked `src/**/*.rs` files against an optional `base_ref`.
pub fn collect_targets_with_base(
    root: &Path,
    config: &GateConfig,
    base_ref: Option<&str>,
) -> Result<MutationTargets> {
    let Ok(inside) = runner::run_cmd("git", &["rev-parse", "--is-inside-work-tree"], root) else {
        return Ok(MutationTargets::default());
    };
    if !inside.success || inside.stdout.trim() != "true" {
        return Ok(MutationTargets::default());
    }

    let has_head =
        runner::run_cmd("git", &["rev-parse", "--verify", "HEAD"], root).is_ok_and(|o| o.success);

    let mut diff_text = String::new();
    let mut files = BTreeSet::new();
    let mut base_ref_error = None;

    if let Some(base) = base_ref {
        let diff_base = resolve_diff_base(root, base, has_head)?;
        let out = runner::run_cmd("git", &["diff", &diff_base, "--", "*.rs"], root)?;
        if out.success {
            diff_text = out.stdout;
        } else {
            let reason = out
                .stderr
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("unknown git diff error");
            base_ref_error = Some(format!("git diff against `{base}` failed: {reason}"));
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
        base_ref_error,
    })
}

fn resolve_diff_base(root: &Path, base: &str, has_head: bool) -> Result<String> {
    if !has_head {
        return Ok(base.to_owned());
    }
    let mb = runner::run_cmd("git", &["merge-base", base, "HEAD"], root)?;
    if mb.success {
        let sha = mb.stdout.trim();
        if !sha.is_empty() {
            return Ok(sha.to_owned());
        }
    }
    Ok(base.to_owned())
}

fn is_mutable_src_path(rel_path: &str, excludes: &[String]) -> bool {
    if rel_path.is_empty() {
        return false;
    }
    let is_src = rel_path.starts_with("src/") || rel_path.contains("/src/");
    if !is_src {
        return false;
    }
    !excludes.iter().any(|ex| matches_exclude(rel_path, ex))
}

fn matches_exclude(path: &str, pat: &str) -> bool {
    if path == pat {
        return true;
    }
    if let Some(dir) = pat.strip_suffix('/') {
        return path.starts_with(pat) || path == dir;
    }
    if let Some(suffix) = pat.strip_prefix("**/") {
        return path == suffix || path.ends_with(&format!("/{suffix}"));
    }
    if let Some(prefix) = pat.strip_suffix('*') {
        return path.starts_with(prefix);
    }
    if let Some(suffix) = pat.strip_prefix('*') {
        return path.ends_with(suffix);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn collects_untracked_greenfield_src_files_and_respects_glob_excludes() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rust-gate-mtargets-{nanos}"));
        fs::create_dir_all(dir.join("src/generated")).unwrap();
        fs::create_dir_all(dir.join("tests")).unwrap();

        runner::run_cmd("git", &["init", "-b", "main"], &dir).unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(dir.join("src/generated/out.rs"), "pub fn g() {}\n").unwrap();
        fs::write(
            dir.join("src/math.rs"),
            "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
        )
        .unwrap();
        fs::write(dir.join("tests/smoke.rs"), "#[test] fn ok() {}\n").unwrap();

        let mut cfg = GateConfig::default();
        cfg.mutants.exclude = vec!["src/main.rs".to_owned(), "src/generated/*".to_owned()];

        let targets = collect_targets(&dir, &cfg).unwrap();
        assert!(targets.in_git);
        assert_eq!(targets.target_files, vec!["src/math.rs".to_owned()]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_base_ref_surfaces_explicit_error() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rust-gate-badref-{nanos}"));
        fs::create_dir_all(dir.join("src")).unwrap();
        runner::run_cmd("git", &["init", "-b", "main"], &dir).unwrap();
        fs::write(dir.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();

        let cfg = GateConfig::default();
        let targets = collect_targets_with_base(&dir, &cfg, Some("nonexistent-ref-xyz")).unwrap();
        assert!(targets.base_ref_error.is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    fn git_commit_all(dir: &Path, msg: &str) {
        assert!(runner::run_cmd("git", &["add", "."], dir).unwrap().success);
        assert!(
            runner::run_cmd(
                "git",
                &[
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.com",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-m",
                    msg,
                ],
                dir,
            )
            .unwrap()
            .success
        );
    }

    #[test]
    fn base_ref_uses_merge_base_and_ignores_unrelated_main_commits() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rust-gate-mergebase-{nanos}"));
        fs::create_dir_all(dir.join("src")).unwrap();

        runner::run_cmd("git", &["init", "-b", "main"], &dir).unwrap();
        fs::write(dir.join("src/base.rs"), "pub fn base() -> i32 { 1 }\n").unwrap();
        git_commit_all(&dir, "initial main");

        assert!(
            runner::run_cmd("git", &["checkout", "-b", "feat"], &dir)
                .unwrap()
                .success
        );
        fs::write(dir.join("src/feature.rs"), "pub fn feat() -> i32 { 2 }\n").unwrap();
        git_commit_all(&dir, "feature change");

        assert!(
            runner::run_cmd("git", &["checkout", "main"], &dir)
                .unwrap()
                .success
        );
        fs::write(
            dir.join("src/unrelated.rs"),
            "pub fn unrelated() -> i32 { 3 }\n",
        )
        .unwrap();
        git_commit_all(&dir, "unrelated main commit");

        assert!(
            runner::run_cmd("git", &["checkout", "feat"], &dir)
                .unwrap()
                .success
        );

        let targets =
            collect_targets_with_base(&dir, &GateConfig::default(), Some("main")).unwrap();
        assert_eq!(targets.base_ref_error, None);
        assert!(
            targets.diff_text.contains("src/feature.rs"),
            "{}",
            targets.diff_text
        );
        assert!(
            !targets.diff_text.contains("src/unrelated.rs"),
            "{}",
            targets.diff_text
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
