//! Parallel real processes on one home: the pre-open schema inspection must
//! not mistake another reader's SQLite side files for a broken store, and a
//! reader must work beside a writer. Both an ordinary home and a trial home.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Barrier};
use std::thread;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_aggountant"))
}

fn init(home: &Path, trial: bool) {
    let mut command = bin();
    command.arg("--home").arg(home).args(["--json", "init"]);
    if trial {
        command.arg("--trial");
    }
    let output = command.output().expect("spawn init");
    assert!(
        output.status.success(),
        "init failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn read_verify(home: &Path) -> Result<(), String> {
    let output = bin()
        .arg("--home")
        .arg(home)
        .args(["--json", "voucher", "verify"])
        .output()
        .expect("spawn voucher verify");
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "voucher verify failed: stdout {} stderr {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

fn write_voucher(home: &Path, key: &str) -> Result<(), String> {
    let input = format!(
        r#"{{"natural_key":"{key}","actor":"agent","draft":{{"document_date":"2026-03-11","posting_date":"2026-03-11","description":"Synthetic parallel voucher","postings":[{{"account":"7690","amount":{{"amount":"10.00","currency":"EUR"}},"side":"debit"}},{{"account":"2700","amount":{{"amount":"10.00","currency":"EUR"}},"side":"credit"}}]}}}}"#
    );
    let mut child = bin()
        .arg("--home")
        .arg(home)
        .args(["--json", "voucher", "seal"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn voucher seal");
    child
        .stdin
        .take()
        .expect("child stdin")
        .write_all(input.as_bytes())
        .expect("write voucher seal input");
    let output = child.wait_with_output().expect("wait voucher seal");
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "voucher seal failed: stdout {} stderr {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

/// Start `readers` verify processes and `writers` seal processes together, then
/// require every one to succeed.
fn parallel_batch(
    home: &Path,
    readers: usize,
    writers: usize,
    keys: &[String],
) -> Vec<Result<(), String>> {
    let barrier = Arc::new(Barrier::new(readers + writers));
    let mut handles = Vec::new();
    for _ in 0..readers {
        let barrier = Arc::clone(&barrier);
        let home = home.to_path_buf();
        handles.push(thread::spawn(move || {
            barrier.wait();
            read_verify(&home)
        }));
    }
    for key in keys.iter().take(writers) {
        let barrier = Arc::clone(&barrier);
        let home = home.to_path_buf();
        let key = key.clone();
        handles.push(thread::spawn(move || {
            barrier.wait();
            write_voucher(&home, &key)
        }));
    }
    handles
        .into_iter()
        .map(|handle| handle.join().expect("worker thread"))
        .collect()
}

fn assert_batches_pass(label: &str, home: &Path, rounds: usize) {
    let mut key_id = 0usize;
    for round in 0..rounds {
        // All readers started together: another reader creates and removes the
        // WAL/SHM side files the old inspection compared.
        for failure in parallel_batch(home, 6, 0, &[]) {
            assert!(failure.is_ok(), "{label} round {round}: {failure:?}");
        }
        // A reading mix beside a writing process: the writer appends to the
        // WAL and may checkpoint when it closes.
        let mut keys = Vec::new();
        for _ in 0..2 {
            keys.push(format!("parallel-{label}-{round}-{key_id}"));
            key_id += 1;
        }
        for failure in parallel_batch(home, 4, 2, &keys) {
            assert!(failure.is_ok(), "{label} mixed round {round}: {failure:?}");
        }
    }
}

#[test]
fn parallel_reads_and_a_reader_beside_a_writer_succeed_on_both_home_kinds() {
    let ordinary = tempfile::tempdir().unwrap();
    init(ordinary.path(), false);
    assert_batches_pass("ordinary", ordinary.path(), 10);

    let trial = tempfile::tempdir().unwrap();
    init(trial.path(), true);
    assert_batches_pass("trial", trial.path(), 10);
}
