//! `run list` through the binary: each entry carries the workflow, period,
//! derived status and open gate `run show` reports for the same Run, `--open`
//! keeps the Runs that have not ended, and listing writes nothing to the home.

use crate::common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

fn run(home: &Path, json: bool, args: &[&str]) -> (i32, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_aggountant"));
    cmd.arg("--home").arg(home);
    if json {
        cmd.arg("--json");
    }
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn aggountant");
    common::feed_stdin(&mut child, b"");
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn ok(home: &Path, args: &[&str]) -> Value {
    let (code, stdout, stderr) = run(home, true, args);
    assert_eq!(code, 0, "{args:?}: {stderr}");
    serde_json::from_str(&stdout).unwrap()
}

fn start(home: &Path, period: &str) -> String {
    ok(home, &["run", "start", "close-period", "--period", period])["run_id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn answer(home: &Path, run_id: &str, answer: &str) {
    ok(
        home,
        &[
            "run",
            "answer",
            "--run-id",
            run_id,
            "--gate",
            "ApproveClose",
            "--answer",
            answer,
        ],
    );
}

/// Every file under `dir` with its bytes and modification time.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
                out.insert(path.clone(), (std::fs::read(&path).unwrap(), modified));
            }
        }
    }
    out
}

#[test]
fn run_list_agrees_with_run_show_filters_open_runs_and_writes_nothing() {
    let home = common::initialized_home();
    let home = home.path();

    let rejected = start(home, "2026-01");
    answer(home, &rejected, "reject");
    let completed = start(home, "2026-01");
    answer(home, &completed, "approve");
    let awaiting = start(home, "2026-02");
    // A Run whose journal does not parse is listed, not fatal to the list.
    let broken = home.join("process").join("runs").join("cp-broken");
    std::fs::create_dir_all(broken.join("events")).unwrap();
    std::fs::write(broken.join("events").join("00000001.json"), b"{").unwrap();

    let before = snapshot(home);
    let listed = ok(home, &["run", "list"]);
    let entries = listed["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 4, "{listed}");
    let mut ids: Vec<&str> = entries
        .iter()
        .map(|e| e["run_id"].as_str().unwrap())
        .collect();
    assert_eq!(listed["runs"], serde_json::json!(ids));
    ids.sort();
    assert_eq!(listed["runs"], serde_json::json!(ids), "sorted by id");

    let mut statuses = BTreeMap::new();
    for entry in entries {
        let run_id = entry["run_id"].as_str().unwrap();
        if run_id == "cp-broken" {
            let (code, _, stderr) = run(home, true, &["run", "show", "--run-id", run_id]);
            assert_ne!(code, 0);
            let shown: Value = serde_json::from_str(&stderr).unwrap();
            assert_eq!(entry["error"]["error_code"], shown["error_code"]);
            assert_eq!(entry["error"]["error_code"], "JOURNAL_CORRUPT");
            assert!(entry.get("status").is_none());
            continue;
        }
        let shown = ok(home, &["run", "show", "--run-id", run_id]);
        for key in ["workflow", "workflow_version", "period", "status"] {
            assert_eq!(entry[key], shown[key], "{key} of {run_id}");
        }
        let open_gate = shown["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["answered"].is_null())
            .map_or(Value::Null, |g| g["gate_id"].clone());
        assert_eq!(entry["open_gate_id"], open_gate, "{run_id}");
        assert!(entry.get("error").is_none());
        statuses.insert(run_id.to_string(), entry["status"].clone());
    }
    assert_eq!(statuses[&rejected], "rejected");
    assert_eq!(statuses[&completed], "completed");
    assert_eq!(statuses[&awaiting], "awaiting_gate");
    let awaiting_entry = entries.iter().find(|e| e["run_id"] == awaiting).unwrap();
    assert_eq!(awaiting_entry["open_gate_id"], "ApproveClose");
    assert_eq!(awaiting_entry["period"], "2026-02");
    assert_eq!(awaiting_entry["workflow"], "close-period");

    let open = ok(home, &["run", "list", "--open"]);
    let mut expected = vec![awaiting.clone(), "cp-broken".to_string()];
    expected.sort();
    assert_eq!(open["runs"], serde_json::json!(expected), "{open}");
    assert_eq!(open["entries"].as_array().unwrap().len(), 2);

    let (code, text, stderr) = run(home, false, &["run", "list"]);
    assert_eq!(code, 0, "{stderr}");
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with("RUN"), "{text}");
    assert!(lines[0].contains("WORKFLOW") && lines[0].contains("OPEN GATE"));
    let awaiting_line = lines.iter().find(|l| l.contains(&awaiting)).unwrap();
    assert!(awaiting_line.contains("close-period"), "{text}");
    assert!(awaiting_line.contains("2026-02"), "{text}");
    assert!(awaiting_line.contains("awaiting_gate"), "{text}");
    assert!(awaiting_line.contains("ApproveClose"), "{text}");
    assert!(text.contains("unreadable (JOURNAL_CORRUPT)"), "{text}");

    assert_eq!(snapshot(home), before, "run list wrote to the home");
}

#[test]
fn run_list_of_a_home_without_runs_is_empty() {
    let home = common::initialized_home();
    let listed = ok(home.path(), &["run", "list", "--open"]);
    assert_eq!(listed["runs"], serde_json::json!([]));
    assert_eq!(listed["entries"], serde_json::json!([]));
    let (code, text, _) = run(home.path(), false, &["run", "list"]);
    assert_eq!(code, 0);
    assert_eq!(text.trim(), "no runs");
}
