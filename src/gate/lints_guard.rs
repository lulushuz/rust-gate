//! Guard ensuring `Cargo.toml` strict `[lints]` are not removed or weakened.

use std::fs;
use std::path::Path;

use toml::Value;

use crate::config::GateConfig;
use crate::gate::{Finding, Severity};

/// Verify `Cargo.toml` preserves `unsafe_code = "forbid"` and required Clippy deny lints.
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

    let lints_table = resolve_lints_table(&doc);
    let Some(lints) = lints_table else {
        return vec![Finding {
            rule: "lints-missing".to_owned(),
            severity: Severity::Error,
            file: Some("Cargo.toml".to_owned()),
            line: None,
            message: "Missing `[lints]` (or `[workspace.lints]`) section in Cargo.toml".to_owned(),
            hint: Some("Restore strict `[lints]` or run `rust-gate init --force`.".to_owned()),
        }];
    };

    let mut findings = Vec::new();

    if config.lints_guard.require_unsafe_forbid {
        let unsafe_level = lints
            .get("rust")
            .and_then(Value::as_table)
            .and_then(|rust| lint_level(rust.get("unsafe_code")));

        if unsafe_level != Some("forbid") {
            findings.push(Finding {
                rule: "lints-weakened".to_owned(),
                severity: Severity::Error,
                file: Some("Cargo.toml".to_owned()),
                line: None,
                message: "`[lints.rust] unsafe_code` must be set to \"forbid\"".to_owned(),
                hint: Some("Do not weaken unsafe_code in Cargo.toml.".to_owned()),
            });
        }
    }

    let clippy = lints.get("clippy").and_then(Value::as_table);
    for required in &config.lints_guard.required_clippy_deny {
        let level = clippy.and_then(|tbl| lint_level(tbl.get(required)));
        if !matches!(level, Some("deny" | "forbid")) {
            findings.push(Finding {
                rule: "lints-weakened".to_owned(),
                severity: Severity::Error,
                file: Some("Cargo.toml".to_owned()),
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

    findings
}

fn resolve_lints_table(doc: &Value) -> Option<&toml::map::Map<String, Value>> {
    if let Some(lints) = doc.get("lints").and_then(Value::as_table) {
        return Some(lints);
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
