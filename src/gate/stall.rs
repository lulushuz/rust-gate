//! Consecutive identical failure stall detection persisted in `.rust-gate/state.json`.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::GateConfig;
use crate::gate::{CheckResult, CheckStatus, GateStatus};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct StallState {
    last_signature: Option<String>,
    consecutive_count: usize,
}

/// Compute a deterministic SHA-256 signature for the failing checks and findings.
pub fn compute_failure_signature(mode: &str, strict: bool, checks: &[CheckResult]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(mode.as_bytes());
    hasher.update(b"\n");
    hasher.update(if strict { b"strict\n" } else { b"normal\n" });

    for check in checks {
        let relevant =
            check.status == CheckStatus::Fail || (strict && check.status == CheckStatus::Skipped);
        if !relevant {
            continue;
        }
        hasher.update(check.name.as_bytes());
        hasher.update(b":");
        hasher.update(
            match check.status {
                CheckStatus::Fail => "fail",
                CheckStatus::Skipped => "skipped",
                _ => "other",
            }
            .as_bytes(),
        );
        hasher.update(b"\n");
        if check.findings.is_empty() {
            hasher.update(check.summary.as_bytes());
            hasher.update(b"\n");
        } else {
            for finding in &check.findings {
                hasher.update(finding.rule.as_bytes());
                hasher.update(b"|");
                if let Some(file) = &finding.file {
                    hasher.update(file.as_bytes());
                }
                hasher.update(b"|");
                if let Some(line) = finding.line {
                    hasher.update(line.to_string().as_bytes());
                }
                hasher.update(b"|");
                hasher.update(finding.message.as_bytes());
                hasher.update(b"\n");
            }
        }
    }

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Record the current gate outcome and return `(stall_detected, consecutive_same_failures)`.
pub fn update_stall(
    root: &Path,
    config: &GateConfig,
    mode: &str,
    strict: bool,
    status: GateStatus,
    checks: &[CheckResult],
) -> Result<(bool, usize)> {
    let state_path = root.join(&config.stall.state_file);
    if status == GateStatus::Pass {
        let cleared = StallState::default();
        write_state(&state_path, &cleared)?;
        return Ok((false, 0));
    }

    let sig = compute_failure_signature(mode, strict, checks);
    let prev = read_state(&state_path)?;
    let count = if prev.last_signature.as_deref() == Some(sig.as_str()) {
        prev.consecutive_count + 1
    } else {
        1
    };

    let next_state = StallState {
        last_signature: Some(sig),
        consecutive_count: count,
    };
    write_state(&state_path, &next_state)?;

    let threshold = config.stall.threshold.max(1);
    Ok((count >= threshold, count))
}

fn read_state(path: &Path) -> Result<StallState> {
    if !path.exists() {
        return Ok(StallState::default());
    }
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read stall state {}", path.display()))?;
    match serde_json::from_str::<StallState>(&raw) {
        Ok(state) => Ok(state),
        Err(_) => Ok(StallState::default()),
    }
}

fn write_state(path: &Path, state: &StallState) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create directory {}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(state).context("failed to serialize stall state")?;
    fs::write(path, json)
        .with_context(|| format!("failed to write stall state {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gate::{Finding, Severity};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rust-gate-stall-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn failing_check(msg: &str) -> Vec<CheckResult> {
        vec![CheckResult::from_findings(
            "clippy",
            100,
            "ok",
            vec![Finding {
                rule: "unwrap_used".to_owned(),
                severity: Severity::Error,
                file: Some("src/lib.rs".to_owned()),
                line: Some(12),
                message: msg.to_owned(),
                hint: None,
            }],
        )]
    }

    #[test]
    fn stall_triggers_on_third_identical_failure_and_resets_on_change_or_pass() {
        let dir = temp_dir("cycle");
        let cfg = GateConfig::default();
        let fail_a = failing_check("used unwrap");
        let fail_b = failing_check("used expect");

        let (stalled, count) =
            update_stall(&dir, &cfg, "check", false, GateStatus::Fail, &fail_a).unwrap();
        assert!(!stalled);
        assert_eq!(count, 1);

        let (stalled, count) =
            update_stall(&dir, &cfg, "check", false, GateStatus::Fail, &fail_a).unwrap();
        assert!(!stalled);
        assert_eq!(count, 2);

        let (stalled, count) =
            update_stall(&dir, &cfg, "check", false, GateStatus::Fail, &fail_a).unwrap();
        assert!(stalled);
        assert_eq!(count, 3);

        // Different failure resets streak to 1
        let (stalled, count) =
            update_stall(&dir, &cfg, "check", false, GateStatus::Fail, &fail_b).unwrap();
        assert!(!stalled);
        assert_eq!(count, 1);

        // Pass resets streak to 0
        let (stalled, count) =
            update_stall(&dir, &cfg, "check", false, GateStatus::Pass, &[]).unwrap();
        assert!(!stalled);
        assert_eq!(count, 0);

        let _ = fs::remove_dir_all(&dir);
    }
}
