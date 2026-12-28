//! End-to-end tests of the trial-home voucher commands on the built binary:
//! explicit trial init, dry-run/apply/stale/idempotency, void/rebook/evidence,
//! authority refusal, and deterministic random sequences checking the plan's
//! invariants (invoice completeness through the live list, balanced daybook,
//! and immutable unique numbers).

use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_aggountant"))
}

fn run(home: &Path, args: &[&str], stdin: &str) -> (i32, String, String) {
    let mut cmd = bin();
    cmd.arg("--home").arg(home).arg("--json").args(args);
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

fn ok(home: &Path, args: &[&str], stdin: &str) -> Value {
    let (code, stdout, stderr) = run(home, args, stdin);
    assert_eq!(code, 0, "args {args:?} failed: {stderr}");
    serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("bad JSON for {args:?}: {e}"))
}

fn err(home: &Path, args: &[&str], stdin: &str) -> (String, String) {
    let (code, stdout, stderr) = run(home, args, stdin);
    assert_eq!(code, 1, "expected user refusal for {args:?}: {stderr}");
    assert!(stdout.is_empty(), "refusal wrote stdout: {stdout}");
    let value: Value = serde_json::from_str(&stderr).expect("error JSON on stderr");
    (
        value["error_code"].as_str().unwrap_or("").to_string(),
        value["message"].as_str().unwrap_or("").to_string(),
    )
}

fn init_trial(home: &Path) -> Value {
    let value = ok(home, &["init", "--trial"], "");
    assert_eq!(value["trial"], true);
    assert!(home.join("trial.json").is_file());
    value
}

fn seal(home: &Path, key: &str, description: &str, date: &str, cents: &str) -> Value {
    let input = json!({
        "natural_key": key,
        "actor": "agent",
        "draft": {
            "document_date": date,
            "posting_date": date,
            "description": description,
            "postings": [
                {"account":"7690","amount":{"amount":cents,"currency":"EUR"},"side":"debit"},
                {"account":"2700","amount":{"amount":cents,"currency":"EUR"},"side":"credit"}
            ]
        }
    });
    ok(home, &["voucher", "seal"], &input.to_string())
}

fn show(home: &Path, number: &str) -> Value {
    ok(home, &["voucher", "show", number], "")
}

fn snapshot(show: &Value) -> Value {
    json!({
        "id": show["entry"]["id"],
        "version": show["entry"]["version"],
        "content_hash": show["entry"]["content_hash"],
    })
}

fn dry_apply(home: &Path, change: &Value) -> Value {
    let dry = ok(
        home,
        &["voucher", "change", "--dry-run"],
        &change.to_string(),
    );
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["applicable"], true, "dry run refused: {dry}");
    let hash = dry["change_hash"].as_str().expect("change_hash");
    ok(
        home,
        &["voucher", "change", "--approved-change-hash", hash],
        &change.to_string(),
    )
}

#[test]
fn trial_init_is_explicit_and_never_converts_an_existing_home() {
    let normal = tempfile::tempdir().unwrap();
    let init = ok(normal.path(), &["init"], "");
    assert!(init.get("trial").is_none());
    assert!(!normal.path().join("trial.json").exists());
    let (code, message) = err(normal.path(), &["voucher", "numbers"], "");
    assert_eq!(code, "TRIAL_HOME_REQUIRED");
    assert!(message.contains("init --trial"));

    // `init --trial` on an existing normal home refuses and writes no marker.
    let (code, _) = err(normal.path(), &["init", "--trial"], "");
    assert_eq!(code, "ALREADY_INITIALIZED");
    assert!(!normal.path().join("trial.json").exists());

    // A normal home still seals and shows by number as before.
    let sealed = seal(
        normal.path(),
        "normal-1",
        "Normal home",
        "2026-03-11",
        "10.00",
    );
    assert_eq!(sealed["number"], 1);
    assert_eq!(sealed["replayed"], false);
    let shown = show(normal.path(), "1");
    assert_eq!(shown["number"], 1);

    // A trial home opens as one, and the marker and store must agree.
    let trial = tempfile::tempdir().unwrap();
    init_trial(trial.path());
    ok(trial.path(), &["voucher", "numbers"], "");
    let doctor = ok(trial.path(), &["doctor"], "");
    assert_eq!(
        doctor["summary"]["fail"], 0,
        "doctor failed on trial: {doctor}"
    );
    let fiscal = doctor["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "store.fiscal")
        .unwrap();
    assert_eq!(fiscal["status"], "ok", "{fiscal}");
    let marker = trial.path().join("trial.json");
    let bytes = std::fs::read(&marker).unwrap();
    std::fs::remove_file(&marker).unwrap();
    let (code, message) = err(trial.path(), &["voucher", "numbers"], "");
    assert_eq!(code, "TRIAL_HOME_REQUIRED");
    assert!(message.contains("never converted"));
    std::fs::write(&marker, &bytes).unwrap();

    // Authority filing is refused by name on a trial home.
    let (code, message) = err(trial.path(), &["file-vat", "start"], "{}");
    assert_eq!(code, "TRIAL_UNSUPPORTED");
    assert!(message.contains("trial home"));
    assert!(message.contains("file-vat preview"));
}

#[test]
fn dry_run_apply_stale_and_repeated_request_on_the_built_binary() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    init_trial(home);
    seal(
        home,
        "invoice-1",
        "Fictional invoice",
        "2026-03-11",
        "100.00",
    );
    let shown = show(home, "1");
    let snap = snapshot(&shown);
    let mut draft = shown["draft"].clone();
    draft["postings"][0]["account"] = json!("7700");
    let change = json!({
        "action": "edit",
        "reason": "wrong expense account",
        "actor": "agent",
        "voucher": snap,
        "draft": draft,
    });
    let dry = ok(
        home,
        &["voucher", "change", "--dry-run"],
        &change.to_string(),
    );
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["applicable"], true);
    assert_eq!(dry["before"][0]["number"], 1);
    assert_eq!(dry["after"][0]["number"], 1);
    assert_eq!(
        dry["after"][0]["body"]["body"]["postings"][0]["account"],
        "7700"
    );
    assert_eq!(dry["vat"].as_array().unwrap().len(), 1);
    assert_eq!(dry["months"].as_array().unwrap().len(), 1);
    assert_eq!(dry["dependencies"]["open"], json!([]));
    let hash = dry["change_hash"].as_str().unwrap().to_string();

    // Apply without approval is refused, and nothing changes.
    let (code, _) = err(home, &["voucher", "change"], &change.to_string());
    assert_eq!(code, "APPROVAL_REQUIRED");

    // A different input under the same approved hash is refused before writing.
    let mut altered = change.clone();
    altered["reason"] = json!("another reason");
    let (code, _) = err(
        home,
        &["voucher", "change", "--approved-change-hash", &hash],
        &altered.to_string(),
    );
    assert_eq!(code, "CHANGE_PREPARATION_CHANGED");

    let applied = ok(
        home,
        &["voucher", "change", "--approved-change-hash", &hash],
        &change.to_string(),
    );
    assert_eq!(applied["replayed"], false);
    let seq = applied["changeset_seq"].as_u64().unwrap();
    let repeated = ok(
        home,
        &["voucher", "change", "--approved-change-hash", &hash],
        &change.to_string(),
    );
    assert_eq!(repeated["replayed"], true);
    assert_eq!(repeated["changeset_seq"], seq);

    // Prepare a change from the current view, move the voucher meanwhile, then
    // apply the old dry run: it is refused and names what is current.
    let current = show(home, "1");
    let old_snap = snapshot(&current);
    let mut first_draft = current["draft"].clone();
    first_draft["postings"][0]["account"] = json!("7690");
    let first = json!({
        "action": "edit", "reason": "first intent", "actor": "agent",
        "voucher": old_snap, "draft": first_draft,
    });
    let first_dry = ok(
        home,
        &["voucher", "change", "--dry-run"],
        &first.to_string(),
    );
    let first_hash = first_dry["change_hash"].as_str().unwrap().to_string();
    let mut other_draft = current["draft"].clone();
    other_draft["description"] = json!("Fictional invoice moved meanwhile");
    let other = json!({
        "action": "edit", "reason": "intervening change", "actor": "agent",
        "voucher": old_snap, "draft": other_draft,
    });
    dry_apply(home, &other);
    let (code, message) = err(
        home,
        &["voucher", "change", "--approved-change-hash", &first_hash],
        &first.to_string(),
    );
    assert_eq!(code, "STALE_BASE_VERSION");
    assert!(
        message.contains("current live snapshot is #1"),
        "stale refusal does not name current version: {message}"
    );

    // Reads: history names actor, time, reason and before; changes list and
    // one change show the steps; numbers keeps number 1.
    let history = ok(home, &["voucher", "history", "1"], "");
    let events = history["events"].as_array().unwrap();
    assert!(events
        .iter()
        .any(|e| e["reason"] == "wrong expense account"));
    assert!(events
        .iter()
        .any(|e| e["kind"] == "voucher.retire" && e["before"]["state"] == "live"));
    assert!(events
        .iter()
        .all(|e| !e["time"].as_str().unwrap().is_empty()));
    let changes = ok(home, &["voucher", "changes"], "");
    assert!(changes["count"].as_u64().unwrap() >= 2);
    let one = ok(home, &["voucher", "changes", &seq.to_string()], "");
    assert!(!one["ops"].as_array().unwrap().is_empty());
    let numbers = ok(home, &["voucher", "numbers"], "");
    assert_eq!(numbers["numbers"].as_array().unwrap().len(), 1);
    assert_eq!(numbers["numbers"][0]["number"], 1);
    assert_eq!(numbers["numbers"][0]["live"], true);

    // Report and hledger export carry the live voucher with its number once.
    let report = ok(
        home,
        &[
            "report",
            "statements",
            "--period",
            "2026-03",
            "--company",
            "Esimerkki Oy",
        ],
        "",
    );
    assert_eq!(report["report"]["sources"].as_array().unwrap().len(), 1);
    assert_eq!(report["report"]["sources"][0]["voucher_number"], 1);
    let export = ok(home, &["export", "journal", "--period", "2026-03"], "");
    let text = export["content"].as_str().unwrap();
    assert!(text.contains("2026-03-11 * (1)"), "{text}");
    assert_eq!(text.matches(" * (1)").count(), 1);
}

#[test]
fn void_rebook_evidence_and_undo_keep_numbers_and_refuse_stale_paths() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    init_trial(home);
    seal(
        home,
        "invoice-a",
        "Fictional invoice",
        "2026-03-11",
        "100.00",
    );
    let shown = show(home, "1");
    let snap = snapshot(&shown);
    let void = json!({
        "action": "void", "reason": "duplicate invoice", "actor": "agent", "voucher": snap,
    });
    let void_applied = dry_apply(home, &void);
    let void_seq = void_applied["changeset_seq"].as_u64().unwrap();

    // The live outputs are empty now and the retired number keeps its reason.
    let report = ok(
        home,
        &[
            "report",
            "statements",
            "--period",
            "2026-03",
            "--company",
            "Esimerkki Oy",
        ],
        "",
    );
    assert!(report["report"]["sources"].as_array().unwrap().is_empty());
    let numbers = ok(home, &["voucher", "numbers"], "");
    assert_eq!(numbers["numbers"][0]["live"], false);
    let retired = ok(home, &["voucher", "show", "1"], "");
    assert!(retired["entry"].is_null());
    assert_eq!(retired["last_entry"]["state"], "void");
    assert!(retired["history"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "voucher.retire" && e["reason"] == "duplicate invoice"));

    // Repeating the original seal after the void reports the retired state,
    // not a sealed voucher that is supposedly in the books.
    let replay_input = json!({
        "natural_key": "invoice-a",
        "actor": "agent",
        "draft": {
            "document_date": "2026-03-11",
            "posting_date": "2026-03-11",
            "description": "Fictional invoice",
            "postings": [
                {"account":"7690","amount":{"amount":"100.00","currency":"EUR"},"side":"debit"},
                {"account":"2700","amount":{"amount":"100.00","currency":"EUR"},"side":"credit"}
            ]
        }
    });
    let replay = ok(home, &["voucher", "seal"], &replay_input.to_string());
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["entry_state"], "void");
    assert_eq!(replay["current_numbers"], json!([]));

    // Attach later evidence to the exact voided entry snapshot (version 2).
    let void_id = shown["entry"]["id"].as_str().unwrap().to_string();
    let voided = ok(home, &["voucher", "show", &void_id], "");
    let voided_snap = snapshot(&voided);
    assert_eq!(voided_snap["version"], 2);
    let evidence_file = home.join("evidence.txt");
    std::fs::write(&evidence_file, b"later proof").unwrap();
    let artifact = ok(
        home,
        &[
            "artifact",
            "attach",
            "--file",
            evidence_file.to_str().unwrap(),
        ],
        "",
    );
    let evidence = json!({
        "action": "evidence", "reason": "later proof", "actor": "agent",
        "voucher": voided_snap,
        "reference": "later receipt",
        "evidence_hash": artifact["attachment_ref"],
    });
    let evidence_dry = ok(
        home,
        &["voucher", "change", "--dry-run"],
        &evidence.to_string(),
    );
    assert_eq!(evidence_dry["applicable"], true);
    assert_eq!(evidence_dry["after"][0]["number"], 1);
    dry_apply(home, &evidence);

    // Rebook the voided part into the next open month, against the same document.
    let mut draft = shown["draft"].clone();
    draft["posting_date"] = json!("2026-04-01");
    let rebook = json!({
        "action": "rebook", "reason": "rebook the real invoice", "actor": "agent",
        "voucher": voided_snap, "siblings": [], "draft": draft,
        "missing_amount": {"amount":"100.00","currency":"EUR"},
    });
    let rebook_dry = ok(
        home,
        &["voucher", "change", "--dry-run"],
        &rebook.to_string(),
    );
    assert_eq!(rebook_dry["applicable"], true);
    assert_eq!(rebook_dry["after"][0]["number"], 2);
    let rebook_applied = dry_apply(home, &rebook);
    let rebook_seq = rebook_applied["changeset_seq"].as_u64().unwrap();
    let numbers = ok(home, &["voucher", "numbers"], "");
    let register = numbers["numbers"].as_array().unwrap();
    assert_eq!(register.len(), 2);
    assert_eq!(register[0]["number"], 1);
    assert_eq!(register[0]["live"], false);
    assert_eq!(register[1]["number"], 2);
    assert_eq!(register[1]["live"], true);
    assert!(register[0]["history"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "rebook.claimed"));

    // Undoing the void would duplicate the rebooked part: refused.
    let undo_void = json!({
        "action": "undo", "reason": "undo void", "actor": "agent", "changeset": void_seq,
    });
    let (code, _) = err(home, &["voucher", "change"], &undo_void.to_string());
    assert_eq!(code, "APPROVAL_REQUIRED");
    let (code, message) = err(
        home,
        &["voucher", "change", "--dry-run"],
        &undo_void.to_string(),
    );
    assert_eq!(code, "VOUCHER_STATE_CONFLICT");
    assert!(message.contains("rebooked"), "{message}");

    // Undoing the rebook creation retires its fresh number and keeps 1 retired.
    let undo_rebook = json!({
        "action": "undo", "reason": "undo rebook", "actor": "agent",
        "changeset": rebook_seq,
    });
    dry_apply(home, &undo_rebook);
    let numbers = ok(home, &["voucher", "numbers"], "");
    let register = numbers["numbers"].as_array().unwrap();
    assert_eq!(register.len(), 2);
    assert!(register.iter().all(|n| n["live"] == false));
    let report = ok(
        home,
        &[
            "report",
            "statements",
            "--period",
            "2026-03",
            "--company",
            "Esimerkki Oy",
        ],
        "",
    );
    assert!(report["report"]["sources"].as_array().unwrap().is_empty());
}

fn cents(value: &str) -> u64 {
    let (whole, frac) = value.split_once('.').unwrap_or((value, "00"));
    let frac = format!("{frac:0<2}");
    whole.parse::<u64>().unwrap() * 100 + frac[..2].parse::<u64>().unwrap()
}

fn money(value: u64) -> String {
    format!("{}.{:02}", value / 100, value % 100)
}

fn signed_cents(value: &str) -> Option<i64> {
    let (negative, raw) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value),
    };
    let (whole, frac) = raw.split_once('.').unwrap_or((raw, "00"));
    if whole.is_empty() || frac.len() < 2 {
        return None;
    }
    let cents = whole.parse::<i64>().ok()? * 100 + frac[..2].parse::<i64>().ok()?;
    Some(if negative { -cents } else { cents })
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        self.0 >> 16
    }
    fn pick(&mut self, len: usize) -> usize {
        (self.next() as usize) % len
    }
}

#[test]
fn random_sequences_on_the_built_binary_keep_the_plan_invariants() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    init_trial(home);
    seal(
        home,
        "invoice-1",
        "Fictional invoice one",
        "2026-03-11",
        "100.00",
    );
    seal(
        home,
        "invoice-2",
        "Fictional invoice two",
        "2026-03-12",
        "60.00",
    );
    seal(
        home,
        "invoice-3",
        "Fictional invoice three",
        "2026-03-13",
        "40.00",
    );
    seal(
        home,
        "payroll-1",
        "Fictional payroll summary",
        "2026-03-31",
        "300.00",
    );

    let artifact_file = home.join("proof.txt");
    std::fs::write(&artifact_file, b"proof").unwrap();
    let artifact_ref = ok(
        home,
        &[
            "artifact",
            "attach",
            "--file",
            artifact_file.to_str().unwrap(),
        ],
        "",
    )["attachment_ref"]
        .as_str()
        .unwrap()
        .to_string();

    let mut owners: BTreeMap<u64, String> = BTreeMap::new();
    let mut undoable: Option<u64> = None;
    let mut rng = Lcg(0x5eed_1234);
    let mut step = 0u64;

    let check = |owners: &mut BTreeMap<u64, String>| {
        let verify = ok(home, &["voucher", "verify"], "");
        assert_eq!(verify["ok"], true);
        let numbers = ok(home, &["voucher", "numbers"], "");
        let register = numbers["numbers"].as_array().unwrap();
        let max = register
            .iter()
            .map(|n| n["number"].as_u64().unwrap())
            .max()
            .unwrap_or(0);
        let mut seen = BTreeSet::new();
        let mut live = BTreeSet::new();
        for row in register {
            let number = row["number"].as_u64().unwrap();
            let slot = row["holder_slot_id"]
                .as_str()
                .expect("holder slot")
                .to_string();
            assert!(seen.insert(number), "number {number} appears twice");
            if let Some(previous) = owners.get(&number) {
                assert_eq!(previous, &slot, "number {number} changed slot");
            } else {
                owners.insert(number, slot);
            }
            if row["live"] == true {
                live.insert(number);
            }
        }
        assert_eq!(
            seen,
            (1..=max).collect(),
            "numbers must stay dense 1..={max}"
        );

        let list = ok(
            home,
            &[
                "voucher",
                "list",
                "--posting-from",
                "2026-03-01",
                "--posting-to",
                "2026-03-31",
            ],
            "",
        );
        let listed: Vec<u64> = list["vouchers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["number"].as_u64().unwrap())
            .collect();
        let listed_set: BTreeSet<u64> = listed.iter().copied().collect();
        assert_eq!(
            listed_set.len(),
            listed.len(),
            "live daybook repeats a number"
        );
        assert_eq!(listed_set, live, "daybook and number register disagree");

        let report = ok(
            home,
            &[
                "report",
                "statements",
                "--period",
                "2026-03",
                "--company",
                "Esimerkki Oy",
            ],
            "",
        );
        assert_eq!(report["report"]["sections"]["balance"]["balanced"], true);
        let sources = report["report"]["sources"].as_array().unwrap();
        let source_numbers: Vec<u64> = sources
            .iter()
            .map(|s| s["voucher_number"].as_u64().unwrap())
            .collect();
        let source_set: BTreeSet<u64> = source_numbers.iter().copied().collect();
        assert_eq!(source_set, live, "report sources differ from live vouchers");
        assert_eq!(source_numbers.len(), live.len(), "report repeats a voucher");

        let export = ok(home, &["export", "journal", "--period", "2026-03"], "");
        let text = export["content"].as_str().unwrap();
        let mut export_numbers = BTreeSet::new();
        let mut sum_cents: i64 = 0;
        for line in text.lines() {
            if line.starts_with("2026-03-") && line.contains(" * (") {
                let start = line.find(" * (").unwrap() + 4;
                let end = line[start..].find(')').unwrap() + start;
                let number: u64 = line[start..end].parse().unwrap();
                assert!(
                    export_numbers.insert(number),
                    "hledger repeats voucher {number}"
                );
            }
            if line.starts_with("    ") {
                if let Some(amount) = line.split_whitespace().rev().nth(1) {
                    if let Some(value) = signed_cents(amount) {
                        sum_cents += value;
                    }
                }
            }
        }
        assert_eq!(
            export_numbers, live,
            "hledger transactions differ from live vouchers"
        );
        assert_eq!(sum_cents, 0, "daybook postings do not sum to zero");
    };

    check(&mut owners);

    for _ in 0..14 {
        step += 1;
        let numbers = ok(home, &["voucher", "numbers"], "");
        let live: Vec<Value> = numbers["numbers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["live"] == true)
            .cloned()
            .collect();
        if live.is_empty() {
            break;
        }
        let action = rng.pick(6);
        match action {
            0 => {
                // Edit content or account of a live voucher.
                let number = live[rng.pick(live.len())]["number"].as_u64().unwrap();
                let shown = show(home, &number.to_string());
                let mut draft = shown["draft"].clone();
                let first_account = draft["postings"][0]["account"].as_str().unwrap_or("");
                if step % 2 == 0 && matches!(first_account, "7690" | "7700") {
                    draft["postings"][0]["account"] = json!(if first_account == "7690" {
                        "7700"
                    } else {
                        "7690"
                    });
                } else {
                    draft["description"] = json!(format!("edited step {step}"));
                }
                let change = json!({
                    "action":"edit","reason":format!("random edit {step}"),"actor":"agent",
                    "voucher": snapshot(&shown), "draft": draft,
                });
                let applied = dry_apply(home, &change);
                undoable = Some(applied["changeset_seq"].as_u64().unwrap());
            }
            1 => {
                // Split a two-posting live voucher into two documents parts.
                let mut candidate = None;
                for row in &live {
                    let number = row["number"].as_u64().unwrap();
                    let shown = show(home, &number.to_string());
                    if let Some(postings) = shown["draft"]["postings"].as_array() {
                        if postings.len() == 2 {
                            if let (Some(a), Some(b)) = (
                                postings[0]["amount"]["amount"].as_str(),
                                postings[1]["amount"]["amount"].as_str(),
                            ) {
                                let total = cents(a);
                                if total == cents(b) && total >= 2 {
                                    candidate = Some((shown, total));
                                    break;
                                }
                            }
                        }
                    }
                }
                if let Some((shown, total)) = candidate {
                    let mut first = shown["draft"].clone();
                    let mut second = shown["draft"].clone();
                    let first_amount = money(total / 2);
                    let second_amount = money(total - total / 2);
                    first["postings"][0]["amount"]["amount"] = json!(first_amount);
                    first["postings"][1]["amount"]["amount"] = json!(first_amount);
                    second["postings"][0]["amount"]["amount"] = json!(second_amount);
                    second["postings"][1]["amount"]["amount"] = json!(second_amount);
                    first["description"] = json!(format!("split A step {step}"));
                    second["description"] = json!(format!("split B step {step}"));
                    let change = json!({
                        "action":"split","reason":format!("random split {step}"),"actor":"agent",
                        "voucher": snapshot(&shown), "continuing_index": 0,
                        "drafts":[first, second],
                    });
                    let applied = dry_apply(home, &change);
                    undoable = Some(applied["changeset_seq"].as_u64().unwrap());
                }
            }
            2 => {
                // Merge two live parts of the same document when there are any.
                let mut by_document: BTreeMap<String, Vec<u64>> = BTreeMap::new();
                for row in &live {
                    let number = row["number"].as_u64().unwrap();
                    let shown = show(home, &number.to_string());
                    let doc = shown["entry"]["document_id"].as_str().unwrap().to_string();
                    by_document.entry(doc).or_default().push(number);
                }
                if let Some((_, pair)) = by_document.iter().find(|(_, v)| v.len() >= 2) {
                    let a = show(home, &pair[0].to_string());
                    let b = show(home, &pair[1].to_string());
                    let mut totals: BTreeMap<(String, String), u64> = BTreeMap::new();
                    for doc in [&a, &b] {
                        for posting in doc["draft"]["postings"].as_array().unwrap() {
                            let key = (
                                posting["account"].as_str().unwrap().to_string(),
                                posting["side"].as_str().unwrap().to_string(),
                            );
                            *totals.entry(key).or_default() +=
                                cents(posting["amount"]["amount"].as_str().unwrap());
                        }
                    }
                    let postings: Vec<Value> = totals
                        .into_iter()
                        .map(|((account, side), amount)| {
                            json!({
                                "account": account,
                                "amount": {"amount": money(amount), "currency": "EUR"},
                                "side": side,
                            })
                        })
                        .collect();
                    let mut draft = a["draft"].clone();
                    draft["description"] = json!(format!("merged step {step}"));
                    draft["postings"] = json!(postings);
                    let change = json!({
                        "action":"merge","reason":format!("random merge {step}"),"actor":"agent",
                        "vouchers":[snapshot(&a), snapshot(&b)],
                        "survivor": snapshot(&a),
                        "draft": draft,
                    });
                    let applied = dry_apply(home, &change);
                    undoable = Some(applied["changeset_seq"].as_u64().unwrap());
                }
            }
            3 => {
                let number = live[rng.pick(live.len())]["number"].as_u64().unwrap();
                let shown = show(home, &number.to_string());
                let change = json!({
                    "action":"void","reason":format!("random void {step}"),"actor":"agent",
                    "voucher": snapshot(&shown),
                });
                let applied = dry_apply(home, &change);
                undoable = Some(applied["changeset_seq"].as_u64().unwrap());
            }
            4 => {
                let number = live[rng.pick(live.len())]["number"].as_u64().unwrap();
                let shown = show(home, &number.to_string());
                let change = json!({
                    "action":"evidence","reason":format!("random evidence {step}"),"actor":"agent",
                    "voucher": snapshot(&shown),
                    "reference": format!("proof step {step}"),
                    "evidence_hash": artifact_ref,
                });
                dry_apply(home, &change);
            }
            _ => {
                if let Some(seq) = undoable.take() {
                    let change = json!({
                        "action":"undo","reason":format!("random undo {step}"),"actor":"agent",
                        "changeset": seq,
                    });
                    dry_apply(home, &change);
                }
            }
        }
        check(&mut owners);
    }
    assert!(
        owners.len() >= 4,
        "the sequence should have allocated numbers"
    );
}

fn text(home: &Path, args: &[&str]) -> (i32, String, String) {
    let out = bin()
        .arg("--home")
        .arg(home)
        .args(args)
        .output()
        .expect("spawn aggountant");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn text_ok(home: &Path, args: &[&str]) -> String {
    let (code, stdout, stderr) = text(home, args);
    assert_eq!(code, 0, "args {args:?} failed: {stderr}");
    stdout
}

#[test]
fn trial_text_output_speaks_numbers_states_local_time_and_content() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    init_trial(home);
    seal(
        home,
        "invoice-1",
        "Fictional invoice one",
        "2026-03-11",
        "100.00",
    );
    seal(
        home,
        "invoice-2",
        "Fictional invoice two",
        "2026-03-12",
        "60.00",
    );

    let shown = text_ok(home, &["voucher", "show", "1"]);
    assert!(shown.contains("voucher #1 — live"), "{shown}");
    assert!(shown.contains("VAT: "), "{shown}");
    for forbidden in ["v1", "content_hash", "version ", "v-"] {
        assert!(!shown.contains(forbidden), "{shown}");
    }

    let first = show(home, "1");
    let mut draft = first["draft"].clone();
    draft["postings"][0]["account"] = json!("7700");
    draft["postings"][0]["amount"]["amount"] = json!("120.00");
    draft["postings"][1]["amount"]["amount"] = json!("120.00");
    let edit = json!({
        "action": "edit", "reason": "wrong expense account", "actor": "agent",
        "voucher": snapshot(&first), "draft": draft,
    });
    let mut child = bin()
        .arg("--home")
        .arg(home)
        .args(["voucher", "change", "--dry-run"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    common::feed_stdin(&mut child, edit.to_string().as_bytes());
    let preview = child.wait_with_output().unwrap();
    assert!(preview.status.success());
    let preview_text = String::from_utf8(preview.stdout).unwrap();
    assert!(
        preview_text.contains("dry run: edit voucher #1 — nothing written"),
        "{preview_text}"
    );
    assert!(!preview_text.contains("v1"), "{preview_text}");
    assert!(!preview_text.contains("change_hash"), "{preview_text}");
    assert!(!preview_text.contains("v-"), "{preview_text}");

    let applied = dry_apply(home, &edit);
    let seq = applied["changeset_seq"].as_u64().unwrap();

    let history = text_ok(home, &["voucher", "history", "1"]);
    assert!(history.contains("edited #1"), "{history}");
    assert!(history.contains("2026-"), "{history}");
    assert!(
        history.lines().any(|line| {
            let Some(rest) = line.strip_prefix("changeset ") else {
                return false;
            };
            let mut parts = rest.split_whitespace();
            let date = parts.nth(1).unwrap_or("");
            let time = parts.next().unwrap_or("");
            date.len() == 10
                && time.len() == 8
                && time.as_bytes().get(2) == Some(&b':')
                && time.as_bytes().get(5) == Some(&b':')
        }),
        "history lacks a local time to the second: {history}"
    );
    assert!(
        !history.contains("+00:00"),
        "history time is not local: {history}"
    );
    assert!(history.contains("    - 7690"), "{history}");
    assert!(history.contains("    + 7700"), "{history}");
    assert!(history.contains("100.00 EUR"), "{history}");
    assert!(history.contains("120.00 EUR"), "{history}");
    for forbidden in ["v1", "voucher_change", "v-", "content_hash"] {
        assert!(!history.contains(forbidden), "{history}");
    }

    let changes = text_ok(home, &["voucher", "changes"]);
    assert!(changes.contains("edited #1"), "{changes}");
    assert!(!changes.contains("voucher_change"), "{changes}");
    assert!(!changes.contains("v1"), "{changes}");
    let one_change = text_ok(home, &["voucher", "changes", &seq.to_string()]);
    assert!(one_change.contains("edited #1"), "{one_change}");
    assert!(one_change.contains("    - 7690"), "{one_change}");
    assert!(one_change.contains("    + 7700"), "{one_change}");
    assert!(!one_change.contains("voucher_change"), "{one_change}");
    assert!(!one_change.contains("v-"), "{one_change}");
    assert!(!one_change.contains("operations: 0"), "{one_change}");

    // A voided number, returned through undo, shows only its present state
    // and its present retirement reason.
    let second = show(home, "2");
    let void = json!({
        "action": "void", "reason": "first void", "actor": "agent",
        "voucher": snapshot(&second),
    });
    let void_applied = dry_apply(home, &void);
    let retired = text_ok(home, &["voucher", "numbers"]);
    assert!(retired.contains("2       retired"), "{retired}");
    assert!(retired.contains("reason: first void"), "{retired}");
    let undo = json!({
        "action": "undo", "reason": "undo first void", "actor": "agent",
        "changeset": void_applied["changeset_seq"],
    });
    dry_apply(home, &undo);
    let restored = text_ok(home, &["voucher", "numbers"]);
    assert!(restored.contains("2       live"), "{restored}");
    assert!(!restored.contains("first void"), "{restored}");
    let second_void = json!({
        "action": "void", "reason": "second void", "actor": "agent",
        "voucher": snapshot(&show(home, "2")),
    });
    dry_apply(home, &second_void);
    let re_retired = text_ok(home, &["voucher", "numbers"]);
    assert!(re_retired.contains("reason: second void"), "{re_retired}");
    assert!(!re_retired.contains("first void"), "{re_retired}");
    assert_eq!(re_retired.matches("reason:").count(), 1, "{re_retired}");

    let verify_text = text_ok(home, &["voucher", "verify"]);
    assert!(
        verify_text.contains("1 live voucher, ") && verify_text.contains("entries in the chain"),
        "{verify_text}"
    );
    let verify = ok(home, &["voucher", "verify"], "");
    assert_eq!(verify["live_voucher_count"], 1);
    assert!(verify["voucher_count"].as_u64().unwrap() > 1);

    // Two vouchers from different documents are not merged; each document
    // keeps its own voucher, evidence and history.
    seal(
        home,
        "invoice-3",
        "Fictional invoice three",
        "2026-03-13",
        "40.00",
    );
    let one = show(home, "1");
    let three = show(home, "3");
    let merge = json!({
        "action": "merge", "reason": "different documents", "actor": "agent",
        "vouchers": [snapshot(&one), snapshot(&three)], "survivor": snapshot(&one),
        "draft": one["draft"].clone(),
    });
    let (code, message) = err(
        home,
        &["voucher", "change", "--dry-run"],
        &merge.to_string(),
    );
    assert_eq!(code, "VOUCHER_STATE_CONFLICT", "{message}");
    assert!(message.contains("same document"), "{message}");

    // A slot-filtered history still describes a split and its changed document
    // date rather than calling it an edit of one part.
    let three = show(home, "3");
    let split = json!({
        "action": "split", "reason": "split invoice three", "actor": "agent",
        "voucher": snapshot(&three), "continuing_index": 0,
        "drafts": [
            {"document_date":"2026-03-14","posting_date":"2026-03-13",
             "description":"Fictional invoice three A",
             "postings":[
                 {"account":"7690","amount":{"amount":"20.00","currency":"EUR"},"side":"debit"},
                 {"account":"2700","amount":{"amount":"20.00","currency":"EUR"},"side":"credit"}
             ]},
            {"document_date":"2026-03-14","posting_date":"2026-03-13",
             "description":"Fictional invoice three B",
             "postings":[
                 {"account":"7690","amount":{"amount":"20.00","currency":"EUR"},"side":"debit"},
                 {"account":"2700","amount":{"amount":"20.00","currency":"EUR"},"side":"credit"}
             ]}
        ],
    });
    dry_apply(home, &split);
    let split_history = text_ok(home, &["voucher", "history", "3"]);
    assert!(
        split_history.contains("split #3 into #3, #4"),
        "{split_history}"
    );
    assert!(
        split_history.contains("document 2026-03-14, posting 2026-03-13"),
        "{split_history}"
    );
}

fn run_env(
    home: &Path,
    args: &[&str],
    stdin: &str,
    envs: &[(&str, &str)],
) -> (i32, String, String) {
    let mut cmd = bin();
    cmd.arg("--home").arg(home).arg("--json").args(args);
    for (key, value) in envs {
        cmd.env(key, value);
    }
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

#[test]
fn trial_runs_ordinary_work_and_asks_for_an_obligation_statement() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    init_trial(home);

    let broker_file = home.join("broker.json");
    std::fs::write(
        &broker_file,
        r#"{"consult-llm":[{"status":200,"body":{"type":"final","advice":{"summary":"Fictional advice.","citations":["fictional"]}}}]}"#,
    )
    .unwrap();
    let broker = broker_file.to_str().unwrap();
    let input = json!({
        "period": "2026-03",
        "topic": "vat-deductibility",
        "question": "Is VAT fully deductible for this fictional business service?",
        "facts": [{"key": "business_use", "value": "full"}],
        "raw_source": "FICTIONAL SERVICE RECEIPT\nNET EUR 100.00\nVAT EUR 25.50\nTOTAL EUR 125.50",
        "nature": "fully-deductible",
        "receipt_vat": {"amount": "25.50", "currency": "EUR"},
        "claimed_business_share": "1",
        "document_date": "2026-02-28",
        "obligation": {"kind": "receipt-original", "description": "Original receipt missing", "deadline": "2026-04-30"},
        "knowledge_slug": "fictional-service-vat",
        "draft": {
            "document_date": "2026-02-28", "posting_date": "2026-03-10",
            "description": "Fictional business service",
            "postings": [
                {"account": "7690", "amount": {"amount": "100.00", "currency": "EUR"}, "side": "debit", "vat_code": "purchase-domestic-standard"},
                {"account": "1763", "amount": {"amount": "25.50", "currency": "EUR"}, "side": "debit"},
                {"account": "1910", "amount": {"amount": "125.50", "currency": "EUR"}, "side": "credit"}
            ]
        }
    });
    let (code, stdout, stderr) = run_env(
        home,
        &["capture-receipt", "start"],
        &input.to_string(),
        &[("AGGOUNTANT_BROKER_SCRIPT", broker)],
    );
    assert_eq!(code, 0, "capture start failed: {stderr}");
    let started: Value = serde_json::from_str(&stdout).unwrap();
    let run_id = started["run_id"].as_str().unwrap().to_string();
    for gate in ["ApproveConsultDisclosure", "ApproveVoucher"] {
        let (code, _, stderr) = run_env(
            home,
            &[
                "capture-receipt",
                "answer",
                "--run-id",
                &run_id,
                "--gate",
                gate,
                "--answer",
                "approve",
            ],
            "",
            &[("AGGOUNTANT_BROKER_SCRIPT", broker)],
        );
        assert_eq!(code, 0, "capture gate {gate} failed: {stderr}");
    }
    let obligations = ok(home, &["obligation", "list"], "");
    assert_eq!(obligations["obligations"][0]["status"], "open");

    let shown = show(home, "1");
    let snap = snapshot(&shown);
    let mut draft = shown["draft"].clone();
    draft["postings"][0]["amount"]["amount"] = json!("110.00");
    draft["postings"][1]["amount"]["amount"] = json!("28.05");
    draft["postings"][2]["amount"]["amount"] = json!("138.05");
    let without = json!({
        "action": "edit", "reason": "amount correction", "actor": "agent",
        "voucher": snap, "draft": draft,
    });
    let dry = ok(
        home,
        &["voucher", "change", "--dry-run"],
        &without.to_string(),
    );
    assert_eq!(dry["applicable"], false);
    assert_eq!(
        dry["blocker"]["error_code"],
        "DEPENDENCY_STATEMENT_REQUIRED"
    );
    assert_eq!(dry["dependencies"]["open"][0]["kind"], "Obligation");
    let message = dry["blocker"]["message"].as_str().unwrap();
    assert!(
        message.contains("\"action\":\"follow\"") && message.contains("\"action\":\"settle\""),
        "{message}"
    );
    let list = ok(
        home,
        &[
            "voucher",
            "list",
            "--posting-from",
            "2026-03-01",
            "--posting-to",
            "2026-03-31",
        ],
        "",
    );
    assert_eq!(list["count"], 1, "a refused dry run changed nothing");

    // Moving an obligated voucher to another month is not possible with any
    // statement: it is a plain refusal, not an applicable:false dry run.
    let mut moved = without.clone();
    moved["obligation"] = json!({"action":"settle","reason":"try to move"});
    moved["draft"]["posting_date"] = json!("2026-04-01");
    let (code, moved_message) = err(
        home,
        &["voucher", "change", "--dry-run"],
        &moved.to_string(),
    );
    assert_eq!(code, "DEPENDENCY_PROTECTED");
    assert!(moved_message.contains("another period"), "{moved_message}");

    // Statements and fields an action does not use are refused, not ignored.
    let undo_with_statement = json!({
        "action":"undo","reason":"ignored statement","actor":"agent",
        "changeset":1,"obligation":{"action":"settle","reason":"x"},
    });
    let (code, _) = err(
        home,
        &["voucher", "change", "--dry-run"],
        &undo_with_statement.to_string(),
    );
    assert_eq!(code, "INVALID_CHANGE_REQUEST");
    let receipt_form = json!({
        "natural_key":"receipt-form",
        "actor":"agent",
        "source":{
            "amount":{"amount":"100.00","currency":"EUR"},
            "document_date":"2026-02-28",
            "description":"Fictional receipt"
        },
        "proposal":{
            "posting_date":"2026-03-10",
            "net_account":"7690",
            "contra_account":"2700",
            "vat":{"type":"no-vat"}
        }
    });
    let both = json!({
        "action":"edit","reason":"both draft forms","actor":"agent",
        "voucher": snap, "draft": draft, "receipt": receipt_form,
    });
    let (code, _) = err(home, &["voucher", "change", "--dry-run"], &both.to_string());
    assert_eq!(code, "INVALID_CHANGE_REQUEST");

    let mut with_statement = without.clone();
    with_statement["obligation"] = json!({"action": "follow"});
    let applied = dry_apply(home, &with_statement);
    assert_eq!(applied["replayed"], false);
    assert_eq!(
        ok(home, &["obligation", "list"], "")["obligations"][0]["status"],
        "open"
    );
    let obligation_id = ok(home, &["obligation", "list"], "")["obligations"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let resolved = ok(home, &["obligation", "resolve", "--id", &obligation_id], "");
    assert_eq!(resolved["status"], "resolved");

    // Payroll computation proposes vouchers on the trial home without posting.
    let payroll_help = {
        let out = bin()
            .args(["payroll", "compute", "--help"])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let example = payroll_help
        .split_once("```json\n")
        .unwrap()
        .1
        .split_once("\n```")
        .unwrap()
        .0;
    let payroll = ok(home, &["payroll", "compute"], example);
    assert_eq!(
        payroll["chart_version"],
        shown["entry"]["body"]["body"]["chart_version"]
    );

    // The year-end dry run reads the trial books and writes nothing.
    let preview = ok(
        home,
        &["close-year", "start", "--dry-run"],
        r#"{"year":2026}"#,
    );
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["year"], 2026);
}

#[test]
fn state_drift_and_replayed_dry_runs_do_not_mislead_or_apply() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    init_trial(home);
    seal(
        home,
        "invoice-drift",
        "Fictional invoice",
        "2026-03-11",
        "100.00",
    );

    // Preview an edit of #1, then record another voucher while #1 is unchanged.
    let shown = show(home, "1");
    let mut draft = shown["draft"].clone();
    draft["description"] = json!("Fictional invoice corrected");
    let change = json!({
        "action":"edit","reason":"state drift test","actor":"agent",
        "voucher": snapshot(&shown), "draft": draft,
    });
    let dry = ok(
        home,
        &["voucher", "change", "--dry-run"],
        &change.to_string(),
    );
    let hash = dry["change_hash"].as_str().unwrap().to_string();
    let dry_repeated = ok(
        home,
        &["voucher", "change", "--dry-run"],
        &change.to_string(),
    );
    assert_eq!(dry_repeated["change_hash"], hash);
    seal(
        home,
        "invoice-drift-2",
        "Fictional invoice two",
        "2026-03-12",
        "50.00",
    );
    let (code, message) = err(
        home,
        &["voucher", "change", "--approved-change-hash", &hash],
        &change.to_string(),
    );
    assert_eq!(code, "CHANGE_PREPARATION_CHANGED");
    assert!(message.contains("changeset"), "{message}");
    assert_eq!(
        show(home, "1")["entry"]["body"]["body"]["description"],
        "Fictional invoice"
    );

    // Dry-running an already applied request after its undo reports no change.
    let current = show(home, "1");
    let void = json!({
        "action":"void","reason":"duplicate invoice","actor":"agent",
        "voucher": snapshot(&current),
    });
    let void_applied = dry_apply(home, &void);
    let void_seq = void_applied["changeset_seq"].as_u64().unwrap();
    let undo = json!({
        "action":"undo","reason":"undo the void","actor":"agent",
        "changeset": void_seq,
    });
    dry_apply(home, &undo);
    let replay = ok(home, &["voucher", "change", "--dry-run"], &void.to_string());
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["before"], replay["after"]);
    assert_eq!(replay["vat"], json!([]));
    assert_eq!(replay["months"], json!([]));
    let replay_hash = replay["change_hash"].as_str().unwrap();
    let replayed = ok(
        home,
        &["voucher", "change", "--approved-change-hash", replay_hash],
        &void.to_string(),
    );
    assert_eq!(replayed["replayed"], true);
    assert_eq!(replayed["changeset_seq"], void_seq);
    let still = show(home, "1");
    assert_eq!(still["entry"]["state"], "live");
}
