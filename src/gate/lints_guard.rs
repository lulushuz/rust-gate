//! Guard ensuring `Cargo.toml` and workspace members preserve strict `[lints]`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use toml::Value;

use crate::config::GateConfig;
use crate::gate::{Finding, Severity};

/// Verify `Cargo.toml` and workspace member crates preserve strict lint settings.
pub fn check_manifest_lints(root: &Path, config: &GateConfig) -> Vec<Finding> {
    if !config.lints_guard.enabled {
        return Vec::new();
    }

    let manifest_path = root.join("Cargo.toml");
    let Ok(raw) = fs::read_to_string(&manifest_path) else {
        return vec![Finding {
            rule: "lints-missing".to_owned(),
            severity: Severity::Error,
            file: Some("Cargo.toml".to_owned()),
            line: None,
            message: "Cargo.toml not found; cannot verify lint guard".to_owned(),
            hint: Some("Run `rust-gate init` inside a valid Cargo project root.".to_owned()),
        }];
    };

    let doc: Value = match toml::from_str(&raw) {
        Ok(val) => val,
        Err(err) => {
            return vec![Finding {
                rule: "lints-missing".to_owned(),
                severity: Severity::Error,
                file: Some("Cargo.toml".to_owned()),
                line: None,
                message: format!("Failed to parse Cargo.toml: {err}"),
                hint: Some("Fix Cargo.toml syntax errors.".to_owned()),
            }];
        }
    };

    let mut findings = Vec::new();
    if let Some(lints) = resolve_lints_table(&doc) {
        check_lints_table("Cargo.toml", lints, config, &mut findings);
    } else {
        findings.push(Finding {
            rule: "lints-missing".to_owned(),
            severity: Severity::Error,
            file: Some("Cargo.toml".to_owned()),
            line: None,
            message: "Missing `[lints]` (or `[workspace.lints]`) section in Cargo.toml".to_owned(),
            hint: Some("Restore strict `[lints]` or run `rust-gate init --force`.".to_owned()),
        });
    }

    check_workspace_members(root, &doc, config, &mut findings);
    findings
}

fn check_lints_table(
    rel_manifest: &str,
    lints: &toml::map::Map<String, Value>,
    config: &GateConfig,
    findings: &mut Vec<Finding>,
) {
    if config.lints_guard.require_unsafe_forbid {
        let unsafe_level = lints
            .get("rust")
            .and_then(Value::as_table)
            .and_then(|rust| lint_level(rust.get("unsafe_code")));
        if unsafe_level != Some("forbid") {
            findings.push(Finding {
                rule: "lints-weakened".to_owned(),
                severity: Severity::Error,
                file: Some(rel_manifest.to_owned()),
                line: None,
                message: "`[lints.rust] unsafe_code` must be set to \"forbid\"".to_owned(),
                hint: Some("Do not weaken unsafe_code in Cargo.toml.".to_owned()),
            });
        }
    }

    let clippy = lints.get("clippy").and_then(Value::as_table);
    if config.lints_guard.require_allow_attributes_forbid {
        let level = clippy.and_then(|tbl| lint_level(tbl.get("allow_attributes")));
        if level != Some("forbid") {
            findings.push(Finding {
                rule: "lints-weakened".to_owned(),
                severity: Severity::Error,
                file: Some(rel_manifest.to_owned()),
                line: None,
                message: format!(
                    "`[lints.clippy] allow_attributes` must be \"forbid\" (found: {})",
                    level.unwrap_or("missing")
                ),
                hint: Some("Set `allow_attributes = \"forbid\"` so `#[allow(...)]` cannot bypass lints locally.".to_owned()),
            });
        }
    }

    for required in &config.lints_guard.required_clippy_deny {
        if config.lints_guard.require_allow_attributes_forbid && required == "allow_attributes" {
            continue;
        }
        let level = clippy.and_then(|tbl| lint_level(tbl.get(required)));
        if !matches!(level, Some("deny" | "forbid")) {
            findings.push(Finding {
                rule: "lints-weakened".to_owned(),
                severity: Severity::Error,
                file: Some(rel_manifest.to_owned()),
                line: None,
                message: format!(
                    "`[lints.clippy] {required}` must be \"deny\" or \"forbid\" (found: {})",
                    level.unwrap_or("missing")
                ),
                hint: Some(
                    "Restore strict Clippy deny rules instead of weakening them.".to_owned(),
                ),
            });
        }
    }
}

fn check_workspace_members(
    root: &Path,
    doc: &Value,
    config: &GateConfig,
    findings: &mut Vec<Finding>,
) {
    let Some(ws) = doc.get("workspace").and_then(Value::as_table) else {
        return;
    };
    let members = extract_string_array(ws.get("members"));
    let excludes = extract_string_array(ws.get("exclude"));

    let mut dirs = BTreeSet::new();
    for pat in &members {
        expand_member_pattern(root, pat, &mut dirs);
    }

    for member_dir in dirs {
        let Ok(rel_dir) = member_dir.strip_prefix(root) else {
            continue;
        };
        let rel_dir_str = normalize_rel(rel_dir);
        if excludes.iter().any(|ex| ex == &rel_dir_str) {
            continue;
        }
        let manifest = member_dir.join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        let rel_manifest = format!("{rel_dir_str}/Cargo.toml");
        let Ok(raw) = fs::read_to_string(&manifest) else {
            continue;
        };
        let Ok(member_doc) = toml::from_str::<Value>(&raw) else {
            continue;
        };

        let inherits_ws = member_doc
            .get("lints")
            .and_then(Value::as_table)
            .and_then(|l| l.get("workspace"))
            .and_then(Value::as_bool)
            == Some(true);
        if inherits_ws {
            continue;
        }

        if let Some(own_lints) = member_doc.get("lints").and_then(Value::as_table) {
            check_lints_table(&rel_manifest, own_lints, config, findings);
        } else {
            findings.push(Finding {
                rule: "workspace-member-lints-missing".to_owned(),
                severity: Severity::Error,
                file: Some(rel_manifest),
                line: None,
                message: "Workspace member does not inherit `[lints] workspace = true`".to_owned(),
                hint: Some(
                    "Add `[lints]\nworkspace = true` to this member crate's Cargo.toml.".to_owned(),
                ),
            });
        }
    }
}

fn expand_member_pattern(root: &Path, pat: &str, out: &mut BTreeSet<PathBuf>) {
    if let Some(prefix) = pat.strip_suffix("/*") {
        let parent = root.join(prefix);
        if let Ok(entries) = fs::read_dir(parent) {
            for entry in entries.flatten() {
                if entry.path().is_dir() && entry.path().join("Cargo.toml").is_file() {
                    out.insert(entry.path());
                }
            }
        }
    } else if !pat.contains('*') {
        let dir = root.join(pat);
        if dir.join("Cargo.toml").is_file() {
            out.insert(dir);
        }
    }
}

fn extract_string_array(val: Option<&Value>) -> Vec<String> {
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn resolve_lints_table(doc: &Value) -> Option<&toml::map::Map<String, Value>> {
    if let Some(lints) = doc.get("lints").and_then(Value::as_table) {
        let inherits_workspace = lints.get("workspace").and_then(Value::as_bool) == Some(true);
        if !inherits_workspace {
            return Some(lints);
        }
    }
    doc.get("workspace")
        .and_then(Value::as_table)
        .and_then(|ws| ws.get("lints"))
        .and_then(Value::as_table)
}

fn lint_level(val: Option<&Value>) -> Option<&str> {
    match val? {
        Value::String(s) => Some(s.as_str()),
        Value::Table(tbl) => tbl.get("level").and_then(Value::as_str),
        _ => None,
    }
}

fn normalize_rel(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
#[path = "lints_guard_tests.rs"]
mod tests;
