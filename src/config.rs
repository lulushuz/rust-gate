//! Configuration schema and loader for `rust-gate.toml`.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const CONFIG_FILE_NAME: &str = "rust-gate.toml";

/// Top-level configuration loaded from `rust-gate.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GateConfig {
    pub files: FilesConfig,
    pub contracts: ContractsConfig,
    pub lints_guard: LintsGuardConfig,
    pub scan: ScanConfig,
    pub stall: StallConfig,
    pub mutants: MutantsConfig,
    pub gate: GateBehaviorConfig,
}

impl GateConfig {
    /// Load `rust-gate.toml` from `root`, falling back to defaults if absent.
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join(CONFIG_FILE_NAME);
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(&path)
            .with_context(|| format!("failed to read config file at {}", path.display()))?;
        let cfg: Self = toml::from_str(&raw)
            .with_context(|| format!("failed to parse TOML in {}", path.display()))?;
        Ok(cfg)
    }
}

/// Source file line-limit thresholds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilesConfig {
    pub warn_lines: usize,
    pub fail_lines: usize,
    pub exempt: Vec<String>,
}

impl Default for FilesConfig {
    fn default() -> Self {
        Self {
            warn_lines: 400,
            fail_lines: 600,
            exempt: Vec::new(),
        }
    }
}

/// Locked contract tests and protected config files configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContractsConfig {
    pub dir: String,
    pub lockfile: String,
    pub protected_files: Vec<String>,
}

impl Default for ContractsConfig {
    fn default() -> Self {
        Self {
            dir: "tests/contracts".to_owned(),
            lockfile: "contracts.lock".to_owned(),
            protected_files: vec![
                "rust-gate.toml".to_owned(),
                "clippy.toml".to_owned(),
                "deny.toml".to_owned(),
            ],
        }
    }
}

/// Guard ensuring `Cargo.toml` lints are not removed or weakened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LintsGuardConfig {
    pub enabled: bool,
    pub require_unsafe_forbid: bool,
    pub require_allow_attributes_forbid: bool,
    pub required_clippy_deny: Vec<String>,
}

impl Default for LintsGuardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            require_unsafe_forbid: true,
            require_allow_attributes_forbid: false,
            required_clippy_deny: vec![
                "unwrap_used".to_owned(),
                "expect_used".to_owned(),
                "panic".to_owned(),
                "todo".to_owned(),
                "unimplemented".to_owned(),
                "allow_attributes".to_owned(),
            ],
        }
    }
}

/// Anti-cheat scanner settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanConfig {
    pub ignore_marker: String,
    pub forbid_unjustified_ignore: bool,
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            ignore_marker: "gate-allow:".to_owned(),
            forbid_unjustified_ignore: true,
        }
    }
}

/// Consecutive identical failure stall detection settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StallConfig {
    pub threshold: usize,
    pub state_file: String,
}

impl Default for StallConfig {
    fn default() -> Self {
        Self {
            threshold: 3,
            state_file: ".rust-gate/state.json".to_owned(),
        }
    }
}

/// `cargo-mutants` targeting and timeout configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MutantsConfig {
    pub timeout_secs: Option<u64>,
    pub exclude: Vec<String>,
    pub base_ref: Option<String>,
}

/// Gate output and reporting limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GateBehaviorConfig {
    pub max_findings_per_check: usize,
}

impl Default for GateBehaviorConfig {
    fn default() -> Self {
        Self {
            max_findings_per_check: 10,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rust-gate-cfg-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_config_uses_defaults() {
        let dir = make_temp_dir("missing");
        let cfg = GateConfig::load(&dir).unwrap();
        assert_eq!(cfg, GateConfig::default());
        assert_eq!(cfg.files.warn_lines, 400);
        assert_eq!(cfg.files.fail_lines, 600);
        assert_eq!(cfg.stall.threshold, 3);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn partial_toml_overrides_preserve_other_defaults() {
        let dir = make_temp_dir("partial");
        fs::write(
            dir.join(CONFIG_FILE_NAME),
            "[files]\nwarn_lines = 250\n[mutants]\nexclude = [\"src/main.rs\"]\n",
        )
        .unwrap();

        let cfg = GateConfig::load(&dir).unwrap();
        assert_eq!(cfg.files.warn_lines, 250);
        assert_eq!(cfg.files.fail_lines, 600);
        assert_eq!(cfg.mutants.exclude, vec!["src/main.rs".to_owned()]);
        assert!(cfg.lints_guard.require_unsafe_forbid);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_toml_returns_contextual_error() {
        let dir = make_temp_dir("invalid");
        fs::write(dir.join(CONFIG_FILE_NAME), "[files\nbroken = true").unwrap();

        let err = GateConfig::load(&dir).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("failed to parse TOML"), "unexpected: {msg}");
        let _ = fs::remove_dir_all(&dir);
    }
}
