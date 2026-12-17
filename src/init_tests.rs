use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_crate(label: &str, manifest: &str, files: &[&str]) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("rust-gate-init-{label}-{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("Cargo.toml"), manifest).unwrap();
    for rel in files {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "").unwrap();
    }
    dir
}

#[test]
fn initializes_bin_project_preserving_comments_and_respecting_force() {
    let manifest = "# Keep this comment\n[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    let dir = temp_crate("bin", manifest, &["src/main.rs"]);

    let first = run_init(&dir, false).unwrap();
    assert_eq!(first.project_kind, ProjectKind::Bin);
    assert!(first.created.contains(&"AGENTS.md".to_owned()));
    assert!(first.created.contains(&"rust-gate.toml".to_owned()));
    assert!(first.created.contains(&"clippy.toml".to_owned()));
    assert!(first.created.contains(&"deny.toml".to_owned()));
    assert!(first.created.contains(&".gitignore".to_owned()));
    assert!(first.created.contains(&"contracts.lock".to_owned()));
    assert!(first.updated.contains(&"Cargo.toml".to_owned()));
    assert!(dir.join("contracts.lock").exists());
    assert!(
        fs::read_to_string(dir.join(".gitignore"))
            .unwrap()
            .contains(".rust-gate/")
    );

    let updated_toml = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(updated_toml.contains("# Keep this comment"));
    assert!(updated_toml.contains("unsafe_code = \"forbid\""));
    assert!(updated_toml.contains("unwrap_used = \"deny\""));
    assert!(updated_toml.contains("allow_attributes = \"deny\""));

    fs::write(dir.join("AGENTS.md"), "custom").unwrap();
    let second = run_init(&dir, false).unwrap();
    assert!(second.skipped.contains(&"AGENTS.md".to_owned()));
    assert!(second.skipped.contains(&"contracts.lock".to_owned()));
    assert_eq!(fs::read_to_string(dir.join("AGENTS.md")).unwrap(), "custom");

    let forced = run_init(&dir, true).unwrap();
    assert!(forced.updated.contains(&"AGENTS.md".to_owned()));
    assert!(forced.updated.contains(&"contracts.lock".to_owned()));
    assert!(!forced.created.contains(&"contracts.lock".to_owned()));
    assert!(
        fs::read_to_string(dir.join("AGENTS.md"))
            .unwrap()
            .contains("Agent Constitution")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn detects_lib_bin_lib_and_workspace_and_appends_gitignore() {
    let lib_dir = temp_crate(
        "lib",
        "[package]\nname = \"l\"\nversion = \"0.1.0\"\n",
        &["src/lib.rs"],
    );
    assert_eq!(detect_project_kind(&lib_dir).unwrap(), ProjectKind::Lib);
    let _ = fs::remove_dir_all(&lib_dir);

    let both_dir = temp_crate(
        "both",
        "[package]\nname = \"b\"\nversion = \"0.1.0\"\n",
        &["src/lib.rs", "src/main.rs"],
    );
    assert_eq!(
        detect_project_kind(&both_dir).unwrap(),
        ProjectKind::BinAndLib
    );
    let _ = fs::remove_dir_all(&both_dir);

    let ws_dir = temp_crate(
        "ws",
        "[workspace]\nmembers = [\"crates/a\"]\nresolver = \"2\"\n",
        &[],
    );
    fs::write(ws_dir.join(".gitignore"), "/target").unwrap();
    let report = run_init(&ws_dir, false).unwrap();
    assert_eq!(report.project_kind, ProjectKind::Workspace);
    assert!(report.updated.contains(&".gitignore".to_owned()));
    assert_eq!(
        fs::read_to_string(ws_dir.join(".gitignore")).unwrap(),
        "/target\n.rust-gate/\n"
    );
    let ws_toml = fs::read_to_string(ws_dir.join("Cargo.toml")).unwrap();
    assert!(ws_toml.contains("[workspace.lints.rust]"));
    assert!(ws_toml.contains("[workspace.lints.clippy]"));
    let _ = fs::remove_dir_all(&ws_dir);
}

#[test]
fn scaffolded_ci_workflow_installs_all_strict_deep_tools() {
    let dir = temp_crate(
        "ci-tools",
        "[package]\nname = \"cicheck\"\nversion = \"0.1.0\"\n",
        &["src/lib.rs"],
    );
    let report = run_init(&dir, false).unwrap();
    assert!(
        report
            .created
            .contains(&".github/workflows/rust-gate.yml".to_owned())
    );
    let ci = fs::read_to_string(dir.join(".github/workflows/rust-gate.yml")).unwrap();
    for required in [
        "cargo-deny",
        "cargo-mutants",
        "cargo-nextest",
        "cargo-machete",
        "rust-gate deep --strict --all-mutants --json",
    ] {
        assert!(ci.contains(required), "missing `{required}` in ci.yml");
    }
    let _ = fs::remove_dir_all(&dir);
}
