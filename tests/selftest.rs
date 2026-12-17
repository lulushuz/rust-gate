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
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT\"\n",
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
    assert!(has_rule(&scan2, "justified-ignore-audit"));
}

#[test]
fn selftest_catches_bloated_source_file_and_weakened_lints() {
    let proj = TempProject::new("bloat_and_lints");
    proj.init();

    // Lower line limits for fast test and re-lock as human would.
    let cfg_text = fs::read_to_string(proj.path().join("rust-gate.toml"))
        .unwrap()
        .replace("warn_lines = 400", "warn_lines = 4")
        .replace("fail_lines = 600", "fail_lines = 8");
    fs::write(proj.path().join("rust-gate.toml"), cfg_text).unwrap();
    assert!(proj.run_gate(&["lock"]).status.success());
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

#[test]
fn selftest_strict_mode_honesty_on_check_and_deep() {
    let proj = TempProject::new("strict");
    proj.init();

    let (check_ok, check_report) = proj.run_gate_json(&["check", "--strict", "--json"]);
    assert!(check_ok, "check --strict failed: {check_report}");
    assert_eq!(check_report["summary"]["skipped"], 0);

    let (deep_ok, deep_report) = proj.run_gate_json(&["deep", "--json"]);
    assert!(deep_ok, "non-strict deep failed: {deep_report}");

    let skipped = deep_report["summary"]["skipped"].as_u64().unwrap();
    let (strict_ok, strict_report) = proj.run_gate_json(&["deep", "--strict", "--json"]);
    if skipped > 0 {
        assert!(!strict_ok, "strict mode must fail when checks are skipped");
        assert!(
            strict_report["next"]
                .as_str()
                .unwrap()
                .contains("Strict mode failed")
        );
    } else {
        assert!(strict_ok);
    }
}

#[test]
fn selftest_deep_catches_surviving_mutant_in_untracked_greenfield_file() {
    let proj = TempProject::new("greenfield_mutants");
    proj.init();

    // Initialize git repo and commit scaffolding, leaving src/lib.rs UNTRACKED.
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(proj.path())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "commit.gpgsign", "false"]);

    // Generate Cargo.lock before committing baseline scaffold.
    let gen_lock = Command::new("cargo")
        .args(["generate-lockfile"])
        .current_dir(proj.path())
        .output()
        .unwrap();
    assert!(gen_lock.status.success());

    git(&[
        "add",
        "Cargo.toml",
        "Cargo.lock",
        "rust-gate.toml",
        "clippy.toml",
        "deny.toml",
        "AGENTS.md",
        "contracts.lock",
    ]);
    git(&["commit", "-m", "baseline scaffold"]);

    // Weak test in untracked src/lib.rs: executes `add` without asserting output.
    fs::write(
        proj.path().join("src/lib.rs"),
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn weak_smoke() {\n        let _ = add(0, 0);\n    }\n}\n",
    )
    .unwrap();

    let (ok_weak, report_weak) = proj.run_gate_json(&["deep", "--json"]);
    let mutants_weak = find_check(&report_weak, "mutants");
    if mutants_weak["status"] == "skipped" {
        // Optional tool absent on host; skip mutation assertion honestly.
        return;
    }

    assert!(
        !ok_weak,
        "expected weak greenfield test to fail mutants: {report_weak}"
    );
    assert_eq!(mutants_weak["status"], "fail");
    assert!(has_rule(mutants_weak, "mutant-survived"));

    // Replace with real boundary assertions that kill all mutants.
    fs::write(
        proj.path().join("src/lib.rs"),
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn kills_mutants() {\n        assert_eq!(add(2, 3), 5);\n        assert_eq!(add(-1, 4), 3);\n    }\n}\n",
    )
    .unwrap();

    let (ok_strong, report_strong) = proj.run_gate_json(&["deep", "--json"]);
    assert!(
        ok_strong,
        "expected strong tests to pass deep: {report_strong}"
    );
    assert_eq!(find_check(&report_strong, "mutants")["status"], "pass");
}

#[test]
fn selftest_catches_config_tampering_even_when_guards_disabled() {
    let proj = TempProject::new("config_tamper");
    proj.init();

    // Agent attempts to disable all guards and redirect lockfile inside rust-gate.toml
    fs::write(
        proj.path().join("rust-gate.toml"),
        "[contracts]\nlockfile = \"fake.lock\"\nprotected_files = []\n[lints_guard]\nenabled = false\n[scan]\nforbid_unjustified_ignore = false\n",
    )
    .unwrap();

    let (ok, scan) = proj.run_gate_json(&["scan", "--json"]);
    assert!(!ok);
    assert!(has_rule(&scan, "config-tampered"), "got: {scan}");
}

#[test]
fn selftest_catches_multiline_cfg_attr_ignore_cfg_any_and_allow_expect_bypass() {
    let proj = TempProject::new("attr_bypasses");
    proj.init();

    fs::write(
        proj.path().join("src/lib.rs"),
        "#![allow(clippy::unwrap_used)]\npub fn f(v: Option<i32>) -> i32 {\n    #[expect(clippy::unwrap_used)]\n    v.unwrap()\n}\n",
    )
    .unwrap();
    fs::write(
        proj.path().join("tests/sneaky.rs"),
        "#[cfg(any())]\n#[test]\nfn gone() {}\n\n#[cfg_attr(\n    all(),\n    ignore\n)]\n#[test]\nfn hidden() {}\n",
    )
    .unwrap();

    let (ok, scan) = proj.run_gate_json(&["scan", "--json"]);
    assert!(!ok);
    assert!(has_rule(&scan, "allow-attribute-forbidden"), "{scan}");
    assert!(has_rule(&scan, "expect-bypass-forbidden"), "{scan}");
    assert!(has_rule(&scan, "cfg-disabled-code"), "{scan}");
    assert!(has_rule(&scan, "unjustified-ignore"), "{scan}");
}

#[test]
fn selftest_catches_workspace_member_missing_lint_inheritance() {
    let proj = TempProject::new("ws_member");
    fs::remove_dir_all(proj.path().join("src")).unwrap();
    fs::write(
        proj.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    fs::create_dir_all(proj.path().join("crates/app/src")).unwrap();
    fs::write(
        proj.path().join("crates/app/Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(proj.path().join("crates/app/src/main.rs"), "fn main() {}\n").unwrap();

    proj.init();
    let (ok, scan) = proj.run_gate_json(&["scan", "--json"]);
    assert!(!ok);
    assert!(has_rule(&scan, "workspace-member-lints-missing"), "{scan}");
}

#[cfg(unix)]
#[test]
fn selftest_catches_contract_symlink() {
    use std::os::unix::fs::symlink;

    let proj = TempProject::new("symlink");
    proj.init();
    let outside = proj.path().join("outside.rs");
    fs::write(&outside, "#[test] fn fake() {}\n").unwrap();
    symlink(&outside, proj.path().join("tests/contracts/evil.rs")).unwrap();

    let (ok, scan) = proj.run_gate_json(&["scan", "--json"]);
    assert!(!ok);
    assert!(has_rule(&scan, "contract-symlink-forbidden"), "{scan}");
}
