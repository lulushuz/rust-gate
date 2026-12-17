//! Locked CLI and JSON schema contracts for `rust-gate`.

use std::process::Command;

use serde_json::Value;

fn gate_bin() -> &'static str {
    env!("CARGO_BIN_EXE_rust-gate")
}

fn run_json(args: &[&str]) -> (bool, Value) {
    let out = Command::new(gate_bin()).args(args).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed: Value = serde_json::from_str(&stdout).expect("expected valid JSON output");
    (out.status.success(), parsed)
}

#[test]
fn contract_doctor_json_schema() {
    let (ok, val) = run_json(&["doctor", "--json"]);
    assert!(ok);
    assert_eq!(val["ok"], true);
    let tools = val["tools"].as_array().unwrap();
    assert!(
        tools
            .iter()
            .any(|t| t["name"] == "rustc" && t["required"] == true)
    );
    assert!(
        tools
            .iter()
            .any(|t| t["name"] == "cargo-mutants" && t["required"] == false)
    );
}

#[test]
fn contract_guide_cli_json_schema() {
    let (ok_list, list_val) = run_json(&["guide", "list", "--json"]);
    assert!(ok_list);
    assert_eq!(list_val.as_array().unwrap().len(), 10);

    let (ok_search, search_val) = run_json(&["guide", "search", "panic unwrap", "--json"]);
    assert!(ok_search);
    assert_eq!(search_val.as_array().unwrap()[0]["id"], "panic-freedom");

    let (ok_get, get_val) = run_json(&[
        "guide",
        "get",
        "ownership-borrowing,error-handling",
        "--json",
    ]);
    assert!(ok_get);
    let docs = get_val.as_array().unwrap();
    assert_eq!(docs.len(), 2);
    assert_eq!(docs[0]["id"], "ownership-borrowing");
    assert_eq!(docs[1]["id"], "error-handling");
}

#[test]
fn contract_scan_and_lock_check_pass_on_repo() {
    let (ok_lock, lock_val) = run_json(&["lock", "--check", "--json"]);
    assert!(ok_lock, "lock --check failed: {lock_val}");
    assert_eq!(lock_val["ok"], true);

    let (ok_scan, scan_val) = run_json(&["scan", "--json"]);
    assert!(ok_scan, "scan failed: {scan_val}");
    assert_eq!(scan_val["status"], "pass");
}
