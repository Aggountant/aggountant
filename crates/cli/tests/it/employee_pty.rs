//! The Python standard library supplies a PTY on Linux and macOS. The test
//! drives the actual executable and checks the same terminal cells after each
//! event, rather than snapshotting the Rust view model.
#[cfg(unix)]
#[test]
fn lomake_in_a_real_pty() {
    let scratch = tempfile::tempdir().unwrap();
    let output = std::process::Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/it/employee_pty.py"
        ))
        .arg(env!("CARGO_BIN_EXE_aggountant"))
        .arg(scratch.path())
        .output()
        .expect("start the Python PTY driver");
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
