//! Conditional `unsafe` keyword scan and Miri verification.

use std::fs;
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result};
use walkdir::WalkDir;

use crate::gate::rust_lex::{LexState, lex_rust_line};
use crate::gate::{CheckResult, Finding, Severity};
use crate::runner;

/// Check whether `src/` contains `unsafe`; if so, run `cargo +nightly miri test` when available.
pub fn run_unsafe_miri(root: &Path) -> Result<CheckResult> {
    let start = Instant::now();
    let unsafe_locations = find_unsafe_in_src(root)?;
    if unsafe_locations.is_empty() {
        let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        return Ok(CheckResult::from_findings(
            "miri",
            duration_ms,
            "no unsafe code detected (Miri not required)",
            Vec::new(),
        ));
    }

    if runner::command_exists("cargo", &["+nightly", "miri", "--version"]).is_none() {
        return Ok(CheckResult::skipped(
            "miri",
            format!(
                "unsafe keyword found at {} location(s) (e.g. {}) but Miri is not installed",
                unsafe_locations.len(),
                unsafe_locations[0]
            ),
            "rustup toolchain install nightly && rustup +nightly component add miri",
        ));
    }

    let out = runner::run_cmd("cargo", &["+nightly", "miri", "test"], root)?;
    let findings = if out.success {
        Vec::new()
    } else {
        let msg = out
            .stderr
            .lines()
            .chain(out.stdout.lines())
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("cargo +nightly miri test failed")
            .to_owned();
        vec![Finding {
            rule: "miri-failed".to_owned(),
            severity: Severity::Error,
            file: None,
            line: None,
            message: msg,
            hint: Some(
                "Run `cargo +nightly miri test` to inspect UB or unsupported FFI.".to_owned(),
            ),
        }]
    };

    Ok(CheckResult::from_findings(
        "miri",
        out.duration_ms,
        format!(
            "miri passed ({} unsafe location(s) verified)",
            unsafe_locations.len()
        ),
        findings,
    ))
}

/// Find `file:line` entries in `src/` containing the Rust `unsafe` keyword outside comments/strings.
pub fn find_unsafe_in_src(root: &Path) -> Result<Vec<String>> {
    let mut hits = Vec::new();
    let walker = WalkDir::new(root)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| !is_ignored_dir(root, e.path()));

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
        let rel_str = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        if !(rel_str.starts_with("src/")
            || rel_str.contains("/src/")
            || rel_str == "build.rs"
            || rel_str.ends_with("/build.rs"))
        {
            continue;
        }

        let content = fs::read_to_string(entry.path())
            .with_context(|| format!("failed to read {}", entry.path().display()))?;
        let mut state = LexState::default();
        for (idx, line) in content.lines().enumerate() {
            let (code, _) = lex_rust_line(line, &mut state);
            if contains_unsafe_keyword(&code) {
                hits.push(format!("{rel_str}:{}", idx + 1));
            }
        }
    }
    Ok(hits)
}

fn contains_unsafe_keyword(code: &str) -> bool {
    let bytes = code.as_bytes();
    let kw = b"unsafe";
    let mut start = 0;
    while let Some(pos) = code[start..].find("unsafe") {
        let abs = start + pos;
        let is_raw_ident = abs >= 2 && bytes[abs - 2] == b'r' && bytes[abs - 1] == b'#';
        let before_ok = abs == 0 || !is_ident_byte(bytes[abs - 1]);
        let after_idx = abs + kw.len();
        let after_ok = after_idx >= bytes.len() || !is_ident_byte(bytes[after_idx]);
        if !is_raw_ident && before_ok && after_ok {
            return true;
        }
        start = abs + kw.len();
    }
    false
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_ignored_dir(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    let Some(first) = rel.components().next() else {
        return false;
    };
    matches!(
        first.as_os_str().to_string_lossy().as_ref(),
        "target" | ".git" | ".rust-gate" | "mutants.out" | "repos"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn unsafe_keyword_detection_ignores_identifiers_raw_idents_comments_and_strings() {
        assert!(!contains_unsafe_keyword("let unsafe_code = \"forbid\";"));
        assert!(!contains_unsafe_keyword("pub fn my_unsafe_helper() {}"));
        assert!(!contains_unsafe_keyword("let r#unsafe = 1;"));
        assert!(contains_unsafe_keyword("unsafe { ptr::read(p) }"));
        assert!(contains_unsafe_keyword("pub unsafe fn raw() {}"));
    }

    #[test]
    fn scans_src_directory_without_false_positives_in_comments_or_strings() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rust-gate-miri-{nanos}"));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("src/lib.rs"),
            "// unsafe { }\npub fn ok() -> &'static str { \"unsafe fn\" }\n",
        )
        .unwrap();
        assert_eq!(find_unsafe_in_src(&dir).unwrap(), Vec::<String>::new());

        fs::write(dir.join("src/lib.rs"), "pub unsafe fn danger() {}\n").unwrap();
        let hits = find_unsafe_in_src(&dir).unwrap();
        assert_eq!(hits, vec!["src/lib.rs:1".to_owned()]);
        let _ = fs::remove_dir_all(&dir);
    }
}
