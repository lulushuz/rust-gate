//! Formatting check (`cargo fmt --all -- --check`).

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::Result;

use crate::gate::{CheckResult, Finding, Severity};
use crate::runner;

/// Verify all workspace/crate Rust sources match `rustfmt`.
pub fn run_fmt(root: &Path) -> Result<CheckResult> {
    if runner::command_exists("cargo", &["fmt", "--version"]).is_none() {
        return Ok(CheckResult::skipped(
            "fmt",
            "rustfmt not installed",
            "rustup component add rustfmt",
        ));
    }

    let out = runner::run_cmd("cargo", &["fmt", "--all", "--", "--check"], root)?;
    if out.success {
        return Ok(CheckResult::from_findings(
            "fmt",
            out.duration_ms,
            "formatting clean",
            Vec::new(),
        ));
    }

    let mut findings = parse_fmt_diff(root, &out.stdout);
    if findings.is_empty() {
        let msg = out
            .stderr
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("cargo fmt --check failed")
            .to_owned();
        findings.push(Finding {
            rule: "rustfmt".to_owned(),
            severity: Severity::Error,
            file: None,
            line: None,
            message: msg,
            hint: Some("Run `cargo fmt --all`.".to_owned()),
        });
    }

    Ok(CheckResult::from_findings(
        "fmt",
        out.duration_ms,
        "formatting clean",
        findings,
    ))
}

fn parse_fmt_diff(root: &Path, stdout: &str) -> Vec<Finding> {
    let canon_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut files: BTreeSet<(String, Option<usize>)> = BTreeSet::new();
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("Diff in ") {
            let trimmed = rest.trim_end_matches(':').trim();
            if let Some((path_part, line_part)) = parse_diff_location(trimmed) {
                let rel = normalize_diff_path(root, &canon_root, path_part);
                files.insert((rel, line_part));
            }
        }
    }

    // Keep one finding per file (first line seen).
    let mut seen_paths = BTreeSet::new();
    let mut findings = Vec::new();
    for (file, line) in files {
        if !seen_paths.insert(file.clone()) {
            continue;
        }
        findings.push(Finding {
            rule: "rustfmt".to_owned(),
            severity: Severity::Error,
            file: Some(file),
            line,
            message: "File is not formatted according to rustfmt".to_owned(),
            hint: Some("Run `cargo fmt --all`.".to_owned()),
        });
    }
    findings
}

fn parse_diff_location(text: &str) -> Option<(&str, Option<usize>)> {
    if let Some((path, line_str)) = text.rsplit_once(':')
        && let Ok(line_no) = line_str.trim().parse::<usize>()
    {
        return Some((path.trim(), Some(line_no)));
    }
    if text.is_empty() {
        None
    } else {
        Some((text, None))
    }
}

fn normalize_diff_path(root: &Path, canon_root: &Path, raw: &str) -> String {
    let p = Path::new(raw);
    if let Some(rel) = p
        .strip_prefix(root)
        .ok()
        .or_else(|| p.strip_prefix(canon_root).ok())
    {
        return forward_slash_rel(rel);
    }
    if let Ok(cp) = std::fs::canonicalize(p)
        && let Ok(rel) = cp.strip_prefix(canon_root)
    {
        return forward_slash_rel(rel);
    }
    raw.to_owned()
}

fn forward_slash_rel(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rustfmt_diff_paths_and_deduplicates_per_file() {
        let root = Path::new("/tmp/my-repo");
        let sample = "\
Diff in /tmp/my-repo/src/main.rs:12:
-fn  a() {}
+fn a() {}
Diff in /tmp/my-repo/src/main.rs:20:
-let x=1;
+let x = 1;
Diff in /tmp/my-repo/src/lib.rs:3:
";
        let findings = parse_fmt_diff(root, sample);
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].file.as_deref(), Some("src/lib.rs"));
        assert_eq!(findings[0].line, Some(3));
        assert_eq!(findings[1].file.as_deref(), Some("src/main.rs"));
        assert_eq!(findings[1].line, Some(12));
    }

    #[test]
    fn strips_canonical_root_when_given_relative_dot_path() {
        let cwd = std::env::current_dir().unwrap();
        let abs = cwd.join("src/main.rs");
        let sample = format!("Diff in {}:\n", abs.display());
        let findings = parse_fmt_diff(Path::new("."), &sample);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].file.as_deref(), Some("src/main.rs"));
    }
}
