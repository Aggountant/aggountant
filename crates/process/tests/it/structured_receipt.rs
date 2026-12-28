use std::fs;
use std::path::{Path, PathBuf};

use aggountant_domain::{
    compute_derived_vat_filing, verify_vat_expansion_with_role_table, VatRecompute, VatReturnField,
};
use aggountant_ledger::Ledger;
use aggountant_process::{
    prepare_structured_receipt, record_structured_receipt, ReceiptVatProposal,
    StructuredReceiptInput,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn init_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    home
}

fn input(vat: Value) -> StructuredReceiptInput {
    serde_json::from_value(json!({
        "natural_key": "receipt:fictional-2026-07-15",
        "actor": "test-agent",
        "source": {
            "amount": {"amount": "125.50", "currency": "EUR"},
            "document_date": "2026-07-15",
            "description": "Fictional office service"
        },
        "proposal": {
            "posting_date": "2026-07-16",
            "net_account": "7690",
            "contra_account": "1910",
            "vat": vat
        }
    }))
    .unwrap()
}

/// The receipt with an archived (fictional) source file, as `artifact attach`
/// would have stored it.
fn attached(ledger: &Ledger, mut input: StructuredReceiptInput) -> StructuredReceiptInput {
    let file = format!(
        "fictional receipt {}",
        input.natural_key.as_deref().unwrap()
    );
    input.source.attachment_ref = Some(ledger.attach_artifact(file.as_bytes()).unwrap());
    input
}

fn voucher_count(home: &Path) -> u64 {
    Ledger::open(home).unwrap().verify().unwrap().voucher_count
}

#[test]
fn domestic_input_preview_record_retry_and_recompute_are_one_projection() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let input = attached(
        &ledger,
        input(json!({
            "type": "domestic-input",
            "rate_class": "domestic-standard"
        })),
    );

    let prepared = prepare_structured_receipt(&ledger, &input).unwrap();
    assert!(prepared.projection_valid && prepared.ledger_preflight_valid);
    assert_eq!(voucher_count(home.path()), 0, "preview must not write");
    assert_eq!(prepared.draft.postings()[0].amount.amount_str(), "100.00");
    assert_eq!(prepared.draft.postings()[1].amount.amount_str(), "25.50");

    let first = record_structured_receipt(&ledger, &input, &prepared.preparation_hash).unwrap();
    assert!(!first.replayed);
    let retry = record_structured_receipt(&ledger, &input, &prepared.preparation_hash).unwrap();
    assert!(retry.replayed);
    assert_eq!(first.number, retry.number);
    assert_eq!(voucher_count(home.path()), 1);

    let sealed = ledger.voucher(first.number).unwrap();
    assert_eq!(sealed.body.postings(), prepared.draft.postings());
    assert!(matches!(
        verify_vat_expansion_with_role_table(&sealed.body, ledger.vat_role_table()).unwrap(),
        VatRecompute::Verified { .. }
    ));
    assert_eq!(
        sealed.provenance.source_fingerprint.as_deref(),
        Some(prepared.source_fingerprint.as_str())
    );
}

#[test]
fn no_vat_is_explicit_balanced_and_recomputable() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let mut input = attached(&ledger, input(json!({"type": "no-vat"})));
    input.source.amount = serde_json::from_value(json!({
        "amount": "80.00", "currency": "EUR"
    }))
    .unwrap();
    let prepared = prepare_structured_receipt(&ledger, &input).unwrap();
    assert_eq!(prepared.draft.postings().len(), 2);
    assert_eq!(prepared.draft.vat_expansions().len(), 1);
    let sealed = record_structured_receipt(&ledger, &input, &prepared.preparation_hash).unwrap();
    let body = ledger.voucher(sealed.number).unwrap().body;
    assert!(matches!(
        verify_vat_expansion_with_role_table(&body, ledger.vat_role_table()).unwrap(),
        VatRecompute::Verified { .. }
    ));
}

#[test]
fn missing_date_and_explicit_unsupported_or_unclear_treatment_refuse_without_write() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();

    let mut missing = input(json!({"type": "no-vat"}));
    missing.source.document_date = None;
    let err = prepare_structured_receipt(&ledger, &missing).unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_FACT_REQUIRED");

    let unsupported = input(json!({
        "type": "unsupported",
        "treatment": "margin-scheme",
        "reason": "requires a separate margin calculation"
    }));
    let err = prepare_structured_receipt(&ledger, &unsupported).unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_UNSUPPORTED_TREATMENT");

    let unclear = input(json!({
        "type": "clarification-required",
        "question": "Is the supplier established in Finland?"
    }));
    let err = prepare_structured_receipt(&ledger, &unclear).unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_CLARIFICATION_REQUIRED");
    assert_eq!(voucher_count(home.path()), 0);
}

#[test]
fn approval_hash_binds_the_proposal() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let original = attached(&ledger, input(json!({"type": "no-vat"})));
    let prepared = prepare_structured_receipt(&ledger, &original).unwrap();

    let mut changed_actor = original.clone();
    changed_actor.actor = "different-agent".into();
    let err =
        record_structured_receipt(&ledger, &changed_actor, &prepared.preparation_hash).unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_PREPARATION_CHANGED");

    let changed = attached(
        &ledger,
        input(json!({
            "type": "domestic-input",
            "rate_class": "domestic-standard"
        })),
    );
    let err = record_structured_receipt(&ledger, &changed, &prepared.preparation_hash).unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_PREPARATION_CHANGED");
    assert_eq!(voucher_count(home.path()), 0);
}

#[test]
fn vat_proposal_refuses_members_that_do_not_belong_to_its_type() {
    // `no-vat` with a rate class or scope contradicts itself; serde's container-level
    // `deny_unknown_fields` does not reach the unit variant, so without the variant
    // deserializer the members were dropped and the receipt sealed with no VAT leg.
    let valid = [
        r#""type":"no-vat""#,
        r#""type":"domestic-input","rate_class":"domestic-standard""#,
        r#""type":"reverse-charge","rate_class":"domestic-standard","scope":"eu-goods""#,
        r#""type":"clarification-required","question":"Is this a passenger car?""#,
        r#""type":"unsupported","treatment":"margin-scheme","reason":"needs source facts""#,
    ];
    for members in valid {
        let parsed: ReceiptVatProposal = serde_json::from_str(&format!("{{{members}}}"))
            .unwrap_or_else(|e| panic!("{members} must parse: {e}"));
        // Serialization still emits exactly the members deserialization accepts.
        let value = serde_json::to_value(&parsed).unwrap();
        serde_json::from_value::<ReceiptVatProposal>(value).unwrap();
        for extra in [
            r#""rate_class":"domestic-reduced-a""#,
            r#""scope":"eu-services""#,
            r#""question":"why?""#,
            r#""unknown":1"#,
        ] {
            let json = format!("{{{members},{extra}}}");
            assert!(
                serde_json::from_str::<ReceiptVatProposal>(&json).is_err(),
                "an unknown or duplicate member must be refused: {json}"
            );
        }
    }

    // The issue's reproduction names the refused member.
    let error = serde_json::from_str::<ReceiptVatProposal>(
        r#"{"type":"no-vat","rate_class":"domestic-standard","scope":"eu-goods"}"#,
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("rate_class"),
        "the refusal names the member: {error}"
    );
}

fn reference_dir(home: &Path) -> PathBuf {
    home.join("masterdata/reference")
}

fn install_reverse_charge_chart(home: &Path) {
    let reference = reference_dir(home);
    let chart_path = reference.join("chart-of-accounts.json");
    let mut chart: Value = serde_json::from_slice(&fs::read(&chart_path).unwrap()).unwrap();
    chart["chart"] = json!("capture-rc-chart");
    let accounts = chart["accounts"].as_array_mut().unwrap();
    let input_template = accounts
        .iter()
        .find(|account| account["id"] == "1763")
        .unwrap()
        .clone();
    let output_template = accounts
        .iter()
        .find(|account| account["id"] == "2939")
        .unwrap()
        .clone();
    for (mut template, id) in [
        (input_template.clone(), "1798"),
        (input_template.clone(), "1797"),
        (output_template.clone(), "2982"),
        (output_template.clone(), "2992"),
        (output_template, "2991"),
    ] {
        template["id"] = json!(id);
        accounts.push(template);
    }
    accounts.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    // serde_json maps are key-sorted in this workspace; for this integer/string-only
    // document its compact encoding is the chart's canonical JSON hash preimage.
    let canonical = serde_json::to_vec(&chart).unwrap();
    let version = format!(
        "capture-rc-chart@{}",
        hex::encode(Sha256::digest(&canonical))
    );
    let pretty = serde_json::to_vec_pretty(&chart).unwrap();
    fs::write(&chart_path, &pretty).unwrap();
    fs::write(reference.join("chart_version"), format!("{version}\n")).unwrap();
    fs::write(
        reference
            .join("chart-snapshots")
            .join(format!("{}.json", version.rsplit_once('@').unwrap().1)),
        &pretty,
    )
    .unwrap();
    fs::write(
        reference.join("vat-account-roles.json"),
        serde_json::to_vec_pretty(&json!({
            "table": "capture-reverse-charge",
            "charts": [{
                "chart_version": version,
                "active": true,
                "accounts": [
                    {"account":"1763","role":"input-vat"},
                    {"account":"1798","role":"input-vat"},
                    {"account":"1797","role":"input-vat"},
                    {"account":"2939","role":"tagged-only"},
                    {"account":"2982","role":"reverse-charge-output-vat","reverse_charge_scope":"non-eu-services","paired_input_account":"1763"},
                    {"account":"2992","role":"reverse-charge-output-vat","reverse_charge_scope":"eu-services","paired_input_account":"1798"},
                    {"account":"2991","role":"reverse-charge-output-vat","reverse_charge_scope":"eu-goods","paired_input_account":"1797"}
                ],
                "mistag_guards": [{"account":"7010","dedicated_rate_class":"domestic-electricity"}]
            }]
        }))
        .unwrap(),
    )
    .unwrap();
}

/// An EU goods acquisition on the chart `init` creates: the generated legs land on
/// the default chart's domestic pair, and the return reports it in the EU goods
/// fields (313 base, 305 tax) with the tax deductible in 307.
#[test]
fn eu_goods_reverse_charge_on_the_default_chart_files_in_the_eu_goods_fields() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let mut input = attached(
        &ledger,
        input(json!({
            "type": "reverse-charge",
            "rate_class": "domestic-standard",
            "scope": "eu-goods"
        })),
    );
    input.source.amount = serde_json::from_value(json!({
        "amount": "1000.00", "currency": "EUR"
    }))
    .unwrap();
    let prepared = prepare_structured_receipt(&ledger, &input).unwrap();
    let legs: Vec<_> = prepared
        .draft
        .postings()
        .iter()
        .map(|p| (p.account.as_str().to_string(), p.amount.amount_str()))
        .collect();
    assert!(legs.contains(&("1763".into(), "255.00".into())), "{legs:?}");
    assert!(legs.contains(&("2939".into(), "255.00".into())), "{legs:?}");
    let sealed = record_structured_receipt(&ledger, &input, &prepared.preparation_hash).unwrap();
    let body = ledger.voucher(sealed.number).unwrap().body;
    assert!(matches!(
        verify_vat_expansion_with_role_table(&body, ledger.vat_role_table()).unwrap(),
        VatRecompute::Verified { .. }
    ));

    let period = aggountant_model::PeriodId::parse("2026-07").unwrap();
    let figures = ledger
        .derive_vat_filing_figures(&period, &ledger.period_vouchers(&period).unwrap())
        .unwrap();
    let filing = compute_derived_vat_filing(&figures).unwrap();
    let field = |f| filing.fields.get(f).map(|m| m.amount_str());
    assert_eq!(
        field(VatReturnField::EuGoodsPurchases).as_deref(),
        Some("1000.00")
    );
    assert_eq!(
        field(VatReturnField::EuGoodsPurchaseTax).as_deref(),
        Some("255.00")
    );
    assert_eq!(
        field(VatReturnField::DeductibleTax).as_deref(),
        Some("255.00")
    );
    assert_eq!(field(VatReturnField::TaxPayable).as_deref(), Some("0.00"));
    for domestic_or_service in [
        VatReturnField::DomesticSalesTaxStandard,
        VatReturnField::EuServicesPurchaseTax,
        VatReturnField::EuServicesPurchases,
    ] {
        assert!(filing.fields.get(domestic_or_service).is_none());
    }
}

#[test]
fn chart_owned_reverse_charge_scopes_seal_and_recompute() {
    for (scope, input_account, output_account) in [
        ("eu-services", "1798", "2992"),
        ("eu-goods", "1797", "2991"),
        ("non-eu-services", "1763", "2982"),
    ] {
        let home = init_home();
        install_reverse_charge_chart(home.path());
        let ledger = Ledger::open(home.path()).unwrap();
        let mut input = attached(
            &ledger,
            input(json!({
                "type": "reverse-charge",
                "rate_class": "domestic-standard",
                "scope": scope
            })),
        );
        input.source.amount = serde_json::from_value(json!({
            "amount": "100.00", "currency": "EUR"
        }))
        .unwrap();
        let prepared = prepare_structured_receipt(&ledger, &input).unwrap();
        assert!(prepared
            .draft
            .postings()
            .iter()
            .any(|posting| posting.account.as_str() == input_account));
        assert!(prepared
            .draft
            .postings()
            .iter()
            .any(|posting| posting.account.as_str() == output_account));
        let sealed =
            record_structured_receipt(&ledger, &input, &prepared.preparation_hash).unwrap();
        let body = ledger.voucher(sealed.number).unwrap().body;
        assert!(matches!(
            verify_vat_expansion_with_role_table(&body, ledger.vat_role_table()).unwrap(),
            VatRecompute::Verified { .. }
        ));
    }
}

/// A batch reviewed with one receipt lacking its source file: every dry-run says
/// whether evidence is present, the one without it is named in a warning, and
/// recording it is refused without a write while the others seal.
#[test]
fn batch_dry_run_names_the_receipt_without_evidence_and_recording_it_is_refused() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let receipt = |key: &str, with_file: bool| {
        let mut receipt = input(json!({
            "type": "domestic-input",
            "rate_class": "domestic-standard"
        }));
        receipt.natural_key = Some(key.to_string());
        if with_file {
            attached(&ledger, receipt)
        } else {
            receipt
        }
    };
    let batch = [
        receipt("receipt:batch-1", true),
        receipt("receipt:batch-2", false),
        receipt("receipt:batch-3", true),
    ];

    let previews: Vec<_> = batch
        .iter()
        .map(|receipt| prepare_structured_receipt(&ledger, receipt).unwrap())
        .collect();
    let present: Vec<bool> = previews.iter().map(|p| p.attachment_present).collect();
    assert_eq!(present, [true, false, true]);
    assert!(previews[0].warnings.is_empty() && previews[2].warnings.is_empty());
    let warning = &previews[1].warnings[0];
    assert_eq!(warning.code, "ATTACHMENT_MISSING");
    assert!(
        warning.message.contains("receipt:batch-2"),
        "{}",
        warning.message
    );
    let preview_json = serde_json::to_value(&previews[1]).unwrap();
    assert_eq!(preview_json["attachment_present"], false);
    assert_eq!(preview_json["warnings"][0]["code"], "ATTACHMENT_MISSING");

    let err =
        record_structured_receipt(&ledger, &batch[1], &previews[1].preparation_hash).unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_ATTACHMENT_REQUIRED");
    assert!(err.to_string().contains("receipt:batch-2"), "{err}");
    assert_eq!(
        voucher_count(home.path()),
        0,
        "a refused receipt writes nothing"
    );

    for i in [0, 2] {
        record_structured_receipt(&ledger, &batch[i], &previews[i].preparation_hash).unwrap();
    }
    assert_eq!(voucher_count(home.path()), 2);
}

/// An explicit statement lets a receipt without a file seal; the reason is on the
/// voucher and bound into the source fingerprint and the approval.
#[test]
fn stated_absence_seals_with_the_reason_on_the_voucher() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let bare = input(json!({"type": "domestic-input", "rate_class": "domestic-standard"}));
    let mut stated = bare.clone();
    stated.source.no_attachment = serde_json::from_value(json!({
        "reason": "the user reports the paper receipt lost"
    }))
    .unwrap();

    let bare_preview = prepare_structured_receipt(&ledger, &bare).unwrap();
    let prepared = prepare_structured_receipt(&ledger, &stated).unwrap();
    assert!(!prepared.attachment_present);
    assert_eq!(
        prepared.no_attachment_reason.as_deref(),
        Some("the user reports the paper receipt lost")
    );
    assert_eq!(prepared.warnings[0].code, "ATTACHMENT_ABSENCE_STATED");
    assert!(prepared.warnings[0]
        .message
        .contains("receipt:fictional-2026-07-15"));
    assert_ne!(prepared.source_fingerprint, bare_preview.source_fingerprint);
    assert_ne!(prepared.preparation_hash, bare_preview.preparation_hash);

    // The approval binds the reason: changing it after review is refused.
    let mut reworded = stated.clone();
    reworded.source.no_attachment =
        serde_json::from_value(json!({"reason": "another reason"})).unwrap();
    let err =
        record_structured_receipt(&ledger, &reworded, &prepared.preparation_hash).unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_PREPARATION_CHANGED");

    let sealed = record_structured_receipt(&ledger, &stated, &prepared.preparation_hash).unwrap();
    let body = ledger.voucher(sealed.number).unwrap().body;
    assert_eq!(
        body.description(),
        "Fictional office service [liite puuttuu: the user reports the paper receipt lost]"
    );
    assert!(body.attachment_ref().is_none());
    let retry = record_structured_receipt(&ledger, &stated, &prepared.preparation_hash).unwrap();
    assert!(retry.replayed);
}

#[test]
fn attachment_and_statement_contradict_and_a_blank_reason_is_refused() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let mut both = attached(&ledger, input(json!({"type": "no-vat"})));
    both.source.no_attachment = serde_json::from_value(json!({"reason": "lost"})).unwrap();
    let err = prepare_structured_receipt(&ledger, &both).unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_ATTACHMENT_CONFLICT");

    for reason in ["", " lost", "lost "] {
        let mut blank = input(json!({"type": "no-vat"}));
        blank.source.no_attachment = serde_json::from_value(json!({ "reason": reason })).unwrap();
        let err = prepare_structured_receipt(&ledger, &blank).unwrap_err();
        assert_eq!(err.error_code(), "CAPTURE_FACT_REQUIRED", "{reason:?}");
    }
    let unknown_member = serde_json::from_value::<StructuredReceiptInput>(json!({
        "natural_key": "k",
        "source": {"no_attachment": {"reason": "lost", "note": "x"}},
        "proposal": {"posting_date": "2026-07-16", "net_account": "7690",
                     "contra_account": "1910", "vat": {"type": "no-vat"}}
    }));
    assert!(unknown_member.is_err());
}

/// `artifact attach` printed `artifact_ref`; the receipt input reads it as the
/// attachment, and naming both is refused rather than one silently winning.
#[test]
fn artifact_ref_is_an_alias_of_attachment_ref() {
    let hash = "ab".repeat(32);
    let parse = |source: Value| {
        serde_json::from_value::<StructuredReceiptInput>(json!({
            "natural_key": "k",
            "source": source,
            "proposal": {"posting_date": "2026-07-16", "net_account": "7690",
                         "contra_account": "1910", "vat": {"type": "no-vat"}}
        }))
    };
    let via_alias = parse(json!({ "artifact_ref": hash })).unwrap();
    assert_eq!(via_alias.source.attachment_ref.unwrap().to_hex(), hash);
    let via_name = parse(json!({ "attachment_ref": hash })).unwrap();
    assert_eq!(
        via_name.source.attachment_ref,
        via_alias.source.attachment_ref
    );
    assert!(parse(json!({ "attachment_ref": hash, "artifact_ref": hash })).is_err());
}

/// A receipt with its file, or one with neither file nor statement, prepares to the
/// same fingerprint and preparation hash
/// the build before the no-evidence statement produced, so sealed receipts replay
/// unchanged. The expected strings were produced by that build; a change here is
/// a format break, not a fixture update.
#[test]
fn receipts_with_attachment_keep_their_fingerprint_and_preparation_hash() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let mut receipt = input(json!({"type": "domestic-input", "rate_class": "domestic-standard"}));
    receipt.source.attachment_ref = Some(ledger.attach_artifact(b"fictional receipt").unwrap());
    let prepared = prepare_structured_receipt(&ledger, &receipt).unwrap();
    assert_eq!(
        prepared.source_fingerprint,
        "sha256:v1:4697873dbd0958e50b39b5e9d6be1c6c0f1e80465cd7ed2ae7cf0fb9807893f4"
    );
    assert_eq!(
        prepared.preparation_hash,
        "sha256:v1:85804b9b69a87e9e8198cb7fbe208e787d391cb1e03597d30bfd3d4bf6ad5f2e"
    );
    let bare = input(json!({"type": "domestic-input", "rate_class": "domestic-standard"}));
    let prepared = prepare_structured_receipt(&ledger, &bare).unwrap();
    assert_eq!(
        prepared.source_fingerprint,
        "sha256:v1:f7cc82c00e60c3ac1c9428ad9f30c73657e26dd4071eadf76c727b4bb6f609ae"
    );
    assert_eq!(
        prepared.preparation_hash,
        "sha256:v1:605de9f0bf9c12190a0fbe132a532666e9e9ed0546728eb47c61ab05c481e282"
    );
}

/// A receipt sealed without an attachment before the rule still replays on its
/// exact retry, and the same content under an unused key is still refused.
#[test]
fn a_receipt_sealed_without_attachment_before_the_rule_still_replays() {
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let receipt = input(json!({"type": "domestic-input", "rate_class": "domestic-standard"}));
    let prepared = prepare_structured_receipt(&ledger, &receipt).unwrap();
    // What the earlier build's record did: seal the prepared draft as it was.
    let original = ledger
        .seal_with_source_fingerprint_at_chart(
            &prepared.draft,
            &aggountant_ledger::SealRequest {
                natural_key: prepared.natural_key.clone(),
                actor: prepared.actor.clone(),
                policy_set: aggountant_domain::PolicySet {
                    id: prepared.policy_set.clone(),
                },
            },
            &prepared.source_fingerprint,
            &prepared.chart_version,
        )
        .unwrap();

    let retry = record_structured_receipt(&ledger, &receipt, &prepared.preparation_hash).unwrap();
    assert!(retry.replayed);
    assert_eq!(retry.number, original.number);

    let mut other_key = receipt.clone();
    other_key.natural_key = Some("receipt:fictional-2026-07-15-b".into());
    let other = prepare_structured_receipt(&ledger, &other_key).unwrap();
    let err = record_structured_receipt(&ledger, &other_key, &other.preparation_hash).unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_ATTACHMENT_REQUIRED");
    assert_eq!(voucher_count(home.path()), 1);
}

/// Single-amount receipts of every treatment prepare and seal exactly as the build
/// before multi-line receipts did: the same source fingerprint, preparation hash,
/// and sealed voucher (its chain hash covers the stored bytes). The expected strings were produced by
/// that build; a change here is a format break, not a fixture update.
#[test]
fn single_amount_receipts_keep_fingerprint_preparation_hash_and_sealed_bytes() {
    let cases: [(&str, Value, &str, Option<&str>); 4] = [
        (
            "domestic",
            json!({"type": "domestic-input", "rate_class": "domestic-standard"}),
            "125.50",
            None,
        ),
        ("no-vat", json!({"type": "no-vat"}), "80.00", None),
        (
            "eu-goods",
            json!({"type": "reverse-charge", "rate_class": "domestic-standard", "scope": "eu-goods"}),
            "1000.00",
            None,
        ),
        (
            "stated-absence",
            json!({"type": "domestic-input", "rate_class": "domestic-reduced-1"}),
            "52.90",
            Some("the user reports the paper receipt lost"),
        ),
    ];
    let mut observed = Vec::new();
    for (name, vat, amount, reason) in cases {
        let home = init_home();
        let ledger = Ledger::open(home.path()).unwrap();
        let mut receipt = input(vat);
        receipt.source.amount =
            serde_json::from_value(json!({"amount": amount, "currency": "EUR"})).unwrap();
        match reason {
            Some(reason) => {
                receipt.source.no_attachment =
                    serde_json::from_value(json!({ "reason": reason })).unwrap()
            }
            None => {
                receipt.source.attachment_ref =
                    Some(ledger.attach_artifact(b"fictional receipt").unwrap())
            }
        }
        let prepared = prepare_structured_receipt(&ledger, &receipt).unwrap();
        let sealed =
            record_structured_receipt(&ledger, &receipt, &prepared.preparation_hash).unwrap();
        // The first voucher's chain hash covers its exact stored bytes.
        assert_eq!(sealed.number, 1);
        observed.push(format!(
            "{name} {} {} {}",
            prepared.source_fingerprint, prepared.preparation_hash, sealed.hash
        ));
    }
    let expected: Vec<String> = GOLDEN_SINGLE_AMOUNT.iter().map(|s| s.to_string()).collect();
    assert_eq!(observed, expected, "{observed:#?}");
}

const GOLDEN_SINGLE_AMOUNT: [&str; 4] = [
    "domestic sha256:v1:4697873dbd0958e50b39b5e9d6be1c6c0f1e80465cd7ed2ae7cf0fb9807893f4 \
     sha256:v1:85804b9b69a87e9e8198cb7fbe208e787d391cb1e03597d30bfd3d4bf6ad5f2e \
     7f7bd9b630c81ea310d8e5a09dfb19f4544414317bc6c8d346f048cbc67a4458",
    "no-vat sha256:v1:f000dee1abbb53e46b0ac2160050ef69264f7c7738b104fae324bab14f132171 \
     sha256:v1:31f92c86092e2347e54518c04b65914f1e238ca1ccdb6d95f09b8903d56748cc \
     eb397a1713528ee4c161d6d946279f71370d3bca365a721ce85e21eea53f3e40",
    "eu-goods sha256:v1:a5b7428d923b2a8a9e832b360b84bc0fcbf0a870d17f97cf887fe8451e8f70f3 \
     sha256:v1:5bffd873b82ba66af8745bc947eed421efb422fdded075d9791ae8e4b73de5f0 \
     ddcb4034222b8673bf98a72059173f04e87e9859c96531cccd8b1e03d174a1b5",
    "stated-absence sha256:v1:c77dadaed27a51dc35228dda5820edac3b4cf5621f431b1427443619f2755664 \
     sha256:v1:2acc13450cffd2a9101db4c71057b058615378c50f13d8b03ec1db487b0f41a5 \
     641c85c079887763e0a64b674e36c6e19f14d1c3bfab95a807a5ccabaa3b2d68",
];

#[test]
fn a_committed_receipt_replays_on_its_original_pin_while_an_uncommitted_approval_goes_stale() {
    const A: &str =
        "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b";
    const B: &str =
        "fi-general-2026@78e58a8c564b4249568d19ad30af377a25172f3588cb6fe51becd438e5751e7c";
    let home = init_home();
    let ledger = Ledger::open(home.path()).unwrap();
    let committed = attached(&ledger, input(json!({"type": "no-vat"})));
    let prepared = prepare_structured_receipt(&ledger, &committed).unwrap();
    assert_eq!(prepared.chart_version, A);
    let first = record_structured_receipt(&ledger, &committed, &prepared.preparation_hash).unwrap();
    assert_eq!(first.chart_version, A);

    // An approval prepared but not yet committed before the selection moved.
    let mut pending = attached(&ledger, input(json!({"type": "no-vat"})));
    pending.natural_key = Some("receipt:fictional-uncommitted".into());
    let pending_prepared = prepare_structured_receipt(&ledger, &pending).unwrap();
    assert_eq!(pending_prepared.chart_version, A);

    std::fs::write(
        home.path().join("masterdata/reference/chart_version"),
        serde_json::json!({
            "schema_version": 2,
            "base": A,
            "changes": [{"year": 2026, "start": "2026-01-01", "version": B}]
        })
        .to_string(),
    )
    .unwrap();
    let ledger = Ledger::open(home.path()).unwrap();

    let replay_prepared = prepare_structured_receipt(&ledger, &committed).unwrap();
    assert_eq!(replay_prepared.chart_version, A);
    assert_eq!(replay_prepared.preparation_hash, prepared.preparation_hash);
    let replay =
        record_structured_receipt(&ledger, &committed, &prepared.preparation_hash).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.number, first.number);
    assert_eq!(replay.chart_version, A);

    let fresh = prepare_structured_receipt(&ledger, &pending).unwrap();
    assert_eq!(fresh.chart_version, B);
    let err = record_structured_receipt(&ledger, &pending, &pending_prepared.preparation_hash)
        .unwrap_err();
    assert_eq!(err.error_code(), "CAPTURE_PREPARATION_CHANGED");
    assert_eq!(voucher_count(home.path()), 1);
}
