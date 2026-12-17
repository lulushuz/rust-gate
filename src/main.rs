use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "rust-gate",
    version,
    about = "Deterministic verification and anti-cheat harness for greenfield Rust projects"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Initialize rust-gate templates, strict Cargo.toml lints, and contracts.lock.
    Init {
        /// Target project directory (defaults to current directory).
        #[arg(long, value_name = "DIR")]
        path: Option<PathBuf>,
        /// Overwrite existing config/template files.
        #[arg(long)]
        force: bool,
        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Check required and optional Rust verification tools on this machine.
    Doctor {
        /// Target project directory (defaults to current directory).
        #[arg(long, value_name = "DIR")]
        path: Option<PathBuf>,
        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Hash tests/contracts/ into contracts.lock (human approval step) or verify with --check.
    Lock {
        /// Target project directory (defaults to current directory).
        #[arg(long, value_name = "DIR")]
        path: Option<PathBuf>,
        /// Verify contracts.lock without modifying it.
        #[arg(long)]
        check: bool,
        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Run zero-compile anti-cheat and file-bloat checks.
    Scan {
        /// Target project directory (defaults to current directory).
        #[arg(long, value_name = "DIR")]
        path: Option<PathBuf>,
        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Run fast verification gate (scan + fmt + clippy + tests).
    Check {
        /// Target project directory (defaults to current directory).
        #[arg(long, value_name = "DIR")]
        path: Option<PathBuf>,
        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
        /// Fail if any check is skipped due to a missing tool.
        #[arg(long)]
        strict: bool,
    },
    /// Run deep verification gate (check + cargo-deny + smart cargo-mutants + optional miri/machete).
    Deep {
        /// Target project directory (defaults to current directory).
        #[arg(long, value_name = "DIR")]
        path: Option<PathBuf>,
        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
        /// Fail if any check is skipped due to a missing tool.
        #[arg(long)]
        strict: bool,
        /// Mutate the entire crate instead of targeting git diff + untracked files.
        #[arg(long)]
        all_mutants: bool,
        /// Git base ref/commit for diff-based mutation targeting (e.g. origin/main).
        #[arg(long, value_name = "REF")]
        base_ref: Option<String>,
    },
    /// Search or retrieve embedded Modern Rust guidance.
    Guide {
        #[command(subcommand)]
        action: GuideCommands,
    },
}

#[derive(Debug, Subcommand)]
enum GuideCommands {
    /// Search embedded guides by keyword.
    Search {
        /// Search query (2-5 keywords work best).
        query: String,
        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Retrieve one or more guides by comma-separated IDs.
    Get {
        /// Guide ID or comma-separated IDs (e.g. ownership-borrowing,error-handling).
        id: String,
        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
    /// List all available embedded Modern Rust guides.
    List {
        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    match cli.command {
        Commands::Doctor { path, json } => {
            let root = rust_gate::resolve_root(path)?;
            let report = rust_gate::doctor::run_doctor_in(&root);
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", rust_gate::doctor::render_human(&report));
            }
            Ok(if report.ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        Commands::Init { path, force, json } => {
            let root = rust_gate::resolve_root(path)?;
            let report = rust_gate::init::run_init(&root, force)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", rust_gate::init::render_human(&report));
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Lock { path, check, json } => {
            let root = rust_gate::resolve_root(path)?;
            let cfg = rust_gate::config::GateConfig::load(&root)?;
            let report = if check {
                rust_gate::lock::check_lockfile(&root, &cfg)?
            } else {
                rust_gate::lock::write_lockfile(&root, &cfg)?
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", rust_gate::lock::render_human(&report));
            }
            Ok(if report.ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        Commands::Scan { path, json } => {
            let root = rust_gate::resolve_root(path)?;
            let cfg = rust_gate::config::GateConfig::load(&root)?;
            let result = rust_gate::gate::scan::run_scan(&root, &cfg)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                print!("{}", rust_gate::gate::scan::render_human(&result));
            }
            Ok(if result.status == rust_gate::gate::CheckStatus::Fail {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            })
        }
        Commands::Check { path, json, strict } => {
            let root = rust_gate::resolve_root(path)?;
            let cfg = rust_gate::config::GateConfig::load(&root)?;
            let report = rust_gate::gate::run_check(&root, &cfg, strict)?;
            print_gate_report(&report, json)
        }
        Commands::Deep {
            path,
            json,
            strict,
            all_mutants,
            base_ref,
        } => {
            let root = rust_gate::resolve_root(path)?;
            let cfg = rust_gate::config::GateConfig::load(&root)?;
            let report =
                rust_gate::gate::run_deep(&root, &cfg, strict, all_mutants, base_ref.as_deref())?;
            print_gate_report(&report, json)
        }
        Commands::Guide { action } => run_guide(action),
    }
}

fn print_gate_report(report: &rust_gate::gate::GateReport, json: bool) -> anyhow::Result<ExitCode> {
    if json {
        println!("{}", serde_json::to_string_pretty(report)?);
    } else {
        print!("{}", rust_gate::gate::render_report_human(report));
    }
    Ok(if report.status == rust_gate::gate::GateStatus::Pass {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn run_guide(action: GuideCommands) -> anyhow::Result<ExitCode> {
    match action {
        GuideCommands::Search { query, json } => {
            let matches = rust_gate::guide::search_guides(&query);
            if json {
                println!("{}", serde_json::to_string_pretty(&matches)?);
            } else {
                print!(
                    "{}",
                    rust_gate::guide::render_search_human(&query, &matches)
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        GuideCommands::Get { id, json } => {
            let docs = rust_gate::guide::get_guides(&id)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&docs)?);
            } else {
                print!("{}", rust_gate::guide::render_docs_human(&docs));
            }
            Ok(ExitCode::SUCCESS)
        }
        GuideCommands::List { json } => {
            let items = rust_gate::guide::list_guides();
            if json {
                println!("{}", serde_json::to_string_pretty(&items)?);
            } else {
                print!("{}", rust_gate::guide::render_list_human(&items));
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}
