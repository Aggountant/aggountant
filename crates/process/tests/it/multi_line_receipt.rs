//! Receipts with several lines and with the invoice's own VAT figures (issue
//! `receipt-source-vat`). Esimerkki Oy buys from a fictional supplier in July 2026.

use std::path::Path;

use aggountant_domain::{
    verify_vat_expansion_with_role_table, PolicySet, VatRecompute, VatReconciliationStatus,
};
use aggountant_ledger::Ledger;
use aggountant_model::PeriodId;
use aggountant_process::{
    prepare_structured_receipt, record_structured_receipt, ProcessEngine, StructuredReceiptInput,
};
use serde_json::{json, Value};

fn init_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    Ledger::init(home.path()).unwrap();
    home
}

fn eur(amount: &str) -> Value {
    json!({"amount": amount, "currency": "EUR"})
}

fn domestic(rate_class: &str) -> Value {
    json!({"type": "domestic-input", "rate_class": rate_class})
}

/// A receipt from a source and a proposal object, with the attachment filled in.
fn receipt(ledger: &Ledger, key: &str, source: Value, proposal: Value) -> StructuredReceiptInput {
    let mut source = source;
    source["document_date"] = json!("2026-07-15");
    source["description"] = json!("Fictional supplier invoice 1001");
    let file = format!("fictional invoice {key}");
    source["attachment_ref"] = json!(ledger.attach_artifact(file.as_bytes()).unwrap().to_hex());
    let mut proposal = proposal;
    proposal["posting_date"] = json!("2026-07-16");
    proposal["contra_account"] = json!("2700");
    serde_json::from_value(json!({
        "natural_key": key,
        "actor": "test-agent",
        "source": source,
        "proposal": proposal,
    }))
    .unwrap()
}

/// Goods at 25.5 % and an invoicing fee without VAT, as the invoice states them.
fn goods_and_fee(ledger: &Ledger) -> StructuredReceiptInput {
    receipt(
        ledger,
        "receipt:supplier-1001",
        json!({
            "amount": eur("130.40"),
            "lines": [{"amount": eur("125.50")}, {"amount": eur("4.90")}]
        }),
        json!({
            "lines": [
                {"net_account": "4000", "vat": domestic("domestic-standard")},
                {"net_account": "7690", "vat": {"type": "no-vat"}}
            ]
        }),
    )
}

fn record(ledger: &Ledger, input: &StructuredReceiptInput) -> aggountant_ledger::SealedVoucher {
    let prepared = prepare_structured_receipt(ledger, input).unwrap();
    record_structured_receipt(ledger, input, &prepared.preparation_hash).unwrap()
}

fn voucher_count(home: &Path) -> u64 {
    Ledger::open(home).unwrap().verify().unwrap().voucher_count
}

fn postings(ledger: &Ledger, number: u64) -> Vec<(String, String, String)> {
    ledger
        .voucher(number)
        .unwrap()
        .body
        .postings()
        .iter()
        .map(|p| {
            (
                p.account.as_str().to_string(),
                p.amount.amount_str(),
                format!("{:?}", p.side),
            )
        })
        .collect()
}

fn leg(account: &str, amount: &str, side: &str) -> (String, String, String) {
    (account.into(), amount.into(), side.into())
}

/// The first production case: one invoice, two accounts and two VAT treatments,
/// one voucher with one attachment, previewed, approved once and replayed.
#[test]
fn goods_and_an_invoicing_fee_seal_as_one_voucher_with_one_attachment() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let input = goods_and_fee(&ledger);

    let prepared = prepare_structured_receipt(&ledger, &input).unwrap();
    assert!(prepared.attachment_present);
    assert!(prepared.warnings.is_empty(), "{:?}", prepared.warnings);
    assert_eq!(voucher_count(home.path()), 0, "preview must not write");

    let sealed = record_structured_receipt(&ledger, &input, &prepared.preparation_hash).unwrap();
    assert_eq!(
        postings(&ledger, sealed.number),
        [
            leg("4000", "100.00", "Debit"),
            leg("1763", "25.50", "Debit"),
            leg("7690", "4.90", "Debit"),
            leg("2700", "130.40", "Credit"),
        ]
    );
    let body = ledger.voucher(sealed.number).unwrap().body;
    assert_eq!(body.attachment_ref(), input.source.attachment_ref);
    assert_eq!(body.vat_expansions().len(), 2);
    assert!(matches!(
        verify_vat_expansion_with_role_table(&body, ledger.vat_role_table()).unwrap(),
        VatRecompute::VerifiedLines { .. }
    ));

    let retry = record_structured_receipt(&ledger, &input, &prepared.preparation_hash).unwrap();
    assert!(retry.replayed);
    assert_eq!(retry.number, sealed.number);
    assert_eq!(voucher_count(home.path()), 1);

    // The approval binds every line: a changed line after review is refused.
    let mut changed = input.clone();
    changed.proposal.lines.as_mut().unwrap()[1].net_account =
        aggountant_model::AccountId::new("4010").unwrap();
    let err = record_structured_receipt(&ledger, &changed, &prepared.preparation_hash).unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_PREPARATION_CHANGED");
}

/// The VAT return of a multi-line voucher is the return of the same lines sealed
/// as separate receipts: every field, both VAT totals, and the reconciliation.
#[test]
fn a_multi_line_voucher_files_the_same_return_as_its_lines_as_separate_receipts() {
    let lines: [(&str, &str, Value, Option<&str>); 5] = [
        ("125.50", "4000", domestic("domestic-standard"), None),
        // round(12.40 × 25.5 / 125.5) = 2.52; the invoice states 2.53.
        ("12.40", "4000", domestic("domestic-standard"), Some("2.53")),
        ("56.75", "4010", domestic("domestic-reduced-1"), None),
        ("4.90", "7690", json!({"type": "no-vat"}), None),
        (
            "1000.00",
            "4000",
            json!({"type": "reverse-charge", "rate_class": "domestic-standard", "scope": "eu-goods"}),
            None,
        ),
    ];

    let combined_home = init_home();
    let combined = Ledger::open(combined_home.path()).unwrap();
    let source_lines: Vec<Value> = lines
        .iter()
        .map(|(amount, _, _, vat)| match vat {
            Some(vat) => json!({"amount": eur(amount), "vat": eur(vat)}),
            None => json!({"amount": eur(amount)}),
        })
        .collect();
    let proposal_lines: Vec<Value> = lines
        .iter()
        .map(|(_, account, vat, _)| json!({"net_account": account, "vat": vat}))
        .collect();
    let multi = receipt(
        &combined,
        "receipt:supplier-1002",
        json!({"amount": eur("1199.55"), "lines": source_lines}),
        json!({"lines": proposal_lines}),
    );
    record(&combined, &multi);

    let separate_home = init_home();
    let separate = Ledger::open(separate_home.path()).unwrap();
    for (index, (amount, account, vat, invoice_vat)) in lines.iter().enumerate() {
        let mut source = json!({"amount": eur(amount)});
        if let Some(invoice_vat) = invoice_vat {
            source["vat"] = eur(invoice_vat);
        }
        let single = receipt(
            &separate,
            &format!("receipt:supplier-1002-{index}"),
            source,
            json!({"net_account": account, "vat": vat}),
        );
        record(&separate, &single);
    }
    assert_eq!(voucher_count(combined_home.path()), 1);
    assert_eq!(voucher_count(separate_home.path()), 5);

    let july = PeriodId::parse("2026-07").unwrap();
    let preview = |home: &Path| {
        ProcessEngine::open(home)
            .preview_offline_vat(&july, &PolicySet::default())
            .unwrap()
    };
    let (a, b) = (preview(combined_home.path()), preview(separate_home.path()));
    assert_eq!(
        serde_json::to_value(&a.return_fields).unwrap(),
        serde_json::to_value(&b.return_fields).unwrap()
    );
    assert_eq!(
        (&a.sales_vat, &a.purchase_vat, &a.net_vat),
        (&b.sales_vat, &b.purchase_vat, &b.net_vat)
    );
    // 25.50 + 2.53 + 6.75 (56.75 at 13.5 %) + 255.00 self-assessed and deducted.
    assert_eq!(a.purchase_vat, "289.78");
    assert_eq!(a.sales_vat, "255.00");
    assert_eq!(
        a.vat_reconciliation.status,
        VatReconciliationStatus::Reconciled
    );
    assert_eq!(
        b.vat_reconciliation.status,
        VatReconciliationStatus::Reconciled
    );
}

/// The second production case: VAT derived from the gross is 10.74 where the
/// invoice states 10.75. Within a cent the invoice's figure seals; further away
/// it is refused with both figures and the difference, and nothing is written.
#[test]
fn the_invoice_vat_seals_within_a_cent_and_is_refused_beyond_it() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let single = |key: &str, vat: Option<&str>| {
        let mut source = json!({"amount": eur("52.85")});
        if let Some(vat) = vat {
            source["vat"] = eur(vat);
        }
        receipt(
            &ledger,
            key,
            source,
            json!({"net_account": "4000", "vat": domestic("domestic-standard")}),
        )
    };
    // round(52.85 × 25.5 / 125.5) = round(10.7386) = 10.74
    let derived = prepare_structured_receipt(&ledger, &single("receipt:a", None)).unwrap();
    assert_eq!(derived.draft.postings()[1].amount.amount_str(), "10.74");

    let input = single("receipt:b", Some("10.75"));
    let sealed = record(&ledger, &input);
    assert_eq!(
        postings(&ledger, sealed.number),
        [
            leg("4000", "42.10", "Debit"),
            leg("1763", "10.75", "Debit"),
            leg("2700", "52.85", "Credit"),
        ]
    );

    // The approval binds the stated figure.
    let prepared =
        prepare_structured_receipt(&ledger, &single("receipt:c", Some("10.75"))).unwrap();
    let err = record_structured_receipt(
        &ledger,
        &single("receipt:c", Some("10.73")),
        &prepared.preparation_hash,
    )
    .unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_PREPARATION_CHANGED");

    let err = prepare_structured_receipt(&ledger, &single("receipt:d", Some("10.77"))).unwrap_err();
    assert_eq!(err.error_code(), "VAT_SOURCE_OUTSIDE_ROUNDING");
    let message = err.to_string();
    for part in ["10.77", "10.74", "0.03"] {
        assert!(message.contains(part), "{part} missing: {message}");
    }
    assert_eq!(voucher_count(home.path()), 1);

    // A no-VAT purchase has no invoice VAT to take.
    let no_vat = receipt(
        &ledger,
        "receipt:e",
        json!({"amount": eur("52.85"), "vat": eur("0.00")}),
        json!({"net_account": "4000", "vat": {"type": "no-vat"}}),
    );
    let err = prepare_structured_receipt(&ledger, &no_vat).unwrap_err();
    assert!(err.to_string().contains("VAT_STRUCTURE"), "{err}");
}

/// `source.vat` on a receipt with lines: one domestic line without its own VAT
/// takes the total less the others; with several such lines the total is checked
/// against what seals, never divided.
#[test]
fn the_invoice_vat_total_is_used_when_one_line_can_take_it_and_checked_otherwise() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    // Goods 52.85 derive 10.74; the invoice states a VAT total of 10.75.
    let mut input = receipt(
        &ledger,
        "receipt:supplier-1003",
        json!({
            "amount": eur("57.75"),
            "vat": eur("10.75"),
            "lines": [{"amount": eur("52.85")}, {"amount": eur("4.90")}]
        }),
        json!({
            "lines": [
                {"net_account": "4000", "vat": domestic("domestic-standard")},
                {"net_account": "7690", "vat": {"type": "no-vat"}}
            ]
        }),
    );
    let sealed = record(&ledger, &input);
    assert_eq!(
        postings(&ledger, sealed.number),
        [
            leg("4000", "42.10", "Debit"),
            leg("1763", "10.75", "Debit"),
            leg("7690", "4.90", "Debit"),
            leg("2700", "57.75", "Credit"),
        ]
    );

    input.natural_key = Some("receipt:supplier-1003-b".into());
    input.source.vat = serde_json::from_value(eur("10.80")).unwrap();
    let err = prepare_structured_receipt(&ledger, &input).unwrap_err();
    assert_eq!(err.error_code(), "VAT_SOURCE_OUTSIDE_ROUNDING");
    assert!(err.to_string().contains("source.vat 10.80"), "{err}");

    // Two domestic lines without their own VAT: 25.50 + 6.75 = 32.25 must match.
    let two = |key: &str, total: &str| {
        receipt(
            &ledger,
            key,
            json!({
                "amount": eur("182.25"),
                "vat": eur(total),
                "lines": [{"amount": eur("125.50")}, {"amount": eur("56.75")}]
            }),
            json!({
                "lines": [
                    {"net_account": "4000", "vat": domestic("domestic-standard")},
                    {"net_account": "4010", "vat": domestic("domestic-reduced-1")}
                ]
            }),
        )
    };
    prepare_structured_receipt(&ledger, &two("receipt:two-a", "32.25")).unwrap();
    let err = prepare_structured_receipt(&ledger, &two("receipt:two-b", "32.26")).unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_SOURCE_TOTAL_MISMATCH");
    let message = err.to_string();
    for part in ["32.26", "32.25", "0.01", "source.lines[].vat"] {
        assert!(message.contains(part), "{part} missing: {message}");
    }
}

#[test]
fn lines_must_pair_up_and_add_up_to_the_invoice_total() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let two_lines = json!([
        {"net_account": "4000", "vat": domestic("domestic-standard")},
        {"net_account": "7690", "vat": {"type": "no-vat"}}
    ]);
    let cases = [
        (
            json!({"amount": eur("130.40"), "lines": [{"amount": eur("125.50")}, {"amount": eur("4.90")}]}),
            json!({"net_account": "4000", "vat": {"type": "no-vat"}}),
            "CAPTURE_LINES_MISMATCH",
        ),
        (
            json!({"amount": eur("130.40")}),
            json!({"lines": two_lines}),
            "CAPTURE_LINES_MISMATCH",
        ),
        (
            json!({"amount": eur("125.50"), "lines": [{"amount": eur("125.50")}]}),
            json!({"lines": [two_lines[0]]}),
            "CAPTURE_LINES_MISMATCH",
        ),
        (
            json!({"amount": eur("130.40"), "lines": [{"amount": eur("125.50")}, {"amount": eur("4.90")}]}),
            json!({"lines": [two_lines[0]]}),
            "CAPTURE_LINES_MISMATCH",
        ),
        (
            json!({"amount": eur("130.40"), "lines": [{"amount": eur("125.50")}, {"amount": eur("4.90")}]}),
            json!({"net_account": "4000", "lines": two_lines}),
            "CAPTURE_LINES_MISMATCH",
        ),
        (
            json!({"amount": eur("130.50"), "lines": [{"amount": eur("125.50")}, {"amount": eur("4.90")}]}),
            json!({"lines": two_lines}),
            "CAPTURE_SOURCE_TOTAL_MISMATCH",
        ),
        (
            json!({"amount": eur("130.40"), "lines": [{"amount": eur("125.50")}, {"amount": eur("4.90")}]}),
            json!({"lines": [two_lines[0], {"net_account": "7690", "vat": {"type": "clarification-required", "question": "Is the fee taxable?"}}]}),
            "CAPTURE_CLARIFICATION_REQUIRED",
        ),
        (
            json!({"amount": eur("130.40"), "lines": [{"amount": eur("125.50")}, {"amount": eur("4.90"), "vat": eur("0.98")}]}),
            json!({"lines": two_lines}),
            "INVALID_ANSWER",
        ),
    ];
    for (index, (source, proposal, code)) in cases.into_iter().enumerate() {
        let input = receipt(&ledger, &format!("receipt:bad-{index}"), source, proposal);
        let err = prepare_structured_receipt(&ledger, &input).unwrap_err();
        assert_eq!(err.error_code(), code, "case {index}: {err}");
    }
    let total = receipt(
        &ledger,
        "receipt:bad-total",
        json!({"amount": eur("130.50"), "lines": [{"amount": eur("125.50")}, {"amount": eur("4.90")}]}),
        json!({"lines": two_lines}),
    );
    let message = prepare_structured_receipt(&ledger, &total)
        .unwrap_err()
        .to_string();
    for part in ["130.50", "130.40", "0.10"] {
        assert!(message.contains(part), "{part} missing: {message}");
    }
    assert_eq!(voucher_count(home.path()), 0);
}

/// The attachment rules apply to the whole receipt.
#[test]
fn a_multi_line_receipt_follows_the_attachment_rules() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let mut bare = goods_and_fee(&ledger);
    bare.source.attachment_ref = None;
    let prepared = prepare_structured_receipt(&ledger, &bare).unwrap();
    assert!(!prepared.attachment_present);
    assert_eq!(prepared.warnings[0].code, "ATTACHMENT_MISSING");
    let err = record_structured_receipt(&ledger, &bare, &prepared.preparation_hash).unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_ATTACHMENT_REQUIRED");
    assert_eq!(voucher_count(home.path()), 0);

    let mut stated = bare.clone();
    stated.source.no_attachment =
        serde_json::from_value(json!({"reason": "the user reports the invoice lost"})).unwrap();
    let sealed = record(&ledger, &stated);
    let body = ledger.voucher(sealed.number).unwrap().body;
    assert!(body
        .description()
        .ends_with("[liite puuttuu: the user reports the invoice lost]"));
    assert_eq!(body.vat_expansions().len(), 2);
}
