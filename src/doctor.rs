//! Toolchain readiness checks for `rust-gate doctor`.

use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::runner;

const PROJECT_CHECK_FILES: &[&str] = &[
    "Cargo.toml",
    "rust-gate.toml",
    "clippy.toml",
    "deny.toml",
    "contracts.lock",
    "AGENTS.md",
];

/// Readiness state of a single required or optional Rust ecosystem tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolStatus {
    pub name: String,
    pub required: bool,
    pub installed: bool,
    pub version: Option<String>,
    pub role: String,
    pub install_hint: String,
}

/// Presence check for a `rust-gate` project configuration/contract file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFileStatus {
    pub path: String,
    pub present: bool,
}

/// Aggregate toolchain and optional project readiness report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorReport {
    pub ok: bool,
    pub tools: Vec<ToolStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub project_files: Vec<ProjectFileStatus>,
}

struct ToolSpec {
    name: &'static str,
    program: &'static str,
    args: &'static [&'static str],
    required: bool,
    role: &'static str,
    install_hint: &'static str,
}

const TOOL_SPECS: &[ToolSpec] = &[
    ToolSpec {
        name: "rustc",
        program: "rustc",
        args: &["--version"],
        required: true,
        role: "Rust compiler",
        install_hint: "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh",
    },
    ToolSpec {
        name: "cargo",
        program: "cargo",
        args: &["--version"],
        required: true,
        role: "Rust build and package manager",
        install_hint: "Installed via rustup",
    },
    ToolSpec {
        name: "rustfmt",
        program: "cargo",
        args: &["fmt", "--version"],
        required: true,
        role: "Code formatting verification",
        install_hint: "rustup component add rustfmt",
    },
    ToolSpec {
        name: "clippy",
        program: "cargo",
        args: &["clippy", "--version"],
        required: true,
        role: "Compiler-level lints and panic guards",
        install_hint: "rustup component add clippy",
    },
    ToolSpec {
        name: "cargo-nextest",
        program: "cargo",
        args: &["nextest", "--version"],
        required: false,
        role: "Fast parallel test runner (falls back to cargo test)",
        install_hint: "cargo install --locked cargo-nextest",
    },
    ToolSpec {
        name: "cargo-deny",
        program: "cargo",
        args: &["deny", "--version"],
        required: false,
        role: "Dependency advisories, bans, licenses, and sources (deep gate)",
        install_hint: "cargo install --locked cargo-deny",
    },
    ToolSpec {
        name: "cargo-mutants",
        program: "cargo",
        args: &["mutants", "--version"],
        required: false,
        role: "Targeted mutation testing (deep gate)",
        install_hint: "cargo install --locked cargo-mutants",
    },
    ToolSpec {
        name: "cargo-machete",
        program: "cargo",
        args: &["machete", "--version"],
        required: false,
        role: "Unused dependency detection (deep gate, optional)",
        install_hint: "cargo install cargo-machete",
    },
    ToolSpec {
        name: "miri",
        program: "cargo",
        args: &["+nightly", "miri", "--version"],
        required: false,
        role: "Undefined behavior checker when unsafe code exists (deep gate, conditional)",
        install_hint: "rustup toolchain install nightly && rustup +nightly component add miri",
    },
];

/// Probe all required and optional verification tools on the host.
pub fn run_doctor() -> DoctorReport {
    evaluate_with(TOOL_SPECS, None, |program, args| {
        runner::command_exists(program, args)
    })
}

/// Probe host verification tools and check project readiness files under `root`.
pub fn run_doctor_in(root: &Path) -> DoctorReport {
    evaluate_with(TOOL_SPECS, Some(root), |program, args| {
        runner::command_exists(program, args)
    })
}

fn evaluate_with<F>(specs: &[ToolSpec], project_root: Option<&Path>, mut probe: F) -> DoctorReport
where
    F: FnMut(&str, &[&str]) -> Option<String>,
{
    let tools: Vec<ToolStatus> = specs
        .iter()
        .map(|spec| {
            let version = probe(spec.program, spec.args);
            ToolStatus {
                name: spec.name.to_owned(),
                required: spec.required,
                installed: version.is_some(),
                version,
                role: spec.role.to_owned(),
                install_hint: spec.install_hint.to_owned(),
            }
        })
        .collect();

    let project_files = project_root
        .map(|root| {
            PROJECT_CHECK_FILES
                .iter()
                .map(|rel| ProjectFileStatus {
                    path: (*rel).to_owned(),
                    present: root.join(rel).exists(),
                })
                .collect()
        })
        .unwrap_or_default();

    let ok = tools
        .iter()
        .filter(|tool| tool.required)
        .all(|tool| tool.installed);

    DoctorReport {
        ok,
        tools,
        project_files,
    }
}

/// Format a human-readable readiness report.
pub fn render_human(report: &DoctorReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "rust-gate doctor");
    let _ = writeln!(
        out,
        "overall: {}",
        if report.ok {
            "READY (all required tools installed)"
        } else {
            "MISSING REQUIRED TOOLS"
        }
    );
    let _ = writeln!(out);

    for tool in &report.tools {
        let state = if tool.installed {
            "ok"
        } else if tool.required {
            "MISSING (required)"
        } else {
            "missing (optional)"
        };
        let tier = if tool.required { "req" } else { "opt" };
        let ver = tool.version.as_deref().unwrap_or("-");
        let _ = writeln!(out, "[{tier}] {:<14} {:<18} {ver}", tool.name, state);
        if !tool.installed {
            let _ = writeln!(out, "      install: {}", tool.install_hint);
        }
    }

    if !report.project_files.is_empty() {
        let _ = writeln!(out, "\nproject files:");
        for pf in &report.project_files {
            let state = if pf.present { "present" } else { "missing" };
            let _ = writeln!(out, "  {:<16} {state}", pf.path);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn missing_required_tool_marks_report_not_ready() {
        let report = evaluate_with(TOOL_SPECS, None, |program, args| {
            if program == "cargo" && args.first().copied() == Some("clippy") {
                None
            } else {
                Some("1.0.0".to_owned())
            }
        });

        assert!(!report.ok);
        let clippy = report.tools.iter().find(|t| t.name == "clippy").unwrap();
        assert!(!clippy.installed);
        assert!(clippy.required);
        let human = render_human(&report);
        assert!(human.contains("MISSING REQUIRED TOOLS"));
        assert!(human.contains("rustup component add clippy"));
    }

    #[test]
    fn missing_optional_tools_keep_report_ready() {
        let report = evaluate_with(TOOL_SPECS, None, |program, args| {
            let is_optional = program == "cargo"
                && matches!(
                    args.first().copied(),
                    Some("nextest" | "deny" | "mutants" | "machete" | "+nightly")
                );
            if is_optional {
                None
            } else {
                Some("1.0.0".to_owned())
            }
        });

        assert!(report.ok);
        let json = serde_json::to_string(&report).unwrap();
        let parsed: DoctorReport = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, report);
    }

    #[test]
    fn doctor_in_reports_project_file_presence() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rust-gate-doc-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Cargo.toml"), "").unwrap();
        fs::write(dir.join("rust-gate.toml"), "").unwrap();

        let report = evaluate_with(TOOL_SPECS, Some(&dir), |_, _| Some("1.0".to_owned()));
        assert_eq!(report.project_files.len(), PROJECT_CHECK_FILES.len());
        assert!(
            report
                .project_files
                .iter()
                .any(|f| f.path == "Cargo.toml" && f.present)
        );
        assert!(
            report
                .project_files
                .iter()
                .any(|f| f.path == "deny.toml" && !f.present)
        );
        assert!(render_human(&report).contains("project files:"));
        let _ = fs::remove_dir_all(&dir);
    }
}
