use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_project(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("rust-gate-lock-{label}-{nanos}"));
    fs::create_dir_all(dir.join("tests/contracts")).unwrap();
    dir
}

#[test]
fn clean_write_and_verify_ignores_dotfiles_and_locks_protected_configs() {
    let dir = temp_project("clean");
    let cfg = GateConfig::default();
    fs::write(dir.join("tests/contracts/.gitkeep"), "").unwrap();
    fs::write(dir.join("tests/contracts/b.rs"), "#[test] fn b() {}\n").unwrap();
    fs::write(dir.join("tests/contracts/a.rs"), "#[test] fn a() {}\n").unwrap();
    fs::write(dir.join("rust-gate.toml"), "[files]\nwarn_lines = 400\n").unwrap();
    fs::write(dir.join("clippy.toml"), "allow-unwrap-in-tests = true\n").unwrap();

    let written = write_lockfile(&dir, &cfg).unwrap();
    assert_eq!(written.count, 2);
    assert!(written.ok);

    let checked = check_lockfile(&dir, &cfg).unwrap();
    assert!(checked.ok);
    assert_eq!(checked.mismatches, Vec::<ContractMismatch>::new());

    // Tamper protected config and also try clearing protected_files in config!
    fs::write(
        dir.join("rust-gate.toml"),
        "[files]\nwarn_lines = 99999\n[contracts]\nprotected_files = []\n",
    )
    .unwrap();
    let tampered_cfg = GateConfig::load(&dir).unwrap();
    let mismatches = verify_lockfile(&dir, &tampered_cfg).unwrap();
    assert!(mismatches.iter().any(|m| matches!(
        m,
        ContractMismatch::ConfigModified { path, .. } if path == "rust-gate.toml"
    )));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn verify_detects_missing_lockfile_modified_deleted_and_unlocked() {
    let dir = temp_project("mismatches");
    let cfg = GateConfig::default();
    let a_path = dir.join("tests/contracts/a.rs");
    let b_path = dir.join("tests/contracts/b.rs");
    fs::write(&a_path, "#[test] fn a() {}\n").unwrap();

    let missing = verify_lockfile(&dir, &cfg).unwrap();
    assert!(matches!(
        missing.as_slice(),
        [ContractMismatch::MissingLockfile { file_count: 1, .. }]
    ));

    write_lockfile(&dir, &cfg).unwrap();

    fs::write(&a_path, "#[test] fn a() { /* edited */ }\n").unwrap();
    let modified = verify_lockfile(&dir, &cfg).unwrap();
    assert!(matches!(
        modified.as_slice(),
        [ContractMismatch::Modified { path, .. }] if path == "tests/contracts/a.rs"
    ));

    fs::remove_file(&a_path).unwrap();
    fs::write(&b_path, "#[test] fn b() {}\n").unwrap();
    let mixed = verify_lockfile(&dir, &cfg).unwrap();
    assert_eq!(mixed.len(), 2);
    assert!(mixed.iter().any(
        |m| matches!(m, ContractMismatch::Deleted { path } if path == "tests/contracts/a.rs")
    ));
    assert!(mixed.iter().any(
        |m| matches!(m, ContractMismatch::Unlocked { path } if path == "tests/contracts/b.rs")
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn verify_rejects_symlinks_in_contracts_and_protected_configs() {
    use std::os::unix::fs::symlink;

    let dir = temp_project("symlinks");
    let cfg = GateConfig::default();
    let real_file = dir.join("real.rs");
    fs::write(&real_file, "#[test] fn x() {}\n").unwrap();
    symlink(&real_file, dir.join("tests/contracts/link.rs")).unwrap();

    let mismatches = verify_lockfile(&dir, &cfg).unwrap();
    assert!(mismatches.iter().any(|m| matches!(
        m,
        ContractMismatch::SymlinkForbidden { path } if path == "tests/contracts/link.rs"
    )));
    let _ = fs::remove_dir_all(&dir);
}
