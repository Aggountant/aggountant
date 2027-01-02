//! RF3 `file-vat` Run tests — the M3 gate at the Run level. The Broker substrate
//! is proven in `aggountant-broker`; here we prove the *Run* composes it correctly:
//! the preview-gate byte-binding, the `Unknown`→NeedsAttention (no blind retry) +
//! deliberate-retry recovery, the payment net-invariant, the audited irreversible
//! filing, and the `Sealed` precondition.

use serde_json::{json, Value};

use aggountant_broker::{
    Broker, PankkiMaksuAdapter, RawResponse, Registry, ScriptedTransport,
    ScriptedVeroFileVatReturnAdapter, ScriptedVeroFiledVatReturnAdapter,
    ScriptedVeroVatPeriodsAdapter, Transport, TransportError, Vault, VeroAttestations,
    VeroFilingMode, VeroFilingProfile, SVC_PANKKI_MAKSU, SVC_VERO_FILED_VAT_RETURN,
    SVC_VERO_FILE_VAT_RETURN, SVC_VERO_VAT_PERIODS,
};
use aggountant_domain::{
    vat_expand, vat_expand_with_role_table, PolicySet, ReverseChargeScope, VatAccountRoleTable,
    VatExpandInput, VatTreatment,
};
use aggountant_ledger::{Ledger, PeriodState, SealRequest};
use aggountant_model::{AccountId, Currency, Date, Money, PeriodId, Posting, Side, VoucherDraft};
use aggountant_process::{AuthorityOutcome, AuthorityReceipt};
use aggountant_process::{
    EffectStatus, FileVatFilingStatus, FileVatInput, FileVatReconcile, FileVatReconcileOutcome,
    FileVatStatus, FileVatStatusPlan, FixedClock, ProcessEngine, RunStatus, RunView, Seam,
};

fn filing_outcome(view: &RunView) -> Option<AuthorityOutcome> {
    view.effects
        .iter()
        .find(|e| e.key == "submit-filing")
        .expect("submit-filing effect")
        .outcome
        .clone()
}

fn effect_status(view: &RunView, key: &str) -> EffectStatus {
    view.effects
        .iter()
        .find(|e| e.key == key)
        .unwrap_or_else(|| panic!("no effect {key} in run"))
        .status
}

fn q1() -> PeriodId {
    PeriodId::parse("2026-Q1").unwrap()
}

fn eur(s: &str) -> Money {
    Money::parse(s, Currency::new("EUR").unwrap()).unwrap()
}

/// Seal into `ledger` (Q1, while still Open) a balanced sales and a balanced
/// purchase voucher whose `document_date` (2026-02, so the 25,5 % standard rate)
/// makes the derived VAT aggregates `round(base × 25,5 %)`. Callers pick bases
/// that yield the sales/purchase VAT their `FileVatInput` will claim, so the
/// file-vat cross-check (derived == input) passes.
fn seal_vat_vouchers(ledger: &Ledger, sales_base: &str, purchase_base: &str) {
    let req = |nk: &str| SealRequest {
        natural_key: nk.to_string(),
        actor: "test".to_string(),
        policy_set: PolicySet::default(),
    };
    let d = Date::parse("2026-02-15").unwrap();
    let acc = |id: &str| AccountId::new(id).unwrap();
    let vat = |c: &str| Some(aggountant_model::VatCode::new(c).unwrap());

    // Sales: credit revenue (3000) tagged output VAT, debit bank (1910).
    let sales = VoucherDraft::new(
        d,
        d,
        "sales invoice".into(),
        vec![
            Posting {
                account: acc("1910"),
                amount: eur(sales_base),
                side: Side::Debit,
                vat_code: None,
            },
            Posting {
                account: acc("3000"),
                amount: eur(sales_base),
                side: Side::Credit,
                vat_code: vat("sales-domestic-standard"),
            },
        ],
        None,
    )
    .unwrap();
    ledger.seal(&sales, &req("sales-v1")).unwrap();

    // Purchase: debit purchases (4000) tagged input VAT, credit bank (1910).
    let purchase = VoucherDraft::new(
        d,
        d,
        "purchase invoice".into(),
        vec![
            Posting {
                account: acc("4000"),
                amount: eur(purchase_base),
                side: Side::Debit,
                vat_code: vat("purchase-domestic-standard"),
            },
            Posting {
                account: acc("1910"),
                amount: eur(purchase_base),
                side: Side::Credit,
                vat_code: None,
            },
        ],
        None,
    )
    .unwrap();
    ledger.seal(&purchase, &req("purchase-v1")).unwrap();
}

/// Init a home, seal VAT vouchers whose derived aggregates equal
/// (`sales_vat`, `purchase_vat`), then close+seal Q1 — the `file-vat` precondition.
/// Bases are chosen so `round(base × 25,5 %)` hits the target VAT figure exactly.
fn sealed_home_with(sales_base: &str, purchase_base: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init(home.path()).unwrap();
    store_vat_reference(home.path());
    seal_vat_vouchers(&ledger, sales_base, purchase_base);
    let auth = ledger.begin_close(&q1(), "close-run", "closer").unwrap();
    ledger.seal_period(&q1(), &auth, "closer").unwrap();
    home
}

/// The default sealed home: sales base 10000 → 2550,00 output VAT; purchase base
/// 4000 → 1020,00 deductible VAT (both at 25,5 %) — the figures `input()` claims.
fn sealed_home() -> tempfile::TempDir {
    sealed_home_with("10000.00", "4000.00")
}

fn reopen_add_sales_and_reseal(ledger: &Ledger) {
    let authority = ledger.acquire_authority(&q1(), "close-run").unwrap();
    ledger
        .reopen_period(&q1(), &authority, PeriodState::Closing, "closer")
        .unwrap();
    let d = Date::parse("2026-02-20").unwrap();
    ledger
        .seal_with_authority(
            &VoucherDraft::new(
                d,
                d,
                "late sales correction".into(),
                vec![
                    Posting {
                        account: AccountId::new("1910").unwrap(),
                        amount: eur("100.00"),
                        side: Side::Debit,
                        vat_code: None,
                    },
                    Posting {
                        account: AccountId::new("3000").unwrap(),
                        amount: eur("100.00"),
                        side: Side::Credit,
                        vat_code: Some(
                            aggountant_model::VatCode::new("sales-domestic-standard").unwrap(),
                        ),
                    },
                ],
                None,
            )
            .unwrap(),
            &SealRequest {
                natural_key: "late-sales-correction".into(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
            Some(&authority),
        )
        .unwrap();
    ledger.seal_period(&q1(), &authority, "closer").unwrap();
}

fn assert_no_filing_attempt(broker: &Broker) {
    assert!(broker
        .outbox_entry(SVC_VERO_FILE_VAT_RETURN, "submit-filing:2026-Q1")
        .unwrap()
        .is_none());
}

/// Init a home, seal a **VAT-A domestic-input** voucher (ADR-7 Pattern B): gross
/// 125,50 at 25,5 % splits into net 100,00 on the expense account (`7690`), deductible
/// input VAT 25,50 on `1763`, contra 125,50 on `1910` — all legs **untagged** (the
/// euro sits on the VAT account, not on a code). The legacy tagged path would derive
/// 0,00 here; the account-sum projection files 25,50 of deductible VAT. Then close +
/// seal Q1.
///
/// (Uses the domestic-input pattern rather than a reverse charge because the current
/// default chart `fi-general-2026` carries `1763` but not the reverse-charge accounts
/// `1798`/`2992`/… — those arrive with company-chart adoption, F25. The reverse-charge
/// account-sum + recompute are proven at the domain level in `aggountant-domain`.)
fn domestic_input_draft() -> VoucherDraft {
    let d = Date::parse("2026-02-15").unwrap();
    vat_expand(&VatExpandInput {
        amount: eur("125.50"),
        net_account: AccountId::new("7690").unwrap(),
        contra_account: AccountId::new("1910").unwrap(),
        treatment: VatTreatment::DomesticInput {
            rate_class: "domestic-standard".into(),
        },
        document_date: d,
        posting_date: d,
        description: "domestic purchase with deductible input VAT".into(),
        attachment_ref: None,
        source_vat: None,
    })
    .unwrap()
}

fn sealed_home_domestic_input() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init(home.path()).unwrap();
    store_vat_reference(home.path());
    ledger
        .seal(
            &domestic_input_draft(),
            &SealRequest {
                natural_key: "di-v1".to_string(),
                actor: "test".to_string(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap();
    let auth = ledger.begin_close(&q1(), "close-run", "closer").unwrap();
    ledger.seal_period(&q1(), &auth, "closer").unwrap();
    home
}

fn sealed_home_shared_reverse_charge_services(tagged_sale: bool) -> tempfile::TempDir {
    const CHART_VERSION: &str =
        "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b";
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init(home.path()).unwrap();
    store_vat_reference(home.path());
    let d = Date::parse("2026-02-15").unwrap();
    for (natural_key, amount, scope) in [
        ("eu-service", "100.00", ReverseChargeScope::EuServices),
        (
            "non-eu-service",
            "100.00",
            ReverseChargeScope::NonEuServices,
        ),
    ] {
        let draft = vat_expand_with_role_table(
            &VatExpandInput {
                amount: eur(amount),
                net_account: AccountId::new("7690").unwrap(),
                contra_account: AccountId::new("1910").unwrap(),
                treatment: VatTreatment::ReverseCharge {
                    rate_class: "domestic-standard".into(),
                    scope,
                },
                document_date: d,
                posting_date: d,
                description: natural_key.into(),
                attachment_ref: None,
                source_vat: None,
            },
            CHART_VERSION,
            VatAccountRoleTable::bundled(),
        )
        .unwrap();
        ledger
            .seal(
                &draft,
                &SealRequest {
                    natural_key: natural_key.into(),
                    actor: "test".into(),
                    policy_set: PolicySet::default(),
                },
            )
            .unwrap();
    }
    if tagged_sale {
        let posting = |account: &str, amount: &str, side, code: Option<&str>| Posting {
            account: AccountId::new(account).unwrap(),
            amount: eur(amount),
            side,
            vat_code: code.map(|code| aggountant_model::VatCode::new(code).unwrap()),
        };
        let sale = VoucherDraft::new(
            d,
            d,
            "fictional tagged domestic sale".into(),
            vec![
                posting("1700", "125.50", Side::Debit, None),
                posting(
                    "3000",
                    "100.00",
                    Side::Credit,
                    Some("sales-domestic-standard"),
                ),
                posting("2939", "25.50", Side::Credit, None),
            ],
            None,
        )
        .unwrap();
        ledger
            .seal(
                &sale,
                &SealRequest {
                    natural_key: "tagged-sale".into(),
                    actor: "test".into(),
                    policy_set: PolicySet::default(),
                },
            )
            .unwrap();
    }
    let auth = ledger.begin_close(&q1(), "close-run", "closer").unwrap();
    ledger.seal_period(&q1(), &auth, "closer").unwrap();
    home
}

type Steps = Vec<Result<RawResponse, TransportError>>;

fn ok(status: u16, body: Value) -> Result<RawResponse, TransportError> {
    Ok(RawResponse::new(status, body))
}

fn verotili_ok() -> Steps {
    vec![
        ok(
            200,
            json!({"FilingPeriod":[{
                "Period":"2026-03-31", "Frequency":"VATQTR",
                "StartDate":"2026-01-01", "EndDate":"2026-03-31",
                "Status":"Missing", "CustomsComparisonDataOnImportsOfGoods":0,
                "DueDate":"2026-05-12"
            }]}),
        );
        2
    ] // preview and pre-dispatch
}

fn broker_with(home: &std::path::Path, verotili: Steps, submit: Steps, payment: Steps) -> Broker {
    let filed = vec![ok(200, json!({"Status":"Missing"}))];
    broker_with_filed(home, verotili, submit, filed, payment)
}

/// As [`broker_with`], with the GetFiledVATReturn answers scripted too.
fn broker_with_filed(
    home: &std::path::Path,
    verotili: Steps,
    submit: Steps,
    filed: Steps,
    payment: Steps,
) -> Broker {
    scripted_broker(home, verotili, submit, filed, Some(payment))
}

/// The direct Vero.fi route: the three Vero services and no bank payment adapter.
fn direct_broker(home: &std::path::Path, verotili: Steps, submit: Steps) -> Broker {
    let filed = vec![ok(200, json!({"Status":"Missing"}))];
    scripted_broker(home, verotili, submit, filed, None)
}

fn scripted_broker(
    home: &std::path::Path,
    verotili: Steps,
    submit: Steps,
    filed: Steps,
    payment: Option<Steps>,
) -> Broker {
    let mut vault = Vault::new();
    let mut reg = Registry::new();
    for s in [
        SVC_VERO_VAT_PERIODS,
        SVC_VERO_FILE_VAT_RETURN,
        SVC_VERO_FILED_VAT_RETURN,
        SVC_PANKKI_MAKSU,
    ] {
        vault.set(s, "secret");
    }
    let vt: Box<dyn Transport> = Box::new(ScriptedTransport::new(verotili));
    let submit = submit
        .into_iter()
        .map(|step| {
            step.map(|mut response| {
                if response.status == 200 && response.body.get("UniqueIdentifier").is_none() {
                    let id = response
                        .body
                        .get("receipt")
                        .and_then(Value::as_str)
                        .unwrap_or("R");
                    response.body =
                        json!({"UniqueIdentifier":id,"AcceptedTimestamp":"2026-05-01T10:00:00Z"});
                }
                response
            })
        })
        .collect();
    let sb: Box<dyn Transport> = Box::new(ScriptedTransport::new(submit));
    let filed: Box<dyn Transport> = Box::new(ScriptedTransport::new(filed));
    reg.register(Box::new(ScriptedVeroVatPeriodsAdapter::new(vt)));
    reg.register(Box::new(ScriptedVeroFileVatReturnAdapter::new(sb)));
    reg.register(Box::new(ScriptedVeroFiledVatReturnAdapter::new(filed)));
    if let Some(payment) = payment {
        let pm: Box<dyn Transport> = Box::new(ScriptedTransport::new(payment));
        reg.register(Box::new(PankkiMaksuAdapter::new(pm)));
    }
    Broker::new(home, vault, reg)
}

fn input() -> FileVatInput {
    serde_json::from_value(input_json()).unwrap()
}

fn input_json() -> Value {
    json!({
        "period": "2026-Q1",
        "sales_vat": {"amount": "2550.00", "currency": "EUR"},
        "purchase_vat": {"amount": "1020.00", "currency": "EUR"},
        "business_id": "1572860-0",
        "contact_name": "Ada Operator",
        "contact_phone": "+358401234567",
        "payee_iban": "FI2112345600000785",
    })
}

// --- Offline/manual fallback ------------------------------------------------

#[test]
fn offline_preview_is_read_only_and_uses_sealed_ledger_figures() {
    let home = sealed_home();
    let database = home.path().join("fiscal.sqlite");
    let before = std::fs::read(&database).unwrap();
    assert!(!home.path().join("process/runs").exists());

    let preview = ProcessEngine::open(home.path())
        .preview_offline_vat(&q1(), &PolicySet::default())
        .unwrap();

    assert_eq!(preview.sales_vat, "2550.00");
    assert_eq!(preview.purchase_vat, "1020.00");
    assert_eq!(preview.net_vat, "1530.00");
    assert_eq!(preview.payment_amount, "1530.00");
    assert!(preview
        .return_fields
        .get(aggountant_domain::VatReturnField::TaxPayable)
        .is_some());
    // Both filing routes are named without checking Vero.fi readiness.
    let instruction = preview.filing_instruction;
    assert!(instruction.contains("did not check"), "{instruction}");
    assert!(instruction.contains("vero-fi status"), "{instruction}");
    assert!(instruction.contains("file-vat start"), "{instruction}");
    assert!(instruction.contains("ApproveFiling"), "{instruction}");
    assert!(
        instruction.contains("file-vat complete-manual"),
        "{instruction}"
    );
    assert!(
        !instruction.contains("does not create or upload"),
        "{instruction}"
    );
    assert_eq!(std::fs::read(database).unwrap(), before);
    assert!(!home.path().join("process/runs").exists());
}

#[test]
fn manual_completion_records_channel_and_non_secret_evidence() {
    let home = sealed_home();
    let completed = ProcessEngine::open(home.path())
        .complete_manual_vat(&q1(), "omavero", "archive/vero/2026-q1-receipt.pdf", None)
        .unwrap();
    assert!(completed.period.vat_filed);
    assert_eq!(completed.manual_filing.channel, "omavero");
    assert_eq!(
        completed.manual_filing.evidence_ref,
        "archive/vero/2026-q1-receipt.pdf"
    );
    assert!(completed.manual_filing.remote_status_evidence_ref.is_none());
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(ledger.verify().unwrap().ok);
    assert_eq!(
        ledger.manual_vat_filing_evidence(&q1()).unwrap(),
        Some(completed.manual_filing)
    );
}

#[test]
fn outcome_unknown_blocks_manual_completion_until_resolution_evidence() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![Err(TransportError::Timeout)],
        vec![],
    );
    let started = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let parked = engine
        .answer_file_vat(&started.run.run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert_eq!(parked.status, RunStatus::NeedsAttention);

    let refused = engine
        .complete_manual_vat(&q1(), "ilmoitin", "archive/vero/manual-receipt.txt", None)
        .unwrap_err();
    assert!(refused.to_string().contains("OUTCOME_UNKNOWN"));
    assert!(
        !Ledger::open(home.path())
            .unwrap()
            .period_view(&q1())
            .unwrap()
            .vat_filed
    );

    let completed = engine
        .complete_manual_vat(
            &q1(),
            "ilmoitin",
            "archive/vero/manual-receipt.txt",
            Some("archive/vero/remote-status-missing.txt"),
        )
        .unwrap();
    assert_eq!(completed.manual_filing.channel, "ilmoitin");
    assert_eq!(
        completed
            .manual_filing
            .remote_status_evidence_ref
            .as_deref(),
        Some("archive/vero/remote-status-missing.txt")
    );
}

/// The journalled error code of the filing effect's last rejection.
fn filing_rejection_code(engine: &ProcessEngine, run_id: &str) -> Option<String> {
    engine
        .journal(run_id)
        .unwrap()
        .into_iter()
        .rev()
        .find_map(|event| match event.payload {
            aggountant_process::EventPayload::EffectRejected {
                effect_key,
                error_code,
            } if effect_key == "submit-filing" => Some(error_code),
            _ => None,
        })
}

#[test]
fn a_success_status_without_a_receipt_parks_unknown_and_blocks_manual_completion() {
    // A receipt field is present but empty; `broker_with` passes such a body through.
    for (status, body) in [
        (
            200,
            json!({"UniqueIdentifier": "VERO-R1", "AcceptedTimestamp": ""}),
        ),
        (
            202,
            json!({"UniqueIdentifier": "VERO-R1", "AcceptedTimestamp": "2026-05-01T10:00:00Z"}),
        ),
    ] {
        let home = sealed_home();
        let engine = ProcessEngine::open(home.path());
        let broker = broker_with(home.path(), verotili_ok(), vec![ok(status, body)], vec![]);
        let started = engine
            .start_file_vat(&input(), &broker, &PolicySet::default())
            .unwrap();
        let run_id = started.run.run_id;
        let parked = engine
            .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
            .unwrap();
        assert_eq!(parked.status, RunStatus::NeedsAttention, "HTTP {status}");
        assert_eq!(
            effect_status(&parked, "submit-filing"),
            EffectStatus::Rejected
        );
        assert_eq!(
            filing_rejection_code(&engine, &run_id).as_deref(),
            Some("OUTCOME_UNKNOWN"),
            "HTTP {status}"
        );
        let ledger = Ledger::open(home.path()).unwrap();
        assert!(!ledger.period_view(&q1()).unwrap().vat_filed);

        let refused = engine
            .complete_manual_vat(&q1(), "omavero", "archive/vero/manual-receipt.txt", None)
            .unwrap_err();
        assert!(refused.to_string().contains("OUTCOME_UNKNOWN"), "{refused}");
        assert!(!ledger.period_view(&q1()).unwrap().vat_filed);
    }
}

#[test]
fn a_receipt_with_an_extra_field_files_the_period() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(
            200,
            json!({
                "UniqueIdentifier": "VERO-R1",
                "AcceptedTimestamp": "2026-05-01T10:00:00Z",
                "ProcessingNote": "added by a later API version",
            }),
        )],
        vec![],
    );
    let started = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    engine
        .answer_file_vat(&started.run.run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(ledger.period_view(&q1()).unwrap().vat_filed);
    let receipt = ledger.vat_filing_receipt(&q1()).unwrap().unwrap();
    assert_eq!(receipt.unique_identifier, "VERO-R1");
}

#[test]
fn manual_completion_rejects_secret_shaped_or_blank_evidence_references() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    for evidence in [
        "",
        " token",
        "token=secret",
        "https://example.test/r?id=secret",
    ] {
        let error = engine
            .complete_manual_vat(&q1(), "omavero", evidence, None)
            .unwrap_err();
        assert!(error.to_string().contains("INVALID_EVIDENCE_REF"));
    }
}

// --- Happy path -------------------------------------------------------------

#[test]
fn happy_path_files_and_pays() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
        vec![ok(200, json!({"receipt": "PMT-1"}))],
    );

    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    assert_eq!(start.net_vat, "1530.00");
    assert_eq!(start.bank_payment_required, "1530.00");
    assert_eq!(start.run.status, RunStatus::AwaitingGate);
    assert_eq!(start.run.gates[0].gate_id, "ApproveFiling");
    let run_id = start.run.run_id.clone();
    let state_path = home
        .path()
        .join("process/runs")
        .join(&run_id)
        .join("file_vat_state.json");
    let state: Value = serde_json::from_slice(&std::fs::read(state_path).unwrap()).unwrap();
    let request: Value =
        serde_json::from_str(state["filing_body"]["request_bytes"].as_str().unwrap()).unwrap();
    assert_eq!(
        request["VATDetails"]["VATOnDomesticSalesByTaxRate"]["HighVATRate"].to_string(),
        "2550.00"
    );
    assert_eq!(
        request["VATDetails"]["DeductibleVAT"].to_string(),
        "1020.00"
    );

    // Approve the filing → filed + audited, payment gate opens.
    let after_filing = engine
        .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert_eq!(after_filing.status, RunStatus::AwaitingGate);
    let ledger = Ledger::open(home.path()).unwrap();
    let view = ledger.period_view(&q1()).unwrap();
    assert!(view.vat_filed, "the filing is recorded in fiscal");
    assert_eq!(view.state, PeriodState::Sealed);
    assert_eq!(
        ledger
            .vat_filing_receipt(&q1())
            .unwrap()
            .unwrap()
            .unique_identifier,
        "VERO-R1"
    );
    assert!(ledger.verify().unwrap().ok, "the audited filing verifies");
    // The approve output and `run show` carry the receipt; the payment is not an
    // authority filing and has none.
    let receipt = Some(AuthorityOutcome::Accepted {
        receipt: Some(AuthorityReceipt::Vero {
            unique_identifier: "VERO-R1".into(),
            accepted_timestamp: "2026-05-01T10:00:00Z".into(),
        }),
        next_command: None,
    });
    assert_eq!(filing_outcome(&after_filing), receipt);
    let shown = engine.show(&run_id).unwrap();
    assert_eq!(filing_outcome(&shown), receipt);
    let json = serde_json::to_value(&shown).unwrap();
    let filing = json["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "submit-filing")
        .unwrap();
    assert_eq!(filing["outcome"]["state"], "accepted");
    assert_eq!(filing["outcome"]["receipt"]["authority"], "vero");
    assert_eq!(filing["outcome"]["receipt"]["unique_identifier"], "VERO-R1");
    assert!(json["effects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["key"] != "submit-filing")
        .all(|e| e.get("outcome").is_none()));

    // Approve the payment → Completed.
    let done = engine
        .answer_file_vat(&run_id, "ApprovePayment", "approve", &broker)
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
}

#[test]
fn approving_an_old_proposal_after_reopen_change_and_reseal_sends_no_request() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "MUST-NOT-BE-SENT"}))],
        vec![],
    );
    let started = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();

    let ledger = Ledger::open(home.path()).unwrap();
    reopen_add_sales_and_reseal(&ledger);
    let error = engine
        .answer_file_vat(&started.run.run_id, "ApproveFiling", "approve", &broker)
        .unwrap_err();

    assert!(error.to_string().contains("VAT_FILING_SOURCE_CHANGED"));
    assert_no_filing_attempt(&broker);
    assert!(!ledger.period_view(&q1()).unwrap().vat_filed);
}

#[test]
fn crash_resume_refuses_an_old_proposal_before_dispatch() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "MUST-NOT-BE-SENT"}))],
        vec![],
    );
    let started = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    engine
        .answer_file_vat_seam(
            &started.run.run_id,
            "ApproveFiling",
            "approve",
            &broker,
            Seam::CrashAfterGateAnswer,
        )
        .unwrap();

    let ledger = Ledger::open(home.path()).unwrap();
    reopen_add_sales_and_reseal(&ledger);
    let error = ProcessEngine::open(home.path())
        .resume_file_vat(&started.run.run_id, &broker)
        .unwrap_err();

    assert!(error.to_string().contains("VAT_FILING_SOURCE_CHANGED"));
    assert_no_filing_attempt(&broker);
    assert!(!ledger.period_view(&q1()).unwrap().vat_filed);
}

#[test]
fn resume_checks_the_authority_after_crashing_with_an_approved_gate() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(home.path(), verotili_ok(), vec![], vec![]);
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let run_id = &start.run.run_id;
    engine
        .answer_file_vat_seam(
            run_id,
            "ApproveFiling",
            "approve",
            &broker,
            Seam::CrashAfterGateAnswer,
        )
        .unwrap();

    let mut filed = verotili_ok();
    filed[0].as_mut().unwrap().body["FilingPeriod"][0]["Status"] = json!("Filed");
    let broker = broker_with(
        home.path(),
        filed,
        vec![ok(200, json!({"receipt":"NEVER"}))],
        vec![],
    );
    let error = engine.resume_file_vat(run_id, &broker).unwrap_err();
    assert_eq!(error.error_code(), "VAT_FILING_NOT_FILEABLE");
    assert_no_filing_attempt(&broker);
    let run = engine.show(run_id).unwrap();
    assert_eq!(effect_status(&run, "submit-filing"), EffectStatus::Planned);
    assert!(filing_outcome(&run).is_none());
    assert_eq!(
        engine
            .answer_file_vat(run_id, "ApproveFiling", "reject", &broker)
            .unwrap()
            .status,
        RunStatus::Rejected
    );
}

#[test]
fn awaiting_filing_refuses_a_changed_ready_profile_identity() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(home.path(), verotili_ok(), vec![], vec![]);
    let started = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let matching = VeroFilingProfile {
        schema_version: 1,
        mode: VeroFilingMode::Production,
        business_id: Some(aggountant_model::BusinessId::parse("1572860-0").unwrap()),
        contact_name: Some(aggountant_model::FilingContactName::parse("Ada Operator").unwrap()),
        contact_phone: Some(aggountant_model::FilingContactPhone::parse("+358401234567").unwrap()),
        attestations: VeroAttestations::default(),
    };
    engine
        .ensure_file_vat_profile_matches(&started.run.run_id, &matching)
        .unwrap();
    let mut changed = matching;
    changed.contact_name =
        Some(aggountant_model::FilingContactName::parse("Eve Operator").unwrap());
    let error = engine
        .ensure_file_vat_profile_matches(&started.run.run_id, &changed)
        .unwrap_err();
    assert!(error.to_string().contains("VERO_FILING_PROFILE_CHANGED"));
}

// --- ADR-7 (VAT-A): a VAT-A period files real (non-zero) figures -------------

#[test]
fn vat_a_domestic_input_period_files_the_deductible_vat() {
    // The regression this slice closes: before the account-sum projection, a period
    // whose only VAT lives on untagged VAT-A legs derived to 0,00 and filed an empty
    // ALV-ilmoitus. Now it files the 25,50 of deductible input VAT sitting on `1763`.
    let home = sealed_home_domestic_input();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-DI"}))],
        vec![],
    );

    let di_input: FileVatInput = serde_json::from_value(json!({
        "period": "2026-Q1",
        "sales_vat": {"amount": "0.00", "currency": "EUR"},
        "purchase_vat": {"amount": "25.50", "currency": "EUR"},
        "business_id": "1572860-0",
        "contact_name": "Ada Operator",
        "contact_phone": "+358401234567",
        "payee_iban": "FI2112345600000785",
    }))
    .unwrap();

    let start = engine
        .start_file_vat(&di_input, &broker, &PolicySet::default())
        .unwrap();
    // Pure deductible VAT → the net is a refund, so no bank payment is due.
    assert_eq!(start.net_vat, "-25.50");
    assert_eq!(start.bank_payment_required, "0.00");
    let run_id = start.run.run_id.clone();
    let state_path = home
        .path()
        .join("process")
        .join("runs")
        .join(&run_id)
        .join("file_vat_state.json");
    let state: Value = serde_json::from_slice(&std::fs::read(state_path).unwrap()).unwrap();
    let request: Value =
        serde_json::from_str(state["filing_body"]["request_bytes"].as_str().unwrap()).unwrap();
    assert_eq!(request["VATDetails"]["DeductibleVAT"].to_string(), "25.50");
    assert!(!request.to_string().contains("308"));

    // Approving the filing completes the Run (no payment leg): the filing is recorded.
    let done = engine
        .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(ledger.period_view(&q1()).unwrap().vat_filed);
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn file_vat_preview_contains_complete_shared_service_category_fields() {
    for tagged_sale in [false, true] {
        let home = sealed_home_shared_reverse_charge_services(tagged_sale);
        let engine = ProcessEngine::open(home.path());
        let broker = broker_with(home.path(), verotili_ok(), vec![], vec![]);
        let claimed: FileVatInput = serde_json::from_value(json!({
            "period": "2026-Q1",
            "sales_vat": {"amount": if tagged_sale { "76.50" } else { "51.00" }, "currency": "EUR"},
            "purchase_vat": {"amount": "51.00", "currency": "EUR"},
            "business_id": "1572860-0",
            "contact_name": "Ada Operator",
            "contact_phone": "+358401234567",
            "payee_iban": "FI2112345600000785"
        }))
        .unwrap();
        let start = engine
            .start_file_vat(&claimed, &broker, &PolicySet::default())
            .unwrap();
        assert_eq!(start.net_vat, if tagged_sale { "25.50" } else { "0.00" });
        let preview = engine
            .preview_offline_vat(&q1(), &PolicySet::default())
            .unwrap();
        assert_eq!(preview.net_vat, start.net_vat);
        assert_eq!(
            preview
                .return_fields
                .get(aggountant_domain::VatReturnField::DomesticSalesTaxStandard)
                .unwrap()
                .amount_str(),
            if tagged_sale { "51.00" } else { "25.50" }
        );
        let state_path = home
            .path()
            .join("process/runs")
            .join(start.run.run_id)
            .join("file_vat_state.json");
        let state: Value = serde_json::from_slice(&std::fs::read(state_path).unwrap()).unwrap();
        let request: Value =
            serde_json::from_str(state["filing_body"]["request_bytes"].as_str().unwrap()).unwrap();
        assert_eq!(
            request["VATDetails"]["VATOnDomesticSalesByTaxRate"]["HighVATRate"].to_string(),
            if tagged_sale { "51.00" } else { "25.50" }
        );
        assert_eq!(
            request["VATDetails"]["VATOnPurchasesAndImports"]["ServicesFromEUMemberStates"]
                .to_string(),
            "25.50"
        );
        assert_eq!(
            request["VATDetails"]["SalesPurchasesImports"]["PurchasesOfServicesFromEUMemberStates"]
                .to_string(),
            "100.00"
        );
        assert!(!request.to_string().contains("308"));
    }
}

#[test]
fn vat_a_period_refuses_a_zero_filing_that_ignores_the_sealed_legs() {
    // A CLI input that claims 0,00 (the old blind figure) must now be refused: the
    // sealed VAT-A legs derive to 25,50, so the cross-check parks NeedsAttention.
    let home = sealed_home_domestic_input();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(home.path(), verotili_ok(), vec![], vec![]);
    let zero_input: FileVatInput = serde_json::from_value(json!({
        "period": "2026-Q1",
        "sales_vat": {"amount": "0.00", "currency": "EUR"},
        "purchase_vat": {"amount": "0.00", "currency": "EUR"},
        "business_id": "1572860-0",
        "contact_name": "Ada Operator",
        "contact_phone": "+358401234567",
        "payee_iban": "FI2112345600000785",
    }))
    .unwrap();
    let err = engine
        .start_file_vat(&zero_input, &broker, &PolicySet::default())
        .unwrap_err();
    assert!(
        format!("{err}").contains("25.50"),
        "the mismatch names the sealed-ledger figures, got: {err}"
    );
}

#[test]
fn vat_a_filing_binds_the_sealed_expansion_policy() {
    let home = sealed_home_domestic_input();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(home.path(), vec![], vec![], vec![]);
    let claimed: FileVatInput = serde_json::from_value(json!({
        "period": "2026-Q1",
        "sales_vat": {"amount": "0.00", "currency": "EUR"},
        "purchase_vat": {"amount": "25.50", "currency": "EUR"},
        "business_id": "1572860-0",
        "contact_name": "Ada Operator",
        "contact_phone": "+358401234567",
        "payee_iban": "FI2112345600000785",
    }))
    .unwrap();

    let filing_policy = PolicySet {
        id: "different-policy".into(),
    };
    let error = engine
        .start_file_vat(&claimed, &broker, &filing_policy)
        .unwrap_err();
    assert_eq!(error.error_code(), "PROCESS_STORE");
    assert!(error.to_string().contains("VAT_STRUCTURE"));
    assert!(error.to_string().contains("differs from filing policy_set"));
}

// --- M3: timeout → Unknown → NeedsAttention → deliberate retry recovers -----

#[test]
fn filing_timeout_parks_and_refuses_blind_retry() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    // The filing submit times out first (Unknown); any blind retry is refused.
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![
            Err(TransportError::Timeout),
            ok(
                409,
                json!({"receipt": "VERO-RECOVERED", "idempotency_key": "file:2026-Q1"}),
            ),
        ],
        vec![ok(200, json!({"receipt": "PMT-1"}))],
    );

    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let run_id = start.run.run_id.clone();

    // Approve → the submit times out → Unknown → NeedsAttention. NOT filed yet.
    let parked = engine
        .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert_eq!(parked.status, RunStatus::NeedsAttention);
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(
        !ledger.period_view(&q1()).unwrap().vat_filed,
        "no blind filing on Unknown"
    );

    // Vero has no idempotency/409 contract: even a deliberate retry is refused.
    let error = engine
        .retry_file_vat_submit(&run_id, "submit-filing", &broker)
        .unwrap_err();
    assert_eq!(error.error_code(), "INVALID_ANSWER");
    let still_missing = engine.reconcile_file_vat(&run_id, &broker).unwrap();
    assert_eq!(still_missing.run.status, RunStatus::NeedsAttention);
    assert!(!ledger.period_view(&q1()).unwrap().vat_filed);
}

// --- An unknown filing outcome blocks every new filing of the period ---------

/// How many FileVATReturn requests the period's outbox records.
fn filing_attempts(home: &std::path::Path) -> usize {
    broker_with(home, vec![], vec![], vec![])
        .outbox_entry(SVC_VERO_FILE_VAT_RETURN, "submit-filing:2026-Q1")
        .unwrap()
        .map_or(0, |entry| entry.attempts.len())
}

fn q1_filed(home: &std::path::Path) -> bool {
    Ledger::open(home)
        .unwrap()
        .period_view(&q1())
        .unwrap()
        .vat_filed
}

/// Run 1 approves Q1 and its FileVATReturn times out: the outcome is unknown.
fn run_with_unknown_outcome(engine: &ProcessEngine, home: &std::path::Path) -> String {
    let broker = broker_with(
        home,
        verotili_ok(),
        vec![Err(TransportError::Timeout)],
        vec![],
    );
    let run_id = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let parked = engine
        .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert_eq!(parked.status, RunStatus::NeedsAttention);
    assert_eq!(filing_attempts(home), 1);
    match filing_outcome(&parked) {
        Some(AuthorityOutcome::OutcomeUnknown { next_command, .. }) => assert_eq!(
            next_command,
            Some(format!("aggountant file-vat reconcile --run-id {run_id}"))
        ),
        other => panic!("expected outcome_unknown, got {other:?}"),
    }
    run_id
}

/// A clock at a Finnish local time: UTC+3 from April to September, else UTC+2
/// (the tests use no date in the switch months).
fn finnish_clock(local: &str) -> FixedClock {
    let local = jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", local).unwrap();
    let offset = if (4..=9).contains(&local.month()) {
        3
    } else {
        2
    };
    let utc = jiff::tz::Offset::constant(offset)
        .to_timestamp(local)
        .unwrap();
    FixedClock::new(u64::try_from(utc.as_second()).unwrap())
}

/// Ask the authority about `run_id` at `local` time; it answers `answer`.
fn reconcile_at(
    engine: &ProcessEngine,
    home: &std::path::Path,
    run_id: &str,
    local: &str,
    answer: Result<RawResponse, TransportError>,
) -> Result<FileVatReconcile, aggountant_process::ProcessError> {
    let broker = broker_with_filed(home, vec![], vec![], vec![answer], vec![]);
    engine.reconcile_file_vat_at(run_id, &broker, &finnish_clock(local))
}

fn not_found() -> Result<RawResponse, TransportError> {
    ok(200, json!({"Status": "Missing"}))
}

/// A second Run would succeed at once if it were allowed to send.
fn broker_that_would_file(home: &std::path::Path) -> Broker {
    broker_with(
        home,
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R2"}))],
        vec![],
    )
}

#[test]
fn a_new_run_is_refused_before_any_request_while_an_earlier_filing_is_unknown() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    // Run 2 was started before Run 1's filing went unknown and waits for approval.
    let early = engine
        .start_file_vat(
            &input(),
            &broker_with(home.path(), verotili_ok(), vec![], vec![]),
            &PolicySet::default(),
        )
        .unwrap()
        .run
        .run_id;
    run_with_unknown_outcome(&engine, home.path());

    let refused = engine
        .start_file_vat(
            &input(),
            &broker_that_would_file(home.path()),
            &PolicySet::default(),
        )
        .unwrap_err();
    assert_eq!(refused.error_code(), "VAT_FILING_UNRESOLVED", "{refused}");
    assert!(
        refused.to_string().contains("file-vat reconcile"),
        "{refused}"
    );

    let refused = engine
        .answer_file_vat(
            &early,
            "ApproveFiling",
            "approve",
            &broker_that_would_file(home.path()),
        )
        .unwrap_err();
    assert_eq!(refused.error_code(), "VAT_FILING_UNRESOLVED", "{refused}");
    // The refused approval is not recorded, and nothing was sent.
    let view = engine.show(&early).unwrap();
    assert_eq!(view.status, RunStatus::AwaitingGate);
    assert_eq!(filing_attempts(home.path()), 1);
    assert!(!q1_filed(home.path()));
}

#[test]
fn not_found_answers_without_a_bank_day_between_do_not_release_the_period() {
    // Friday then the weekend; Maundy Thursday then Good Friday and Easter Monday.
    for (first, too_soon) in [
        ("2026-11-20 10:00", ["2026-11-20 16:00", "2026-11-22 23:00"]),
        ("2026-04-02 10:00", ["2026-04-03 10:00", "2026-04-06 23:00"]),
    ] {
        let home = sealed_home();
        let engine = ProcessEngine::open(home.path());
        let run1 = run_with_unknown_outcome(&engine, home.path());

        let answer = reconcile_at(&engine, home.path(), &run1, first, not_found()).unwrap();
        assert_eq!(answer.outcome, FileVatReconcileOutcome::NotFound);
        assert!(answer.next_check_from.is_some());
        for when in too_soon {
            let answer = reconcile_at(&engine, home.path(), &run1, when, not_found()).unwrap();
            assert_eq!(answer.outcome, FileVatReconcileOutcome::NotFound, "{when}");
            assert_eq!(answer.run.status, RunStatus::NeedsAttention, "{when}");
        }
        assert_eq!(
            engine
                .start_file_vat(
                    &input(),
                    &broker_that_would_file(home.path()),
                    &PolicySet::default()
                )
                .unwrap_err()
                .error_code(),
            "VAT_FILING_UNRESOLVED"
        );
        assert_eq!(filing_attempts(home.path()), 1);
        assert!(!q1_filed(home.path()));
    }
}

#[test]
fn two_not_found_answers_a_bank_day_apart_close_run_1_and_run_2_files_once() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = run_with_unknown_outcome(&engine, home.path());

    let first = reconcile_at(&engine, home.path(), &run1, "2026-11-20 10:00", not_found()).unwrap();
    // 10:00 Finnish time is 08:00 UTC; the second answer counts from Monday 10:00.
    assert_eq!(
        first.next_check_from.unwrap().to_string(),
        "2026-11-23T08:00:00+00:00"
    );
    let early = reconcile_at(&engine, home.path(), &run1, "2026-11-23 09:59", not_found()).unwrap();
    assert_eq!(early.outcome, FileVatReconcileOutcome::NotFound);
    let closed =
        reconcile_at(&engine, home.path(), &run1, "2026-11-23 10:00", not_found()).unwrap();
    assert_eq!(closed.outcome, FileVatReconcileOutcome::ClosedNotFiled);
    // Nothing is left to do in Run 1: its filing and payment are skipped.
    assert_eq!(closed.run.status, RunStatus::Completed);
    assert_eq!(
        effect_status(&closed.run, "submit-payment"),
        EffectStatus::Skipped
    );
    assert_eq!(
        effect_status(&closed.run, "submit-filing"),
        EffectStatus::Skipped
    );
    let dates: Vec<String> = closed
        .authority_checks
        .iter()
        .map(|check| format!("{} {}", check.finnish_date, check.remote_status))
        .collect();
    assert_eq!(
        dates,
        [
            "2026-11-20 Missing",
            "2026-11-23 Missing",
            "2026-11-23 Missing"
        ]
    );
    // The note pins the answer's instant in whole seconds with `Z`; journals
    // already written carry exactly this text and must keep parsing.
    let notes: Vec<String> = engine
        .journal(&run1)
        .unwrap()
        .iter()
        .filter_map(|event| match &event.payload {
            aggountant_process::EventPayload::EffectSucceeded { effect_key, note }
                if effect_key.starts_with("authority-check:") =>
            {
                Some(note.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        notes,
        [
            "Missing checked_at=2026-11-20T08:00:00Z",
            "Missing checked_at=2026-11-23T07:59:00Z",
            "Missing checked_at=2026-11-23T08:00:00Z"
        ]
    );
    // The evidence is in Run 1's journal.
    assert!(engine.journal(&run1).unwrap().iter().any(|event| matches!(
        &event.payload,
        aggountant_process::EventPayload::EffectSucceeded { effect_key, note }
            if effect_key.starts_with("authority-check:") && note.starts_with("Missing")
    )));

    let broker = broker_that_would_file(home.path());
    let run2 = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    engine
        .answer_file_vat(&run2, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert!(q1_filed(home.path()));
    assert_eq!(
        filing_attempts(home.path()),
        2,
        "Run 1's timeout and Run 2's filing"
    );

    // The closed Run never adopts Run 2's filing, nor sends anything.
    let resumed = engine
        .resume_file_vat(&run1, &broker_with(home.path(), vec![], vec![], vec![]))
        .unwrap();
    assert_eq!(
        effect_status(&resumed, "submit-filing"),
        EffectStatus::Skipped
    );
    assert_eq!(filing_attempts(home.path()), 2);
}

#[test]
fn a_legacy_not_filed_run_can_refresh_its_checks_and_authorize_one_retry() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = run_with_unknown_outcome(&engine, home.path());
    reconcile_at(&engine, home.path(), &run1, "2026-11-20 10:00", not_found()).unwrap();
    reconcile_at(&engine, home.path(), &run1, "2026-11-23 10:00", not_found()).unwrap();
    // Simulate the old on-disk schema: the Run closed, but the outbox had no
    // durable way to bind the closure to a specific attempt.
    rusqlite::Connection::open(home.path().join("integration/outbox/outbox.db"))
        .unwrap()
        .execute_batch("DROP TABLE outbox_resolutions")
        .unwrap();
    let reported = status_with(&engine, home.path(), vec![]).unwrap();
    assert_eq!(reported.status, FileVatFilingStatus::OutcomeUnknown);
    assert_eq!(
        reported.next_command,
        Some(format!("aggountant file-vat reconcile --run-id {run1}"))
    );
    let broker = broker_that_would_file(home.path());
    let denied = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap_err();
    assert!(denied
        .to_string()
        .contains(&format!("file-vat reconcile --run-id {run1}")));
    let first = reconcile_at(&engine, home.path(), &run1, "2026-11-24 10:00", not_found()).unwrap();
    assert_eq!(first.outcome, FileVatReconcileOutcome::NotFound);
    assert!(engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .is_err());
    let second =
        reconcile_at(&engine, home.path(), &run1, "2026-11-25 10:00", not_found()).unwrap();
    assert_eq!(second.outcome, FileVatReconcileOutcome::ClosedNotFiled);
    let run2 = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    engine
        .answer_file_vat(&run2, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert!(q1_filed(home.path()));
    assert_eq!(filing_attempts(home.path()), 2);
}

/// A home from before the outbox fence: the Run closed as not filed, the return
/// was recorded by hand without remote-status evidence, and the outbox has no
/// resolution table. Opening it with the fence must still keep a way out.
fn legacy_manual_filing_after_closed_run(home: &std::path::Path, engine: &ProcessEngine) -> String {
    let run1 = run_with_unknown_outcome(engine, home);
    reconcile_at(engine, home, &run1, "2026-11-20 10:00", not_found()).unwrap();
    let closed = reconcile_at(engine, home, &run1, "2026-11-23 10:00", not_found()).unwrap();
    assert_eq!(closed.outcome, FileVatReconcileOutcome::ClosedNotFiled);
    // On the pre-fence version the closed Run allowed recording the hand filing
    // without remote-status evidence.
    engine
        .complete_manual_vat(&q1(), "omavero", "archive/vero/2026-q1.pdf", None)
        .unwrap();
    rusqlite::Connection::open(home.join("integration/outbox/outbox.db"))
        .unwrap()
        .execute_batch("DROP TABLE outbox_resolutions")
        .unwrap();
    run1
}

#[test]
fn a_legacy_manual_filing_settles_with_its_slot_without_recording_another() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let _run1 = legacy_manual_filing_after_closed_run(home.path(), &engine);
    let before = Ledger::open(home.path())
        .unwrap()
        .vat_filings(&q1())
        .unwrap();
    assert_eq!(before.len(), 1);
    let settle = "aggountant file-vat complete-manual --period 2026-Q1 --channel omavero \
                  --evidence-ref archive/vero/2026-q1.pdf --remote-status-evidence-ref";

    let reported = status_with(&engine, home.path(), vec![]).unwrap();
    assert_eq!(reported.status, FileVatFilingStatus::OutcomeUnknown);
    let next = reported.next_command.as_deref().unwrap_or("");
    assert!(next.contains(settle), "{next}");
    assert!(reported.message.contains(settle), "{}", reported.message);
    assert!(
        !reported.message.contains("--replacement"),
        "{}",
        reported.message
    );

    // Repeating without the required authority evidence still refuses, but names
    // the exact command instead of leaving the user to reconstruct its arguments.
    let refused = engine
        .complete_manual_vat(&q1(), "omavero", "archive/vero/2026-q1.pdf", None)
        .unwrap_err();
    assert!(refused.to_string().contains("OUTCOME_UNKNOWN"), "{refused}");
    assert!(refused.to_string().contains(settle), "{refused}");
    assert!(!refused.to_string().contains("--replacement"), "{refused}");

    // `--replacement` would record a second filing that never happened: refused
    // before anything is written, naming the settling command.
    let refused = engine
        .complete_manual_vat_replacement(
            &q1(),
            "omavero",
            "archive/vero/2026-q1-replacement.pdf",
            Some("archive/vero/2026-q1-status.pdf"),
        )
        .unwrap_err();
    assert!(refused.to_string().contains(settle), "{refused}");
    assert!(!refused.to_string().contains("--replacement"), "{refused}");
    assert_eq!(
        Ledger::open(home.path())
            .unwrap()
            .vat_filings(&q1())
            .unwrap(),
        before,
        "refusal recorded nothing"
    );

    // The printed command run without replacing its placeholder settles nothing.
    let refused = engine
        .complete_manual_vat(
            &q1(),
            "omavero",
            "archive/vero/2026-q1.pdf",
            Some("<evidence-of-authority-status>"),
        )
        .unwrap_err();
    assert!(
        refused.to_string().contains("is a placeholder"),
        "{refused}"
    );
    assert_eq!(
        status_with(&engine, home.path(), vec![]).unwrap().status,
        FileVatFilingStatus::OutcomeUnknown
    );

    let settle_again = || {
        serde_json::to_value(
            engine
                .complete_manual_vat(
                    &q1(),
                    "omavero",
                    "archive/vero/2026-q1.pdf",
                    Some("archive/vero/2026-q1-status.pdf"),
                )
                .unwrap(),
        )
        .unwrap()["outcome"]
            .clone()
    };
    assert_eq!(settle_again(), "settled");
    assert_eq!(settle_again(), "already_recorded");
    let after = Ledger::open(home.path())
        .unwrap()
        .vat_filings(&q1())
        .unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after, before, "the recorded filing was not rewritten");
    let evidence: String =
        rusqlite::Connection::open(home.path().join("integration/outbox/outbox.db"))
            .unwrap()
            .query_row(
                "SELECT evidence_ref FROM outbox_resolutions
             WHERE service = ?1 AND effect_key = ?2 AND through_attempt = 1",
                rusqlite::params![SVC_VERO_FILE_VAT_RETURN, "submit-filing:2026-Q1"],
                |row| row.get(0),
            )
            .unwrap();
    assert_eq!(evidence, "archive/vero/2026-q1-status.pdf");
    let settled = status_with(&engine, home.path(), vec![]).unwrap();
    assert_eq!(settled.status, FileVatFilingStatus::FiledWithoutReceipt);
    assert!(settled.next_command.is_none());
    assert_eq!(filing_attempts(home.path()), 1, "nothing was sent");

    // A genuine replacement works once the slot is settled.
    engine
        .complete_manual_vat_replacement(
            &q1(),
            "omavero",
            "archive/vero/2026-q1-replacement.pdf",
            Some("archive/vero/2026-q1-replacement-status.pdf"),
        )
        .unwrap();
    assert_eq!(
        Ledger::open(home.path())
            .unwrap()
            .vat_filings(&q1())
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn a_legacy_reconciled_filing_settles_on_a_second_reconcile_without_sending() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = run_with_unknown_outcome(&engine, home.path());
    let adopted = reconcile_at(
        &engine,
        home.path(),
        &run1,
        "2026-11-20 10:00",
        processed_return(home.path(), &run1),
    )
    .unwrap();
    assert_eq!(adopted.outcome, FileVatReconcileOutcome::Adopted);
    // The filing landed, but a home from before the fence has no outbox resolution.
    rusqlite::Connection::open(home.path().join("integration/outbox/outbox.db"))
        .unwrap()
        .execute_batch("DROP TABLE outbox_resolutions")
        .unwrap();

    let reported = status_with(&engine, home.path(), vec![]).unwrap();
    assert_eq!(reported.status, FileVatFilingStatus::OutcomeUnknown);
    assert_eq!(
        reported.next_command,
        Some(format!("aggountant file-vat reconcile --run-id {run1}"))
    );
    let again = engine
        .reconcile_file_vat(
            &run1,
            &broker_with_filed(home.path(), vec![], vec![], vec![], vec![]),
        )
        .unwrap();
    assert_eq!(again.outcome, FileVatReconcileOutcome::Adopted);
    assert_eq!(filing_attempts(home.path()), 1, "nothing was sent");
    assert_eq!(
        status_with(&engine, home.path(), vec![]).unwrap().status,
        FileVatFilingStatus::FiledWithoutReceipt
    );
}

#[test]
fn stale_absence_evidence_does_not_release_a_third_send_after_a_retry_times_out() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = run_with_unknown_outcome(&engine, home.path());
    reconcile_at(&engine, home.path(), &run1, "2026-11-20 10:00", not_found()).unwrap();
    reconcile_at(&engine, home.path(), &run1, "2026-11-23 10:00", not_found()).unwrap();

    // The confirmed absence allowed Run 2 to retry; the retry timed out too.
    let retrying = broker_with(
        home.path(),
        verotili_ok(),
        vec![Err(TransportError::Timeout)],
        vec![],
    );
    let run2 = engine
        .start_file_vat(&input(), &retrying, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let parked = engine
        .answer_file_vat(&run2, "ApproveFiling", "approve", &retrying)
        .unwrap();
    assert_eq!(parked.status, RunStatus::NeedsAttention);
    assert_eq!(filing_attempts(home.path()), 2);

    // One fresh "not found" answer must not use Run 1's old evidence to permit a
    // third send while Run 2's retry is still uncertain.
    let answer =
        reconcile_at(&engine, home.path(), &run2, "2026-11-24 10:00", not_found()).unwrap();
    assert_eq!(answer.outcome, FileVatReconcileOutcome::NotFound);
    let refused = engine
        .start_file_vat(
            &input(),
            &broker_that_would_file(home.path()),
            &PolicySet::default(),
        )
        .unwrap_err();
    assert_eq!(refused.error_code(), "VAT_FILING_UNRESOLVED");
    assert_eq!(filing_attempts(home.path()), 2);
}

#[test]
fn a_found_return_is_adopted_and_nothing_is_sent() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = run_with_unknown_outcome(&engine, home.path());
    let state_path = home
        .path()
        .join("process/runs")
        .join(&run1)
        .join("file_vat_state.json");
    let state: Value = serde_json::from_slice(&std::fs::read(state_path).unwrap()).unwrap();
    let request: Value =
        serde_json::from_str(state["filing_body"]["request_bytes"].as_str().unwrap()).unwrap();
    let details = &request["VATDetails"];
    let processed = ok(
        200,
        json!({
            "Status": "Processed",
            "SubmittedDate": "2099-01-01",
            "VATOnDomesticSales": details["VATOnDomesticSalesByTaxRate"],
            "VATOnPurchasesAndImports": details["VATOnPurchasesAndImports"],
            "DeductibleTax": {"DeductibleVAT": details["DeductibleVAT"]},
            "SalesPurchasesImports": details["SalesPurchasesImports"],
        }),
    );
    // A "not found" first does not stand in the way of a later adoption.
    reconcile_at(&engine, home.path(), &run1, "2026-11-20 10:00", not_found()).unwrap();
    let adopted = reconcile_at(&engine, home.path(), &run1, "2026-11-20 14:00", processed).unwrap();
    assert_eq!(adopted.outcome, FileVatReconcileOutcome::Adopted);
    assert_eq!(
        effect_status(&adopted.run, "submit-filing"),
        EffectStatus::Succeeded
    );
    assert!(q1_filed(home.path()));
    // Adopted from the authority's processed return: accepted, but no receipt.
    assert_eq!(
        filing_outcome(&adopted.run),
        Some(AuthorityOutcome::Accepted {
            receipt: None,
            next_command: Some("aggountant file-vat status --period 2026-Q1".into()),
        })
    );
    assert_eq!(filing_attempts(home.path()), 1);
    assert!(engine
        .start_file_vat(
            &input(),
            &broker_that_would_file(home.path()),
            &PolicySet::default()
        )
        .is_err());
    assert_eq!(filing_attempts(home.path()), 1);
}

#[test]
fn a_failed_or_unreadable_read_records_nothing() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = run_with_unknown_outcome(&engine, home.path());
    reconcile_at(&engine, home.path(), &run1, "2026-11-20 10:00", not_found()).unwrap();
    for failed in [
        Err(TransportError::Timeout),
        ok(500, json!({"ErrorCode": "TEMPORARY"})),
        ok(200, json!(["not", "an", "object"])),
    ] {
        assert!(reconcile_at(&engine, home.path(), &run1, "2026-11-23 09:00", failed).is_err());
    }
    let checks = engine
        .journal(&run1)
        .unwrap()
        .into_iter()
        .filter(|event| {
            matches!(
                &event.payload,
                aggountant_process::EventPayload::EffectSucceeded { effect_key, .. }
                    if effect_key.starts_with("authority-check:")
            )
        })
        .count();
    assert_eq!(checks, 1);
    assert_eq!(
        engine.show(&run1).unwrap().status,
        RunStatus::NeedsAttention
    );
    // An answer that is neither the return nor "not found" starts the count over.
    let other = reconcile_at(
        &engine,
        home.path(),
        &run1,
        "2026-11-23 10:00",
        ok(200, json!({"Status": "Being Processed"})),
    )
    .unwrap();
    assert_eq!(other.outcome, FileVatReconcileOutcome::Unresolved);
    let again = reconcile_at(&engine, home.path(), &run1, "2026-11-24 10:00", not_found()).unwrap();
    assert_eq!(again.outcome, FileVatReconcileOutcome::NotFound);
    assert_eq!(filing_attempts(home.path()), 1);
}

/// A processed return whose amounts differ is not adopted, and reconcile names
/// the amounts. The same answer with the approved amounts, shaped as the schema
/// returns it (every amount present, zeros included), is adopted.
#[test]
fn reconcile_names_differing_amounts_and_adopts_a_schema_shaped_match() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = run_with_unknown_outcome(&engine, home.path());
    let answer = |high: &str| {
        json!({
            "Status": "Processed",
            "SubmittedDate": "2099-01-01",
            "VATOnDomesticSales": {"HighVATRate": high, "MediumVATRate": 0.0, "LowVATRate": 0.0},
            "VATOnPurchasesAndImports": {
                "GoodsFromEUMemberStates": 0.0, "ServicesFromEUMemberStates": 0.0,
                "ImportOfGoodsOutsideEU": 0.0, "ConstructionServicesAndScrapMetal": 0.0
            },
            "DeductibleTax": {"DeductibleVAT": 1020.0},
            "TaxPayableOrNegativeTaxThatQualifiesForRefund": 1530.0,
            "SalesPurchasesImports": {"ZeroVATRateTurnover": 0.0}
        })
    };
    let differs = reconcile_at(
        &engine,
        home.path(),
        &run1,
        "2026-11-20 10:00",
        ok(200, answer("2500.00")),
    )
    .unwrap();
    assert_eq!(differs.outcome, FileVatReconcileOutcome::Unresolved);
    assert_eq!(
        serde_json::to_value(&differs.differences).unwrap(),
        json!([{"field": "VATOnDomesticSalesByTaxRate.HighVATRate", "code": "301",
                "approved": 2550, "authority": 2500}])
    );
    assert!(
        differs
            .message
            .contains("301 VATOnDomesticSalesByTaxRate.HighVATRate: approved 2550, authority 2500"),
        "{}",
        differs.message
    );

    let adopted = reconcile_at(
        &engine,
        home.path(),
        &run1,
        "2026-11-20 14:00",
        ok(200, answer("2550")),
    )
    .unwrap();
    assert_eq!(
        adopted.outcome,
        FileVatReconcileOutcome::Adopted,
        "{}",
        adopted.message
    );
    assert!(adopted.differences.is_empty());
    assert_eq!(filing_attempts(home.path()), 1);
}

// --- An interrupted filing: ask the authority, then adopt or start over -------

/// Run 1 approves Q1 and stops at `seam` while sending, the FileVATReturn answering
/// with `submit`.
fn interrupted_run(
    engine: &ProcessEngine,
    home: &std::path::Path,
    seam: Seam,
    submit: Steps,
) -> String {
    let broker = broker_with(home, verotili_ok(), submit, vec![]);
    let run_id = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let crashed = engine
        .answer_file_vat_seam(&run_id, "ApproveFiling", "approve", &broker, seam)
        .unwrap();
    assert_eq!(
        effect_status(&crashed, "submit-filing"),
        EffectStatus::Executing
    );
    run_id
}

/// `file-vat status` for Q1 with GetFiledVATReturn answering `filed`. No submit
/// step is scripted, so a FileVATReturn request would show as an extra attempt.
fn status_with(
    engine: &ProcessEngine,
    home: &std::path::Path,
    filed: Steps,
) -> Result<FileVatStatus, aggountant_process::ProcessError> {
    let journal_len: usize = engine
        .list()
        .unwrap()
        .iter()
        .map(|run| engine.journal(run).unwrap().len())
        .sum();
    let attempts = filing_attempts(home);
    let result = match engine.file_vat_status_plan(&q1()).unwrap() {
        FileVatStatusPlan::Answered(status) => Ok(status),
        FileVatStatusPlan::Query(query) => {
            let broker = broker_with_filed(home, vec![], vec![], filed, vec![]);
            engine.query_file_vat_status(&query, &broker)
        }
    };
    let after: usize = engine
        .list()
        .unwrap()
        .iter()
        .map(|run| engine.journal(run).unwrap().len())
        .sum();
    assert_eq!(after, journal_len, "status records nothing");
    assert_eq!(filing_attempts(home), attempts, "status sends no filing");
    result
}

fn refuses_a_new_run(engine: &ProcessEngine, home: &std::path::Path) {
    let refused = engine
        .start_file_vat(
            &input(),
            &broker_that_would_file(home),
            &PolicySet::default(),
        )
        .unwrap_err();
    assert_eq!(refused.error_code(), "VAT_FILING_UNRESOLVED", "{refused}");
    assert!(
        refused
            .to_string()
            .contains("file-vat status --period 2026-Q1"),
        "{refused}"
    );
}

/// Run 2 starts and files Q1; returns the period's FileVATReturn attempts.
fn new_run_files(engine: &ProcessEngine, home: &std::path::Path) -> usize {
    let broker = broker_that_would_file(home);
    let run2 = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    engine
        .answer_file_vat(&run2, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert!(q1_filed(home));
    filing_attempts(home)
}

fn processed_return(home: &std::path::Path, run_id: &str) -> Result<RawResponse, TransportError> {
    let state_path = home
        .join("process/runs")
        .join(run_id)
        .join("file_vat_state.json");
    let state: Value = serde_json::from_slice(&std::fs::read(state_path).unwrap()).unwrap();
    let request: Value =
        serde_json::from_str(state["filing_body"]["request_bytes"].as_str().unwrap()).unwrap();
    let details = &request["VATDetails"];
    ok(
        200,
        json!({
            "Status": "Processed",
            "SubmittedDate": "2099-01-01",
            "VATOnDomesticSales": details["VATOnDomesticSalesByTaxRate"],
            "VATOnPurchasesAndImports": details["VATOnPurchasesAndImports"],
            "DeductibleTax": {"DeductibleVAT": details["DeductibleVAT"]},
            "SalesPurchasesImports": details["SalesPurchasesImports"],
        }),
    )
}

#[test]
fn an_interrupted_filing_with_a_receipt_is_adopted_without_any_request() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = interrupted_run(
        &engine,
        home.path(),
        Seam::CrashAfterFilingBrokerSuccess,
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
    );
    refuses_a_new_run(&engine, home.path());

    // The receipt in the outbox settles it; the authority is not even asked.
    let reported = status_with(&engine, home.path(), vec![]).unwrap();
    assert_eq!(reported.status, FileVatFilingStatus::InterruptedFiled);
    assert!(!reported.authority_checked);
    assert_eq!(reported.receipt.unwrap().unique_identifier, "VERO-R1");
    let reconcile = format!("aggountant file-vat reconcile --run-id {run1}");
    assert_eq!(reported.next_command.as_deref(), Some(reconcile.as_str()));

    // No GetFiledVATReturn step and no FileVATReturn step is scripted.
    let adopted = engine
        .reconcile_file_vat(
            &run1,
            &broker_with_filed(home.path(), vec![], vec![], vec![], vec![]),
        )
        .unwrap();
    assert_eq!(adopted.outcome, FileVatReconcileOutcome::Adopted);
    assert!(adopted.authority_checks.is_empty());
    assert_eq!(
        effect_status(&adopted.run, "submit-filing"),
        EffectStatus::Succeeded
    );
    assert_eq!(
        adopted.run.status,
        RunStatus::AwaitingGate,
        "the payment gate opens"
    );
    let receipt = Ledger::open(home.path())
        .unwrap()
        .vat_filing_receipt(&q1())
        .unwrap()
        .unwrap();
    assert_eq!(receipt.unique_identifier, "VERO-R1");
    assert_eq!(filing_attempts(home.path()), 1);
    assert!(Ledger::open(home.path()).unwrap().verify().unwrap().ok);
    let reported = status_with(&engine, home.path(), vec![not_found()]).unwrap();
    assert_eq!(reported.status, FileVatFilingStatus::Received);
}

#[test]
fn an_interrupted_filing_the_authority_shows_processed_is_adopted() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = interrupted_run(
        &engine,
        home.path(),
        Seam::CrashAfterFilingDispatch,
        vec![Err(TransportError::Timeout)],
    );
    let processed = || processed_return(home.path(), &run1);
    let reported = status_with(&engine, home.path(), vec![processed()]).unwrap();
    assert_eq!(reported.status, FileVatFilingStatus::InterruptedFiled);
    assert!(reported.authority_checked);
    assert_eq!(reported.remote_status.as_deref(), Some("Processed"));

    let adopted =
        reconcile_at(&engine, home.path(), &run1, "2026-11-20 10:00", processed()).unwrap();
    assert_eq!(adopted.outcome, FileVatReconcileOutcome::Adopted);
    assert!(q1_filed(home.path()));
    assert_eq!(filing_attempts(home.path()), 1);
}

#[test]
fn an_interrupted_filing_that_never_left_is_closed_on_one_not_found_and_run_2_files_once() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = interrupted_run(
        &engine,
        home.path(),
        Seam::CrashBeforeFilingDispatch,
        vec![],
    );
    assert_eq!(filing_attempts(home.path()), 0);
    refuses_a_new_run(&engine, home.path());

    let reported = status_with(&engine, home.path(), vec![not_found()]).unwrap();
    assert_eq!(reported.status, FileVatFilingStatus::InterruptedNotFiled);
    assert!(reported.authority_checked);
    assert_eq!(reported.remote_status.as_deref(), Some("Missing"));
    assert_eq!(
        reported.next_command,
        Some(format!("aggountant file-vat reconcile --run-id {run1}"))
    );

    let closed =
        reconcile_at(&engine, home.path(), &run1, "2026-11-20 10:00", not_found()).unwrap();
    assert_eq!(closed.outcome, FileVatReconcileOutcome::ClosedNotFiled);
    assert_eq!(closed.run.status, RunStatus::Completed);
    assert_eq!(
        effect_status(&closed.run, "submit-filing"),
        EffectStatus::Skipped
    );
    assert_eq!(closed.authority_checks.len(), 1, "the evidence is recorded");
    assert!(engine.journal(&run1).unwrap().iter().any(|event| matches!(
        &event.payload,
        aggountant_process::EventPayload::EffectSkipped { effect_key, reason }
            if effect_key == "submit-filing" && reason.starts_with("NOT_FILED")
    )));

    assert_eq!(new_run_files(&engine, home.path()), 1, "Run 2 files once");
}

#[test]
fn an_interrupted_request_that_may_have_arrived_needs_two_not_found_answers() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = interrupted_run(
        &engine,
        home.path(),
        Seam::CrashAfterFilingDispatch,
        vec![Err(TransportError::Timeout)],
    );
    assert_eq!(filing_attempts(home.path()), 1);

    let reported = status_with(&engine, home.path(), vec![not_found()]).unwrap();
    assert_eq!(reported.status, FileVatFilingStatus::FilingInterrupted);
    assert_eq!(reported.remote_status.as_deref(), Some("Missing"));
    assert!(
        reported.message.contains("bank day"),
        "{}",
        reported.message
    );

    let first = reconcile_at(&engine, home.path(), &run1, "2026-11-20 10:00", not_found()).unwrap();
    assert_eq!(first.outcome, FileVatReconcileOutcome::NotFound);
    refuses_a_new_run(&engine, home.path());
    let closed =
        reconcile_at(&engine, home.path(), &run1, "2026-11-23 10:00", not_found()).unwrap();
    assert_eq!(closed.outcome, FileVatReconcileOutcome::ClosedNotFiled);

    assert_eq!(
        new_run_files(&engine, home.path()),
        2,
        "Run 1's timeout and Run 2's filing"
    );
}

#[test]
fn a_failed_read_about_an_interrupted_filing_changes_nothing() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = interrupted_run(
        &engine,
        home.path(),
        Seam::CrashBeforeFilingDispatch,
        vec![],
    );
    for failed in [
        || Err(TransportError::Timeout),
        || ok(500, json!({"ErrorCode": "TEMPORARY"})),
        || ok(200, json!(["not", "an", "object"])),
    ] {
        let error =
            status_with(&engine, home.path(), vec![failed(), failed(), failed()]).unwrap_err();
        assert_eq!(error.error_code(), "VAT_STATUS_UNKNOWN", "{error}");
        assert!(error.to_string().contains("do not file again"), "{error}");
        let before = engine.journal(&run1).unwrap().len();
        assert!(reconcile_at(&engine, home.path(), &run1, "2026-11-20 10:00", failed()).is_err());
        assert_eq!(engine.journal(&run1).unwrap().len(), before);
    }
    assert_eq!(
        effect_status(&engine.show(&run1).unwrap(), "submit-filing"),
        EffectStatus::Executing
    );
    refuses_a_new_run(&engine, home.path());
    assert_eq!(filing_attempts(home.path()), 0);
}

#[test]
fn an_interrupted_request_is_judged_by_the_outbox_answer_it_left() {
    for (answer, expected) in [
        // A structured 400 is a refusal: nothing was accepted.
        (
            ok(
                400,
                json!({"ErrorCode": "INVALID", "ErrorText": "bad field"}),
            ),
            FileVatFilingStatus::InterruptedNotFiled,
        ),
        // A MALFORMED answer counts as possibly accepted, as in a journalled rejection.
        (
            ok(400, json!("not structured")),
            FileVatFilingStatus::FilingInterrupted,
        ),
    ] {
        let home = sealed_home();
        let engine = ProcessEngine::open(home.path());
        interrupted_run(
            &engine,
            home.path(),
            Seam::CrashAfterFilingDispatch,
            vec![answer],
        );
        let reported = status_with(&engine, home.path(), vec![not_found()]).unwrap();
        assert_eq!(reported.status, expected, "{}", reported.message);
    }
}

#[test]
fn an_earlier_unknown_attempt_keeps_an_interrupted_run_from_closing_on_one_answer() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = run_with_unknown_outcome(&engine, home.path());
    reconcile_at(&engine, home.path(), &run1, "2026-11-20 10:00", not_found()).unwrap();
    reconcile_at(&engine, home.path(), &run1, "2026-11-23 10:00", not_found()).unwrap();
    // Run 2 stops before it sends anything; Run 1's attempt still may have arrived,
    // and attempts are not told apart by the clock.
    interrupted_run(
        &engine,
        home.path(),
        Seam::CrashBeforeFilingDispatch,
        vec![],
    );
    let reported = status_with(&engine, home.path(), vec![not_found()]).unwrap();
    assert_eq!(reported.status, FileVatFilingStatus::FilingInterrupted);
}

#[test]
fn a_manual_filing_after_an_interruption_closes_the_run_without_claiming_it() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = interrupted_run(
        &engine,
        home.path(),
        Seam::CrashBeforeFilingDispatch,
        vec![],
    );
    // The authority shows the approved values processed, but Run 1 sent nothing:
    // the return was filed some other way and is not Run 1's to record.
    let processed = || processed_return(home.path(), &run1);
    let reported = status_with(&engine, home.path(), vec![processed()]).unwrap();
    assert_eq!(reported.status, FileVatFilingStatus::FilingInterrupted);
    assert!(reported.next_command.is_none());
    assert!(
        reported.message.contains("complete-manual"),
        "{}",
        reported.message
    );
    let unresolved =
        reconcile_at(&engine, home.path(), &run1, "2026-11-20 10:00", processed()).unwrap();
    assert_eq!(unresolved.outcome, FileVatReconcileOutcome::Unresolved);
    assert!(!q1_filed(home.path()));
    refuses_a_new_run(&engine, home.path());

    engine
        .complete_manual_vat(
            &q1(),
            "omavero",
            "archive/vero/q1.pdf",
            Some("omavero-status-q1"),
        )
        .unwrap();
    let reported = status_with(&engine, home.path(), vec![]).unwrap();
    assert_eq!(reported.status, FileVatFilingStatus::FiledWithoutReceipt);
    assert_eq!(
        reported.next_command,
        Some(format!("aggountant file-vat reconcile --run-id {run1}"))
    );

    let closed = engine
        .reconcile_file_vat(
            &run1,
            &broker_with_filed(home.path(), vec![], vec![], vec![], vec![]),
        )
        .unwrap();
    assert_eq!(closed.outcome, FileVatReconcileOutcome::Superseded);
    assert_eq!(closed.run.status, RunStatus::Completed);
    assert_eq!(
        effect_status(&closed.run, "submit-filing"),
        EffectStatus::Skipped
    );
    assert!(closed
        .run
        .gates
        .iter()
        .all(|gate| gate.gate_id != "ApprovePayment"));
    assert_eq!(filing_attempts(home.path()), 0);
}

#[test]
fn an_interrupted_run_after_the_fiscal_commit_catches_up_through_reconcile() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run1 = interrupted_run(
        &engine,
        home.path(),
        Seam::CrashAfterFilingFiscalCommit,
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
    );
    let reported = status_with(&engine, home.path(), vec![not_found()]).unwrap();
    assert_eq!(reported.status, FileVatFilingStatus::Received);
    assert_eq!(
        reported.next_command,
        Some(format!("aggountant file-vat reconcile --run-id {run1}"))
    );
    let adopted = engine
        .reconcile_file_vat(
            &run1,
            &broker_with_filed(home.path(), vec![], vec![], vec![], vec![]),
        )
        .unwrap();
    assert_eq!(adopted.outcome, FileVatReconcileOutcome::Adopted);
    assert_eq!(adopted.run.status, RunStatus::AwaitingGate);
    assert_eq!(filing_attempts(home.path()), 1);
    let reported = status_with(&engine, home.path(), vec![not_found()]).unwrap();
    assert!(reported.next_command.is_none());
}

#[test]
fn reconciliation_repairs_the_fence_after_the_reconciled_fiscal_commit() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let run_id = run_with_unknown_outcome(&engine, home.path());
    let state: Value = serde_json::from_slice(
        &std::fs::read(
            home.path()
                .join("process/runs")
                .join(&run_id)
                .join("file_vat_state.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let ledger = Ledger::open(home.path()).unwrap();
    let auth = ledger.acquire_filing_authority(&q1(), &run_id).unwrap();
    // Simulate reconciliation matching the return remotely and crashing immediately
    // after the fiscal write, before it could settle the outbox or the Run.
    ledger
        .file_vat(
            &q1(),
            &auth,
            state["filing_sent_hash"].as_str().unwrap(),
            "test",
        )
        .unwrap();
    let reported = status_with(&engine, home.path(), vec![]).unwrap();
    assert_eq!(
        reported.next_command,
        Some(format!("aggountant file-vat reconcile --run-id {run_id}"))
    );
    let adopted = engine
        .reconcile_file_vat(
            &run_id,
            &broker_with_filed(home.path(), vec![], vec![], vec![], vec![]),
        )
        .unwrap();
    assert_eq!(adopted.outcome, FileVatReconcileOutcome::Adopted);
    assert_eq!(filing_attempts(home.path()), 1);
    assert_eq!(
        status_with(&engine, home.path(), vec![]).unwrap().status,
        FileVatFilingStatus::FiledWithoutReceipt
    );
}

#[test]
fn failed_remote_period_preflight_does_not_claim_local_filing_authority() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let unavailable = broker_with(
        home.path(),
        vec![ok(500, json!({"ErrorCode":"TEMPORARY"}))],
        vec![],
        vec![],
    );
    assert!(engine
        .start_file_vat(&input(), &unavailable, &PolicySet::default())
        .is_err());

    let available = broker_with(home.path(), verotili_ok(), vec![], vec![]);
    let start = engine
        .start_file_vat(&input(), &available, &PolicySet::default())
        .unwrap();
    assert_eq!(start.run.status, RunStatus::AwaitingGate);
}

/// The single Run a failed `start_file_vat` left behind, and its reconcile
/// effect's journalled rejection code.
fn only_run_and_reconcile_rejection(engine: &ProcessEngine) -> (String, Option<String>) {
    let runs = engine.list().unwrap();
    assert_eq!(runs.len(), 1, "exactly one Run was created: {runs:?}");
    let run_id = runs[0].clone();
    let code = engine
        .journal(&run_id)
        .unwrap()
        .into_iter()
        .rev()
        .find_map(|event| match event.payload {
            aggountant_process::EventPayload::EffectRejected {
                effect_key,
                error_code,
            } if effect_key == "reconcile" => Some(error_code),
            _ => None,
        });
    (run_id, code)
}

#[test]
fn a_failed_period_read_ends_the_run_not_filed() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let unavailable = broker_with(
        home.path(),
        vec![Err(TransportError::Timeout)],
        vec![],
        vec![],
    );
    let err = engine
        .start_file_vat(&input(), &unavailable, &PolicySet::default())
        .unwrap_err();

    let (run_id, code) = only_run_and_reconcile_rejection(&engine);
    assert!(
        err.to_string().contains(&run_id),
        "error names the Run: {err}"
    );
    assert!(err.to_string().contains("was not filed"), "{err}");
    let view = engine.show(&run_id).unwrap();
    assert_eq!(view.status, RunStatus::NotFiled);
    assert_eq!(effect_status(&view, "reconcile"), EffectStatus::Rejected);
    assert_eq!(effect_status(&view, "submit-filing"), EffectStatus::Planned);
    assert_eq!(code.as_deref(), Some("FETCH_FAILED"));
    // The code stays on the Run's own view, not only in the journal.
    let reconcile = view.effects.iter().find(|e| e.key == "reconcile").unwrap();
    assert_eq!(reconcile.error_code.as_deref(), Some("FETCH_FAILED"));
    assert_no_filing_attempt(&unavailable);

    // The Run blocks nothing: `file-vat status` says the period is not filed, and
    // the corrected retry starts and reaches the approval.
    match engine.file_vat_status_plan(&q1()).unwrap() {
        FileVatStatusPlan::Answered(status) => {
            assert_eq!(status.status, FileVatFilingStatus::NotFiled)
        }
        FileVatStatusPlan::Query(_) => panic!("a Run that sent nothing needs no query"),
    }
    let broker = broker_with(home.path(), verotili_ok(), vec![], vec![]);
    let retry = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    assert_eq!(retry.run.status, RunStatus::AwaitingGate);
    // `run resume` leaves the finished Run as it is.
    let events = engine.journal(&run_id).unwrap().len();
    assert_eq!(engine.resume(&run_id).unwrap().status, RunStatus::NotFiled);
    assert_eq!(engine.journal(&run_id).unwrap().len(), events);
}

#[test]
fn a_period_the_authority_will_not_accept_ends_the_run_not_filed() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let filed = vec![ok(
        200,
        json!({"FilingPeriod":[{
            "Period":"2026-03-31", "Frequency":"VATQTR",
            "StartDate":"2026-01-01", "EndDate":"2026-03-31",
            "Status":"Filed", "CustomsComparisonDataOnImportsOfGoods":0,
            "DueDate":"2026-05-12"
        }]}),
    )];
    let broker = broker_with(home.path(), filed, vec![], vec![]);
    let err = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap_err();
    assert!(
        err.to_string().contains("VERO_VAT_PERIOD_NOT_FILEABLE"),
        "{err}"
    );

    let (run_id, code) = only_run_and_reconcile_rejection(&engine);
    assert_eq!(engine.show(&run_id).unwrap().status, RunStatus::NotFiled);
    assert_eq!(code.as_deref(), Some("VERO_VAT_PERIOD_NOT_FILEABLE"));
    assert_no_filing_attempt(&broker);
}

// --- M3: preview-gate binds approval to the sent bytes ----------------------

#[test]
fn tampering_the_payload_after_binding_is_refused() {
    for tamper_remote_period in [false, true] {
        let home = sealed_home();
        let engine = ProcessEngine::open(home.path());
        let broker = broker_with(
            home.path(),
            verotili_ok(),
            vec![ok(200, json!({"receipt": "R1"}))],
            vec![ok(200, json!({"receipt": "PMT"}))],
        );
        let start = engine
            .start_file_vat(&input(), &broker, &PolicySet::default())
            .unwrap();
        let run_id = start.run.run_id.clone();

        let state_path = home
            .path()
            .join("process")
            .join("runs")
            .join(&run_id)
            .join("file_vat_state.json");
        let mut state: Value =
            serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
        if tamper_remote_period {
            state["vero_period"]["DueDate"] = json!("2099-01-01");
        } else {
            state["filing_body"]["request_bytes"] = json!("{}");
        }
        std::fs::write(&state_path, serde_json::to_vec(&state).unwrap()).unwrap();

        // Approval binds both exact filing bytes and the authority preflight snapshot.
        let err = engine
            .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
            .unwrap_err();
        assert_eq!(err.error_code(), "JOURNAL_CORRUPT");
        assert!(
            !Ledger::open(home.path())
                .unwrap()
                .period_view(&q1())
                .unwrap()
                .vat_filed
        );
    }
}

// --- M3: payment net-invariant ---------------------------------------------

#[test]
fn payment_amount_must_equal_reconciled_required() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "R1"}))],
        vec![ok(200, json!({"receipt": "PMT"}))],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let run_id = start.run.run_id.clone();
    engine
        .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
        .unwrap();

    // Tamper only the payment amount (not the bound sent_hash check target) — the
    // net-invariant guard must catch a mismatch vs. bank_payment_required. To reach
    // the invariant we must keep the sent_hash binding consistent, so we tamper the
    // stored `bank_payment_required` to a different figure than the payment body.
    let state_path = home
        .path()
        .join("process")
        .join("runs")
        .join(&run_id)
        .join("file_vat_state.json");
    let mut state: Value = serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
    state["bank_payment_required"] = json!("1.00");
    std::fs::write(&state_path, serde_json::to_vec(&state).unwrap()).unwrap();

    let err = engine
        .answer_file_vat(&run_id, "ApprovePayment", "approve", &broker)
        .unwrap_err();
    assert_eq!(err.error_code(), "INVALID_ANSWER");
    assert!(err.to_string().contains("bank_payment_required"));
}

// --- Precondition -----------------------------------------------------------

#[test]
fn file_vat_requires_a_sealed_period() {
    let home = tempfile::tempdir().unwrap();
    Ledger::init(home.path()).unwrap();
    store_vat_reference(home.path());
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(home.path(), verotili_ok(), vec![], vec![]);
    let err = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "PERIOD_NOT_SEALED");
}

// --- M3 hardening: retry cannot bypass approval or send tampered bytes ------

#[test]
fn retry_before_approval_is_refused() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "R"}))],
        vec![],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    // The filing gate is open but NOT approved — a retry must not dispatch.
    let err = engine
        .retry_file_vat_submit(&start.run.run_id, "submit-filing", &broker)
        .unwrap_err();
    // Either the effect is not parked for retry, or the gate is not approved.
    assert!(
        matches!(err.error_code(), "INVALID_ANSWER" | "GATE_NOT_OPEN"),
        "got {}",
        err.error_code()
    );
    assert!(
        !Ledger::open(home.path())
            .unwrap()
            .period_view(&q1())
            .unwrap()
            .vat_filed
    );
}

#[test]
fn retry_with_a_tampered_payload_is_refused() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    // Filing submit times out → parked NeedsAttention (gate already approved).
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![
            Err(TransportError::Timeout),
            ok(200, json!({"receipt": "R"})),
        ],
        vec![],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let run_id = start.run.run_id.clone();
    let parked = engine
        .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert_eq!(parked.status, RunStatus::NeedsAttention);

    // Tamper the persisted filing body, then retry — the binding recompute must catch
    // it and refuse to send unapproved bytes.
    let state_path = home
        .path()
        .join("process")
        .join("runs")
        .join(&run_id)
        .join("file_vat_state.json");
    let mut state: Value = serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
    state["filing_body"]["request_bytes"] = json!("{}");
    std::fs::write(&state_path, serde_json::to_vec(&state).unwrap()).unwrap();

    let err = engine
        .retry_file_vat_submit(&run_id, "submit-filing", &broker)
        .unwrap_err();
    assert_eq!(err.error_code(), "INVALID_ANSWER");
    assert!(
        !Ledger::open(home.path())
            .unwrap()
            .period_view(&q1())
            .unwrap()
            .vat_filed
    );
}

// --- M3 hardening: a refund files but sends no zero-value payment ------------

#[test]
fn refund_period_completes_after_filing_without_a_payment() {
    // Sales base 400 → 102,00 output; purchase base 2000 → 510,00 deductible
    // (both at 25,5 %). purchase_vat > sales_vat → net is a refund → bank 0.00.
    let home = sealed_home_with("400.00", "2000.00");
    let engine = ProcessEngine::open(home.path());
    let refund_input: FileVatInput = serde_json::from_value(json!({
        "period": "2026-Q1",
        "sales_vat": {"amount": "102.00", "currency": "EUR"},
        "purchase_vat": {"amount": "510.00", "currency": "EUR"},
        "business_id": "1572860-0",
        "contact_name": "Ada Operator",
        "contact_phone": "+358401234567",
        "payee_iban": "FI2112345600000785",
    }))
    .unwrap();
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
        vec![], // no payment adapter script needed — no payment is sent
    );
    let start = engine
        .start_file_vat(&refund_input, &broker, &PolicySet::default())
        .unwrap();
    assert_eq!(start.bank_payment_required, "0.00");
    // Approving the filing completes the Run — no ApprovePayment gate opens.
    let done = engine
        .answer_file_vat(&start.run.run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert!(done.gates.iter().all(|g| g.gate_id != "ApprovePayment"));
    assert!(
        Ledger::open(home.path())
            .unwrap()
            .period_view(&q1())
            .unwrap()
            .vat_filed
    );
}

// --- Reject path ------------------------------------------------------------

#[test]
fn rejecting_the_filing_gate_declines_without_filing() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(home.path(), verotili_ok(), vec![], vec![]);
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let after = engine
        .answer_file_vat(&start.run.run_id, "ApproveFiling", "reject", &broker)
        .unwrap();
    assert_eq!(after.status, RunStatus::Rejected);
    assert!(
        !Ledger::open(home.path())
            .unwrap()
            .period_view(&q1())
            .unwrap()
            .vat_filed
    );
}

// --- Accounting integrity: derived-vs-input VAT cross-check -----------------

#[test]
fn file_vat_refuses_figures_that_disagree_with_the_sealed_ledger() {
    // The sealed vouchers derive to 2550,00 / 1020,00, but the input claims a
    // (lower) 2000,00 / 900,00 — the cross-check must refuse to file unverified
    // figures, park NeedsAttention, and record the rejection. Nothing is filed.
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(home.path(), verotili_ok(), vec![], vec![]);
    let bad_input: FileVatInput = serde_json::from_value(json!({
        "period": "2026-Q1",
        "sales_vat": {"amount": "2000.00", "currency": "EUR"},
        "purchase_vat": {"amount": "900.00", "currency": "EUR"},
        "business_id": "1572860-0",
        "contact_name": "Ada Operator",
        "contact_phone": "+358401234567",
        "payee_iban": "FI2112345600000785",
    }))
    .unwrap();

    let err = engine
        .start_file_vat(&bad_input, &broker, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "VAT_FIGURES_MISMATCH");
    // The error names both the input and the derived figures.
    assert!(err.to_string().contains("2550.00"), "got {err}");
    assert!(err.to_string().contains("2000.00"), "got {err}");

    // Nothing was filed; the period is untouched and still verifies.
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(!ledger.period_view(&q1()).unwrap().vat_filed);
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn file_vat_accepts_figures_that_match_the_sealed_ledger() {
    // The mirror of the mismatch case: input == derived → the Run starts and
    // parks on the ApproveFiling gate exactly as before the cross-check existed.
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "R1"}))],
        vec![ok(200, json!({"receipt": "PMT"}))],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    assert_eq!(start.run.status, RunStatus::AwaitingGate);
    assert_eq!(start.run.gates[0].gate_id, "ApproveFiling");
}

// --- Resume: the S3 spike-notes gap (crash around the broker/fiscal seam) --------

#[test]
fn resume_adopts_fiscal_after_a_crash_between_commit_and_effectstate() {
    // The window the spike-notes flag: the fiscal `file_vat` COMMIT landed
    // (`vat_filed` set) but the process died before journalling `EffectSucceeded`.
    // `resume_file_vat` must adopt fiscal (fiscal wins) WITHOUT re-hitting the
    // authority — proven here by giving resume an *exhausted* broker (no scripted
    // steps left): if resume touched the network it would fail, but it does not.
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
        vec![ok(200, json!({"receipt": "PMT-1"}))],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let run_id = start.run.run_id.clone();

    // Approve the filing, but crash right after the fiscal COMMIT.
    let crashed = engine
        .answer_file_vat_seam(
            &run_id,
            "ApproveFiling",
            "approve",
            &broker,
            Seam::CrashAfterFilingFiscalCommit,
        )
        .unwrap();
    assert_eq!(
        effect_status(&crashed, "submit-filing"),
        EffectStatus::Executing,
        "process EffectState lags the fiscal COMMIT"
    );
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(
        ledger.period_view(&q1()).unwrap().vat_filed,
        "fiscal is authoritative: the filing IS recorded"
    );
    // No payment gate yet (crash was before the postcondition ran).
    assert!(crashed.gates.iter().all(|g| g.gate_id != "ApprovePayment"));

    // Resume with a fresh engine AND an authority that has no steps left to serve:
    // adopting fiscal must not require a network call.
    let no_network = broker_with(home.path(), vec![], vec![], vec![]);
    let resumed = ProcessEngine::open(home.path())
        .resume_file_vat(&run_id, &no_network)
        .unwrap();
    assert_eq!(
        effect_status(&resumed, "submit-filing"),
        EffectStatus::Succeeded
    );
    assert_eq!(resumed.status, RunStatus::AwaitingGate);
    assert_eq!(resumed.gates.last().unwrap().gate_id, "ApprovePayment");

    // The reconciled Run drives to a clean payment + completion (now with a broker).
    let done = ProcessEngine::open(home.path())
        .answer_file_vat(&run_id, "ApprovePayment", "approve", &broker)
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn resume_completes_a_delivered_but_uncommitted_filing() {
    // The other half of the seam: the authority accepted the return (the outbox holds
    // a terminal-success attempt) but the process died BEFORE the fiscal COMMIT — so
    // `vat_filed` is still false and the filing effect is stuck `Executing`. The
    // deliberate `retry` cannot help (it requires a *parked* Rejected effect), so
    // without resume the Run is wedged. Resume re-drives the idempotent submit: the
    // outbox replays the delivered attempt (no double filing) and the COMMIT completes.
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
        vec![ok(200, json!({"receipt": "PMT-1"}))],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let run_id = start.run.run_id.clone();

    let crashed = engine
        .answer_file_vat_seam(
            &run_id,
            "ApproveFiling",
            "approve",
            &broker,
            Seam::CrashAfterFilingBrokerSuccess,
        )
        .unwrap();
    assert_eq!(
        effect_status(&crashed, "submit-filing"),
        EffectStatus::Executing
    );
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(
        !ledger.period_view(&q1()).unwrap().vat_filed,
        "the fiscal COMMIT never happened"
    );

    // A deliberate retry is refused — the effect is Executing, not parked Rejected.
    let retry_err = engine
        .retry_file_vat_submit(&run_id, "submit-filing", &broker)
        .unwrap_err();
    assert_eq!(retry_err.error_code(), "INVALID_ANSWER");

    // Resume unwedges it: the outbox replays the delivered attempt (no extra network
    // step is consumed) and the fiscal COMMIT completes.
    let resumed = ProcessEngine::open(home.path())
        .resume_file_vat(&run_id, &broker)
        .unwrap();
    assert_eq!(
        effect_status(&resumed, "submit-filing"),
        EffectStatus::Succeeded
    );
    assert_eq!(resumed.status, RunStatus::AwaitingGate);
    assert_eq!(resumed.gates.last().unwrap().gate_id, "ApprovePayment");
    assert!(ledger.period_view(&q1()).unwrap().vat_filed);
    assert!(ledger.verify().unwrap().ok, "no double filing");
}

#[test]
fn resume_does_not_blindly_retry_a_parked_unknown_filing() {
    // M3 invariant: a genuine Unknown parks NeedsAttention and must NOT be
    // auto-re-dispatched — recovery from Unknown is the deliberate `retry`'s job.
    // resume must be a no-op on a parked (Rejected) filing effect, not a blind retry.
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        // First submit times out (Unknown → parked). The SECOND step is only reached
        // by a *deliberate* retry — resume must never consume it.
        vec![
            Err(TransportError::Timeout),
            ok(
                409,
                json!({"receipt": "VERO-RECOVERED", "idempotency_key": "file:2026-Q1"}),
            ),
        ],
        vec![ok(200, json!({"receipt": "PMT-1"}))],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let run_id = start.run.run_id.clone();

    let parked = engine
        .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert_eq!(parked.status, RunStatus::NeedsAttention);
    assert_eq!(
        effect_status(&parked, "submit-filing"),
        EffectStatus::Rejected
    );

    // Resume must leave the parked effect untouched (no re-dispatch, no fiscal filing).
    let resumed = ProcessEngine::open(home.path())
        .resume_file_vat(&run_id, &broker)
        .unwrap();
    assert_eq!(
        resumed.status,
        RunStatus::NeedsAttention,
        "resume must not un-park a genuine Unknown"
    );
    assert_eq!(
        effect_status(&resumed, "submit-filing"),
        EffectStatus::Rejected
    );
    assert!(
        !Ledger::open(home.path())
            .unwrap()
            .period_view(&q1())
            .unwrap()
            .vat_filed,
        "resume did not blindly file"
    );

    // A Vero filing retry remains forbidden; reconciliation is the only path.
    let error = engine
        .retry_file_vat_submit(&run_id, "submit-filing", &broker)
        .unwrap_err();
    assert_eq!(error.error_code(), "INVALID_ANSWER");
    assert!(
        !Ledger::open(home.path())
            .unwrap()
            .period_view(&q1())
            .unwrap()
            .vat_filed
    );
}

#[test]
fn resume_unwedges_a_crash_between_filing_success_and_postcondition() {
    // The wedge: filing EffectSucceeded is journalled but the process dies before
    // finish_filing_postcondition opens ApprovePayment — the Run is left `Running`
    // with no open gate, and neither the filing branch (already succeeded) nor the
    // payment branch (no gate) advances it. resume must converge the postcondition.
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
        vec![ok(200, json!({"receipt": "PMT-1"}))],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let run_id = start.run.run_id.clone();

    let crashed = engine
        .answer_file_vat_seam(
            &run_id,
            "ApproveFiling",
            "approve",
            &broker,
            Seam::CrashAfterFilingSuccess,
        )
        .unwrap();
    assert_eq!(
        effect_status(&crashed, "submit-filing"),
        EffectStatus::Succeeded
    );
    assert_eq!(crashed.status, RunStatus::Running, "wedged: no open gate");
    assert!(crashed.gates.iter().all(|g| g.gate_id != "ApprovePayment"));
    assert!(
        Ledger::open(home.path())
            .unwrap()
            .period_view(&q1())
            .unwrap()
            .vat_filed
    );

    // Resume converges the postcondition (no authority round-trip needed for the gate).
    let no_network = broker_with(home.path(), vec![], vec![], vec![]);
    let resumed = ProcessEngine::open(home.path())
        .resume_file_vat(&run_id, &no_network)
        .unwrap();
    assert_eq!(resumed.status, RunStatus::AwaitingGate);
    assert_eq!(resumed.gates.last().unwrap().gate_id, "ApprovePayment");

    // And it drives to a clean completion.
    let done = ProcessEngine::open(home.path())
        .answer_file_vat(&run_id, "ApprovePayment", "approve", &broker)
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert!(Ledger::open(home.path()).unwrap().verify().unwrap().ok);
}

#[test]
fn resume_does_not_blindly_retry_a_parked_unknown_payment() {
    // Same M3 guarantee on the payment leg: a payment Unknown parks NeedsAttention;
    // resume must not auto-re-submit it.
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
        vec![
            Err(TransportError::Timeout),
            ok(200, json!({"receipt": "PMT-RECOVERED"})),
        ],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let run_id = start.run.run_id.clone();
    engine
        .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    let parked = engine
        .answer_file_vat(&run_id, "ApprovePayment", "approve", &broker)
        .unwrap();
    assert_eq!(parked.status, RunStatus::NeedsAttention);
    assert_eq!(
        effect_status(&parked, "submit-payment"),
        EffectStatus::Rejected
    );

    let resumed = ProcessEngine::open(home.path())
        .resume_file_vat(&run_id, &broker)
        .unwrap();
    assert_eq!(resumed.status, RunStatus::NeedsAttention);
    assert_eq!(
        effect_status(&resumed, "submit-payment"),
        EffectStatus::Rejected
    );

    // Asking explicitly is not evidence that the bank did not receive it.
    let error = engine
        .retry_file_vat_submit(&run_id, "submit-payment", &broker)
        .unwrap_err();
    assert_eq!(error.error_code(), "OUTBOX_DISPATCH_BLOCKED");
    let entry = broker
        .outbox_entry(SVC_PANKKI_MAKSU, "submit-payment:2026-Q1")
        .unwrap()
        .unwrap();
    assert_eq!(entry.attempts.len(), 1);
}

#[test]
fn resume_completes_an_approved_but_crashed_payment() {
    // Payment approve-then-crash: the filing is done, the operator approved the
    // payment, but the process died before the payment submit ran. Resume re-drives it.
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
        vec![ok(200, json!({"receipt": "PMT-1"}))],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let run_id = start.run.run_id.clone();
    engine
        .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
        .unwrap();

    let crashed = engine
        .answer_file_vat_seam(
            &run_id,
            "ApprovePayment",
            "approve",
            &broker,
            Seam::CrashAfterGateAnswer,
        )
        .unwrap();
    assert_eq!(
        effect_status(&crashed, "submit-payment"),
        EffectStatus::Planned,
        "the payment submit never ran"
    );
    assert_eq!(crashed.status, RunStatus::Running, "wedged behind the gate");

    let resumed = ProcessEngine::open(home.path())
        .resume_file_vat(&run_id, &broker)
        .unwrap();
    assert_eq!(resumed.status, RunStatus::Completed);
    assert_eq!(
        effect_status(&resumed, "submit-payment"),
        EffectStatus::Succeeded
    );
    assert!(Ledger::open(home.path()).unwrap().verify().unwrap().ok);
}

#[test]
fn resume_is_idempotent_and_a_noop_on_a_settled_run() {
    // Resume must be safe to run repeatedly and a no-op once nothing is outstanding.
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
        vec![ok(200, json!({"receipt": "PMT-1"}))],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let run_id = start.run.run_id.clone();

    // Parked on the ApproveFiling gate (nothing approved yet): resume changes nothing.
    let a = engine.resume_file_vat(&run_id, &broker).unwrap();
    let b = engine.resume_file_vat(&run_id, &broker).unwrap();
    assert_eq!(a.status, RunStatus::AwaitingGate);
    assert_eq!(b.status, RunStatus::AwaitingGate);
    assert_eq!(a.gates.last().unwrap().gate_id, "ApproveFiling");

    // Drive to completion, then resume twice more — still a no-op, still Completed.
    engine
        .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    engine
        .answer_file_vat(&run_id, "ApprovePayment", "approve", &broker)
        .unwrap();
    let c = engine.resume_file_vat(&run_id, &broker).unwrap();
    let d = engine.resume_file_vat(&run_id, &broker).unwrap();
    assert_eq!(c.status, RunStatus::Completed);
    assert_eq!(d.status, RunStatus::Completed);
    assert!(Ledger::open(home.path()).unwrap().verify().unwrap().ok);
}

#[test]
fn monthly_filing_is_scoped_to_the_sealed_month() {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init(home.path()).unwrap();
    store_vat_reference(home.path());
    let july = PeriodId::parse("2026-07").unwrap();
    let authority = ledger.begin_close(&july, "july-close", "closer").unwrap();
    ledger.seal_period(&july, &authority, "closer").unwrap();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        vec![
            ok(
                200,
                json!({"FilingPeriod":[{
                    "Period":"2026-07-31", "Frequency":"VATMON",
                    "StartDate":"2026-07-01", "EndDate":"2026-07-31",
                    "Status":"Missing", "DueDate":"2026-09-14"
                }]}),
            );
            2
        ],
        vec![ok(200, json!({"receipt":"JULY"}))],
        vec![],
    );
    let input: FileVatInput = serde_json::from_value(json!({
        "period":"2026-07",
        "sales_vat":{"amount":"0.00","currency":"EUR"},
        "purchase_vat":{"amount":"0.00","currency":"EUR"},
        "business_id": "1572860-0",
        "contact_name": "Ada Operator",
        "contact_phone": "+358401234567",
        "payee_iban":"FI2112345600000785"
    }))
    .unwrap();
    let started = engine
        .start_file_vat(&input, &broker, &PolicySet::default())
        .unwrap();
    engine
        .answer_file_vat(&started.run.run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert!(ledger.period_view(&july).unwrap().vat_filed);
    assert!(
        !ledger
            .period_view(&PeriodId::parse("2026-08").unwrap())
            .unwrap()
            .vat_filed
    );
    assert!(ledger.verify().unwrap().ok);
}

/// If another run filed while an approved proposal was still Planned, resume
/// must not claim it as this Run's own filing, even without a receipt.
#[test]
fn resume_does_not_adopt_another_filing_for_a_planned_effect() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker_a = broker_with(home.path(), verotili_ok(), vec![], vec![]);
    let run_a = engine
        .start_file_vat(&input(), &broker_a, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    engine
        .answer_file_vat_seam(
            &run_a,
            "ApproveFiling",
            "approve",
            &broker_a,
            Seam::CrashAfterGateAnswer,
        )
        .unwrap();

    let mut other = input_json();
    other["contact_name"] = json!("Bea Operator");
    let other: FileVatInput = serde_json::from_value(other).unwrap();
    let broker_b = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-B"}))],
        vec![],
    );
    let run_b = engine
        .start_file_vat(&other, &broker_b, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let filed_b = engine
        .answer_file_vat(&run_b, "ApproveFiling", "approve", &broker_b)
        .unwrap();
    assert!(matches!(
        filing_outcome(&filed_b),
        Some(AuthorityOutcome::Accepted {
            receipt: Some(AuthorityReceipt::Vero { ref unique_identifier, .. }),
            ..
        }) if unique_identifier == "VERO-B"
    ));

    let error = engine.resume_file_vat(&run_a, &broker_a).unwrap_err();
    assert_eq!(error.error_code(), "PERIOD_TRANSITION_CONFLICT");
    let run = engine.show(&run_a).unwrap();
    assert_eq!(effect_status(&run, "submit-filing"), EffectStatus::Planned);
    assert!(filing_outcome(&run).is_none());
}

// --- Payment on the direct Vero.fi route (issue vat-run-payment-terminal) ----

fn payment_json(view: &RunView) -> Value {
    serde_json::to_value(view).unwrap()["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "submit-payment")
        .unwrap()["payment"]
        .clone()
}

fn journal_len(engine: &ProcessEngine, run_id: &str) -> usize {
    engine.journal(run_id).unwrap().len()
}

/// A Run parked at `ApprovePayment` after an accepted filing, as every build
/// before this fix left a payable direct-route return. The payment gate opens
/// because the filing broker can pay; the journal is the same either way.
fn parked_at_approve_payment(home: &std::path::Path) -> (ProcessEngine, String) {
    let engine = ProcessEngine::open(home);
    let broker = broker_with(
        home,
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
        vec![],
    );
    let run_id = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let parked = engine
        .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert_eq!(parked.status, RunStatus::AwaitingGate);
    assert_eq!(parked.gates.last().unwrap().gate_id, "ApprovePayment");
    (engine, run_id)
}

#[test]
fn a_payable_direct_route_filing_completes_with_the_payment_left_to_the_user() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = direct_broker(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    assert_eq!(start.bank_payment_required, "1530.00");

    let done = engine
        .answer_file_vat(&start.run.run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert!(done.gates.iter().all(|g| g.gate_id != "ApprovePayment"));
    assert_eq!(
        effect_status(&done, "submit-payment"),
        EffectStatus::Skipped
    );
    assert!(matches!(
        filing_outcome(&done),
        Some(AuthorityOutcome::Accepted {
            receipt: Some(_),
            ..
        })
    ));
    // `run show` gives what the user pays; nothing says it is paid.
    let payment = payment_json(&engine.show(&start.run.run_id).unwrap());
    assert_eq!(payment["state"], "left_to_user");
    assert_eq!(payment["amount"], "1530.00");
    assert_eq!(payment["currency"], "EUR");
    assert_eq!(payment["payee_iban"], "FI2112345600000785");
    assert_eq!(payment["due_date"], "2026-05-12");
    assert!(payment.get("next_command").is_none());
    assert_eq!(payment["reference"], "12345672");
    assert_eq!(payment["reference_kind"], "self_assessed");
    let message = payment["message"].as_str().unwrap();
    assert!(message.contains("did not pay"), "{message}");
    assert!(message.contains("with the reference 12345672"), "{message}");
    // No bank payment was attempted.
    assert!(broker
        .outbox_entry(SVC_PANKKI_MAKSU, "submit-payment:2026-Q1")
        .unwrap()
        .is_none());
    assert!(Ledger::open(home.path()).unwrap().verify().unwrap().ok);
}

/// A Run started before aggountant kept payment references stored no
/// `reference` in its payment proposal. It reads as it did: no reference
/// fields, and the message points to OmaVero for the reference.
#[test]
fn a_run_stored_without_a_payment_reference_reads_unchanged() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = direct_broker(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    engine
        .answer_file_vat(&start.run.run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    // Rewrite the stored proposal as an older build wrote it.
    let state_path = home
        .path()
        .join("process")
        .join("runs")
        .join(&start.run.run_id)
        .join("file_vat_state.json");
    let mut state: Value = serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
    let body = state["payment_body"].as_object_mut().unwrap();
    assert_eq!(body.remove("reference").unwrap(), "12345672");
    assert_eq!(body.remove("reference_kind").unwrap(), "self_assessed");
    std::fs::write(&state_path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();

    let payment = payment_json(&engine.show(&start.run.run_id).unwrap());
    assert_eq!(payment["payee_iban"], "FI2112345600000785");
    assert!(payment.get("reference").is_none(), "{payment}");
    assert!(payment.get("reference_kind").is_none(), "{payment}");
    let message = payment["message"].as_str().unwrap();
    assert!(
        message.contains("with the company's VAT payment reference shown in OmaVero"),
        "{message}"
    );
}

/// The payment proposal of a first return names the reference it is paid
/// with, so a first return without one is refused before a Run exists. The
/// payment arrangement reference is never taken for it.
#[test]
fn a_first_return_needs_the_vat_payment_reference() {
    let home = sealed_home();
    aggountant_process::write_tax_payments(
        home.path(),
        &serde_json::from_str(r#"{"schema_version":1,"payment_arrangement_reference":"33334442"}"#)
            .unwrap(),
    )
    .unwrap();
    let engine = ProcessEngine::open(home.path());
    let broker = direct_broker(home.path(), verotili_ok(), vec![]);
    let err = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap_err();
    assert_eq!(err.error_code(), "TAX_PAYMENT_REFERENCE_MISSING");
    assert!(engine.list().unwrap().is_empty());
}

/// A reference or account corrected after the Run prepared its proposal is
/// not filed with the old one: the approval is refused before anything is
/// sent, and the Run can still be rejected.
#[test]
fn a_payment_detail_corrected_after_the_start_refuses_the_filing_approval() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = direct_broker(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
    );
    let start = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    aggountant_process::write_tax_payments(
        home.path(),
        &serde_json::from_str(r#"{"schema_version":1,"self_assessed_reference":"11112220"}"#)
            .unwrap(),
    )
    .unwrap();
    let err = engine
        .answer_file_vat(&start.run.run_id, "ApproveFiling", "approve", &broker)
        .unwrap_err();
    assert_eq!(err.error_code(), "TAX_PAYMENT_DETAILS_CHANGED");
    assert_eq!(filing_attempts(home.path()), 0);
    let rejected = engine
        .answer_file_vat(&start.run.run_id, "ApproveFiling", "reject", &broker)
        .unwrap();
    assert_eq!(rejected.status, RunStatus::Rejected);

    // The same reference with a corrected account is refused too.
    let broker = direct_broker(home.path(), verotili_ok(), vec![]);
    let again = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    aggountant_process::write_tax_payments(
        home.path(),
        &serde_json::from_str(
            r#"{"schema_version":1,"payee_iban":"FI9112345600000786","self_assessed_reference":"11112220"}"#,
        )
        .unwrap(),
    )
    .unwrap();
    let err = engine
        .answer_file_vat(&again.run.run_id, "ApproveFiling", "approve", &broker)
        .unwrap_err();
    assert_eq!(err.error_code(), "TAX_PAYMENT_DETAILS_CHANGED");
}

#[test]
fn a_refund_on_the_direct_route_still_completes_as_no_payment_required() {
    let home = sealed_home_with("400.00", "2000.00");
    let engine = ProcessEngine::open(home.path());
    let mut refund = input_json();
    refund["sales_vat"]["amount"] = json!("102.00");
    refund["purchase_vat"]["amount"] = json!("510.00");
    let refund: FileVatInput = serde_json::from_value(refund).unwrap();
    let broker = direct_broker(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
    );
    let start = engine
        .start_file_vat(&refund, &broker, &PolicySet::default())
        .unwrap();
    let done = engine
        .answer_file_vat(&start.run.run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(
        effect_status(&done, "submit-payment"),
        EffectStatus::Succeeded
    );
    assert!(payment_json(&done).is_null());
}

#[test]
fn a_run_parked_at_approve_payment_is_completed_with_user_pays() {
    let home = sealed_home();
    let (engine, run_id) = parked_at_approve_payment(home.path());
    let ledger = Ledger::open(home.path()).unwrap();
    let filings_before = serde_json::to_value(ledger.vat_filings(&q1()).unwrap()).unwrap();

    // `run show` on the parked Run names the way out.
    let shown = engine.show(&run_id).unwrap();
    let payment = payment_json(&shown);
    assert_eq!(payment["state"], "awaiting_approval");
    assert_eq!(payment["amount"], "1530.00");
    assert_eq!(
        payment["next_command"],
        format!("aggountant file-vat user-pays --run-id {run_id}")
    );

    // Approving the payment on the direct route is refused and records nothing.
    let direct = direct_broker(home.path(), vec![], vec![]);
    let before = journal_len(&engine, &run_id);
    let error = engine
        .answer_file_vat(&run_id, "ApprovePayment", "approve", &direct)
        .unwrap_err();
    assert_eq!(error.error_code(), "VAT_PAYMENT_ROUTE_UNAVAILABLE");
    assert!(error.to_string().contains("file-vat user-pays"), "{error}");
    assert_eq!(journal_len(&engine, &run_id), before);
    assert_eq!(
        engine.show(&run_id).unwrap().status,
        RunStatus::AwaitingGate
    );

    // `user-pays` completes it without a network or credentials.
    let offline = Broker::new(home.path(), Vault::new(), Registry::new());
    let done = engine
        .leave_file_vat_payment_to_user(&run_id, &offline)
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(
        effect_status(&done, "submit-payment"),
        EffectStatus::Skipped
    );
    let gate = done
        .gates
        .iter()
        .find(|g| g.gate_id == "ApprovePayment")
        .unwrap();
    assert_eq!(gate.answered.as_deref(), Some("user-pays"));
    let payment = payment_json(&done);
    assert_eq!(payment["state"], "left_to_user");
    assert_eq!(payment["due_date"], "2026-05-12");
    // The filing and its receipt are untouched.
    assert!(matches!(
        filing_outcome(&done),
        Some(AuthorityOutcome::Accepted {
            receipt: Some(_),
            ..
        })
    ));
    assert_eq!(
        serde_json::to_value(ledger.vat_filings(&q1()).unwrap()).unwrap(),
        filings_before
    );
    assert!(ledger.verify().unwrap().ok);

    // Repeating it changes nothing; approving the answered gate is refused.
    let after = journal_len(&engine, &run_id);
    let again = engine
        .leave_file_vat_payment_to_user(&run_id, &offline)
        .unwrap();
    assert_eq!(again.status, RunStatus::Completed);
    assert_eq!(journal_len(&engine, &run_id), after);
    assert_eq!(
        engine
            .answer_file_vat(&run_id, "ApprovePayment", "approve", &direct)
            .unwrap_err()
            .error_code(),
        "GATE_NOT_OPEN"
    );
}

#[test]
fn user_pays_finishes_a_payment_approved_but_never_sent() {
    let home = sealed_home();
    let (engine, run_id) = parked_at_approve_payment(home.path());
    let broker = broker_with(home.path(), vec![], vec![], vec![]);
    let crashed = engine
        .answer_file_vat_seam(
            &run_id,
            "ApprovePayment",
            "approve",
            &broker,
            Seam::CrashAfterGateAnswer,
        )
        .unwrap();
    assert_eq!(crashed.status, RunStatus::Running);
    let offline = Broker::new(home.path(), Vault::new(), Registry::new());
    let done = engine
        .leave_file_vat_payment_to_user(&run_id, &offline)
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(
        effect_status(&done, "submit-payment"),
        EffectStatus::Skipped
    );
}

#[test]
fn user_pays_is_refused_once_a_bank_payment_was_sent() {
    let home = sealed_home();
    let (engine, run_id) = parked_at_approve_payment(home.path());
    let broker = broker_with(
        home.path(),
        vec![],
        vec![],
        vec![Err(TransportError::Timeout)],
    );
    let unknown = engine
        .answer_file_vat(&run_id, "ApprovePayment", "approve", &broker)
        .unwrap();
    assert_eq!(unknown.status, RunStatus::NeedsAttention);
    let before = journal_len(&engine, &run_id);
    let offline = Broker::new(home.path(), Vault::new(), Registry::new());
    let error = engine
        .leave_file_vat_payment_to_user(&run_id, &offline)
        .unwrap_err();
    assert_eq!(error.error_code(), "INVALID_ANSWER");
    assert!(
        error
            .to_string()
            .contains("check the payment with the bank"),
        "{error}"
    );
    assert_eq!(journal_len(&engine, &run_id), before);
}

#[test]
fn user_pays_is_refused_before_the_filing_is_accepted() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = direct_broker(home.path(), verotili_ok(), vec![]);
    let run_id = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    let before = journal_len(&engine, &run_id);
    let error = engine
        .leave_file_vat_payment_to_user(&run_id, &broker)
        .unwrap_err();
    assert_eq!(error.error_code(), "INVALID_ANSWER");
    assert_eq!(journal_len(&engine, &run_id), before);
    assert_eq!(
        engine.show(&run_id).unwrap().status,
        RunStatus::AwaitingGate
    );
}

#[test]
fn user_pays_trusts_the_journal_when_the_outbox_is_not_at_hand() {
    let home = sealed_home();
    let (engine, run_id) = parked_at_approve_payment(home.path());
    let broker = broker_with(
        home.path(),
        vec![],
        vec![],
        vec![Err(TransportError::Timeout)],
    );
    engine
        .answer_file_vat(&run_id, "ApprovePayment", "approve", &broker)
        .unwrap();
    drop(broker);
    // The outbox stays on one machine (gitignored); a checkout without it still
    // has the journal, which says the payment was sent.
    std::fs::remove_dir_all(home.path().join("integration/outbox")).unwrap();
    let offline = Broker::new(home.path(), Vault::new(), Registry::new());
    let error = engine
        .leave_file_vat_payment_to_user(&run_id, &offline)
        .unwrap_err();
    assert_eq!(error.error_code(), "INVALID_ANSWER");
    assert_eq!(
        engine.show(&run_id).unwrap().status,
        RunStatus::NeedsAttention
    );
}

#[test]
fn user_pays_on_a_refund_records_no_payment_required_instead() {
    let home = sealed_home_with("400.00", "2000.00");
    let engine = ProcessEngine::open(home.path());
    let mut refund = input_json();
    refund["sales_vat"]["amount"] = json!("102.00");
    refund["purchase_vat"]["amount"] = json!("510.00");
    let refund: FileVatInput = serde_json::from_value(refund).unwrap();
    let broker = direct_broker(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-R1"}))],
    );
    let run_id = engine
        .start_file_vat(&refund, &broker, &PolicySet::default())
        .unwrap()
        .run
        .run_id;
    // Crash between the filing's success and the no-payment record.
    let crashed = engine
        .answer_file_vat_seam(
            &run_id,
            "ApproveFiling",
            "approve",
            &broker,
            Seam::CrashAfterFilingSuccess,
        )
        .unwrap();
    assert_eq!(crashed.status, RunStatus::Running);
    let offline = Broker::new(home.path(), Vault::new(), Registry::new());
    let done = engine
        .leave_file_vat_payment_to_user(&run_id, &offline)
        .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(
        effect_status(&done, "submit-payment"),
        EffectStatus::Succeeded
    );
    assert!(payment_json(&done).is_null());
}

/// A Q1 with EU goods, EU services and export sales (and a credit note on the
/// goods) beside a domestic sale: the return carries their values in 309, 311 and 312.
fn sealed_home_with_zero_rated_sales() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init(home.path()).unwrap();
    store_vat_reference(home.path());
    let d = Date::parse("2026-02-15").unwrap();
    let sale =
        |nk: &str, account: &str, base: &str, side: Side, code: &str, buyer: Option<&str>| {
            let counter = match side {
                Side::Credit => Side::Debit,
                Side::Debit => Side::Credit,
            };
            let draft = VoucherDraft::new(
                d,
                d,
                format!("fictional {code} sale"),
                vec![
                    Posting {
                        account: AccountId::new("1700").unwrap(),
                        amount: eur(base),
                        side: counter,
                        vat_code: None,
                    },
                    Posting {
                        account: AccountId::new(account).unwrap(),
                        amount: eur(base),
                        side,
                        vat_code: Some(aggountant_model::VatCode::new(code).unwrap()),
                    },
                ],
                None,
            )
            .unwrap();
            let draft = match buyer {
                Some(id) => draft.with_buyer_vat_id(id.into()).unwrap(),
                None => draft,
            };
            let req = SealRequest {
                natural_key: nk.to_string(),
                actor: "test".to_string(),
                policy_set: PolicySet::default(),
            };
            ledger.seal(&draft, &req).unwrap();
        };
    let se = Some("SE556677889901");
    sale(
        "eu-goods",
        "3000",
        "5000.00",
        Side::Credit,
        "sales-eu-goods",
        se,
    );
    sale(
        "eu-goods-credit",
        "3000",
        "1000.00",
        Side::Debit,
        "sales-eu-goods",
        se,
    );
    sale(
        "eu-services",
        "3000",
        "2500.00",
        Side::Credit,
        "sales-eu-services",
        se,
    );
    sale(
        "export",
        "3000",
        "1500.00",
        Side::Credit,
        "sales-zero-rated",
        None,
    );
    sale(
        "domestic",
        "3000",
        "1000.00",
        Side::Credit,
        "sales-domestic-standard",
        None,
    );
    let auth = ledger.begin_close(&q1(), "close-run", "closer").unwrap();
    ledger.seal_period(&q1(), &auth, "closer").unwrap();
    home
}

#[test]
fn zero_rated_and_eu_sales_are_filed_in_309_311_312() {
    let home = sealed_home_with_zero_rated_sales();
    let engine = ProcessEngine::open(home.path());
    let preview = engine
        .preview_offline_vat(&q1(), &PolicySet::default())
        .unwrap();
    use aggountant_domain::VatReturnField::{
        DomesticSalesTaxStandard, EuGoodsSales, EuServicesSales, ZeroRatedTurnover,
    };
    let field = |f| preview.return_fields.get(f).map(|m: &Money| m.amount_str());
    assert_eq!(field(ZeroRatedTurnover).as_deref(), Some("1500.00"));
    assert_eq!(field(EuGoodsSales).as_deref(), Some("4000.00"));
    assert_eq!(field(EuServicesSales).as_deref(), Some("2500.00"));
    assert_eq!(field(DomesticSalesTaxStandard).as_deref(), Some("255.00"));
    assert_eq!(preview.sales_vat, "255.00");

    let codes: Vec<u16> = preview
        .return_fields
        .iter()
        .map(|(f, _)| f.code())
        .collect();
    assert_eq!(codes, [301, 307, 308, 309, 311, 312]);

    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(200, json!({"receipt": "VERO-EU"}))],
        vec![],
    );
    let claimed: FileVatInput = serde_json::from_value(json!({
        "period": "2026-Q1",
        "sales_vat": {"amount": "255.00", "currency": "EUR"},
        "purchase_vat": {"amount": "0.00", "currency": "EUR"},
        "business_id": "1234567-1",
        "contact_name": "Ada Operator",
        "contact_phone": "+358401234567",
        "payee_iban": "FI2112345600000785"
    }))
    .unwrap();
    let start = engine
        .start_file_vat(&claimed, &broker, &PolicySet::default())
        .unwrap();
    let state_path = home
        .path()
        .join("process/runs")
        .join(&start.run.run_id)
        .join("file_vat_state.json");
    let mut state: Value = serde_json::from_slice(&std::fs::read(&state_path).unwrap()).unwrap();
    let request: Value =
        serde_json::from_str(state["filing_body"]["request_bytes"].as_str().unwrap()).unwrap();
    let sales = &request["VATDetails"]["SalesPurchasesImports"];
    assert_eq!(sales["ZeroVATRateTurnover"].to_string(), "1500.00");
    assert_eq!(sales["SalesOfGoodsToEUMemberStates"].to_string(), "4000.00");
    assert_eq!(
        sales["SalesOfServicesToEUMemberStates"].to_string(),
        "2500.00"
    );

    // The run state keeps the stored keys earlier builds wrote, where 310 and
    // 311 are the EU sales of goods and services (codes 311 and 312), so a run
    // prepared by an earlier build is read with the same meaning.
    let old_form = json!({
        "301": {"amount": "255.00", "currency": "EUR"},
        "307": {"amount": "0.00", "currency": "EUR"},
        "308": {"amount": "255.00", "currency": "EUR"},
        "309": {"amount": "1500.00", "currency": "EUR"},
        "310": {"amount": "4000.00", "currency": "EUR"},
        "311": {"amount": "2500.00", "currency": "EUR"}
    });
    assert_eq!(state["filing_fields"], old_form);

    // Were the stored keys read as codes, 311 would be the EU goods sales: a
    // state keyed like that does not match the books and is refused.
    state["filing_fields"] = json!({
        "301": {"amount": "255.00", "currency": "EUR"},
        "307": {"amount": "0.00", "currency": "EUR"},
        "308": {"amount": "255.00", "currency": "EUR"},
        "309": {"amount": "1500.00", "currency": "EUR"},
        "311": {"amount": "4000.00", "currency": "EUR"},
        "312": {"amount": "2500.00", "currency": "EUR"}
    });
    std::fs::write(&state_path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();
    let refused = engine
        .answer_file_vat(&start.run.run_id, "ApproveFiling", "approve", &broker)
        .unwrap_err();
    assert!(
        refused.to_string().contains("VAT_FILING_SOURCE_CHANGED"),
        "{refused}"
    );

    // The state as an earlier build wrote it matches the books, and the
    // approved filing is sent on resume.
    state["filing_fields"] = old_form;
    std::fs::write(&state_path, serde_json::to_vec_pretty(&state).unwrap()).unwrap();
    engine.resume_file_vat(&start.run.run_id, &broker).unwrap();
    let ledger = Ledger::open(home.path()).unwrap();
    assert!(ledger.period_view(&q1()).unwrap().vat_filed);
}

/// Store the company's VAT payment reference (fictional), which a first
/// return's payment proposal requires.
fn store_vat_reference(home: &std::path::Path) {
    aggountant_process::write_tax_payments(
        home,
        &serde_json::from_str(r#"{"schema_version":1,"self_assessed_reference":"12345672"}"#)
            .unwrap(),
    )
    .unwrap();
}

#[test]
fn a_definitely_rejected_filing_run_does_not_block_chart_preflight() {
    let home = sealed_home();
    let engine = ProcessEngine::open(home.path());
    let broker = broker_with(
        home.path(),
        verotili_ok(),
        vec![ok(
            400,
            json!({"ErrorCode": "INVALID", "ErrorText": "bad field"}),
        )],
        vec![],
    );
    let started = engine
        .start_file_vat(&input(), &broker, &PolicySet::default())
        .unwrap();
    let run_id = started.run.run_id.clone();
    let parked = engine
        .answer_file_vat(&run_id, "ApproveFiling", "approve", &broker)
        .unwrap();
    assert_eq!(parked.status, RunStatus::NeedsAttention);
    let ledger = Ledger::open_read_only(home.path()).unwrap();
    let preflight = engine.preflight_chart_change(2027, &ledger).unwrap();
    assert!(
        !preflight
            .blockers
            .iter()
            .any(|blocker| blocker.offending_id.as_deref() == Some(run_id.as_str())),
        "{:?}",
        preflight.blockers
    );
    // A definite refusal was not sent; filing the period manually and then
    // checking again still leaves no unresolved filing blocker.
    engine
        .complete_manual_vat(&q1(), "omavero", "archive/vero/manual-receipt.txt", None)
        .unwrap();
    let ledger = Ledger::open_read_only(home.path()).unwrap();
    let preflight = engine.preflight_chart_change(2027, &ledger).unwrap();
    assert!(preflight.blockers.is_empty(), "{:?}", preflight.blockers);
}
