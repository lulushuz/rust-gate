use super::*;
use crate::init;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_init_crate(label: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("rust-gate-scan-{label}-{nanos}"));
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    init::run_init(&dir, false).unwrap();
    dir
}

#[test]
fn clean_project_passes_scan_even_with_ignore_in_comments_and_strings() {
    let dir = temp_init_crate("clean");
    fs::write(
        dir.join("src/lib.rs"),
        "// #[ignore] in comment\npub fn sample() -> &'static str { \"#[ignore]\" }\n",
    )
    .unwrap();
    let cfg = GateConfig::load(&dir).unwrap();
    let res = run_scan(&dir, &cfg).unwrap();
    assert_eq!(
        res.status,
        CheckStatus::Pass,
        "findings: {:?}",
        res.findings
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn scan_catches_tampered_contract_weakened_lints_unjustified_ignore_and_bloat() {
    let dir = temp_init_crate("violations");
    fs::create_dir_all(dir.join("tests/contracts")).unwrap();
    fs::write(dir.join("tests/contracts/c.rs"), "#[test] fn ok() {}\n").unwrap();
    let mut cfg = GateConfig::load(&dir).unwrap();
    lock::write_lockfile(&dir, &cfg).unwrap();

    fs::write(
        dir.join("tests/contracts/c.rs"),
        "#[test] fn tampered() {}\n",
    )
    .unwrap();
    let manifest = fs::read_to_string(dir.join("Cargo.toml"))
        .unwrap()
        .replace("unwrap_used = \"deny\"", "unwrap_used = \"allow\"");
    fs::write(dir.join("Cargo.toml"), manifest).unwrap();
    fs::create_dir_all(dir.join("tests")).unwrap();
    fs::write(
        dir.join("tests/t.rs"),
        "#[test]\n#[ignore]\nfn bad() {}\n// gate-allow: needs docker\n#[test]\n#[ignore]\nfn ok() {}\n",
    )
    .unwrap();
    cfg.files.warn_lines = 5;
    cfg.files.fail_lines = 10;
    let big = "pub fn x() {}\n".repeat(12);
    fs::write(dir.join("src/big.rs"), &big).unwrap();
    fs::write(dir.join("src/exempt_big.rs"), &big).unwrap();
    cfg.files.exempt = vec!["src/exempt_*".to_owned()];

    let res = run_scan(&dir, &cfg).unwrap();
    assert_eq!(res.status, CheckStatus::Fail);
    let rules: Vec<&str> = res.findings.iter().map(|f| f.rule.as_str()).collect();
    assert!(rules.contains(&"contract-modified"), "{rules:?}");
    assert!(rules.contains(&"lints-weakened"), "{rules:?}");
    assert!(rules.contains(&"file-too-long"), "{rules:?}");
    assert_eq!(
        res.findings
            .iter()
            .filter(|f| f.rule == "unjustified-ignore")
            .count(),
        1
    );
    assert_eq!(
        res.findings
            .iter()
            .filter(|f| f.rule == "justified-ignore-audit")
            .count(),
        1
    );
    assert!(
        !res.findings
            .iter()
            .any(|f| f.file.as_deref() == Some("src/exempt_big.rs"))
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn scan_catches_forbidden_attrs_in_workspace_member_build_rs() {
    let dir = temp_init_crate("member-build-rs");
    fs::create_dir_all(dir.join("crates/sub")).unwrap();
    fs::write(
        dir.join("crates/sub/build.rs"),
        "#[allow(clippy::unwrap_used)]\nfn main() {}\n",
    )
    .unwrap();

    let cfg = GateConfig::load(&dir).unwrap();
    let res = run_scan(&dir, &cfg).unwrap();
    assert_eq!(res.status, CheckStatus::Fail);
    assert!(res.findings.iter().any(|f| {
        f.rule == "allow-attribute-forbidden" && f.file.as_deref() == Some("crates/sub/build.rs")
    }));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn scan_code_dir_covers_root_build_rs_workspace_crates_and_ignores_examples() {
    let dir = temp_init_crate("code-dirs");
    for rel in [
        "build.rs",
        "crates/sub/build.rs",
        "crates/sub/src/lib.rs",
        "crates/sub/tests/it.rs",
        "examples/demo.rs",
    ] {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let body = if rel.ends_with("lib.rs") {
            "#[allow(clippy::unwrap_used)]\npub fn f() {}\n"
        } else if rel.ends_with("it.rs") {
            "#[allow(clippy::unwrap_used)]\n#[test]\nfn t() {}\n"
        } else {
            "#[allow(clippy::unwrap_used)]\nfn main() {}\n"
        };
        fs::write(p, body).unwrap();
    }

    let cfg = GateConfig::load(&dir).unwrap();
    let res = run_scan(&dir, &cfg).unwrap();
    assert_eq!(res.status, CheckStatus::Fail);

    for expected_file in [
        "build.rs",
        "crates/sub/build.rs",
        "crates/sub/src/lib.rs",
        "crates/sub/tests/it.rs",
    ] {
        assert!(
            res.findings.iter().any(|f| {
                f.rule == "allow-attribute-forbidden" && f.file.as_deref() == Some(expected_file)
            }),
            "expected finding for {expected_file}, got {:?}",
            res.findings
        );
    }
    assert!(
        !res.findings
            .iter()
            .any(|f| f.file.as_deref() == Some("examples/demo.rs")),
        "examples/demo.rs should not be scanned as code dir: {:?}",
        res.findings
    );

    let _ = fs::remove_dir_all(&dir);
}
