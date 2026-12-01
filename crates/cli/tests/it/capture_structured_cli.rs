use crate::common;

use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};

fn invoke(home: &Path, args: &[&str], input: &Value) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_aggountant"));
    command
        .arg("--home")
        .arg(home)
        .arg("--json")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    common::feed_stdin(&mut child, input.to_string().as_bytes());
    child.wait_with_output().unwrap()
}

fn success(home: &Path, args: &[&str], input: &Value) -> Value {
    let output = invoke(home, args, input);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn failure(home: &Path, args: &[&str], input: &Value) -> Value {
    let output = invoke(home, args, input);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    serde_json::from_slice(&output.stderr).unwrap()
}

fn receipt() -> Value {
    json!({
        "natural_key": "receipt:cli-fictional-1",
        "actor": "cli-test-agent",
        "source": {
            "amount": {"amount":"125.50","currency":"EUR"},
            "document_date": "2026-07-15",
            "description": "Fictional domestic service"
        },
        "proposal": {
            "posting_date": "2026-07-16",
            "net_account": "7690",
            "contra_account": "1910",
            "vat": {"type":"domestic-input","rate_class":"domestic-standard"}
        }
    })
}

/// Archive a fictional source file and return the receipt that names it with the
/// key `artifact attach` prints.
fn attached_receipt(home: &Path) -> Value {
    let file = home.join("fictional-receipt.txt");
    std::fs::write(&file, "Fictional domestic service 125.50 EUR").unwrap();
    let attached = success(
        home,
        &["artifact", "attach", "--file", file.to_str().unwrap()],
        &json!(null),
    );
    // One name for one thing: the output key is the input key; the old key stays.
    assert_eq!(attached["attachment_ref"], attached["artifact_ref"]);
    let mut receipt = receipt();
    receipt["source"]["attachment_ref"] = attached["attachment_ref"].clone();
    receipt
}

#[test]
fn dry_run_then_one_bound_approval_seals_and_retry_replays() {
    let home = tempfile::tempdir().unwrap();
    success(home.path(), &["init"], &json!(null));
    let receipt = || attached_receipt(home.path());

    let preview = success(
        home.path(),
        &["capture-receipt", "record", "--dry-run"],
        &receipt(),
    );
    assert_eq!(preview["attachment_present"], true);
    assert_eq!(preview["warnings"], json!([]));
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["projection_valid"], true);
    assert_eq!(preview["ledger_preflight_valid"], true);
    assert!(preview.get("number").is_none());
    assert!(preview.get("would_seal").is_none());
    let hash = preview["preparation_hash"].as_str().unwrap();

    let missing_approval = failure(home.path(), &["capture-receipt", "record"], &receipt());
    assert_eq!(missing_approval["error_code"], "APPROVAL_REQUIRED");

    let recorded = success(
        home.path(),
        &[
            "capture-receipt",
            "record",
            "--approved-preparation-hash",
            hash,
        ],
        &receipt(),
    );
    assert_eq!(recorded["dry_run"], false);
    assert_eq!(recorded["replayed"], false);
    assert!(recorded["source_fingerprint"].is_string());

    let retry = success(
        home.path(),
        &[
            "capture-receipt",
            "record",
            "--approved-preparation-hash",
            hash,
        ],
        &receipt(),
    );
    assert_eq!(retry["number"], recorded["number"]);
    assert_eq!(retry["replayed"], true);
}

/// A receipt without a file: the dry-run reports it in JSON and in the human
/// summary, and recording it is refused until the absence is stated.
#[test]
fn receipt_without_attachment_is_reported_and_refused_until_stated() {
    let home = tempfile::tempdir().unwrap();
    success(home.path(), &["init"], &json!(null));

    let preview = success(
        home.path(),
        &["capture-receipt", "record", "--dry-run"],
        &receipt(),
    );
    assert_eq!(preview["attachment_present"], false);
    assert_eq!(preview["warnings"][0]["code"], "ATTACHMENT_MISSING");
    let message = preview["warnings"][0]["message"].as_str().unwrap();
    assert!(message.contains("receipt:cli-fictional-1"), "{message}");
    let hash = preview["preparation_hash"].as_str().unwrap().to_string();

    let human = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .arg("--home")
        .arg(home.path())
        .args(["capture-receipt", "record", "--dry-run"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map(|mut child| {
            common::feed_stdin(&mut child, receipt().to_string().as_bytes());
            child.wait_with_output().unwrap()
        })
        .unwrap();
    let text = String::from_utf8_lossy(&human.stdout);
    assert!(text.contains("attachment: MISSING"), "{text}");
    assert!(text.contains("ATTACHMENT_MISSING"), "{text}");

    let refused = failure(
        home.path(),
        &[
            "capture-receipt",
            "record",
            "--approved-preparation-hash",
            &hash,
        ],
        &receipt(),
    );
    assert_eq!(refused["error_code"], "CAPTURE_ATTACHMENT_REQUIRED");
    assert_eq!(
        success(home.path(), &["voucher", "verify"], &json!(null))["voucher_count"],
        0
    );

    let mut stated = receipt();
    stated["source"]["no_attachment"] = json!({"reason": "the user reports the receipt lost"});
    let preview = success(
        home.path(),
        &["capture-receipt", "record", "--dry-run"],
        &stated,
    );
    assert_eq!(preview["attachment_present"], false);
    assert_eq!(preview["warnings"][0]["code"], "ATTACHMENT_ABSENCE_STATED");
    let recorded = success(
        home.path(),
        &[
            "capture-receipt",
            "record",
            "--approved-preparation-hash",
            preview["preparation_hash"].as_str().unwrap(),
        ],
        &stated,
    );
    let shown = success(
        home.path(),
        &["voucher", "show", &recorded["number"].to_string()],
        &json!(null),
    );
    assert!(
        shown
            .to_string()
            .contains("[liite puuttuu: the user reports the receipt lost]"),
        "{shown}"
    );
}

#[test]
fn missing_date_unsupported_treatment_and_unknown_field_are_deterministic_refusals() {
    let home = tempfile::tempdir().unwrap();
    success(home.path(), &["init"], &json!(null));

    let mut missing = receipt();
    missing["source"]
        .as_object_mut()
        .unwrap()
        .remove("document_date");
    let error = failure(
        home.path(),
        &["capture-receipt", "record", "--dry-run"],
        &missing,
    );
    assert_eq!(error["error_code"], "CAPTURE_FACT_REQUIRED");

    let mut unsupported = receipt();
    unsupported["proposal"]["vat"] = json!({
        "type": "unsupported",
        "treatment": "margin-scheme",
        "reason": "needs separate source facts"
    });
    let error = failure(
        home.path(),
        &["capture-receipt", "record", "--dry-run"],
        &unsupported,
    );
    assert_eq!(error["error_code"], "CAPTURE_UNSUPPORTED_TREATMENT");

    let mut unknown_class = receipt();
    unknown_class["proposal"]["vat"]["rate_class"] = json!("domestic-bogus");
    let error = failure(
        home.path(),
        &["capture-receipt", "record", "--dry-run"],
        &unknown_class,
    );
    assert_eq!(error["error_code"], "CAPTURE_VAT_CLASS_UNKNOWN");
    let message = error["message"].as_str().unwrap();
    assert!(!message.contains("VAT_CODE"), "{message}");
    assert!(!message.contains("INVALID_ANSWER"), "{message}");
    assert!(message.contains("\"domestic-bogus\""), "{message}");
    assert!(message.contains("domestic-standard"), "{message}");

    // A known class with no edition for the date is missing rate data, not a
    // wrong class: the Domain code is named once.
    let mut undated = receipt();
    undated["source"]["document_date"] = json!("2012-07-15");
    let error = failure(
        home.path(),
        &["capture-receipt", "record", "--dry-run"],
        &undated,
    );
    let message = error["message"].as_str().unwrap();
    assert_eq!(message.matches("VAT_CODE").count(), 1, "{message}");

    let mut unknown = receipt();
    unknown["source"]["guessed_vat"] = json!(true);
    let error = failure(
        home.path(),
        &["capture-receipt", "record", "--dry-run"],
        &unknown,
    );
    assert_eq!(error["error_code"], "INVALID_INPUT");
    assert!(error["message"].as_str().unwrap().contains("unknown field"));
}

#[test]
fn domestic_input_with_a_zero_rated_sale_class_is_refused_with_the_fitting_treatment() {
    // The issue's reproduction: domestic-input + eu-goods resolved to 0 % and the
    // dry run reported a valid voucher with no VAT legs.
    let home = tempfile::tempdir().unwrap();
    success(home.path(), &["init"], &json!(null));

    for (class, fits) in [
        (
            "eu-goods",
            r#"{"type":"reverse-charge","rate_class":"domestic-standard","scope":"eu-goods"}"#,
        ),
        (
            "eu-services",
            r#"{"type":"reverse-charge","rate_class":"domestic-standard","scope":"eu-services"}"#,
        ),
        ("zero-rated", r#"{"type":"no-vat"}"#),
    ] {
        let mut proposal = receipt();
        proposal["source"]["amount"]["amount"] = json!("10.00");
        proposal["proposal"]["vat"]["rate_class"] = json!(class);
        for args in [
            &["capture-receipt", "record", "--dry-run"][..],
            &[
                "capture-receipt",
                "record",
                "--approved-preparation-hash",
                "sha256:v1:0000",
            ][..],
        ] {
            let error = failure(home.path(), args, &proposal);
            assert_eq!(
                error["error_code"], "VAT_TREATMENT_CLASS_MISMATCH",
                "{error}"
            );
            assert_eq!(error["error_kind"], "user");
            let message = error["message"].as_str().unwrap();
            assert!(message.contains(fits), "{message}");
            assert!(!message.contains("INVALID_ANSWER"), "{message}");
            assert!(
                error["hint"].as_str().unwrap().contains("reverse-charge"),
                "{error}"
            );
        }
    }

    // The supported pair still previews, and nothing was sealed by the refusals.
    let mut reverse = receipt();
    reverse["proposal"]["vat"] =
        json!({"type":"reverse-charge","rate_class":"domestic-standard","scope":"eu-goods"});
    let preview = success(
        home.path(),
        &["capture-receipt", "record", "--dry-run"],
        &reverse,
    );
    assert_eq!(preview["projection_valid"], true);
    let verified = success(home.path(), &["voucher", "verify"], &json!(null));
    assert_eq!(verified["voucher_count"], 0, "{verified}");
}

#[test]
fn no_vat_with_a_rate_class_or_scope_is_refused_on_dry_run_and_record() {
    // `no-vat` carrying a rate class or scope contradicts itself. The members used to
    // be dropped silently and the receipt sealed with no VAT leg, losing the input
    // VAT deduction from the return.
    let home = tempfile::tempdir().unwrap();
    success(home.path(), &["init"], &json!(null));

    // The approval hash of the clean no-vat receipt: if the surplus members were
    // dropped, the contradictory input would match it and seal.
    let mut clean = receipt();
    clean["proposal"]["vat"] = json!({"type": "no-vat"});
    let preview = success(
        home.path(),
        &["capture-receipt", "record", "--dry-run"],
        &clean,
    );
    let hash = preview["preparation_hash"].as_str().unwrap().to_string();

    for (vat, member) in [
        (
            json!({"type":"no-vat","rate_class":"domestic-standard","scope":"eu-goods"}),
            "rate_class",
        ),
        (json!({"type":"no-vat","scope":"eu-services"}), "scope"),
    ] {
        let mut contradictory = receipt();
        contradictory["proposal"]["vat"] = vat;
        for args in [
            &["capture-receipt", "record", "--dry-run"][..],
            &[
                "capture-receipt",
                "record",
                "--approved-preparation-hash",
                &hash,
            ][..],
        ] {
            let error = failure(home.path(), args, &contradictory);
            assert_eq!(error["error_code"], "INVALID_INPUT", "{error}");
            let message = error["message"].as_str().unwrap();
            assert!(message.contains(member), "{message}");
        }
    }

    let verified = success(home.path(), &["voucher", "verify"], &json!(null));
    assert_eq!(verified["voucher_count"], 0, "{verified}");
}

/// The multi-line example of `capture-receipt record --help`, run as written:
/// one voucher, one attachment, the coffee line's invoice VAT sealed. An invoice
/// figure further than a cent from the derived one is refused with its own code
/// and the guide's hint.
#[test]
fn a_multi_line_invoice_seals_one_voucher_and_an_invoice_vat_outside_rounding_is_refused() {
    let home = tempfile::tempdir().unwrap();
    success(home.path(), &["init"], &json!(null));
    let mut receipt = attached_receipt(home.path());
    receipt["source"]["amount"] = json!({"amount": "85.45", "currency": "EUR"});
    receipt["source"]["lines"] = json!([
        {"amount": {"amount": "62.75", "currency": "EUR"}},
        {"amount": {"amount": "22.70", "currency": "EUR"},
         "vat": {"amount": "2.70", "currency": "EUR"}}
    ]);
    receipt["proposal"] = json!({
        "posting_date": "2026-07-16", "contra_account": "2700",
        "lines": [
            {"net_account": "7700", "vat": {"type": "domestic-input", "rate_class": "domestic-standard"}},
            {"net_account": "5500", "vat": {"type": "domestic-input", "rate_class": "domestic-reduced-1"}}
        ]
    });
    let preview = success(
        home.path(),
        &["capture-receipt", "record", "--dry-run"],
        &receipt,
    );
    let legs: Vec<(String, String)> = preview["draft"]["postings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["account"].as_str().unwrap().to_string(),
                p["amount"]["amount"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let expected: Vec<(String, String)> = [
        ("7700", "50.00"),
        ("1763", "12.75"),
        ("5500", "20.00"),
        ("1763", "2.70"),
        ("2700", "85.45"),
    ]
    .iter()
    .map(|(a, m)| (a.to_string(), m.to_string()))
    .collect();
    assert_eq!(legs, expected);
    assert_eq!(
        preview["draft"]["vat_expansion_lines"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let hash = preview["preparation_hash"].as_str().unwrap();
    let recorded = success(
        home.path(),
        &[
            "capture-receipt",
            "record",
            "--approved-preparation-hash",
            hash,
        ],
        &receipt,
    );
    assert_eq!(recorded["replayed"], false);

    let mut off = receipt.clone();
    off["natural_key"] = json!("receipt:cli-fictional-2");
    off["source"]["lines"][1]["vat"] = json!({"amount": "2.75", "currency": "EUR"});
    let error = failure(
        home.path(),
        &["capture-receipt", "record", "--dry-run"],
        &off,
    );
    assert_eq!(
        error["error_code"], "VAT_SOURCE_OUTSIDE_ROUNDING",
        "{error}"
    );
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains("lines[1]") && message.contains("0.05"),
        "{message}"
    );
    assert!(error["hint"].is_string(), "{error}");

    let verified = success(home.path(), &["voucher", "verify"], &json!(null));
    assert_eq!(verified["voucher_count"], 1, "{verified}");
}
