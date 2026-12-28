//! Golden tests for the deterministic camt.053 parser and lawful projection.
//! The source-fingerprint regression intentionally composes the public Import and
//! Ledger APIs because the parallel CLI worktree boundary forbids changing the
//! production call site in this slice.

use aggountant_domain::{build_draft, PolicySet};
use aggountant_import::{
    assignment_for, check_assignments_unique, parse_camt, project_draft, project_voucher,
    Assignment, ContraPosting, Direction, ImportError, ReverseChargeScope, VatTreatment,
};
use aggountant_ledger::{Ledger, SealRequest};
use aggountant_model::{AccountId, Currency, Money, Side, VatCode};

const SAMPLE: &str = include_str!("../fixtures/holvi-camt053-sample.xml");
const SAMPLE_052: &str = include_str!("../fixtures/holvi-camt052-sample.xml");

fn contra(account: &str, amount: &str, vat_code: Option<&str>) -> ContraPosting {
    contra_in(account, amount, "EUR", vat_code)
}

fn contra_in(account: &str, amount: &str, currency: &str, vat_code: Option<&str>) -> ContraPosting {
    ContraPosting {
        account: AccountId::new(account).unwrap(),
        amount: Money::parse(amount, Currency::new(currency).unwrap()).unwrap(),
        vat_code: vat_code.map(|code| VatCode::new(code).unwrap()),
    }
}

fn assignment(bank_ref: &str, contra_account: &str) -> Assignment {
    Assignment {
        bank_ref: bank_ref.to_string(),
        bank_account: AccountId::new("1910").unwrap(),
        contra_postings: vec![contra(contra_account, "124.00", None)],
        vat_treatment: None,
        document_date: None,
        description: None,
        not_booked_by: Vec::new(),
        not_booked_by_snapshots: Vec::new(),
        not_imported_bank_accounts: Vec::new(),
    }
}

#[test]
fn parses_only_booked_entries_with_canonical_fields() {
    let stmt = parse_camt(SAMPLE).unwrap();
    assert_eq!(stmt.account_iban, "FI2112345600000785");
    assert_eq!(stmt.currency.as_deref(), Some("EUR"));

    // The PDNG (pending) entry is skipped — only the two BOOK entries remain.
    assert_eq!(stmt.transactions.len(), 2);

    let out = &stmt.transactions[0];
    assert_eq!(out.direction, Direction::Debit);
    assert_eq!(out.amount.amount_str(), "124.00");
    assert_eq!(out.amount.currency().as_str(), "EUR");
    // KPL 2:4: the accounting date is the booking date, not the value date.
    assert_eq!(out.booking_date.to_string(), "2026-03-14");
    assert_eq!(
        out.value_date.map(|d| d.to_string()).as_deref(),
        Some("2026-03-15")
    );
    assert_eq!(out.accounting_date.to_string(), "2026-03-14");
    // Counterparty for money-out is the creditor.
    assert_eq!(out.counterparty.as_deref(), Some("Hetzner Online GmbH"));
    assert_eq!(
        out.description.as_deref(),
        Some("Palvelinvuokra maaliskuu 2026")
    );
    assert_eq!(out.bank_ref, "HLV-2026-0314-001");
    assert_eq!(
        out.natural_key,
        "bank-import:holvi:FI2112345600000785:HLV-2026-0314-001"
    );
    assert_eq!(
        out.source_fingerprint(),
        "sha256:v1:8aa071dbbfa000a85059b2be11bbb8eae0e40637daf43c5b660751926fe3c13a"
    );

    let inc = &stmt.transactions[1];
    assert_eq!(inc.direction, Direction::Credit);
    assert_eq!(inc.amount.amount_str(), "2480.00");
    // Counterparty for money-in is the debtor.
    assert_eq!(inc.counterparty.as_deref(), Some("Asiakas Oy"));
    // Multiple <Ustrd> are joined.
    assert_eq!(
        inc.description.as_deref(),
        Some("Lasku 2026-0042 Konsultointi")
    );
}

#[test]
fn changed_reexport_is_flagged_through_parse_project_and_seal() {
    let original = parse_camt(SAMPLE).unwrap();
    // Value date is a retained source fact but is intentionally not projected to
    // the voucher (BookgDt is the accounting date). This isolates the source
    // fingerprint check: both projected vouchers are byte-identical.
    let corrected_xml = SAMPLE.replacen("<Dt>2026-03-15</Dt>", "<Dt>2026-03-16</Dt>", 1);
    let corrected = parse_camt(&corrected_xml).unwrap();
    let original_txn = &original.transactions[0];
    let corrected_txn = &corrected.transactions[0];
    assert_eq!(original_txn.natural_key, corrected_txn.natural_key);
    assert_eq!(original_txn.booking_date, corrected_txn.booking_date);
    assert_ne!(original_txn.value_date, corrected_txn.value_date);
    assert_eq!(original_txn.accounting_date, corrected_txn.accounting_date);
    assert_eq!(original_txn.direction, corrected_txn.direction);
    assert_eq!(original_txn.amount, corrected_txn.amount);
    assert_eq!(original_txn.counterparty, corrected_txn.counterparty);
    assert_eq!(original_txn.description, corrected_txn.description);
    assert_ne!(
        original_txn.source_fingerprint(),
        corrected_txn.source_fingerprint()
    );

    let assignment = assignment(&original_txn.bank_ref, "7690");
    let original_draft = project_voucher(original_txn, &assignment, None).unwrap();
    let corrected_draft = project_voucher(corrected_txn, &assignment, None).unwrap();
    assert_eq!(
        aggountant_wire::canonical_bytes(&original_draft).unwrap(),
        aggountant_wire::canonical_bytes(&corrected_draft).unwrap(),
        "projected draft bytes must be identical to isolate the source check"
    );

    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init(home.path()).unwrap();
    let request = SealRequest {
        natural_key: original_txn.natural_key.clone(),
        actor: "import-test".into(),
        policy_set: PolicySet::default(),
    };
    ledger
        .seal_with_source_fingerprint(
            &original_draft,
            &request,
            &original_txn.source_fingerprint(),
        )
        .unwrap();
    let error = ledger
        .seal_with_source_fingerprint(
            &corrected_draft,
            &request,
            &corrected_txn.source_fingerprint(),
        )
        .unwrap_err();
    assert_eq!(error.error_code(), "IDEMPOTENCY_KEY_REUSE");
    assert!(error
        .to_string()
        .contains("projected voucher content is unchanged"));
    assert_eq!(ledger.verify().unwrap().voucher_count, 1);
}

#[test]
fn camt052_and_camt053_yield_equivalent_transactions() {
    // Holvi's self-service export is camt.052 (BkToCstmrAcctRpt -> Rpt), not
    // camt.053. Only the container differs; the per-<Ntry> payload is identical,
    // so the two fixtures (same entries under different containers) must reduce
    // to byte-for-byte equal canonical statements.
    let s053 = parse_camt(SAMPLE).unwrap();
    let s052 = parse_camt(SAMPLE_052).unwrap();

    assert_eq!(s052.account_iban, s053.account_iban);
    assert_eq!(s052.currency, s053.currency);
    // The PDNG entry is skipped in both — only the two BOOK entries remain.
    assert_eq!(s052.transactions.len(), 2);
    // The camt.052 fixture also carries bank transaction codes, which the
    // camt.053 one lacks; they are passthrough data outside the entry's
    // identity, so every other field and the fingerprint are equal.
    let without_codes = |txns: &[aggountant_import::BankTransaction]| {
        txns.iter()
            .cloned()
            .map(|mut t| {
                t.transaction_code = None;
                t
            })
            .collect::<Vec<_>>()
    };
    assert!(s052
        .transactions
        .iter()
        .all(|t| t.transaction_code.is_some()));
    assert_eq!(
        without_codes(&s052.transactions),
        without_codes(&s053.transactions)
    );
    for (a, b) in s052.transactions.iter().zip(&s053.transactions) {
        assert_eq!(a.source_fingerprint(), b.source_fingerprint());
    }
}

#[test]
fn camt052_is_accepted_not_rejected_as_wrong_format() {
    // Regression: before this fix the .052 container was rejected with
    // "no <BkToCstmrStmt>". It must now parse cleanly.
    let stmt = parse_camt(SAMPLE_052).unwrap();
    assert_eq!(stmt.account_iban, "FI2112345600000785");
    assert_eq!(stmt.transactions[0].direction, Direction::Debit);
    assert_eq!(stmt.transactions[0].amount.amount_str(), "124.00");
    assert_eq!(
        stmt.transactions[0].counterparty.as_deref(),
        Some("Hetzner Online GmbH")
    );
    assert_eq!(
        stmt.transactions[0].natural_key,
        "bank-import:holvi:FI2112345600000785:HLV-2026-0314-001"
    );
}

/// A minimal camt.052 report document (`BkToCstmrAcctRpt → Rpt`), parameterized.
fn rpt_xml(body: &str) -> String {
    format!(
        r#"<?xml version="1.0"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.052.001.02">
  <BkToCstmrAcctRpt><Rpt>
    <Acct><Id><IBAN>FI2112345600000785</IBAN></Id><Ccy>EUR</Ccy></Acct>
    {body}
  </Rpt></BkToCstmrAcctRpt>
</Document>"#
    )
}

#[test]
fn camt052_reversal_entry_is_booked_with_its_reversal_flag() {
    // camt.052 (interim) can carry reversals. A reversal is booked in its own
    // direction under its own reference and says it is a reversal.
    let body = r#"<Ntry>
      <Amt Ccy="EUR">1.00</Amt><CdtDbtInd>CRDT</CdtDbtInd>
      <RvslInd>true</RvslInd><Sts>BOOK</Sts>
      <BookgDt><Dt>2026-03-14</Dt></BookgDt>
      <NtryDtls><TxDtls><Refs><AcctSvcrRef>REF-RVSL</AcctSvcrRef></Refs></TxDtls></NtryDtls>
    </Ntry>"#;
    let stmt = parse_camt(&rpt_xml(body)).unwrap();
    assert_eq!(stmt.transactions[0].direction, Direction::Credit);
    assert!(stmt.transactions[0].reversal.is_some());

    // RvslInd=false is the normal case and carries no reversal.
    let ok_body = r#"<Ntry>
      <Amt Ccy="EUR">1.00</Amt><CdtDbtInd>DBIT</CdtDbtInd>
      <RvslInd>false</RvslInd><Sts>BOOK</Sts>
      <BookgDt><Dt>2026-03-14</Dt></BookgDt>
      <NtryDtls><TxDtls><Refs><AcctSvcrRef>REF-OK</AcctSvcrRef></Refs></TxDtls></NtryDtls>
    </Ntry>"#;
    let stmt = parse_camt(&rpt_xml(ok_body)).unwrap();
    assert_eq!(stmt.transactions.len(), 1);
    assert!(stmt.transactions[0].reversal.is_none());
}

#[test]
fn document_with_both_containers_is_refused() {
    // A document carrying both a .053 and a .052 container must be refused rather
    // than silently processing only one.
    let xml = r#"<?xml version="1.0"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.02">
  <BkToCstmrStmt><Stmt><Acct><Id><IBAN>FI2112345600000785</IBAN></Id></Acct></Stmt></BkToCstmrStmt>
  <BkToCstmrAcctRpt><Rpt><Acct><Id><IBAN>FI2112345600000785</IBAN></Id></Acct></Rpt></BkToCstmrAcctRpt>
</Document>"#;
    let err = parse_camt(xml).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CAMT");
    assert!(err.to_string().contains("both"), "{err}");
}

#[test]
fn report_missing_iban_is_refused_not_scoped_under_the_first() {
    // A second <Rpt> without an IBAN must not inherit the first report's account.
    let xml = format!(
        r#"<?xml version="1.0"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.052.001.02">
  <BkToCstmrAcctRpt>
    <Rpt><Acct><Id><IBAN>FI2112345600000785</IBAN></Id><Ccy>EUR</Ccy></Acct>
      {}
    </Rpt>
    <Rpt><Acct><Ccy>EUR</Ccy></Acct>
      {}
    </Rpt>
  </BkToCstmrAcctRpt>
</Document>"#,
        book_entry("EUR", "1.00", "REF-A"),
        book_entry("EUR", "2.00", "REF-B"),
    );
    let err = parse_camt(&xml).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CAMT");
    assert!(err.to_string().contains("no <Acct/Id/IBAN>"), "{err}");
}

#[test]
fn multi_rpt_same_account_concatenates_entries() {
    // Several <Rpt> blocks for the same account concatenate their entries.
    let xml = format!(
        r#"<?xml version="1.0"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.052.001.02">
  <BkToCstmrAcctRpt>
    <Rpt><Acct><Id><IBAN>FI2112345600000785</IBAN></Id><Ccy>EUR</Ccy></Acct>
      {}
    </Rpt>
    <Rpt><Acct><Id><IBAN>FI2112345600000785</IBAN></Id><Ccy>EUR</Ccy></Acct>
      {}
    </Rpt>
  </BkToCstmrAcctRpt>
</Document>"#,
        book_entry("EUR", "1.00", "REF-A"),
        book_entry("EUR", "2.00", "REF-B"),
    );
    let stmt = parse_camt(&xml).unwrap();
    assert_eq!(stmt.transactions.len(), 2);
}

const MARCH: &str =
    r#"<FrToDt><FrDtTm>2026-03-01T00:00:00</FrDtTm><ToDtTm>2026-03-31T23:59:59</ToDtTm></FrToDt>"#;

#[test]
fn balance_only_camt052_report_is_an_explicit_empty_report() {
    // An intraday .052 can carry balances and zero <Ntry>. That is a valid
    // statement, not an error, but it must say it had no entries and for
    // which account and period, so a wrong export is not read as a quiet month.
    let body = format!(
        "{MARCH}{}{}",
        bal("OPBD", "100.00", "CRDT"),
        bal("CLBD", "100.00", "CRDT")
    );
    let stmt = parse_camt(&rpt_xml(&body)).unwrap();
    assert_eq!(stmt.account_iban, "FI2112345600000785");
    assert!(stmt.transactions.is_empty());
    let empty = stmt.empty_report.as_ref().expect("an empty report says so");
    assert_eq!(empty.account_iban, "FI2112345600000785");
    assert_eq!(empty.periods.len(), 1);
    assert_eq!(empty.periods[0].from.to_string(), "2026-03-01");
    assert_eq!(empty.periods[0].to.to_string(), "2026-03-31");
    assert_eq!(empty.unbooked_count, 0);
    assert!(
        empty.message.contains("FI2112345600000785")
            && empty.message.contains("2026-03-01..2026-03-31")
            && empty.message.contains("no booked entries")
            && empty.message.contains("quiet month"),
        "{}",
        empty.message
    );
    assert!(!empty.message.contains("  "), "{}", empty.message);
    let json = serde_json::to_value(&stmt).unwrap();
    assert_eq!(json["empty_report"]["account_iban"], "FI2112345600000785");
    assert_eq!(json["empty_report"]["periods"][0]["to"], "2026-03-31");
}

#[test]
fn balance_only_camt053_statement_is_an_explicit_empty_report() {
    let body = format!(
        "{MARCH}{}{}",
        bal("OPBD", "100.00", "CRDT"),
        bal("CLBD", "100.00", "CRDT")
    );
    let stmt = parse_camt(&stmt_xml("FI2112345600000785", &body)).unwrap();
    let empty = stmt.empty_report.expect("an empty statement says so");
    assert_eq!(empty.account_iban, "FI2112345600000785");
    assert_eq!(empty.periods[0].from.to_string(), "2026-03-01");
    assert_eq!(stmt.statements[0].balances_reconcile, Some(true));
}

#[test]
fn an_empty_report_whose_balances_differ_says_the_file_is_missing_entries() {
    // Opening and closing differ but no entry explains the change: a
    // truncated export, not a quiet month.
    let body = format!(
        "{MARCH}{}{}",
        bal("OPBD", "100.00", "CRDT"),
        bal("CLBD", "40.00", "CRDT")
    );
    let stmt = parse_camt(&stmt_xml("FI2112345600000785", &body)).unwrap();
    let empty = stmt.empty_report.expect("empty");
    assert!(
        empty.message.contains("missing entries")
            && empty.message.contains("do not import it as a quiet month"),
        "{}",
        empty.message
    );
    assert!(!empty.message.contains("  "), "{}", empty.message);
}

#[test]
fn an_empty_report_without_a_period_still_names_the_account() {
    let stmt = parse_camt(&rpt_xml(&bal("CLBD", "100.00", "CRDT"))).unwrap();
    let empty = stmt.empty_report.expect("empty");
    assert!(empty.periods.is_empty());
    assert!(
        empty.message.contains("FI2112345600000785") && empty.message.contains("undeclared period"),
        "{}",
        empty.message
    );
}

#[test]
fn a_report_with_entries_has_no_empty_report() {
    let stmt = parse_camt(SAMPLE).unwrap();
    assert!(!stmt.transactions.is_empty());
    assert!(stmt.empty_report.is_none());
    let json = serde_json::to_value(&stmt).unwrap();
    assert!(json.get("empty_report").is_none());
}

#[test]
fn a_malformed_camt052_is_not_reported_as_camt053() {
    // The error code and message name camt in general, never camt.053 for a
    // camt.052 input.
    let body = r#"<Ntry><CdtDbtInd>DBIT</CdtDbtInd><Sts>BOOK</Sts>
      <BookgDt><Dt>2026-03-14</Dt></BookgDt><AcctSvcrRef>REF-A</AcctSvcrRef></Ntry>"#;
    let err = parse_camt(&rpt_xml(body)).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CAMT");
    let message = err.to_string();
    assert!(message.starts_with("INVALID_CAMT: "), "{message}");
    assert!(!message.contains("053"), "{message}");
}

#[test]
fn entry_with_multiple_ntrydtls_blocks_is_refused() {
    // Two <NtryDtls> blocks each with one <TxDtls> is still a batched entry — the
    // aggregate amount would misattribute the second sub-transaction.
    let body = r#"<Ntry>
      <Amt Ccy="EUR">100.00</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts>BOOK</Sts>
      <BookgDt><Dt>2026-03-14</Dt></BookgDt>
      <NtryDtls><TxDtls><Refs><AcctSvcrRef>REF-1</AcctSvcrRef></Refs></TxDtls></NtryDtls>
      <NtryDtls><TxDtls><Refs><AcctSvcrRef>REF-2</AcctSvcrRef></Refs></TxDtls></NtryDtls>
    </Ntry>"#;
    let err = parse_camt(&rpt_xml(body)).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CAMT");
    assert!(err.to_string().contains("batched"), "{err}");
}

#[test]
fn statement_period_and_balances_are_reported_and_reconciled() {
    let stmt = parse_camt(SAMPLE).unwrap();
    assert_eq!(stmt.statements.len(), 1);
    let summary = &stmt.statements[0];
    assert_eq!(summary.id.as_deref(), Some("2026-03"));
    let period = summary.period.as_ref().unwrap();
    assert_eq!(period.from.to_string(), "2026-03-01");
    assert_eq!(period.to.to_string(), "2026-03-31");
    let opening = summary.opening_balance.as_ref().unwrap();
    assert_eq!(opening.balance_type, "OPBD");
    assert_eq!(opening.amount.amount_str(), "1000.00");
    let closing = summary.closing_balance.as_ref().unwrap();
    assert_eq!(closing.balance_type, "CLBD");
    assert_eq!(closing.amount.amount_str(), "3356.00");
    assert_eq!(closing.date.to_string(), "2026-03-31");
    assert_eq!(summary.balances.len(), 2);
    // Two booked entries (-124.00 + 2480.00); the pending one is not counted.
    assert_eq!(summary.entry_count, 2);
    assert_eq!(
        summary.entries_net.as_ref().unwrap().amount_str(),
        "2356.00"
    );
    assert_eq!(summary.balances_reconcile, Some(true));

    let json = serde_json::to_value(&stmt).unwrap();
    assert_eq!(json["statements"][0]["closing_balance"]["type"], "CLBD");
    assert_eq!(
        json["statements"][0]["closing_balance"]["amount"]["amount"],
        "3356.00"
    );
    assert_eq!(json["statements"][0]["period"]["from"], "2026-03-01");
}

fn bal(code: &str, amount: &str, indicator: &str) -> String {
    format!(
        r#"<Bal><Tp><CdOrPrtry><Cd>{code}</Cd></CdOrPrtry></Tp>
      <Amt Ccy="EUR">{amount}</Amt><CdtDbtInd>{indicator}</CdtDbtInd>
      <Dt><Dt>2026-03-31</Dt></Dt></Bal>"#
    )
}

#[test]
fn balances_that_the_entries_do_not_explain_do_not_reconcile() {
    // Opening 10.00, one 1.00 debit, closing 8.00: one cent of the file is unread.
    let body = format!(
        "{}{}{}",
        bal("OPBD", "10.00", "CRDT"),
        bal("CLBD", "8.00", "CRDT"),
        book_entry("EUR", "1.00", "REF-1")
    );
    let stmt = parse_camt(&stmt_xml("FI2112345600000785", &body)).unwrap();
    let summary = &stmt.statements[0];
    assert!(summary.period.is_none());
    assert_eq!(summary.entries_net.as_ref().unwrap().amount_str(), "-1.00");
    assert_eq!(summary.balances_reconcile, Some(false));
}

#[test]
fn a_debit_balance_is_negative_and_prcd_opens_when_opbd_is_absent() {
    let body = format!(
        "{}{}{}",
        bal("PRCD", "5.00", "DBIT"),
        bal("CLBD", "6.00", "DBIT"),
        book_entry("EUR", "1.00", "REF-1")
    );
    let stmt = parse_camt(&stmt_xml("FI2112345600000785", &body)).unwrap();
    let summary = &stmt.statements[0];
    let opening = summary.opening_balance.as_ref().unwrap();
    assert_eq!(opening.balance_type, "PRCD");
    assert_eq!(opening.amount.amount_str(), "-5.00");
    assert_eq!(
        summary
            .closing_balance
            .as_ref()
            .unwrap()
            .amount
            .amount_str(),
        "-6.00"
    );
    assert_eq!(summary.balances_reconcile, Some(true));
}

#[test]
fn a_zero_debit_balance_is_not_negative_zero() {
    let stmt = parse_camt(&stmt_xml(
        "FI2112345600000785",
        &bal("OPBD", "0.00", "DBIT"),
    ))
    .unwrap();
    let opening = stmt.statements[0].opening_balance.as_ref().unwrap();
    assert_eq!(opening.amount.amount_str(), "0.00");
}

#[test]
fn an_interim_report_without_a_closing_balance_has_no_reconciliation() {
    let body = format!(
        "{}{}",
        bal("OPBD", "10.00", "CRDT"),
        bal("ITBD", "9.00", "CRDT")
    );
    let stmt = parse_camt(&rpt_xml(&body)).unwrap();
    let summary = &stmt.statements[0];
    assert!(summary.closing_balance.is_none());
    assert_eq!(summary.balances.len(), 2);
    assert_eq!(summary.balances_reconcile, None);
}

#[test]
fn each_report_block_is_summarised_with_its_own_entries() {
    let xml = format!(
        r#"<?xml version="1.0"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.052.001.02">
  <BkToCstmrAcctRpt>
    <Rpt><Acct><Id><IBAN>FI2112345600000785</IBAN></Id><Ccy>EUR</Ccy></Acct>
      {}
    </Rpt>
    <Rpt><Acct><Id><IBAN>FI2112345600000785</IBAN></Id><Ccy>EUR</Ccy></Acct>
      {}{}
    </Rpt>
  </BkToCstmrAcctRpt>
</Document>"#,
        book_entry("EUR", "1.00", "REF-A"),
        book_entry("EUR", "2.00", "REF-B"),
        book_entry("EUR", "3.00", "REF-C"),
    );
    let stmt = parse_camt(&xml).unwrap();
    assert_eq!(stmt.statements.len(), 2);
    assert_eq!(stmt.statements[0].entry_count, 1);
    assert_eq!(stmt.statements[1].entry_count, 2);
    assert_eq!(
        stmt.statements[1]
            .entries_net
            .as_ref()
            .unwrap()
            .amount_str(),
        "-5.00"
    );
}

#[test]
fn entries_in_several_currencies_never_reconcile() {
    // Without Acct/Ccy the parser accepts entries in different currencies; the
    // numbers must not be added as if they were one currency.
    let xml = SAMPLE.replacen("<Ccy>EUR</Ccy>", "", 1).replacen(
        r#"<Amt Ccy="EUR">2480.00</Amt>"#,
        r#"<Amt Ccy="USD">2480.00</Amt>"#,
        1,
    );
    let stmt = parse_camt(&xml).unwrap();
    assert_eq!(stmt.transactions[1].amount.currency().as_str(), "USD");
    let summary = &stmt.statements[0];
    assert!(summary.entries_net.is_none());
    assert_eq!(summary.balances_reconcile, Some(false));
}

#[test]
fn a_balance_without_a_type_or_indicator_is_refused() {
    let no_type = r#"<Bal><Amt Ccy="EUR">1.00</Amt><CdtDbtInd>CRDT</CdtDbtInd>
      <Dt><Dt>2026-03-31</Dt></Dt></Bal>"#;
    let err = parse_camt(&stmt_xml("FI2112345600000785", no_type)).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CAMT");
    let bad_indicator = bal("CLBD", "1.00", "XXXX");
    let err = parse_camt(&stmt_xml("FI2112345600000785", &bad_indicator)).unwrap_err();
    assert!(err.to_string().contains("CdtDbtInd"), "{err}");
}

#[test]
fn parse_is_deterministic() {
    let a = parse_camt(SAMPLE).unwrap();
    let b = parse_camt(SAMPLE).unwrap();
    assert_eq!(a, b);
}

#[test]
fn projection_maps_direction_to_sides_and_balances() {
    let stmt = parse_camt(SAMPLE).unwrap();

    // Money out (Debit): bank credited, contra (expense) debited.
    let out = &stmt.transactions[0];
    let draft =
        build_draft(project_draft(out, &assignment(&out.bank_ref, "7690"), None).unwrap()).unwrap();
    let postings = draft.postings();
    assert_eq!(postings.len(), 2);
    let bank = postings
        .iter()
        .find(|p| p.account.as_str() == "1910")
        .unwrap();
    let contra_leg = postings
        .iter()
        .find(|p| p.account.as_str() == "7690")
        .unwrap();
    assert_eq!(bank.side, Side::Credit);
    assert_eq!(contra_leg.side, Side::Debit);
    assert_eq!(bank.amount.amount_str(), "124.00");

    // Money in (Credit): bank debited, contra (income) credited.
    let inc = &stmt.transactions[1];
    let draft = build_draft(
        project_draft(
            inc,
            &Assignment {
                bank_ref: inc.bank_ref.clone(),
                bank_account: AccountId::new("1910").unwrap(),
                contra_postings: vec![contra("3000", "2480.00", None)],
                vat_treatment: None,
                document_date: None,
                description: None,
                not_booked_by: Vec::new(),
                not_booked_by_snapshots: Vec::new(),
                not_imported_bank_accounts: Vec::new(),
            },
            None,
        )
        .unwrap(),
    )
    .unwrap();
    let bank = draft
        .postings()
        .iter()
        .find(|p| p.account.as_str() == "1910")
        .unwrap();
    let contra = draft
        .postings()
        .iter()
        .find(|p| p.account.as_str() == "3000")
        .unwrap();
    assert_eq!(bank.side, Side::Debit);
    assert_eq!(contra.side, Side::Credit);
}

#[test]
fn projection_preserves_a_canonically_zero_rate_vat_code() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let mut a = assignment(&out.bank_ref, "7690");
    a.contra_postings[0].vat_code = Some(VatCode::new("purchase-zero-rated").unwrap());
    let draft = build_draft(project_draft(out, &a, None).unwrap()).unwrap();
    let bank = draft
        .postings()
        .iter()
        .find(|p| p.account.as_str() == "1910")
        .unwrap();
    let contra = draft
        .postings()
        .iter()
        .find(|p| p.account.as_str() == "7690")
        .unwrap();
    assert!(bank.vat_code.is_none());
    assert_eq!(
        contra.vat_code.as_ref().map(VatCode::as_str),
        Some("purchase-zero-rated")
    );
    assert_eq!(draft.document_date(), out.accounting_date);
    assert_eq!(draft.posting_date(), out.accounting_date);
}

#[test]
fn projection_refuses_every_taxable_leg_in_a_split_gross_allocation() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let assignment = Assignment {
        bank_ref: out.bank_ref.clone(),
        bank_account: AccountId::new("1910").unwrap(),
        contra_postings: vec![
            contra("4000", "100.00", Some("purchase-zero-rated")),
            contra("4010", "24.00", Some("purchase-domestic-reduced-1")),
        ],
        vat_treatment: None,
        document_date: Some(aggountant_model::Date::parse("2026-03-01").unwrap()),
        description: None,
        not_booked_by: Vec::new(),
        not_booked_by_snapshots: Vec::new(),
        not_imported_bank_accounts: Vec::new(),
    };

    let error = project_voucher(out, &assignment, None).unwrap_err();
    assert_eq!(error.error_code(), "UNSAFE_LEGACY_VAT_CODE");
    assert!(error.to_string().contains("contra_postings[1].vat_code"));
    assert!(error.to_string().contains("gross allocations"));
}

#[test]
fn projection_refuses_taxable_sales_tags_on_money_in() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let incoming = &stmt.transactions[1];
    let mut a = assignment(&incoming.bank_ref, "3000");
    a.contra_postings[0].amount = incoming.amount.clone();
    a.contra_postings[0].vat_code = Some(VatCode::new("sales-domestic-standard").unwrap());
    a.document_date = Some(aggountant_model::Date::parse("2026-03-01").unwrap());

    let error = project_voucher(incoming, &a, None).unwrap_err();
    assert_eq!(error.error_code(), "UNSAFE_LEGACY_VAT_CODE");
    assert!(error
        .to_string()
        .contains("sales VAT expansion is unsupported"));
}

#[test]
fn projection_does_not_treat_an_unknown_legacy_code_as_zero() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let mut a = assignment(&out.bank_ref, "7690");
    a.contra_postings[0].vat_code = Some(VatCode::new("purchase-unknown-class").unwrap());

    let error = project_voucher(out, &a, None).unwrap_err();
    assert_eq!(error.error_code(), "VAT_CODE");
    assert!(error.to_string().contains("unknown-class"));
}

#[test]
fn projection_splits_loan_principal_and_interest_to_separate_accounts() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let assignment = Assignment {
        bank_ref: out.bank_ref.clone(),
        bank_account: AccountId::new("1910").unwrap(),
        contra_postings: vec![
            contra("2350", "100.00", None),
            contra("8310", "24.00", None),
        ],
        vat_treatment: None,
        document_date: None,
        description: Some("Loan instalment".to_string()),
        not_booked_by: Vec::new(),
        not_booked_by_snapshots: Vec::new(),
        not_imported_bank_accounts: Vec::new(),
    };

    let draft = build_draft(project_draft(out, &assignment, None).unwrap()).unwrap();
    assert_eq!(draft.postings().len(), 3);
    assert!(draft.postings().iter().any(
        |posting| posting.account.as_str() == "2350" && posting.amount.amount_str() == "100.00"
    ));
    assert!(draft.postings().iter().any(
        |posting| posting.account.as_str() == "8310" && posting.amount.amount_str() == "24.00"
    ));
}

#[test]
fn projection_splits_a_money_in_entry_to_multiple_credit_legs() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let incoming = &stmt.transactions[1];
    let assignment = Assignment {
        bank_ref: incoming.bank_ref.clone(),
        bank_account: AccountId::new("1910").unwrap(),
        contra_postings: vec![
            contra("3000", "2400.00", None),
            contra("2930", "80.00", None),
        ],
        vat_treatment: None,
        document_date: None,
        description: None,
        not_booked_by: Vec::new(),
        not_booked_by_snapshots: Vec::new(),
        not_imported_bank_accounts: Vec::new(),
    };

    let draft = build_draft(project_draft(incoming, &assignment, None).unwrap()).unwrap();
    assert!(draft
        .postings()
        .iter()
        .filter(|posting| posting.account.as_str() != "1910")
        .all(|posting| posting.side == Side::Credit));
}

#[test]
fn projection_refuses_a_split_that_does_not_equal_the_bank_amount() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let assignment = Assignment {
        bank_ref: out.bank_ref.clone(),
        bank_account: AccountId::new("1910").unwrap(),
        contra_postings: vec![
            contra("2350", "100.00", None),
            contra("8310", "23.99", None),
        ],
        vat_treatment: None,
        document_date: None,
        description: None,
        not_booked_by: Vec::new(),
        not_booked_by_snapshots: Vec::new(),
        not_imported_bank_accounts: Vec::new(),
    };

    let error = project_draft(out, &assignment, None).unwrap_err();
    assert_eq!(error.error_code(), "INVALID_ASSIGNMENT");
    assert!(error
        .to_string()
        .contains("123.99 EUR does not equal bank transaction amount 124.00 EUR"));
}

#[test]
fn projection_refuses_an_empty_or_non_positive_split() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let empty = Assignment {
        bank_ref: out.bank_ref.clone(),
        bank_account: AccountId::new("1910").unwrap(),
        contra_postings: vec![],
        vat_treatment: None,
        document_date: None,
        description: None,
        not_booked_by: Vec::new(),
        not_booked_by_snapshots: Vec::new(),
        not_imported_bank_accounts: Vec::new(),
    };
    let error = project_draft(out, &empty, None).unwrap_err();
    assert_eq!(error.error_code(), "INVALID_ASSIGNMENT");
    assert!(error.to_string().contains("has no contra_postings"));

    let zero = Assignment {
        bank_ref: out.bank_ref.clone(),
        bank_account: AccountId::new("1910").unwrap(),
        contra_postings: vec![contra("2350", "124.00", None), contra("8310", "0.00", None)],
        vat_treatment: None,
        document_date: None,
        description: None,
        not_booked_by: Vec::new(),
        not_booked_by_snapshots: Vec::new(),
        not_imported_bank_accounts: Vec::new(),
    };
    let error = project_draft(out, &zero, None).unwrap_err();
    assert_eq!(error.error_code(), "INVALID_ASSIGNMENT");
    assert!(error.to_string().contains("amount must be > 0"));
}

#[test]
fn projection_refuses_a_split_with_a_different_currency() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let assignment = Assignment {
        bank_ref: out.bank_ref.clone(),
        bank_account: AccountId::new("1910").unwrap(),
        contra_postings: vec![contra_in("2350", "124.00", "USD", None)],
        vat_treatment: None,
        document_date: None,
        description: None,
        not_booked_by: Vec::new(),
        not_booked_by_snapshots: Vec::new(),
        not_imported_bank_accounts: Vec::new(),
    };

    let error = project_draft(out, &assignment, None).unwrap_err();
    assert_eq!(error.error_code(), "INVALID_ASSIGNMENT");
    assert!(error
        .to_string()
        .contains("currency USD does not match bank transaction currency EUR"));
}

#[test]
fn missing_assignment_is_refused_not_guessed() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let err = assignment_for(out, &[]).unwrap_err();
    assert!(matches!(err, ImportError::MissingAssignment(_)));
    assert_eq!(err.error_code(), "MISSING_ASSIGNMENT");
}

#[test]
fn description_override_wins_else_falls_back() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let mut a = assignment(&out.bank_ref, "7690");
    a.description = Some("Custom memo".to_string());
    let draft = build_draft(project_draft(out, &a, None).unwrap()).unwrap();
    assert_eq!(draft.description(), "Custom memo");

    // Without an override, the description is built from the transaction.
    let draft =
        build_draft(project_draft(out, &assignment(&out.bank_ref, "7690"), None).unwrap()).unwrap();
    assert_eq!(
        draft.description(),
        "Hetzner Online GmbH — Palvelinvuokra maaliskuu 2026"
    );
}

#[test]
fn malformed_xml_is_an_invalid_camt_error() {
    let err = parse_camt("<not-a-statement/>").unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CAMT");

    let err = parse_camt("<Document>{ broken").unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CAMT");
}

/// A minimal single-entry statement, parameterized, for the fix-coverage tests.
fn stmt_xml(iban: &str, body: &str) -> String {
    format!(
        r#"<?xml version="1.0"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.02">
  <BkToCstmrStmt><Stmt>
    <Acct><Id><IBAN>{iban}</IBAN></Id><Ccy>EUR</Ccy></Acct>
    {body}
  </Stmt></BkToCstmrStmt>
</Document>"#
    )
}

fn book_entry(amt_ccy: &str, amt: &str, reference: &str) -> String {
    format!(
        r#"<Ntry>
      <Amt Ccy="{amt_ccy}">{amt}</Amt>
      <CdtDbtInd>DBIT</CdtDbtInd>
      <Sts>BOOK</Sts>
      <BookgDt><Dt>2026-03-14</Dt></BookgDt>
      <NtryDtls><TxDtls><Refs><AcctSvcrRef>{reference}</AcctSvcrRef></Refs></TxDtls></NtryDtls>
    </Ntry>"#
    )
}

#[test]
fn multi_account_document_is_refused() {
    // Two <Stmt> for different IBANs must not collapse under the first IBAN.
    let xml = format!(
        r#"<?xml version="1.0"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.02">
  <BkToCstmrStmt>
    <Stmt><Acct><Id><IBAN>FI2112345600000785</IBAN></Id><Ccy>EUR</Ccy></Acct>
      {}
    </Stmt>
    <Stmt><Acct><Id><IBAN>FI5542345670000081</IBAN></Id><Ccy>EUR</Ccy></Acct>
      {}
    </Stmt>
  </BkToCstmrStmt>
</Document>"#,
        book_entry("EUR", "1.00", "REF-A"),
        book_entry("EUR", "2.00", "REF-B"),
    );
    let err = parse_camt(&xml).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CAMT");
    assert!(err.to_string().contains("mixes accounts"), "{err}");
}

#[test]
fn batched_entry_with_multiple_txdtls_is_refused() {
    let body = r#"<Ntry>
      <Amt Ccy="EUR">100.00</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts>BOOK</Sts>
      <BookgDt><Dt>2026-03-14</Dt></BookgDt>
      <NtryDtls>
        <TxDtls><Refs><AcctSvcrRef>REF-1</AcctSvcrRef></Refs></TxDtls>
        <TxDtls><Refs><AcctSvcrRef>REF-2</AcctSvcrRef></Refs></TxDtls>
      </NtryDtls>
    </Ntry>"#;
    let err = parse_camt(&stmt_xml("FI2112345600000785", body)).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CAMT");
    assert!(err.to_string().contains("batched"), "{err}");
}

#[test]
fn placeholder_acctsvcrref_falls_through_to_endtoendid() {
    // Entry-level AcctSvcrRef is the "NOTPROVIDED" sentinel; a usable EndToEndId
    // must still be selected rather than shadowed then refused.
    let body = r#"<Ntry>
      <Amt Ccy="EUR">1.00</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts>BOOK</Sts>
      <BookgDt><Dt>2026-03-14</Dt></BookgDt>
      <AcctSvcrRef>NOTPROVIDED</AcctSvcrRef>
      <NtryDtls><TxDtls><Refs><EndToEndId>E2E-USABLE</EndToEndId></Refs></TxDtls></NtryDtls>
    </Ntry>"#;
    let stmt = parse_camt(&stmt_xml("FI2112345600000785", body)).unwrap();
    assert_eq!(stmt.transactions[0].bank_ref, "E2E-USABLE");
}

#[test]
fn duplicate_dedup_key_within_a_statement_is_refused() {
    // Two entries with the same reference would collapse to one on seal.
    let body = format!(
        "{}\n{}",
        book_entry("EUR", "1.00", "DUP-REF"),
        book_entry("EUR", "2.00", "DUP-REF")
    );
    let err = parse_camt(&stmt_xml("FI2112345600000785", &body)).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CAMT");
    assert!(err.to_string().contains("dedup key"), "{err}");
}

#[test]
fn foreign_currency_entry_is_refused() {
    let body = book_entry("USD", "1.00", "REF-USD");
    let err = parse_camt(&stmt_xml("FI2112345600000785", &body)).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CAMT");
    assert!(err.to_string().contains("currency"), "{err}");
}

#[test]
fn duplicate_assignments_are_refused() {
    let dup = vec![
        assignment("HLV-2026-0314-001", "7690"),
        assignment("HLV-2026-0314-001", "7700"),
    ];
    let err = check_assignments_unique(&dup).unwrap_err();
    // A duplicate is an *invalid* assignment, not a *missing* one.
    assert_eq!(err.error_code(), "INVALID_ASSIGNMENT");
    assert!(check_assignments_unique(&[assignment("A", "7690")]).is_ok());
}

#[test]
fn datetime_booking_date_uses_the_calendar_part() {
    let body = r#"<Ntry>
      <Amt Ccy="EUR">1.00</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts>BOOK</Sts>
      <BookgDt><DtTm>2026-03-14T09:30:00+02:00</DtTm></BookgDt>
      <NtryDtls><TxDtls><Refs><AcctSvcrRef>REF-DTTM</AcctSvcrRef></Refs></TxDtls></NtryDtls>
    </Ntry>"#;
    let stmt = parse_camt(&stmt_xml("FI2112345600000785", body)).unwrap();
    assert_eq!(
        stmt.transactions[0].accounting_date.to_string(),
        "2026-03-14"
    );
}

#[test]
fn entry_without_a_reference_is_refused() {
    // An Ntry with no AcctSvcrRef / EndToEndId cannot yield a stable dedup key.
    let xml = r#"<?xml version="1.0"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.02">
  <BkToCstmrStmt><Stmt>
    <Acct><Id><IBAN>FI2112345600000785</IBAN></Id></Acct>
    <Ntry>
      <Amt Ccy="EUR">1.00</Amt>
      <CdtDbtInd>DBIT</CdtDbtInd>
      <Sts>BOOK</Sts>
      <BookgDt><Dt>2026-03-14</Dt></BookgDt>
    </Ntry>
  </Stmt></BkToCstmrStmt>
</Document>"#;
    let err = parse_camt(xml).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_CAMT");
}

// --- ADR-7 (VAT-A) project_voucher expansion --------------------------------

/// Build an assignment whose contra account is ADR-7's net account, carrying a
/// VAT treatment that drives the Domain expansion.
fn treated(bank_ref: &str, net: &str, treatment: VatTreatment) -> Assignment {
    treated_with_amount(bank_ref, net, "124.00", treatment)
}

fn treated_with_amount(
    bank_ref: &str,
    net: &str,
    amount: &str,
    treatment: VatTreatment,
) -> Assignment {
    Assignment {
        bank_ref: bank_ref.to_string(),
        bank_account: AccountId::new("1910").unwrap(),
        contra_postings: vec![contra(net, amount, None)],
        vat_treatment: Some(treatment),
        document_date: Some(aggountant_model::Date::parse("2026-03-14").unwrap()),
        description: None,
        not_booked_by: Vec::new(),
        not_booked_by_snapshots: Vec::new(),
        not_imported_bank_accounts: Vec::new(),
    }
}

#[test]
fn domestic_treatment_uses_explicit_document_date_and_preserves_bank_posting_date() {
    let xml = SAMPLE.replacen(">124.00</Amt>", ">129.00</Amt>", 1);
    let xml = xml.replacen(">2026-03-14</Dt>", ">2024-09-02</Dt>", 1);
    let stmt = parse_camt(&xml).unwrap();
    let out = &stmt.transactions[0];
    let mut a = treated_with_amount(
        &out.bank_ref,
        "7690",
        "129.00",
        VatTreatment::DomesticInput {
            rate_class: "domestic-standard".into(),
        },
    );
    a.document_date = Some(aggountant_model::Date::parse("2024-08-31").unwrap());

    let draft = project_voucher(out, &a, None).unwrap();
    assert_eq!(draft.document_date().to_string(), "2024-08-31");
    assert_eq!(draft.posting_date().to_string(), "2024-09-02");
    let amount = |account: &str| {
        draft
            .postings()
            .iter()
            .find(|posting| posting.account.as_str() == account)
            .unwrap()
            .amount
            .amount_str()
    };
    assert_eq!(amount("7690"), "104.03");
    assert_eq!(amount("1763"), "24.97");
    assert_eq!(amount("1910"), "129.00");
}

#[test]
fn domestic_treatment_at_current_rate_splits_129_euros_exactly() {
    let xml = SAMPLE.replacen(">124.00</Amt>", ">129.00</Amt>", 1);
    let stmt = parse_camt(&xml).unwrap();
    let out = &stmt.transactions[0];
    let a = treated_with_amount(
        &out.bank_ref,
        "7690",
        "129.00",
        VatTreatment::DomesticInput {
            rate_class: "domestic-standard".into(),
        },
    );
    let draft = project_voucher(out, &a, None).unwrap();
    let amount = |account: &str| {
        draft
            .postings()
            .iter()
            .find(|posting| posting.account.as_str() == account)
            .unwrap()
            .amount
            .amount_str()
    };
    assert_eq!(amount("7690"), "102.79");
    assert_eq!(amount("1763"), "26.21");
    assert_eq!(amount("1910"), "129.00");
}

#[test]
fn project_voucher_refuses_treatment_without_source_document_date() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let mut a = treated(
        &out.bank_ref,
        "7660",
        VatTreatment::DomesticInput {
            rate_class: "domestic-standard".into(),
        },
    );
    a.document_date = None;

    let error = project_voucher(out, &a, None).unwrap_err();
    assert_eq!(error.error_code(), "MISSING_DOCUMENT_DATE");
    assert!(error.to_string().contains("field document_date"));
    assert!(error.to_string().contains("2026-03-14"));
}

#[test]
fn project_voucher_expands_a_reverse_charge_treatment_in_the_domain() {
    // The money-out entry (124,00 on 2026-03-14, 25,5 %) with an EU-services reverse
    // charge expands to the four sealed legs: net 4020 D, bank 1910 K, deductible
    // input 1798 D 31,62, self-assessed output 2992 K 31,62.
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let a = treated(
        &out.bank_ref,
        "4020",
        VatTreatment::ReverseCharge {
            rate_class: "domestic-standard".into(),
            scope: ReverseChargeScope::EuServices,
        },
    );
    let draft = project_voucher(out, &a, None).unwrap();
    assert_eq!(draft.postings().len(), 4);
    let find = |acct: &str, side: Side| {
        draft
            .postings()
            .iter()
            .find(|p| p.account.as_str() == acct && p.side == side)
            .unwrap_or_else(|| panic!("expected {side:?} leg on {acct}"))
            .amount
            .amount_str()
    };
    assert_eq!(find("4020", Side::Debit), "124.00");
    assert_eq!(find("1910", Side::Credit), "124.00");
    assert_eq!(find("1798", Side::Debit), "31.62");
    assert_eq!(find("2992", Side::Credit), "31.62");
    let provenance = draft
        .vat_expansions()
        .first()
        .expect("import must return Domain provenance");
    assert_eq!(provenance.source_amount().amount_str(), "124.00");
    assert_eq!(provenance.resolved_percent(), Some("25.5"));
    assert_eq!(provenance.net_account().as_str(), "4020");
    assert_eq!(provenance.contra_account().as_str(), "1910");
    assert_eq!(provenance.generated_vat_legs().len(), 2);
    assert_eq!(
        provenance.vat_rates_hash().to_hex(),
        "e736ab82100707db6ab806df5b3acffa7285676b0b8401cc0cc45cc46afff4e8"
    );
}

#[test]
fn project_voucher_refuses_a_treatment_on_a_money_in_entry() {
    // Deductible input / reverse-charge VAT is purchase-side; a Credit (money-in)
    // entry with a treatment is refused rather than mis-booked.
    let stmt = parse_camt(SAMPLE).unwrap();
    let inc = &stmt.transactions[1];
    assert_eq!(inc.direction, Direction::Credit);
    let a = treated_with_amount(
        &inc.bank_ref,
        "4020",
        "2480.00",
        VatTreatment::ReverseCharge {
            rate_class: "domestic-standard".into(),
            scope: ReverseChargeScope::EuServices,
        },
    );
    let err = project_voucher(inc, &a, None).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_ASSIGNMENT");
    assert!(err.to_string().contains("money-in"));
}

#[test]
fn project_draft_refuses_vat_treatment() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let a = treated(
        &out.bank_ref,
        "7660",
        VatTreatment::DomesticInput {
            rate_class: "domestic-standard".into(),
        },
    );
    let error = project_draft(out, &a, None).unwrap_err();
    assert_eq!(error.error_code(), "INVALID_ASSIGNMENT");
    assert!(error.to_string().contains("use project_voucher"));
}

#[test]
fn project_voucher_refuses_a_treatment_with_multiple_contra_postings() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let mut a = treated(
        &out.bank_ref,
        "7660",
        VatTreatment::DomesticInput {
            rate_class: "domestic-standard".into(),
        },
    );
    a.contra_postings = vec![
        contra("7660", "100.00", None),
        contra("8310", "24.00", None),
    ];
    let error = project_voucher(out, &a, None).unwrap_err();
    assert_eq!(error.error_code(), "INVALID_ASSIGNMENT");
    assert!(error
        .to_string()
        .contains("VAT expansion supports exactly one net account"));
}

#[test]
fn project_voucher_refuses_both_vat_code_and_vat_treatment() {
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let mut a = treated(
        &out.bank_ref,
        "7660",
        VatTreatment::DomesticInput {
            rate_class: "domestic-standard".into(),
        },
    );
    a.contra_postings[0].vat_code = Some(VatCode::new("purchase-domestic-standard").unwrap());
    let err = project_voucher(out, &a, None).unwrap_err();
    assert_eq!(err.error_code(), "INVALID_ASSIGNMENT");
}

#[test]
fn project_voucher_without_a_treatment_is_the_simple_projection() {
    // No treatment → the unchanged 2-leg bank ↔ contra projection.
    let stmt = parse_camt(SAMPLE).unwrap();
    let out = &stmt.transactions[0];
    let draft = project_voucher(out, &assignment(&out.bank_ref, "7690"), None).unwrap();
    assert_eq!(draft.postings().len(), 2);
}

#[test]
fn an_unbooked_entry_is_listed_unless_the_document_also_books_it() {
    let pending = |status: &str, reference: &str| {
        format!(
            r#"<Ntry><Amt Ccy="EUR">5.00</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts>{status}</Sts>
<BookgDt><Dt>2026-03-02</Dt></BookgDt><AcctSvcrRef>{reference}</AcctSvcrRef></Ntry>"#
        )
    };
    let document = |entries: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.052.001.02"><BkToCstmrAcctRpt>
<Rpt><Id>1</Id><Acct><Id><IBAN>FI2112345600000785</IBAN></Id><Ccy>EUR</Ccy></Acct>{entries}</Rpt>
</BkToCstmrAcctRpt></Document>"#
        )
    };
    let only_pending = parse_camt(&document(&pending("PDNG", "REF-1"))).unwrap();
    assert!(only_pending.transactions.is_empty());
    assert_eq!(only_pending.unbooked.len(), 1);
    assert_eq!(only_pending.unbooked[0].status, "PDNG");
    // Pending entries alone are still an empty report, and it counts them.
    let empty = only_pending
        .empty_report
        .as_ref()
        .expect("no booked entries");
    assert_eq!(empty.unbooked_count, 1);
    assert!(
        empty.message.contains("1 not yet booked"),
        "{}",
        empty.message
    );
    // A pending entry with no usable reference is not listed in `unbooked`,
    // but it is still counted: the account had activity awaiting booking.
    let unreferenced = r#"<Ntry><Amt Ccy="EUR">5.00</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts>PDNG</Sts>
<BookgDt><Dt>2026-03-02</Dt></BookgDt></Ntry>"#;
    let no_ref = parse_camt(&document(unreferenced)).unwrap();
    assert!(no_ref.unbooked.is_empty());
    assert_eq!(no_ref.empty_report.expect("empty").unbooked_count, 1);
    assert_eq!(
        only_pending.unbooked[0].natural_key,
        "bank-import:holvi:FI2112345600000785:REF-1"
    );

    let both = format!("{}{}", pending("PDNG", "REF-1"), pending("BOOK", "REF-1"));
    let booked = parse_camt(&document(&both)).unwrap();
    assert_eq!(booked.transactions.len(), 1);
    assert!(booked.unbooked.is_empty());
}

/// The Ledger tells which account a voucher sealed by the import is the bank
/// leg of from the voucher alone (`imported_bank_leg` in
/// `crates/ledger/src/bank_event.rs`), to find the bank accounts whose
/// statements are imported: without a VAT treatment the bank leg is the first
/// posting and every contra leg is on the other side; with one, the
/// expansion's contra account is the bank account. A projection that changes
/// either shape must change that reading in the same commit.
#[test]
fn the_bank_leg_has_the_shape_the_ledger_reads_back() {
    let stmt = parse_camt(SAMPLE).unwrap();
    for txn in &stmt.transactions {
        let mut split = assignment(&txn.bank_ref, "4000");
        let half = (txn.amount.amount() / rust_decimal::Decimal::from(2)).round_dp(2);
        let rest = txn.amount.amount() - half;
        split.contra_postings = vec![
            contra("4000", &half.to_string(), None),
            contra("1730", &rest.to_string(), None),
        ];
        let draft = project_voucher(txn, &split, None).unwrap();
        let (first, others) = draft.postings().split_first().unwrap();
        assert_eq!(first.account.as_str(), "1910");
        assert!(others.iter().all(|p| p.side != first.side));
        assert!(draft.vat_expansions().is_empty());
    }

    let out = stmt
        .transactions
        .iter()
        .find(|t| t.direction == Direction::Debit)
        .unwrap();
    for treatment in [
        VatTreatment::DomesticInput {
            rate_class: "domestic-standard".into(),
        },
        VatTreatment::ReverseCharge {
            rate_class: "domestic-standard".into(),
            scope: ReverseChargeScope::EuServices,
        },
        VatTreatment::NoVat,
    ] {
        let a = treated_with_amount(&out.bank_ref, "4020", &out.amount.amount_str(), treatment);
        let draft = project_voucher(out, &a, None).unwrap();
        assert_eq!(draft.vat_expansions()[0].contra_account().as_str(), "1910");
    }
}
