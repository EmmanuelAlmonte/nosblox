//! The panic hook (docs/design/diagnostics.md 4.1 `app.panic`, session-lifecycle.md SL6
//! item 5): a panicking child process leaves exactly one `app.panic` record, keeps
//! Rust's own stderr report and exit status, logs a run-time message only as its
//! length, and writes nothing when diagnostics are off.
//!
//! The child is this test executable itself, run with `--exact panic_tests::child` and
//! `NOSBLOX_DIAG_PANIC_CHILD` set; without that variable `child` passes at once. The
//! parent tests never touch this process's sink or hook.

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const MODE: &str = "NOSBLOX_DIAG_PANIC_CHILD";
const DATA: &str = "NOSBLOX_DIAG_PANIC_DATA";
const SECRET: &str = "join-code-5ec2e7c0de";

#[test]
fn child() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    let data = PathBuf::from(std::env::var(DATA).expect("data folder"));
    crate::init("panic-test", &data);
    crate::set_op(Some("op-panic-test"));
    crate::install_panic_hook();
    // A second call must not stack a second hook (two records).
    crate::install_panic_hook();
    match mode.as_str() {
        "static" => panic!("static panic\nwith a control character"),
        _ => {
            let code = std::hint::black_box(SECRET);
            panic!("refused {code}");
        }
    }
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_child(mode: &str, level: &str) -> (Temp, Output) {
    let dir = std::env::temp_dir().join(crate::new_id("nosblox-panic-hook"));
    fs::create_dir_all(&dir).unwrap();
    let temp = Temp(dir);
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "panic_tests::child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(MODE, mode)
        .env(DATA, &temp.0)
        .env("NOSBLOX_DIAG", level)
        .env("NOSBLOX_DIAG_HOST", "PC-T")
        .env_remove("NOSBLOX_DIAG_DIR")
        .output()
        .unwrap();
    (temp, output)
}

fn records(data: &Path) -> Vec<Value> {
    let file = data.join("diagnostics").join("panic-test.jsonl");
    fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn panics(data: &Path) -> Vec<Value> {
    records(data)
        .into_iter()
        .filter(|record| record["ev"] == "app.panic")
        .collect()
}

fn assert_default_report(output: &Output) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "the child must fail: {stderr}");
    assert_eq!(output.status.code(), Some(101), "{stderr}");
    assert!(
        stderr.contains("panicked at") && stderr.contains("panic_tests.rs"),
        "Rust's own report still reaches stderr: {stderr}"
    );
}

#[test]
fn a_static_message_is_recorded_once_with_its_location() {
    let (temp, output) = run_child("static", "info");
    assert_default_report(&output);
    let found = panics(&temp.0);
    assert_eq!(found.len(), 1, "{found:?}");
    let record = &found[0];
    assert_eq!(record["lvl"], "error");
    assert_eq!(record["comp"], "panic-test");
    assert_eq!(record["host"], "PC-T");
    assert_eq!(record["op"], "op-panic-test");
    assert!(record["pid"].as_u64().is_some_and(|pid| pid > 0));
    let location = record["location"].as_str().unwrap();
    assert!(location.contains("panic_tests.rs:"), "{location}");
    let parts: Vec<&str> = location.rsplitn(3, ':').collect();
    assert_eq!(parts.len(), 3, "file:line:column: {location}");
    assert!(parts[0].parse::<u32>().is_ok() && parts[1].parse::<u32>().is_ok());
    assert_eq!(record["message_source"], "static");
    assert_eq!(record["message"], "static panic with a control character");
    assert_eq!(
        record["message_len"],
        "static panic\nwith a control character".chars().count()
    );
    assert!(record["message"].as_str().unwrap().chars().count() <= 200);
}

#[test]
fn a_runtime_message_is_recorded_as_its_length_only() {
    let (temp, output) = run_child("runtime", "info");
    assert_default_report(&output);
    let found = panics(&temp.0);
    assert_eq!(found.len(), 1, "{found:?}");
    let record = &found[0];
    assert_eq!(record["message_source"], "runtime");
    assert!(record.get("message").is_none(), "{record}");
    let expected = format!("refused {SECRET}").chars().count();
    assert_eq!(record["message_len"], expected);
    assert!(
        record["location"]
            .as_str()
            .unwrap()
            .contains("panic_tests.rs:")
    );
    let file = fs::read_to_string(temp.0.join("diagnostics").join("panic-test.jsonl")).unwrap();
    assert!(
        !file.contains(SECRET),
        "the run-time value never reaches the file"
    );
    // Rust's own stderr report still has the full message: only the record omits it.
    assert!(String::from_utf8_lossy(&output.stderr).contains(SECRET));
}

#[test]
fn nothing_is_written_when_diagnostics_are_off() {
    let (temp, output) = run_child("static", "off");
    assert_default_report(&output);
    assert!(records(&temp.0).is_empty());
    assert!(!temp.0.join("diagnostics").join("panic-test.jsonl").exists());
}
