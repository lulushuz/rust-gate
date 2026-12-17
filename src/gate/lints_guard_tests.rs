use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_ws(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("rust-gate-lg-{label}-{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn rejects_deny_when_opt_in_allow_attributes_forbid_is_enabled() {
    let dir = temp_ws("allow_forbid");
    fs::write(
        dir.join("Cargo.toml"),
        r#"[package]
name = "demo"
version = "0.1.0"
[lints.rust]
unsafe_code = "forbid"
[lints.clippy]
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
unimplemented = "deny"
allow_attributes = "deny"
"#,
    )
    .unwrap();

    let default_cfg = GateConfig::default();
    assert_eq!(check_manifest_lints(&dir, &default_cfg), Vec::new());

    let mut strict_cfg = GateConfig::default();
    strict_cfg.lints_guard.require_allow_attributes_forbid = true;
    let findings = check_manifest_lints(&dir, &strict_cfg);
    assert!(
        findings
            .iter()
            .any(|f| f.rule == "lints-weakened" && f.message.contains("allow_attributes"))
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn validates_workspace_member_lint_inheritance() {
    let dir = temp_ws("ws_members");
    fs::write(
        dir.join("Cargo.toml"),
        r#"[workspace]
members = ["crates/*"]
[workspace.lints.rust]
unsafe_code = "forbid"
[workspace.lints.clippy]
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
unimplemented = "deny"
allow_attributes = "forbid"
"#,
    )
    .unwrap();

    fs::create_dir_all(dir.join("crates/good")).unwrap();
    fs::write(
        dir.join("crates/good/Cargo.toml"),
        "[package]\nname = \"good\"\nversion = \"0.1.0\"\n[lints]\nworkspace = true\n",
    )
    .unwrap();

    fs::create_dir_all(dir.join("crates/sneaky")).unwrap();
    fs::write(
        dir.join("crates/sneaky/Cargo.toml"),
        "[package]\nname = \"sneaky\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();

    let cfg = GateConfig::default();
    let findings = check_manifest_lints(&dir, &cfg);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].rule, "workspace-member-lints-missing");
    assert_eq!(
        findings[0].file.as_deref(),
        Some("crates/sneaky/Cargo.toml")
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn non_virtual_workspace_root_inheriting_workspace_lints_resolves_workspace_table() {
    let dir = temp_ws("non_virtual_ws");
    let manifest = r#"[package]
name = "root-pkg"
version = "0.1.0"
edition = "2024"

[workspace]
members = ["crates/*"]

[workspace.lints.rust]
unsafe_code = "forbid"

[workspace.lints.clippy]
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
unimplemented = "deny"
allow_attributes = "deny"

[lints]
workspace = true
"#;
    fs::write(dir.join("Cargo.toml"), manifest).unwrap();

    fs::create_dir_all(dir.join("crates/sub")).unwrap();
    fs::write(
        dir.join("crates/sub/Cargo.toml"),
        "[package]\nname = \"sub\"\nversion = \"0.1.0\"\n[lints]\nworkspace = true\n",
    )
    .unwrap();

    let cfg = GateConfig::default();
    assert_eq!(check_manifest_lints(&dir, &cfg), Vec::new());

    fs::write(
        dir.join("Cargo.toml"),
        manifest.replace("unwrap_used = \"deny\"", "unwrap_used = \"allow\""),
    )
    .unwrap();
    let findings = check_manifest_lints(&dir, &cfg);
    assert!(findings.iter().any(|f| {
        f.rule == "lints-weakened"
            && f.file.as_deref() == Some("Cargo.toml")
            && f.message.contains("unwrap_used")
    }));

    let _ = fs::remove_dir_all(&dir);
}
