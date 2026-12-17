//! Parser for `cargo-mutants` `outcomes.json` reports.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::gate::{Finding, Severity};

/// Aggregated statistics and findings parsed from one or more `outcomes.json` files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MutantStats {
    pub caught: usize,
    pub missed: usize,
    pub timeout: usize,
    pub unviable: usize,
    pub findings: Vec<Finding>,
}

impl MutantStats {
    /// Merge another run's statistics and findings into `self`.
    pub fn merge(&mut self, other: Self) {
        self.caught += other.caught;
        self.missed += other.missed;
        self.timeout += other.timeout;
        self.unviable += other.unviable;
        self.findings.extend(other.findings);
    }

    /// Format a concise single-line summary string.
    pub fn summary_line(&self) -> String {
        format!(
            "caught {}, missed {}, timeout {}, unviable {}",
            self.caught, self.missed, self.timeout, self.unviable
        )
    }
}

#[derive(Debug, Deserialize)]
struct OutcomesDocument {
    #[serde(default)]
    outcomes: Vec<OutcomeEntry>,
}

#[derive(Debug, Deserialize)]
struct OutcomeEntry {
    scenario: serde_json::Value,
    summary: String,
}

#[derive(Debug, Deserialize)]
struct MutantScenarioWrapper {
    #[serde(rename = "Mutant")]
    mutant: Option<MutantInfo>,
}

#[derive(Debug, Deserialize)]
struct MutantInfo {
    name: String,
    file: String,
    function: Option<FunctionInfo>,
    span: Option<SpanInfo>,
    replacement: String,
}

#[derive(Debug, Deserialize)]
struct FunctionInfo {
    function_name: String,
}

#[derive(Debug, Deserialize)]
struct SpanInfo {
    start: LineCol,
}

#[derive(Debug, Deserialize)]
struct LineCol {
    line: usize,
}

/// Read and parse `<out_dir>/mutants.out/outcomes.json`.
pub fn parse_outcomes_dir(out_dir: &Path) -> Result<Option<MutantStats>> {
    let path = out_dir.join("mutants.out/outcomes.json");
    if !path.exists() {
        return Ok(None);
    }
    let raw =
        fs::read_to_string(&path).with_context(|| format!("failed to read {}", path.display()))?;
    let stats = parse_outcomes_json(&raw)?;
    Ok(Some(stats))
}

/// Parse raw `outcomes.json` content into `MutantStats`.
pub fn parse_outcomes_json(raw: &str) -> Result<MutantStats> {
    let doc: OutcomesDocument =
        serde_json::from_str(raw).context("failed to parse cargo-mutants outcomes.json")?;
    let mut stats = MutantStats::default();

    for entry in doc.outcomes {
        if entry.scenario.as_str() == Some("Baseline") {
            if entry.summary != "Success" {
                stats.findings.push(Finding {
                    rule: "mutants-baseline-failed".to_owned(),
                    severity: Severity::Error,
                    file: None,
                    line: None,
                    message: format!(
                        "cargo-mutants baseline failed with outcome `{}`",
                        entry.summary
                    ),
                    hint: Some(
                        "Ensure `cargo test` builds and passes cleanly in a fresh checkout before running `rust-gate deep`."
                            .to_owned(),
                    ),
                });
            }
            continue;
        }
        match entry.summary.as_str() {
            "CaughtMutant" => stats.caught += 1,
            "Unviable" => stats.unviable += 1,
            "MissedMutant" => {
                stats.missed += 1;
                stats.findings.push(build_mutant_finding(
                    "mutant-survived",
                    &entry.scenario,
                    "survived (tests still passed)",
                ));
            }
            "Timeout" => {
                stats.timeout += 1;
                stats.findings.push(build_mutant_finding(
                    "mutant-timeout",
                    &entry.scenario,
                    "timed out under test suite",
                ));
            }
            _ => {}
        }
    }

    Ok(stats)
}

fn build_mutant_finding(rule: &str, scenario: &serde_json::Value, detail: &str) -> Finding {
    if let Ok(wrapper) = serde_json::from_value::<MutantScenarioWrapper>(scenario.clone())
        && let Some(m) = wrapper.mutant
    {
        let fn_name = m
            .function
            .map_or_else(|| "<fn>".to_owned(), |f| f.function_name);
        let line = m.span.map(|s| s.start.line);
        return Finding {
            rule: rule.to_owned(),
            severity: Severity::Error,
            file: Some(m.file.replace('\\', "/")),
            line,
            message: format!(
                "Mutant {detail} in `{fn_name}` (replacement `{}` — {})",
                m.replacement, m.name
            ),
            hint: Some(
                "Add a targeted unit or boundary test asserting the exact expected behavior."
                    .to_owned(),
            ),
        };
    }

    Finding {
        rule: rule.to_owned(),
        severity: Severity::Error,
        file: None,
        line: None,
        message: format!("Mutant {detail}"),
        hint: Some("Add a targeted unit or boundary test covering this behavior.".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_caught_missed_unviable_and_timeout_mutants() {
        let json = r#"{
  "outcomes": [
    { "scenario": "Baseline", "summary": "Success" },
    { "scenario": { "Mutant": { "name": "src/lib.rs:10: replace + with - in add", "file": "src/lib.rs", "function": { "function_name": "add" }, "span": { "start": { "line": 10 } }, "replacement": "-" } }, "summary": "CaughtMutant" },
    { "scenario": { "Mutant": { "name": "src/lib.rs:14: replace > with >= in check", "file": "src/lib.rs", "function": { "function_name": "check" }, "span": { "start": { "line": 14 } }, "replacement": ">=" } }, "summary": "MissedMutant" },
    { "scenario": { "Mutant": { "name": "x", "file": "src/lib.rs", "function": { "function_name": "y" }, "span": { "start": { "line": 20 } }, "replacement": "true" } }, "summary": "Unviable" },
    { "scenario": { "Mutant": { "name": "loop", "file": "src/lib.rs", "function": { "function_name": "spin" }, "span": { "start": { "line": 30 } }, "replacement": "()" } }, "summary": "Timeout" }
  ]
}"#;
        let stats = parse_outcomes_json(json).unwrap();
        assert_eq!(stats.caught, 1);
        assert_eq!(stats.missed, 1);
        assert_eq!(stats.unviable, 1);
        assert_eq!(stats.timeout, 1);
        assert_eq!(stats.findings.len(), 2);
        assert_eq!(stats.findings[0].rule, "mutant-survived");
        assert_eq!(stats.findings[0].file.as_deref(), Some("src/lib.rs"));
        assert_eq!(stats.findings[0].line, Some(14));
        assert!(stats.findings[0].message.contains("`check`"));
        assert_eq!(stats.findings[1].rule, "mutant-timeout");
    }

    #[test]
    fn reports_baseline_failure_instead_of_silent_pass() {
        let json = r#"{
  "outcomes": [
    { "scenario": "Baseline", "summary": "Failure" },
    { "scenario": "Baseline", "summary": "BuildFailure" }
  ]
}"#;
        let stats = parse_outcomes_json(json).unwrap();
        assert_eq!(stats.caught, 0);
        assert_eq!(stats.missed, 0);
        assert_eq!(stats.findings.len(), 2);
        assert_eq!(stats.findings[0].rule, "mutants-baseline-failed");
        assert_eq!(stats.findings[0].severity, Severity::Error);
        assert!(stats.findings[0].message.contains("Failure"));
        assert_eq!(stats.findings[1].rule, "mutants-baseline-failed");
        assert!(stats.findings[1].message.contains("BuildFailure"));
    }
}
