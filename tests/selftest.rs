//! Integration proof suite verifying `rust-gate` catches real agent cheats and weak tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

fn gate_bin() -> &'static str {
    env!("CARGO_BIN_EXE_rust-gate")
}

struct TempProject {
    root: PathBuf,
}

impl TempProject {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "rust-gate-selftest-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(
            root.join("src/lib.rs"),
            "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn adds_numbers() {\n        assert_eq!(add(2, 3), 5);\n    }\n}\n",
        )
        .unwrap();
        Self { root }
    }

    fn path(&self) -> &Path {
        &self.root
    }

    fn run_gate(&self, args: &[&str]) -> Output {
        Command::new(gate_bin())
            .args(args)
            .current_dir(&self.root)
            .output()
            .unwrap()
    }

    fn run_gate_json(&self, args: &[&str]) -> (bool, Value) {
        let out = self.run_gate(args);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let parsed: Value =
            serde_json::from_str(&stdout).expect("valid JSON output from rust-gate");
        (out.status.success(), parsed)
    }

    fn init(&self) {
        let out = self.run_gate(&["init"]);
        assert!(
            out.status.success(),
            "init failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn find_check<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .expect("expected check in GateReport")
}

fn has_rule(check: &Value, rule: &str) -> bool {
    check["findings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["rule"] == rule)
}

#[test]
fn selftest_clean_project_passes_init_lock_scan_and_check() {
    let proj = TempProject::new("clean");
    proj.init();

    fs::write(
        proj.path().join("tests/contracts/contract_smoke.rs"),
        "#[test]\nfn contract_adds() {\n    assert_eq!(fixture::add(10, 20), 30);\n}\n",
    )
    .unwrap();

    let (lock_ok, lock_json) = proj.run_gate_json(&["lock", "--json"]);
    assert!(lock_ok);
    assert_eq!(lock_json["count"], 1);

    let (scan_ok, scan_json) = proj.run_gate_json(&["scan", "--json"]);
    assert!(scan_ok);
    assert_eq!(scan_json["status"], "pass");

    let (check_ok, check_json) = proj.run_gate_json(&["check", "--json"]);
    assert!(check_ok, "check failed: {check_json}");
    assert_eq!(check_json["status"], "pass");
}

#[test]
fn selftest_catches_tampered_unlocked_and_deleted_contracts() {
    let proj = TempProject::new("contracts");
    proj.init();

    let c1 = proj.path().join("tests/contracts/c1.rs");
    let c2 = proj.path().join("tests/contracts/c2.rs");
    fs::write(&c1, "#[test]\nfn c1() {}\n").unwrap();
    assert!(proj.run_gate(&["lock"]).status.success());

    // Tamper c1
    fs::write(&c1, "#[test]\nfn c1_weakened() {}\n").unwrap();
    let (ok, report) = proj.run_gate_json(&["check", "--json"]);
    assert!(!ok);
    assert_eq!(report["status"], "fail");
    assert!(has_rule(find_check(&report, "scan"), "contract-modified"));

    // Delete c1 and add unlocked c2
    fs::remove_file(&c1).unwrap();
    fs::write(&c2, "#[test]\nfn c2() {}\n").unwrap();
    let (ok2, report2) = proj.run_gate_json(&["scan", "--json"]);
    assert!(!ok2);
    assert!(has_rule(&report2, "contract-deleted"));
    assert!(has_rule(&report2, "contract-unlocked"));
}

#[test]
fn selftest_catches_unjustified_ignore_and_allows_justified() {
    let proj = TempProject::new("ignore");
    proj.init();
    fs::write(
        proj.path().join("tests/integration.rs"),
        "#[test]\n#[ignore]\nfn sneaky() {}\n",
    )
    .unwrap();

    let (ok, scan) = proj.run_gate_json(&["scan", "--json"]);
    assert!(!ok);
    assert!(has_rule(&scan, "unjustified-ignore"));

    fs::write(
        proj.path().join("tests/integration.rs"),
        "// gate-allow: requires external hardware\n#[test]\n#[ignore]\nfn allowed() {}\n",
    )
    .unwrap();

    let (ok2, scan2) = proj.run_gate_json(&["scan", "--json"]);
    assert!(ok2, "expected pass with gate-allow: {scan2}");
}

#[test]
fn selftest_catches_bloated_source_file_and_weakened_lints() {
    let proj = TempProject::new("bloat_and_lints");
    proj.init();

    // Lower line limits for fast test
    let cfg_text = fs::read_to_string(proj.path().join("rust-gate.toml"))
        .unwrap()
        .replace("warn_lines = 400", "warn_lines = 4")
        .replace("fail_lines = 600", "fail_lines = 8");
    fs::write(proj.path().join("rust-gate.toml"), cfg_text).unwrap();
    fs::write(
        proj.path().join("src/bloated.rs"),
        "pub fn f() {}\n".repeat(12),
    )
    .unwrap();

    // Weaken Cargo.toml lints
    let manifest = fs::read_to_string(proj.path().join("Cargo.toml"))
        .unwrap()
        .replace("unwrap_used = \"deny\"", "unwrap_used = \"allow\"");
    fs::write(proj.path().join("Cargo.toml"), manifest).unwrap();

    let (ok, scan) = proj.run_gate_json(&["scan", "--json"]);
    assert!(!ok);
    assert!(has_rule(&scan, "file-too-long"));
    assert!(has_rule(&scan, "lints-weakened"));
}

#[test]
fn selftest_catches_unwrap_via_clippy_and_detects_three_strike_stall() {
    let proj = TempProject::new("unwrap_stall");
    proj.init();

    fs::write(
        proj.path().join("src/lib.rs"),
        "pub fn bad(val: Option<i32>) -> i32 {\n    val.unwrap()\n}\n",
    )
    .unwrap();

    for strike in 1..=3 {
        let (ok, report) = proj.run_gate_json(&["check", "--json"]);
        assert!(!ok);
        assert_eq!(report["status"], "fail");
        assert!(has_rule(
            find_check(&report, "clippy"),
            "clippy::unwrap_used"
        ));
        assert_eq!(report["consecutive_same_failures"], strike);
        if strike < 3 {
            assert_eq!(report["stall_detected"], false);
        } else {
            assert_eq!(report["stall_detected"], true);
            assert!(report["next"].as_str().unwrap().contains("STALL DETECTED"));
        }
    }
}
