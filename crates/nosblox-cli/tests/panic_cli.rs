//! The CLI's panic hook through the real binary (docs/design/diagnostics.md 4.1
//! `app.panic`, session-lifecycle.md SL6 item 5). A real panic path, no test-only
//! command: `println!` panics when stdout is a pipe whose reading end is closed
//! (Rust ignores SIGPIPE, so the write fails with EPIPE). Temp folders only. Unix
//! only: the broken-pipe error is not checked on Windows.
#![cfg(unix)]

use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
};

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_cli_panic_leaves_one_app_panic_record_and_keeps_the_default_report() {
    let temp = Temp(std::env::temp_dir().join(nosblox_diag::new_id("nosblox-panic-cli")));
    let steam = temp.0.join("empty-steam");
    fs::create_dir_all(&steam).unwrap();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = Command::new(env!("CARGO_BIN_EXE_nosblox"))
        .arg("--data-dir")
        .arg(&temp.0)
        .arg("--steam-root")
        .arg(&steam)
        .args(["status", "--json"])
        .env_remove("NOSBLOX_DIAG_DIR")
        .env_remove("NOSBLOX_DIAG_OP")
        .env("NOSBLOX_DIAG", "info")
        .env("NOSBLOX_DIAG_HOST", "PC-T")
        .stdin(Stdio::null())
        .stdout(writer)
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(101), "{stderr}");
    assert!(
        stderr.contains("panicked at") && stderr.contains("failed printing to stdout"),
        "Rust's own report still reaches stderr: {stderr}"
    );
    let text = fs::read_to_string(temp.0.join("diagnostics").join("cli.jsonl")).unwrap();
    let records: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let panics: Vec<&Value> = records.iter().filter(|r| r["ev"] == "app.panic").collect();
    assert_eq!(panics.len(), 1, "{text}");
    let record = panics[0];
    assert_eq!(record["lvl"], "error");
    assert_eq!(record["comp"], "cli");
    assert_eq!(record["thread"], "main");
    // `print!` failures carry a run-time message (it holds the OS error): length only.
    assert_eq!(record["message_source"], "runtime");
    assert!(record.get("message").is_none(), "{record}");
    assert!(record["message_len"].as_u64().is_some_and(|len| len > 0));
    let location = record["location"].as_str().unwrap();
    assert_eq!(location.rsplitn(3, ':').count(), 3, "{location}");
    // Same process and op as the run's app.start; no app.exit (the run never returned).
    let start = records.iter().find(|r| r["ev"] == "app.start").unwrap();
    assert_eq!(start["pid"], record["pid"]);
    assert_eq!(start["op"], record["op"]);
    assert!(!records.iter().any(|r| r["ev"] == "app.exit"));
}
