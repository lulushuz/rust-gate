//! Project scaffolding and `Cargo.toml` strict lint injection for `rust-gate init`.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use toml_edit::{DocumentMut, InlineTable, Item, Table, Value};

use crate::config::GateConfig;
use crate::lock;

const TPL_AGENTS: &str = include_str!("../templates/AGENTS.md");
const TPL_CONFIG: &str = include_str!("../templates/rust-gate.toml");
const TPL_CLIPPY: &str = include_str!("../templates/clippy.toml");
const TPL_DENY: &str = include_str!("../templates/deny.toml");
const TPL_CI: &str = include_str!("../templates/ci.yml");

/// Detected Cargo package layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectKind {
    Bin,
    Lib,
    BinAndLib,
    Workspace,
}

impl ProjectKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Bin => "bin",
            Self::Lib => "lib",
            Self::BinAndLib => "bin+lib",
            Self::Workspace => "workspace",
        }
    }
}

/// Summary of files scaffolded or updated by `rust-gate init`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitReport {
    pub project_kind: ProjectKind,
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub skipped: Vec<String>,
    pub lockfile: String,
    pub locked_contracts: usize,
}

/// Detect the Cargo project layout from `Cargo.toml` and `src/`.
pub fn detect_project_kind(root: &Path) -> Result<ProjectKind> {
    let manifest_path = root.join("Cargo.toml");
    if !manifest_path.exists() {
        bail!("no Cargo.toml found at {}", root.display());
    }
    let raw = fs::read_to_string(&manifest_path)
        .with_context(|| format!("failed to read {}", manifest_path.display()))?;
    let doc: DocumentMut = raw
        .parse()
        .with_context(|| format!("failed to parse {}", manifest_path.display()))?;

    if doc.contains_key("workspace") && !doc.contains_key("package") {
        return Ok(ProjectKind::Workspace);
    }

    let has_lib = doc.contains_key("lib") || root.join("src/lib.rs").exists();
    let has_bin = doc.contains_key("bin") || root.join("src/main.rs").exists();
    match (has_bin, has_lib) {
        (true, true) => Ok(ProjectKind::BinAndLib),
        (false, true) => Ok(ProjectKind::Lib),
        _ => Ok(ProjectKind::Bin),
    }
}

/// Scaffold `rust-gate` configuration, templates, strict lints, and initial lockfile.
pub fn run_init(root: &Path, force: bool) -> Result<InitReport> {
    let kind = detect_project_kind(root)?;
    let mut created = Vec::new();
    let mut updated = Vec::new();
    let mut skipped = Vec::new();

    let templates: [(&str, &str); 5] = [
        ("rust-gate.toml", TPL_CONFIG),
        ("clippy.toml", TPL_CLIPPY),
        ("deny.toml", TPL_DENY),
        ("AGENTS.md", TPL_AGENTS),
        (".github/workflows/rust-gate.yml", TPL_CI),
    ];

    for (rel, content) in templates {
        write_template(
            root,
            rel,
            content,
            force,
            &mut created,
            &mut updated,
            &mut skipped,
        )?;
    }

    let contracts_keep = "tests/contracts/.gitkeep";
    if !root.join(contracts_keep).exists() {
        write_template(
            root,
            contracts_keep,
            "",
            false,
            &mut created,
            &mut updated,
            &mut skipped,
        )?;
    }

    if inject_manifest_lints(root, kind, force)? {
        updated.push("Cargo.toml".to_owned());
    } else {
        skipped.push("Cargo.toml (lints already present)".to_owned());
    }

    let cfg = GateConfig::load(root)?;
    let lock_path = root.join(&cfg.contracts.lockfile);
    let locked_contracts = if !lock_path.exists() || force {
        let report = lock::write_lockfile(root, &cfg)?;
        if lock_path.exists() && !created.contains(&cfg.contracts.lockfile) {
            created.push(cfg.contracts.lockfile.clone());
        }
        report.count
    } else {
        lock::check_lockfile(root, &cfg)?.count
    };

    Ok(InitReport {
        project_kind: kind,
        created,
        updated,
        skipped,
        lockfile: cfg.contracts.lockfile,
        locked_contracts,
    })
}

fn write_template(
    root: &Path,
    rel: &str,
    content: &str,
    force: bool,
    created: &mut Vec<String>,
    updated: &mut Vec<String>,
    skipped: &mut Vec<String>,
) -> Result<()> {
    let dest = root.join(rel);
    let existed = dest.exists();
    if existed && !force {
        skipped.push(rel.to_owned());
        return Ok(());
    }
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    fs::write(&dest, content).with_context(|| format!("failed to write {}", dest.display()))?;
    if existed {
        updated.push(rel.to_owned());
    } else {
        created.push(rel.to_owned());
    }
    Ok(())
}

fn inject_manifest_lints(root: &Path, kind: ProjectKind, force: bool) -> Result<bool> {
    let manifest_path = root.join("Cargo.toml");
    let raw = fs::read_to_string(&manifest_path)
        .with_context(|| format!("failed to read {}", manifest_path.display()))?;
    let mut doc: DocumentMut = raw
        .parse()
        .with_context(|| format!("failed to parse {}", manifest_path.display()))?;

    let mut changed = false;
    let lints_table = if kind == ProjectKind::Workspace {
        let ws = ensure_table(doc.as_table_mut(), "workspace", &mut changed)?;
        ensure_table(ws, "lints", &mut changed)?
    } else {
        ensure_table(doc.as_table_mut(), "lints", &mut changed)?
    };

    let rust_table = ensure_table(lints_table, "rust", &mut changed)?;
    changed |= set_str_lint(rust_table, "unsafe_code", "forbid", force);

    let clippy_table = ensure_table(lints_table, "clippy", &mut changed)?;
    changed |= set_level_priority_lint(clippy_table, "all", "deny", -1, force);
    changed |= set_level_priority_lint(clippy_table, "pedantic", "warn", -1, force);

    for lint in [
        "unwrap_used",
        "expect_used",
        "panic",
        "todo",
        "unimplemented",
        "allow_attributes",
    ] {
        changed |= set_str_lint(clippy_table, lint, "deny", force);
    }

    for allowed in [
        "module_name_repetitions",
        "missing_errors_doc",
        "missing_panics_doc",
        "must_use_candidate",
    ] {
        changed |= set_str_lint(clippy_table, allowed, "allow", false);
    }

    if changed {
        fs::write(&manifest_path, doc.to_string())
            .with_context(|| format!("failed to write {}", manifest_path.display()))?;
    }
    Ok(changed)
}

fn ensure_table<'a>(parent: &'a mut Table, key: &str, changed: &mut bool) -> Result<&'a mut Table> {
    if !parent.contains_key(key) || !parent[key].is_table() {
        let mut table = Table::new();
        table.set_implicit(true);
        parent.insert(key, Item::Table(table));
        *changed = true;
    }
    match parent.get_mut(key) {
        Some(Item::Table(table)) => Ok(table),
        _ => bail!("failed to access TOML table `{key}`"),
    }
}

fn set_str_lint(table: &mut Table, key: &str, value: &str, overwrite: bool) -> bool {
    if !overwrite && table.contains_key(key) {
        return false;
    }
    table.insert(key, toml_edit::value(value));
    true
}

fn set_level_priority_lint(
    table: &mut Table,
    key: &str,
    level: &str,
    priority: i64,
    overwrite: bool,
) -> bool {
    if !overwrite && table.contains_key(key) {
        return false;
    }
    let mut inline = InlineTable::new();
    inline.insert("level", Value::from(level));
    inline.insert("priority", Value::from(priority));
    table.insert(key, Item::Value(Value::InlineTable(inline)));
    true
}

/// Format a human-readable initialization summary.
pub fn render_human(report: &InitReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "rust-gate initialized ({} project)",
        report.project_kind.as_str()
    );
    for item in &report.created {
        let _ = writeln!(out, "  created: {item}");
    }
    for item in &report.updated {
        let _ = writeln!(out, "  updated: {item}");
    }
    for item in &report.skipped {
        let _ = writeln!(out, "  skipped: {item}");
    }
    let _ = writeln!(
        out,
        "  locked:  {} ({} contract file(s))",
        report.lockfile, report.locked_contracts
    );
    out
}

#[cfg(test)]
mod tests {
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
        assert!(first.updated.contains(&"Cargo.toml".to_owned()));
        assert!(dir.join("contracts.lock").exists());

        let updated_toml = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        assert!(updated_toml.contains("# Keep this comment"));
        assert!(updated_toml.contains("unsafe_code = \"forbid\""));
        assert!(updated_toml.contains("unwrap_used = \"deny\""));

        fs::write(dir.join("AGENTS.md"), "custom").unwrap();
        let second = run_init(&dir, false).unwrap();
        assert!(second.skipped.contains(&"AGENTS.md".to_owned()));
        assert_eq!(fs::read_to_string(dir.join("AGENTS.md")).unwrap(), "custom");

        let forced = run_init(&dir, true).unwrap();
        assert!(forced.updated.contains(&"AGENTS.md".to_owned()));
        assert!(
            fs::read_to_string(dir.join("AGENTS.md"))
                .unwrap()
                .contains("Agent Constitution")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_lib_bin_lib_and_workspace_and_injects_workspace_lints() {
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
        let report = run_init(&ws_dir, false).unwrap();
        assert_eq!(report.project_kind, ProjectKind::Workspace);
        let ws_toml = fs::read_to_string(ws_dir.join("Cargo.toml")).unwrap();
        assert!(ws_toml.contains("[workspace.lints.rust]"));
        assert!(ws_toml.contains("[workspace.lints.clippy]"));
        let _ = fs::remove_dir_all(&ws_dir);
    }
}
