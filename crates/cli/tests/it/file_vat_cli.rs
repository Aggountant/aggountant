//! S3 done-criterion: the `file-vat` Run runs **end to end via the CLI**, with the
//! authority transport supplied through `$AGGOUNTANT_BROKER_SCRIPT`. Proves the CLI
//! wiring: primitive-per-command, `--json`, structured
//! stdin, machine-readable error codes — and the `BROKER_NOT_CONFIGURED` guard.

use crate::common;

use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_aggountant"))
}

fn help(args: &[&str]) -> String {
    let output = bin().args(args).arg("--help").output().unwrap();
    assert!(output.status.success(), "{:?}", output.status);
    String::from_utf8(output.stdout)
        .unwrap()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn file_snapshot(root: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    fn walk(
        root: &std::path::Path,
        dir: &std::path::Path,
        out: &mut Vec<(std::path::PathBuf, Vec<u8>)>,
    ) {
        if !dir.exists() {
            return;
        }
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.push((
                    path.strip_prefix(root).unwrap().to_path_buf(),
                    std::fs::read(&path).unwrap(),
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn run(
    home: &std::path::Path,
    script: Option<&std::path::Path>,
    args: &[&str],
    stdin: &str,
) -> (i32, String, String) {
    let mut cmd = bin();
    cmd.arg("--home").arg(home).arg("--json");
    cmd.env_remove("AGGOUNTANT_BROKER_SCRIPT");
    for key in [
        "AGGOUNTANT_VERO_API_BASE_URL",
        "AGGOUNTANT_VERO_CREDENTIALS_FILE",
        "AGGOUNTANT_VERO_ENV",
        "AGGOUNTANT_VERO_PRODUCTION_APPROVED",
    ] {
        cmd.env_remove(key);
    }
    if let Some(s) = script {
        cmd.env("AGGOUNTANT_BROKER_SCRIPT", s);
    }
    cmd.args(args);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn aggountant");
    common::feed_stdin(&mut child, stdin.as_bytes());
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

/// Store the company's VAT payment reference (fictional), which a first
/// return's payment proposal requires.
fn store_vat_reference(home: &std::path::Path) {
    let (code, _, err) = run(home, None, &["tax-payments", "set"], TAX_PAYMENTS);
    assert_eq!(code, 0, "{err}");
}

const TAX_PAYMENTS: &str = r#"{"schema_version":1,"self_assessed_reference":"12345672"}"#;

/// A `voucher seal` stdin for a balanced VAT voucher. The `tagged` line carries
/// `base` with `code`, on its accrual side — sales VAT accrues on the credit side,
/// purchase VAT on the debit side — so the derived VAT is positive (a normal
/// invoice, not a credit note). `document_date` 2026-02 selects the 25,5 % rate.
fn vat_seal_json(natural_key: &str, tagged: &str, base: &str, code: &str, counter: &str) -> String {
    let (tagged_side, counter_side) = if code.starts_with("sales-") {
        ("credit", "debit")
    } else {
        ("debit", "credit")
    };
    format!(
        r#"{{
  "draft": {{
    "document_date": "2026-02-15",
    "posting_date": "2026-02-15",
    "description": "vat voucher",
    "postings": [
      {{ "account": "{tagged}", "amount": {{ "amount": "{base}", "currency": "EUR" }}, "side": "{tagged_side}", "vat_code": "{code}" }},
      {{ "account": "{counter}", "amount": {{ "amount": "{base}", "currency": "EUR" }}, "side": "{counter_side}" }}
    ]
  }},
  "natural_key": "{natural_key}"
}}"#
    )
}

/// Seal Q1 (Open→Closing→ApproveClose→Sealed) via the CLI, the file-vat precondition.
/// Also seals a sales (10000 base → 2550,00 output VAT) and a purchase (4000 base →
/// 1020,00 deductible VAT) voucher so the in-Run derived-vs-input cross-check passes.
fn seal_q1(home: &std::path::Path) {
    assert_eq!(run(home, None, &["init"], "").0, 0);
    store_vat_reference(home);
    // Sales output VAT: base on the credit line (revenue) tagged sales-*.
    let (code, _, err) = run(
        home,
        None,
        &["voucher", "seal"],
        &vat_seal_json(
            "sales-v1",
            "3000",
            "10000.00",
            "sales-domestic-standard",
            "1700",
        ),
    );
    assert_eq!(code, 0, "{err}");
    // Purchase input VAT: base on the debit line (an expense) tagged purchase-*.
    let (code, _, err) = run(
        home,
        None,
        &["voucher", "seal"],
        &vat_seal_json(
            "purchase-v1",
            "4000",
            "4000.00",
            "purchase-domestic-standard",
            "1910",
        ),
    );
    assert_eq!(code, 0, "{err}");
    let (code, stdout, err) = run(
        home,
        None,
        &["run", "start", "close-period", "--period", "2026-Q1"],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let started: Value = serde_json::from_str(&stdout).unwrap();
    let run_id = started["run_id"].as_str().unwrap().to_string();
    let (code, _, err) = run(
        home,
        None,
        &[
            "run",
            "answer",
            "--run-id",
            &run_id,
            "--gate",
            "ApproveClose",
            "--answer",
            "approve",
        ],
        "",
    );
    assert_eq!(code, 0, "{err}");
}

const FILE_VAT_INPUT: &str = r#"{
  "period": "2026-Q1",
  "sales_vat": { "amount": "2550.00", "currency": "EUR" },
  "purchase_vat": { "amount": "1020.00", "currency": "EUR" },
  "business_id": "1572860-0",
        "contact_name": "Ada Operator",
        "contact_phone": "+358401234567",
        "payee_iban": "FI2112345600000785"
}"#;

fn happy_script() -> String {
    json!({
      "vero-vat-periods": [{"status": 200, "body": {"FilingPeriod":[{
          "Period":"2026-03-31", "Frequency":"VATQTR",
          "StartDate":"2026-01-01", "EndDate":"2026-03-31",
          "Status":"Missing", "DueDate":"2026-05-12"
      }]}}],
      "vero-file-vat-return": [{"status": 200, "body": {
          "UniqueIdentifier":"VERO-R1", "AcceptedTimestamp":"2026-05-01T10:00:00Z"
      }}],
      "pankki-maksu": [{"status": 200, "body": {"receipt": "PMT-1"}}]
    })
    .to_string()
}

#[test]
fn offline_preview_works_while_vero_is_disabled_without_run_or_credential_access() {
    let home = tempfile::tempdir().unwrap();
    seal_q1(home.path());
    let database = home.path().join("fiscal.sqlite");
    let before = std::fs::read(&database).unwrap();
    let process_before = file_snapshot(&home.path().join("process"));

    let mut cmd = bin();
    cmd.arg("--home")
        .arg(home.path())
        .arg("--json")
        .args(["file-vat", "preview", "--period", "2026-Q1"])
        // Both paths are deliberately unusable. Preview must not inspect either one.
        .env(
            "AGGOUNTANT_BROKER_SCRIPT",
            home.path().join("missing-script.json"),
        )
        .env(
            "AGGOUNTANT_VERO_CREDENTIALS_FILE",
            home.path().join("missing-credentials.json"),
        );
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let preview: Value = serde_json::from_slice(&output.stdout).unwrap();
    let fields = preview["return_fields"].as_array().unwrap();
    let field = |code: &str| {
        fields
            .iter()
            .find(|field| field["code"] == code)
            .unwrap_or_else(|| panic!("no field {code} in {preview}"))
    };
    assert_eq!(field("301")["amount"]["amount"], "2550.00");
    assert_eq!(
        field("301")["label_fi"],
        "Vero kotimaan myynneistä verokannoittain: 25,5 %:n vero"
    );
    assert_eq!(field("307")["amount"]["amount"], "1020.00");
    assert_eq!(field("307")["label_fi"], "Verokauden vähennettävä vero");
    assert_eq!(field("308")["amount"]["amount"], "1530.00");
    assert!(preview.get("filing_fields").is_none());
    assert_eq!(preview["payment_amount"], "1530.00");
    assert!(preview["payment_instruction"]
        .as_str()
        .unwrap()
        .contains("does not initiate"));
    assert_eq!(std::fs::read(database).unwrap(), before);
    assert_eq!(file_snapshot(&home.path().join("process")), process_before);
}

#[test]
fn manual_completion_accepts_only_supported_channels_and_records_evidence() {
    let home = tempfile::tempdir().unwrap();
    seal_q1(home.path());
    let (code, stdout, err) = run(
        home.path(),
        None,
        &[
            "file-vat",
            "complete-manual",
            "--period",
            "2026-Q1",
            "--channel",
            "omavero",
            "--evidence-ref",
            "archive/vero/receipt.pdf",
        ],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let completed: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(completed["vat_filed"], true);
    assert_eq!(completed["manual_filing"]["channel"], "omavero");
    assert_eq!(completed["outcome"], "recorded");
    assert_eq!(
        completed["manual_filing"]["evidence_ref"],
        "archive/vero/receipt.pdf"
    );

    let other = tempfile::tempdir().unwrap();
    seal_q1(other.path());
    let (code, _, stderr) = run(
        other.path(),
        None,
        &[
            "file-vat",
            "complete-manual",
            "--period",
            "2026-Q1",
            "--channel",
            "paper",
            "--evidence-ref",
            "archive/receipt.pdf",
        ],
        "",
    );
    assert_eq!(code, 1);
    assert!(stderr.contains("invalid value 'paper'"), "{stderr}");
}

#[test]
fn cli_manual_completion_requires_resolution_evidence_after_unknown() {
    let home = tempfile::tempdir().unwrap();
    seal_q1(home.path());
    let script = home.path().join("broker_script.json");
    std::fs::write(
        &script,
        json!({
            "vero-vat-periods": [{"status": 200, "body": {"FilingPeriod":[{
                "Period":"2026-03-31", "Frequency":"VATQTR",
                "StartDate":"2026-01-01", "EndDate":"2026-03-31",
                "Status":"Missing", "DueDate":"2026-05-12"
            }]}}],
            "vero-file-vat-return": [{"timeout": true}]
        })
        .to_string(),
    )
    .unwrap();
    let (_, stdout, _) = run(
        home.path(),
        Some(&script),
        &["file-vat", "start"],
        FILE_VAT_INPUT,
    );
    let run_id = serde_json::from_str::<Value>(&stdout).unwrap()["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (code, _, err) = run(
        home.path(),
        Some(&script),
        &["file-vat", "approve-filing", "--run-id", &run_id],
        "",
    );
    assert_eq!(code, 0, "{err}");

    let base = [
        "file-vat",
        "complete-manual",
        "--period",
        "2026-Q1",
        "--channel",
        "ilmoitin",
        "--evidence-ref",
        "archive/manual-receipt.txt",
    ];
    let (code, _, stderr) = run(home.path(), None, &base, "");
    assert_eq!(code, 1);
    assert!(stderr.contains("OUTCOME_UNKNOWN"), "{stderr}");

    let mut resolved = base.to_vec();
    resolved.extend([
        "--remote-status-evidence-ref",
        "archive/status-resolution.txt",
    ]);
    let (code, stdout, stderr) = run(home.path(), None, &resolved, "");
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["manual_filing"]
            ["remote_status_evidence_ref"],
        "archive/status-resolution.txt"
    );
}

#[test]
fn file_vat_help_describes_direct_and_scripted_vero_transport_truthfully() {
    for args in [
        vec!["file-vat"],
        vec!["file-vat", "start"],
        vec!["file-vat", "approve-filing"],
        vec!["file-vat", "reconcile"],
    ] {
        let help = help(&args);
        assert!(
            help.contains("Broker reliability uses an outbox and OutcomeUnknown reconciliation"),
            "{help}"
        );
        assert!(!help.contains("409-recovery"), "{help}");
        assert!(help.contains("fixed Vero.fi target"), "{help}");
        assert!(!help.contains("AGGOUNTANT_VERO_API_BASE_URL"), "{help}");
        assert!(help.contains("AGGOUNTANT_VERO_CREDENTIALS_FILE"), "{help}");
        assert!(help.contains("vero-fi status"), "{help}");
        assert!(
            help.contains("AGGOUNTANT_BROKER_SCRIPT selects the scripted test seam only"),
            "{help}"
        );
        assert!(!help.contains("ships no live network adapter"), "{help}");
    }
}

/// Start a first return but leave the approval gate unanswered.
fn open_q1_gate(home: &std::path::Path, script: &std::path::Path) -> String {
    seal_q1(home);
    std::fs::write(script, happy_script()).unwrap();
    let (code, stdout, err) = run(home, Some(script), &["file-vat", "start"], FILE_VAT_INPUT);
    assert_eq!(code, 0, "{err}");
    let started: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(started["status"], "awaiting_gate");
    started["run_id"].as_str().unwrap().to_string()
}

fn assert_first_return_not_attempted(home: &std::path::Path, run_id: &str) {
    use aggountant_broker::{Outbox, SVC_VERO_FILE_VAT_RETURN};

    assert!(Outbox::open(home)
        .unwrap()
        .load(SVC_VERO_FILE_VAT_RETURN, "submit-filing:2026-Q1")
        .unwrap()
        .is_none());
    let (code, stdout, err) = run(home, None, &["run", "show", "--run-id", run_id], "");
    assert_eq!(code, 0, "{err}");
    let view: Value = serde_json::from_str(&stdout).unwrap();
    let filing = view["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|effect| effect["key"] == "submit-filing")
        .unwrap();
    assert_eq!(filing["status"], "planned");
    assert!(filing["outcome"].is_null());
    let (code, stdout, err) = run(
        home,
        None,
        &["file-vat", "status", "--period", "2026-Q1"],
        "",
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["status"],
        "not_filed"
    );
}

#[test]
fn approving_a_restored_open_gate_does_not_send_an_already_filed_return() {
    let original = tempfile::tempdir().unwrap();
    let restored = tempfile::tempdir().unwrap();
    let script_dir = tempfile::tempdir().unwrap();
    let script = script_dir.path().join("vero.json");
    let run_id = open_q1_gate(original.path(), &script);
    for (path, contents) in file_snapshot(original.path()) {
        let destination = restored.path().join(path);
        std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
        std::fs::write(destination, contents).unwrap();
    }

    let approve = [
        "file-vat",
        "approve-filing",
        "--run-id",
        &run_id,
        "--answer",
        "approve",
    ];
    let (code, stdout, err) = run(original.path(), Some(&script), &approve, "");
    assert_eq!(code, 0, "{err}");
    assert!(stdout.contains("VERO-R1"), "{stdout}");

    // The same scripted authority now advertises Filed; it would still return
    // a receipt if the restored gate ignored the read and submitted again.
    let mut filed: Value = serde_json::from_str(&happy_script()).unwrap();
    filed["vero-vat-periods"][0]["body"]["FilingPeriod"][0]["Status"] = json!("Filed");
    std::fs::write(&script, filed.to_string()).unwrap();
    let (code, _, err) = run(restored.path(), Some(&script), &approve, "");
    assert_eq!(code, 1, "{err}");
    let error: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(error["error_code"], "VAT_FILING_NOT_FILEABLE");
    for text in [
        "already filed",
        "nothing was sent",
        "--answer reject",
        "file-vat status",
        "file-vat complete-manual",
    ] {
        assert!(err.contains(text), "{err}");
    }
    assert_first_return_not_attempted(restored.path(), &run_id);

    let (code, stdout, err) = run(
        restored.path(),
        None,
        &["run", "show", "--run-id", &run_id],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let view: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(view["status"], "needs_attention");
    let message = view["message"].as_str().unwrap();
    assert!(message.contains("Reject this run"), "{message}");
    assert!(message.contains("nothing was sent"), "{message}");
    let next = view["next_command"].as_str().unwrap();
    assert_eq!(
        next,
        format!("aggountant file-vat approve-filing --run-id {run_id} --answer reject")
    );
    let next_args: Vec<&str> = next.split_whitespace().skip(1).collect();
    let (code, stdout, err) = run(restored.path(), None, &next_args, "");
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["status"],
        "rejected"
    );
    std::fs::write(&script, happy_script()).unwrap();
    let (_, _, err) = run(restored.path(), Some(&script), &approve, "");
    assert!(err.contains("GATE_NOT_OPEN"), "{err}");
    assert_first_return_not_attempted(restored.path(), &run_id);
}

#[test]
fn first_return_refuses_every_non_fileable_or_unreadable_period_answer() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let script = home.join("vero.json");
    let run_id = open_q1_gate(home, &script);
    let approve = ["file-vat", "approve-filing", "--run-id", &run_id];
    let happy: Value = serde_json::from_str(&happy_script()).unwrap();
    let row = &happy["vero-vat-periods"][0]["body"]["FilingPeriod"][0];
    let with_status = |status: Value| {
        let mut row = row.clone();
        row["Status"] = status;
        json!({"status": 200, "body": {"FilingPeriod": [row]}})
    };
    for (response, exit, expected_code) in [
        (
            with_status(json!("Filed")),
            1,
            "VERO_VAT_PERIOD_NOT_FILEABLE",
        ),
        (
            with_status(json!("Processed")),
            1,
            "VERO_VAT_PERIOD_NOT_FILEABLE",
        ),
        (
            with_status(json!("Being Processed")),
            1,
            "VERO_VAT_PERIOD_NOT_FILEABLE",
        ),
        (
            with_status(json!("Expired")),
            1,
            "VERO_VAT_PERIOD_NOT_FILEABLE",
        ),
        (
            with_status(json!("Unknown future status")),
            1,
            "VERO_VAT_PERIOD_NOT_FILEABLE",
        ),
        (
            json!({"status": 200, "body": {"FilingPeriod": []}}),
            1,
            "VERO_VAT_PERIOD_MISSING",
        ),
        (
            with_status(json!(null)),
            2,
            "GetVATPeriods response is incomplete",
        ),
        (json!({"timeout": true}), 2, "VAT_STATUS_UNKNOWN"),
    ] {
        let mut script_body = happy.clone();
        script_body["vero-vat-periods"][0] = response.clone();
        std::fs::write(&script, script_body.to_string()).unwrap();
        let (code, _, err) = run(home, Some(&script), &approve, "");
        assert_eq!(code, exit, "{response}: {err}");
        let error: Value = serde_json::from_str(&err).unwrap();
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains(expected_code) && message.contains("nothing was sent"),
            "{response}: {err}"
        );
        assert_first_return_not_attempted(home, &run_id);
    }
}

#[test]
fn an_unreadable_period_status_can_retry_the_same_approval() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let script = home.join("vero.json");
    let run_id = open_q1_gate(home, &script);
    let approve = ["file-vat", "approve-filing", "--run-id", &run_id];
    let mut unavailable: Value = serde_json::from_str(&happy_script()).unwrap();
    // A second read in the same command would succeed and wrongly let it send.
    let healthy = unavailable["vero-vat-periods"][0].clone();
    unavailable["vero-vat-periods"] = json!([{"timeout": true}, healthy]);
    std::fs::write(&script, unavailable.to_string()).unwrap();
    let (code, _, err) = run(home, Some(&script), &approve, "");
    assert_eq!(code, 2, "{err}");
    assert!(
        err.contains("VAT_STATUS_UNKNOWN") && err.contains("nothing was sent"),
        "{err}"
    );
    assert_first_return_not_attempted(home, &run_id);

    let next = format!("aggountant file-vat approve-filing --run-id {run_id} --answer approve");
    let before = file_snapshot(&home.join("process"));
    for verb in ["show", "resume", "list"] {
        let mut args = vec!["run", verb];
        if verb == "list" {
            args.push("--open");
        } else {
            args.extend(["--run-id", &run_id]);
        }
        let (code, stdout, err) = run(home, None, &args, "");
        assert_eq!(code, 0, "{verb}: {err}");
        let value: Value = serde_json::from_str(&stdout).unwrap();
        let entry = if verb == "list" {
            &value["entries"][0]
        } else {
            &value
        };
        assert_eq!(entry["run_id"], run_id);
        assert_eq!(entry["status"], "needs_attention");
        assert_eq!(entry["next_command"], next);
        let message = entry["message"].as_str().unwrap();
        assert!(message.contains("status read failed"), "{message}");
        assert!(message.contains("restored copy"), "{message}");
        let text = bin().arg("--home").arg(home).args(&args).output().unwrap();
        assert!(text.status.success(), "{verb}: {:?}", text.stderr);
        let stdout = String::from_utf8(text.stdout).unwrap();
        assert!(
            stdout.contains("needs_attention") && stdout.contains(&next),
            "{stdout}"
        );
    }
    assert_eq!(file_snapshot(&home.join("process")), before);
    assert_first_return_not_attempted(home, &run_id);

    let mut unfiled: Value = serde_json::from_str(&happy_script()).unwrap();
    unfiled["vero-vat-periods"][0]["body"]["FilingPeriod"][0]["Status"] = json!("Unfiled");
    std::fs::write(&script, unfiled.to_string()).unwrap();
    let (code, stdout, err) = run(home, Some(&script), &approve, "");
    assert_eq!(code, 0, "{err}");
    assert!(stdout.contains("VERO-R1"), "{stdout}");
}

#[test]
fn file_vat_end_to_end_via_cli() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    seal_q1(home);

    let script = home.join("broker_script.json");
    std::fs::write(&script, happy_script()).unwrap();
    // The explicit script seam must neither read nor validate the live profile.
    // This also catches accidental second seam decisions inside input projection.
    std::fs::write(home.join("vero-filing.json"), "not-json").unwrap();

    // Start → parked on ApproveFiling, with the computed figures echoed.
    let (code, stdout, err) = run(home, Some(&script), &["file-vat", "start"], FILE_VAT_INPUT);
    assert_eq!(code, 0, "{err}");
    let started: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(started["status"], "awaiting_gate");
    assert_eq!(started["net_vat"], "1530.00");
    assert_eq!(started["bank_payment_required"], "1530.00");
    let run_id = started["run_id"].as_str().unwrap().to_string();

    // Approve filing → payment gate opens.
    let (code, stdout, err) = run(
        home,
        Some(&script),
        &["file-vat", "approve-filing", "--run-id", &run_id],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let v: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(v["status"], "awaiting_gate");
    // The period is now recorded as filed although nothing left the machine:
    // the output itself says the test seam answered.
    assert_eq!(v["test_seam"]["active"], true, "{v}");
    assert_eq!(v["test_seam"]["variable"], "AGGOUNTANT_BROKER_SCRIPT");
    assert!(v["test_seam"]["message"]
        .as_str()
        .unwrap()
        .contains("nothing was sent"));
    assert_eq!(started["test_seam"]["active"], true);

    // period show → filed. No broker is built, so no seam marker.
    let (_, stdout, _) = run(home, None, &["period", "show", "--period", "2026-Q1"], "");
    let pv: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(pv["vat_filed"], true);
    assert!(pv.get("test_seam").is_none());

    // Approve payment → Completed.
    let (code, stdout, err) = run(
        home,
        Some(&script),
        &["file-vat", "approve-payment", "--run-id", &run_id],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let v: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(v["status"], "completed");

    // The whole chain (including the audited filing self-edge) still verifies.
    let (code, _, _) = run(home, None, &["voucher", "verify"], "");
    assert_eq!(code, 0);
}

#[test]
fn user_pays_completes_a_run_waiting_at_approve_payment_without_a_broker() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    seal_q1(home);
    let script = home.join("broker_script.json");
    std::fs::write(&script, happy_script()).unwrap();
    let (code, stdout, err) = run(home, Some(&script), &["file-vat", "start"], FILE_VAT_INPUT);
    assert_eq!(code, 0, "{err}");
    let run_id = serde_json::from_str::<Value>(&stdout).unwrap()["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (code, _, err) = run(
        home,
        Some(&script),
        &["file-vat", "approve-filing", "--run-id", &run_id],
        "",
    );
    assert_eq!(code, 0, "{err}");

    // No script and no Vero credentials: recording the user's payment is local.
    let (code, stdout, err) = run(
        home,
        None,
        &["file-vat", "user-pays", "--run-id", &run_id],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let v: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(v["status"], "completed", "{v}");
    let payment = v["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "submit-payment")
        .unwrap();
    assert_eq!(payment["status"], "skipped");
    assert_eq!(payment["payment"]["state"], "left_to_user");
    assert_eq!(payment["payment"]["amount"], "1530.00");
    assert_eq!(payment["payment"]["due_date"], "2026-05-12");

    // A Run that is not filed yet is refused with a meaningful code.
    let (code, _, stderr) = run(
        home,
        None,
        &["file-vat", "user-pays", "--run-id", "fv-missing"],
        "",
    );
    assert_eq!(code, 1, "{stderr}");
    assert!(stderr.contains("RUN_NOT_FOUND"), "{stderr}");
}

#[test]
fn the_test_seam_is_announced_on_errors_and_in_human_output() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    seal_q1(home);
    let script = home.join("broker_script.json");
    std::fs::write(&script, happy_script()).unwrap();

    // A refusal through the seam carries the marker in its one error line.
    let (code, _, stderr) = run(
        home,
        Some(&script),
        &["file-vat", "approve-filing", "--run-id", "fv-unknown"],
        "",
    );
    assert_eq!(code, 1, "{stderr}");
    let error: Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(error["test_seam"]["active"], true, "{stderr}");

    // Without --json a person sees a warning on stderr; stdout keeps its line.
    let mut child = bin()
        .arg("--home")
        .arg(home)
        .args(["file-vat", "start"])
        .env("AGGOUNTANT_BROKER_SCRIPT", &script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    common::feed_stdin(&mut child, FILE_VAT_INPUT.as_bytes());
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.starts_with("warning: AGGOUNTANT_BROKER_SCRIPT is set"),
        "{stderr}"
    );
}

#[test]
fn file_vat_without_a_broker_script_refuses() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    seal_q1(home);
    // No configured production readiness: refuse rather than fabricate a filing.
    // This is caller-actionable through `vero-fi status`/`configure` (exit 1).
    let (code, _, stderr) = run(home, None, &["file-vat", "start"], FILE_VAT_INPUT);
    assert_eq!(code, 1);
    assert!(stderr.contains("VERO_NOT_READY"), "{stderr}");
    assert!(!stderr.contains("test_seam"), "{stderr}");
    // Missing identity is projected once by readiness, not re-checked with a
    // second command-specific error after Broker construction.
    for blocker in [
        "VERO_BUSINESS_ID_MISSING",
        "VERO_CONTACT_NAME_MISSING",
        "VERO_CONTACT_PHONE_MISSING",
    ] {
        assert_eq!(stderr.matches(blocker).count(), 1, "{stderr}");
    }
}

#[test]
fn obsolete_environment_activation_cannot_enable_production() {
    let home = tempfile::tempdir().unwrap();
    seal_q1(home.path());
    let mut cmd = bin();
    cmd.arg("--home")
        .arg(home.path())
        .arg("--json")
        .args(["file-vat", "start"])
        .env_remove("AGGOUNTANT_BROKER_SCRIPT")
        .env(
            "AGGOUNTANT_VERO_API_BASE_URL",
            "https://production.example/",
        )
        .env("AGGOUNTANT_VERO_ENV", "production")
        .env_remove("AGGOUNTANT_VERO_PRODUCTION_APPROVED")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    common::feed_stdin(&mut child, FILE_VAT_INPUT.as_bytes());
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("VERO_NOT_READY"));
}

#[test]
fn file_vat_timeout_reconciles_without_resubmitting() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    seal_q1(home);

    // Each CLI invocation is a fresh process with a fresh transport that reads the
    // script from the top — so we rewrite the script between steps to model the
    // world changing between attempts (the first submit times out; reconciliation
    // later observes the accepted return without resubmitting).
    let script = home.join("broker_script.json");
    let periods = json!({"status":200,"body":{"FilingPeriod":[{
        "Period":"2026-03-31", "Frequency":"VATQTR",
        "StartDate":"2026-01-01", "EndDate":"2026-03-31",
        "Status":"Missing", "DueDate":"2026-05-12"
    }]}});
    std::fs::write(
        &script,
        json!({
            "vero-vat-periods":[periods],
            "vero-file-vat-return":[{"timeout":true}]
        })
        .to_string(),
    )
    .unwrap();

    let (_, stdout, _) = run(home, Some(&script), &["file-vat", "start"], FILE_VAT_INPUT);
    let started: Value = serde_json::from_str(&stdout).unwrap();
    let run_id = started["run_id"].as_str().unwrap().to_string();
    let filed_request: Value =
        serde_json::from_str(started["filing_request"].as_str().unwrap()).unwrap();
    let details = &filed_request["VATDetails"];
    let filed = json!({
        "Status":"Processed", "SubmittedDate":"2099-01-01",
        "VATOnDomesticSales": details["VATOnDomesticSalesByTaxRate"],
        "VATOnPurchasesAndImports": details["VATOnPurchasesAndImports"],
        "DeductibleTax":{"DeductibleVAT":details["DeductibleVAT"]},
        "SalesPurchasesImports":details["SalesPurchasesImports"]
    });

    // Approve → Unknown → NeedsAttention.
    let (code, stdout, err) = run(
        home,
        Some(&script),
        &["file-vat", "approve-filing", "--run-id", &run_id],
        "",
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["status"],
        "needs_attention"
    );

    // Visibility has caught up: reconcile the matching latest return. No filing
    // submit operation is configured in this second process, proving no resend.
    std::fs::write(
        &script,
        json!({
            "vero-filed-vat-return":[{"status":200,"body":filed}]
        })
        .to_string(),
    )
    .unwrap();

    let (code, stdout, err) = run(
        home,
        Some(&script),
        &["file-vat", "reconcile", "--run-id", &run_id],
        "",
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["status"],
        "awaiting_gate"
    );
}

// --- Replacement return (issue `vat-replacement-return`) ---------------------

/// A correction voucher posted in April for the filed Q1 return: a missing sale
/// of 100.00 (25,50 output VAT) with the original document date.
const Q1_CORRECTION: &str = r#"{
  "draft": {
    "document_date": "2026-02-20",
    "posting_date": "2026-04-10",
    "description": "Fictional sales invoice missing from Q1",
    "corrects_vat_period": "2026-Q1",
    "postings": [
      { "account": "3000", "amount": { "amount": "100.00", "currency": "EUR" }, "side": "credit", "vat_code": "sales-domestic-standard" },
      { "account": "1700", "amount": { "amount": "100.00", "currency": "EUR" }, "side": "debit" }
    ]
  },
  "natural_key": "q1-correction"
}"#;

const REPLACEMENT_INPUT: &str = r#"{
  "period": "2026-Q1",
  "sales_vat": { "amount": "2575.50", "currency": "EUR" },
  "purchase_vat": { "amount": "1020.00", "currency": "EUR" },
  "business_id": "1572860-0",
  "contact_name": "Ada Operator",
  "contact_phone": "+358401234567",
  "payee_iban": "FI2112345600000785",
  "replacement_reasons": ["calculation-error"]
}"#;

fn replacement_script() -> String {
    json!({
      "vero-vat-periods": [{"status": 200, "body": {"FilingPeriod":[{
          "Period":"2026-03-31", "Frequency":"VATQTR",
          "StartDate":"2026-01-01", "EndDate":"2026-03-31",
          "Status":"Processed", "DueDate":"2026-05-12"
      }]}}],
      "vero-filed-vat-return": [{"status": 200, "body": {
          "Status": "Processed", "SubmittedDate": "2026-05-01",
          "VATOnDomesticSales": {"HighVATRate": 2550.00, "MediumVATRate": 0, "LowVATRate": 0},
          "DeductibleTax": {"DeductibleVAT": 1020.00}
      }}],
      "vero-file-vat-return": [{"status": 200, "body": {
          "UniqueIdentifier":"VERO-R2", "AcceptedTimestamp":"2026-06-02T10:00:00Z"
      }}]
    })
    .to_string()
}

/// Q1 filed through the CLI (receipt VERO-R1) and paid.
fn file_q1(home: &std::path::Path) {
    seal_q1(home);
    let script = home.join("first_script.json");
    std::fs::write(&script, happy_script()).unwrap();
    let (code, stdout, err) = run(home, Some(&script), &["file-vat", "start"], FILE_VAT_INPUT);
    assert_eq!(code, 0, "{err}");
    let started: Value = serde_json::from_str(&stdout).unwrap();
    let run_id = started["run_id"].as_str().unwrap().to_string();
    for gate in ["approve-filing", "approve-payment"] {
        let (code, _, err) = run(
            home,
            Some(&script),
            &["file-vat", gate, "--run-id", &run_id],
            "",
        );
        assert_eq!(code, 0, "{err}");
    }
}

#[test]
fn a_filed_return_is_replaced_end_to_end_via_cli() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    file_q1(home);

    // The correction is posted in an open period and names the return it corrects.
    let (code, _, err) = run(home, None, &["voucher", "validate"], Q1_CORRECTION);
    assert_eq!(code, 0, "{err}");
    let (code, stdout, err) = run(home, None, &["voucher", "seal"], Q1_CORRECTION);
    assert_eq!(code, 0, "{err}");
    let correction: Value = serde_json::from_str(&stdout).unwrap();

    // The preview of the filed period carries the correction and says what to do.
    let (code, stdout, err) = run(
        home,
        None,
        &["file-vat", "preview", "--period", "2026-Q1"],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let preview: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(preview["sales_vat"], "2575.50");
    assert_eq!(preview["filings"].as_array().unwrap().len(), 1);
    let due = preview["attention"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["code"] == "VAT_REPLACEMENT_DUE")
        .expect("a replacement is due");
    assert_eq!(due["vouchers"], json!([correction["number"]]));

    // A first filing stays refused, and names the replacement.
    let first = home.join("first_script.json");
    let (code, _, err) = run(home, Some(&first), &["file-vat", "start"], FILE_VAT_INPUT);
    assert_ne!(code, 0);
    let error: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(error["error_code"], "PERIOD_TRANSITION_CONFLICT");
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("file-vat replace"));

    // Replace: previewed with the changed amount, approved, receipted.
    let script = home.join("replacement_script.json");
    std::fs::write(&script, replacement_script()).unwrap();
    let (code, stdout, err) = run(
        home,
        Some(&script),
        &["file-vat", "replace"],
        REPLACEMENT_INPUT,
    );
    assert_eq!(code, 0, "{err}");
    let started: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(started["status"], "awaiting_gate");
    assert_eq!(started["bank_payment_required"], "0.00");
    assert_eq!(started["replacement"]["replaces_filing"], 1);
    assert_eq!(
        started["replacement"]["reasons"],
        json!(["calculation-error"])
    );
    assert_eq!(started["replacement"]["changes"][0]["code"], "301");
    let request: Value = serde_json::from_str(started["filing_request"].as_str().unwrap()).unwrap();
    assert_eq!(request["ReplacementReturn"], true);
    assert_eq!(request["ReplacementReason"], "CLC");
    let run_id = started["run_id"].as_str().unwrap().to_string();

    let (code, stdout, err) = run(
        home,
        Some(&script),
        &["file-vat", "approve-filing", "--run-id", &run_id],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let done: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(done["status"], "completed");
    let filing = done["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|effect| effect["key"] == "submit-filing")
        .unwrap();
    assert_eq!(filing["outcome"]["receipt"]["unique_identifier"], "VERO-R2");

    // Both receipts are kept; the replacement is in force and nothing is due.
    let (code, stdout, err) = run(
        home,
        None,
        &["file-vat", "preview", "--period", "2026-Q1"],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let preview: Value = serde_json::from_str(&stdout).unwrap();
    let filings = preview["filings"].as_array().unwrap();
    assert_eq!(filings.len(), 2);
    assert_eq!(filings[0]["receipt"]["unique_identifier"], "VERO-R1");
    assert_eq!(filings[1]["receipt"]["unique_identifier"], "VERO-R2");
    assert!(preview["attention"]
        .as_array()
        .unwrap()
        .iter()
        .all(|item| item["code"] != "VAT_REPLACEMENT_DUE"));
    let (code, _, _) = run(home, None, &["voucher", "verify"], "");
    assert_eq!(code, 0);
}

#[test]
fn an_approved_replacement_stops_if_the_authority_no_longer_confirms_the_preview() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    file_q1(home);
    let (code, _, err) = run(home, None, &["voucher", "seal"], Q1_CORRECTION);
    assert_eq!(code, 0, "{err}");
    let script = home.join("replacement.json");
    std::fs::write(&script, replacement_script()).unwrap();
    let (code, stdout, err) = run(
        home,
        Some(&script),
        &["file-vat", "replace"],
        REPLACEMENT_INPUT,
    );
    assert_eq!(code, 0, "{err}");
    let started: Value = serde_json::from_str(&stdout).unwrap();
    let run_id = started["run_id"].as_str().unwrap();

    let current: Value = serde_json::from_str(&replacement_script()).unwrap();
    let mut new_return = current.clone();
    // Same amounts, but a different submitted return.
    new_return["vero-filed-vat-return"][0]["body"]["SubmittedDate"] = json!("2026-06-01");
    let mut new_status = current.clone();
    // The old return still reads Processed while the period's status changes.
    new_status["vero-vat-periods"][0]["body"]["FilingPeriod"][0]["Status"] =
        json!("Being Processed");
    let mut expired = current.clone();
    expired["vero-vat-periods"][0]["body"]["FilingPeriod"][0]["Status"] = json!("Expired");
    let mut pending = current.clone();
    pending["vero-filed-vat-return"][0]["body"]["Status"] = json!("Being Processed");
    let mut already_replaced = current.clone();
    already_replaced["vero-filed-vat-return"][0]["body"]["VATOnDomesticSales"]["HighVATRate"] =
        json!(2575.50);
    let mut read_failure = current.clone();
    // If the broker retried this read automatically, it would succeed and send.
    read_failure["vero-filed-vat-return"] =
        json!([{"timeout": true}, current["vero-filed-vat-return"][0]]);

    let outbox = home.join("integration/outbox");
    let before = file_snapshot(&outbox);
    for (response, exit, detail, guidance) in [
        (
            new_return,
            1,
            "different return is already filed",
            "new replacement preview",
        ),
        (new_status, 1, "changed from", "new replacement preview"),
        (expired, 1, "Expired", "new replacement preview"),
        (
            pending,
            1,
            "VERO_VAT_RETURN_NOT_PROCESSED",
            "If any earlier outcome is still uncertain, do not continue",
        ),
        (
            already_replaced,
            1,
            "VAT_REPLACEMENT_CHANGES_NOTHING",
            "check `aggountant file-vat status",
        ),
        (
            read_failure,
            2,
            "GetFiledVATReturn read failed",
            "Retry the same approval",
        ),
    ] {
        std::fs::write(&script, response.to_string()).unwrap();
        let (code, _, err) = run(
            home,
            Some(&script),
            &["file-vat", "approve-filing", "--run-id", run_id],
            "",
        );
        assert_eq!(code, exit, "{err}");
        let error: Value = serde_json::from_str(&err).unwrap();
        let message = error["message"].as_str().unwrap();
        for text in [detail, guidance, "nothing was sent", "--answer reject"] {
            assert!(message.contains(text), "missing {text}: {err}");
        }
        if detail == "changed from" {
            assert!(
                message.contains("changed from Processed to Being Processed since preview"),
                "{err}"
            );
            assert!(!message.contains("\"Processed\""), "{err}");
        }
        assert_eq!(file_snapshot(&outbox), before);
        let (code, stdout, err) = run(home, None, &["run", "show", "--run-id", run_id], "");
        assert_eq!(code, 0, "{err}");
        let view: Value = serde_json::from_str(&stdout).unwrap();
        let filing = view["effects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|effect| effect["key"] == "submit-filing")
            .unwrap();
        assert_eq!(filing["status"], "planned");
        let message = view["message"].as_str().unwrap();
        if exit == 2 {
            assert_eq!(
                view["next_command"],
                format!("aggountant file-vat approve-filing --run-id {run_id} --answer approve")
            );
            assert!(message.contains("status read failed"), "{message}");
        } else {
            assert_eq!(
                view["next_command"],
                format!("aggountant file-vat approve-filing --run-id {run_id} --answer reject")
            );
            assert!(message.contains("Reject this run"), "{message}");
        }
        assert!(message.contains("nothing was sent"), "{message}");
    }
}

fn start_q1_replacement(home: &std::path::Path, script: &std::path::Path) -> String {
    let (code, _, err) = run(home, None, &["voucher", "seal"], Q1_CORRECTION);
    assert_eq!(code, 0, "{err}");
    std::fs::write(script, replacement_script()).unwrap();
    let (code, stdout, err) = run(
        home,
        Some(script),
        &["file-vat", "replace"],
        REPLACEMENT_INPUT,
    );
    assert_eq!(code, 0, "{err}");
    serde_json::from_str::<Value>(&stdout).unwrap()["run_id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn drifted_replacement_script() -> Value {
    let mut drifted: Value = serde_json::from_str(&replacement_script()).unwrap();
    drifted["vero-vat-periods"][0]["body"]["FilingPeriod"][0]["Status"] = json!("Being Processed");
    drifted
}

#[test]
fn a_drift_refused_replacement_can_be_approved_again_when_the_status_matches() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    file_q1(home);
    let script = home.join("replacement.json");
    let run_id = start_q1_replacement(home, &script);

    std::fs::write(&script, drifted_replacement_script().to_string()).unwrap();
    let approve = ["file-vat", "approve-filing", "--run-id", &run_id];
    let (code, _, err) = run(home, Some(&script), &approve, "");
    assert_eq!(code, 1, "{err}");
    assert_eq!(
        serde_json::from_str::<Value>(&err).unwrap()["error_code"],
        "VAT_FILING_NOT_FILEABLE"
    );
    let (code, stdout, err) = run(home, None, &["run", "show", "--run-id", &run_id], "");
    assert_eq!(code, 0, "{err}");
    let view: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(view["status"], "needs_attention");
    assert_eq!(
        view["next_command"],
        format!("aggountant file-vat approve-filing --run-id {run_id} --answer reject")
    );
    assert!(view["message"]
        .as_str()
        .unwrap()
        .contains("Reject this run"));

    std::fs::write(&script, replacement_script()).unwrap();
    let (code, stdout, err) = run(home, Some(&script), &approve, "");
    assert_eq!(code, 0, "{err}");
    let done: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(done["status"], "completed");
    let filing = done["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|effect| effect["key"] == "submit-filing")
        .unwrap();
    assert_eq!(filing["outcome"]["receipt"]["unique_identifier"], "VERO-R2");
}

#[test]
fn a_drift_refused_replacement_can_be_rejected_and_replaced_again() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    file_q1(home);
    let script = home.join("replacement.json");
    let run_id = start_q1_replacement(home, &script);

    std::fs::write(&script, drifted_replacement_script().to_string()).unwrap();
    let (code, _, err) = run(
        home,
        Some(&script),
        &["file-vat", "approve-filing", "--run-id", &run_id],
        "",
    );
    assert_eq!(code, 1, "{err}");
    let (code, stdout, err) = run(home, None, &["run", "show", "--run-id", &run_id], "");
    assert_eq!(code, 0, "{err}");
    let view: Value = serde_json::from_str(&stdout).unwrap();
    let next = view["next_command"].as_str().unwrap().to_string();
    assert_eq!(
        next,
        format!("aggountant file-vat approve-filing --run-id {run_id} --answer reject")
    );
    let (code, stdout, err) = run(
        home,
        None,
        &[
            "file-vat",
            "approve-filing",
            "--run-id",
            &run_id,
            "--answer",
            "reject",
        ],
        "",
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap()["status"],
        "rejected"
    );

    std::fs::write(&script, replacement_script()).unwrap();
    let (code, stdout, err) = run(
        home,
        Some(&script),
        &["file-vat", "replace"],
        REPLACEMENT_INPUT,
    );
    assert_eq!(code, 0, "{err}");
    let started: Value = serde_json::from_str(&stdout).unwrap();
    let second_run = started["run_id"].as_str().unwrap();
    assert_ne!(second_run, run_id);
    let (code, stdout, err) = run(
        home,
        Some(&script),
        &["file-vat", "approve-filing", "--run-id", second_run],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let done: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(done["status"], "completed");
    let filing = done["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|effect| effect["key"] == "submit-filing")
        .unwrap();
    assert_eq!(filing["outcome"]["receipt"]["unique_identifier"], "VERO-R2");
}

#[test]
fn replace_and_manual_replacement_refuse_what_they_cannot_record() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    seal_q1(home);
    let script = home.join("replacement_script.json");
    std::fs::write(&script, replacement_script()).unwrap();
    let error_code = |err: &str| -> String {
        let error: Value = serde_json::from_str(err).unwrap();
        error["error_code"].as_str().unwrap().to_string()
    };

    // Nothing is filed yet: there is nothing to replace, by either route.
    let (code, _, err) = run(
        home,
        Some(&script),
        &["file-vat", "replace"],
        REPLACEMENT_INPUT,
    );
    assert_ne!(code, 0);
    assert_eq!(error_code(&err), "VAT_PERIOD_NOT_FILED");
    let manual = [
        "file-vat",
        "complete-manual",
        "--period",
        "2026-Q1",
        "--channel",
        "omavero",
        "--evidence-ref",
        "archive/vero/2026-Q1-replacement.pdf",
    ];
    let with_flag: Vec<&str> = manual.iter().copied().chain(["--replacement"]).collect();
    let (code, _, err) = run(home, None, &with_flag, "");
    assert_ne!(code, 0);
    assert_eq!(error_code(&err), "VAT_PERIOD_NOT_FILED");
    // A correction voucher has no filed return to correct either.
    let (code, _, err) = run(home, None, &["voucher", "seal"], Q1_CORRECTION);
    assert_ne!(code, 0);
    assert_eq!(error_code(&err), "VAT_PERIOD_NOT_FILED");

    // Once filed manually, a second plain completion is refused and names the
    // flag; with the flag the OmaVero replacement is recorded beside the first.
    let (code, _, err) = run(home, None, &manual, "");
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = run(home, None, &manual, "");
    assert_ne!(code, 0);
    assert_eq!(error_code(&err), "PERIOD_TRANSITION_CONFLICT");
    let (code, stdout, err) = run(home, None, &with_flag, "");
    assert_eq!(code, 0, "{err}");
    let recorded: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(recorded["vat_filed"], true);
    let repeated: Vec<&str> = with_flag
        .iter()
        .copied()
        .chain([
            "--remote-status-evidence-ref",
            "archive/vero/2026-Q1-status.pdf",
        ])
        .collect();
    let (code, stdout, err) = run(home, None, &repeated, "");
    assert_eq!(code, 0, "{err}");
    let repeat: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(repeat["outcome"], "already_recorded");
    assert!(repeat["notice"]
        .as_str()
        .unwrap()
        .contains("was not stored"));
    assert!(repeat["notice"]
        .as_str()
        .unwrap()
        .contains("archive/vero/2026-Q1-status.pdf"));
    assert!(repeat["manual_filing"]["remote_status_evidence_ref"].is_null());
    let human = bin()
        .arg("--home")
        .arg(home)
        .args(&repeated)
        .output()
        .unwrap();
    assert!(human.status.success(), "{:?}", human.stderr);
    assert!(
        String::from_utf8(human.stdout)
            .unwrap()
            .contains("not stored"),
        "human output names the unstored reference"
    );
    let (_, stdout, _) = run(
        home,
        None,
        &["file-vat", "status", "--period", "2026-Q1"],
        "",
    );
    let status: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(status["status"], "filed_without_receipt");
    assert_eq!(status["filings"].as_array().unwrap().len(), 2);
    // `replace` without a reason is refused before any Run is created.
    let (code, _, err) = run(
        home,
        Some(&script),
        &["file-vat", "replace"],
        FILE_VAT_INPUT,
    );
    assert_ne!(code, 0);
    assert!(err.contains("VAT_REPLACEMENT_REASON_REQUIRED"), "{err}");
}

/// The payee account and the VAT reference come from the company's tax payment
/// details: a first return without a VAT reference is refused before a Run
/// exists, the preview and the payment proposal name the stored values, the
/// payment arrangement reference never reaches a VAT payment, and a stdin
/// account that differs from the stored one is refused.
#[test]
fn vat_payment_details_come_from_the_tax_payment_master_data() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    seal_q1(home);
    let script = home.join("broker_script.json");
    std::fs::write(&script, happy_script()).unwrap();
    let set = |details: &str| {
        let (code, stdout, err) = run(home, None, &["tax-payments", "set"], details);
        assert_eq!(code, 0, "{err}");
        serde_json::from_str::<Value>(&stdout).unwrap()
    };

    // Only an arrangement reference: no reference a VAT payment may use.
    set(r#"{"schema_version":1,"payment_arrangement_reference":"33334442"}"#);
    let process_before = file_snapshot(&home.join("process"));
    let (code, _, err) = run(home, Some(&script), &["file-vat", "start"], FILE_VAT_INPUT);
    assert_eq!(code, 1);
    let error: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(
        error["error_code"], "TAX_PAYMENT_REFERENCE_MISSING",
        "{error}"
    );
    assert_eq!(file_snapshot(&home.join("process")), process_before);

    // Without a stored or given account the start is refused too.
    let no_iban: Value = {
        let mut input: Value = serde_json::from_str(FILE_VAT_INPUT).unwrap();
        input.as_object_mut().unwrap().remove("payee_iban");
        input
    };
    let (code, _, err) = run(
        home,
        Some(&script),
        &["file-vat", "start"],
        &no_iban.to_string(),
    );
    assert_eq!(code, 1);
    let error: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(error["error_code"], "TAX_PAYEE_IBAN_MISSING", "{error}");

    // A company paying with the general reference.
    let stored = set(
        r#"{"schema_version":1,"payee_iban":"FI2112345600000785","general_reference":"76543216","payment_arrangement_reference":"33334442"}"#,
    );
    assert_eq!(stored["vat_reference"]["kind"], "general");

    let (code, stdout, err) = run(
        home,
        None,
        &["file-vat", "preview", "--period", "2026-Q1"],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let preview: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(preview["payee_iban"], "FI2112345600000785");
    assert_eq!(preview["payment_reference"]["reference"], "76543216");
    let instruction = preview["payment_instruction"].as_str().unwrap();
    assert!(instruction.contains("FI2112345600000785"), "{instruction}");
    assert!(instruction.contains("76543216"), "{instruction}");
    assert!(!instruction.contains("33334442"), "{instruction}");

    // A different account on stdin is refused; none on stdin uses the stored one.
    let other = FILE_VAT_INPUT.replace("FI2112345600000785", "FI9112345600000786");
    let (code, _, err) = run(home, Some(&script), &["file-vat", "start"], &other);
    assert_eq!(code, 1);
    let error: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(error["error_code"], "TAX_PAYEE_IBAN_MISMATCH", "{error}");

    let (code, stdout, err) = run(
        home,
        Some(&script),
        &["file-vat", "start"],
        &no_iban.to_string(),
    );
    assert_eq!(code, 0, "{err}");
    let run_id = serde_json::from_str::<Value>(&stdout).unwrap()["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (code, _, err) = run(
        home,
        Some(&script),
        &["file-vat", "approve-filing", "--run-id", &run_id],
        "",
    );
    assert_eq!(code, 0, "{err}");
    let (code, stdout, err) = run(home, None, &["run", "show", "--run-id", &run_id], "");
    assert_eq!(code, 0, "{err}");
    let shown: Value = serde_json::from_str(&stdout).unwrap();
    let payment = shown["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "submit-payment")
        .unwrap()["payment"]
        .clone();
    assert_eq!(payment["payee_iban"], "FI2112345600000785", "{shown}");
    assert_eq!(payment["reference"], "76543216", "{shown}");
    assert_eq!(payment["reference_kind"], "general", "{shown}");
}
