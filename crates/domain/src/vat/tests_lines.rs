//! Invoice VAT figures and multi-line receipts: the rounding rule, the line
//! composition, and exact recomputation of both from sealed provenance.

use super::*;

/// The default chart version the bundled role table knows.
fn chart() -> &'static str {
    "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b"
}

fn input(amount: &str, treatment: VatTreatment, source_vat: Option<&str>) -> VatExpandInput {
    let mut input = expand_input(amount, "7690", "2700", treatment, "2026-07-15");
    input.source_vat = source_vat.map(eur_money);
    input
}

fn line(amount: &str, net: &str, treatment: VatTreatment, vat: Option<&str>) -> VatExpandLine {
    VatExpandLine {
        amount: eur_money(amount),
        net_account: AccountId::new(net).unwrap(),
        treatment,
        source_vat: vat.map(eur_money),
    }
}

fn lines_input(lines: Vec<VatExpandLine>) -> VatExpandLinesInput {
    VatExpandLinesInput {
        lines,
        contra_account: AccountId::new("2700").unwrap(),
        document_date: date("2026-07-15"),
        posting_date: date("2026-07-16"),
        description: "Fictional supplier invoice".into(),
        attachment_ref: None,
    }
}

fn verify(draft: &VoucherDraft) -> Result<VatRecompute, DomainError> {
    let body = VoucherBody::from_draft(draft, 1, chart().to_string()).unwrap();
    let decoded: VoucherBody = serde_json::from_slice(&serde_json::to_vec(&body).unwrap()).unwrap();
    assert_eq!(
        decoded, body,
        "the body round-trips through its stored form"
    );
    verify_vat_expansion_with_role_table(&body, vat_account_role_table())?;
    verify_vat_expansion_for_seal_with_role_table(&body, vat_account_role_table())
}

fn amounts(draft: &VoucherDraft) -> Vec<(String, String, Side)> {
    draft
        .postings()
        .iter()
        .map(|p| {
            (
                p.account.as_str().to_string(),
                p.amount.amount_str(),
                p.side,
            )
        })
        .collect()
}

/// A gross of 53.94 at 25.5 % derives 10.96, and an invoice that states 10.95 or
/// 10.97 for it is a cent away: the invoice's figure is sealed, the net takes the
/// rest, and the voucher still reproduces from its provenance.
#[test]
fn an_invoice_vat_within_a_cent_replaces_the_derived_figure_and_reproduces() {
    let derived = vat_expand_with_role_table(
        &input("53.94", domestic_standard(), None),
        chart(),
        vat_account_role_table(),
    )
    .unwrap();
    // round(53.94 × 25.5 / 125.5) = round(10.9600) = 10.96
    assert_eq!(derived.postings()[1].amount.amount_str(), "10.96");

    for (stated, net) in [("10.95", "42.99"), ("10.97", "42.97")] {
        let draft = vat_expand_with_role_table(
            &input("53.94", domestic_standard(), Some(stated)),
            chart(),
            vat_account_role_table(),
        )
        .unwrap();
        assert_eq!(
            amounts(&draft),
            [
                ("7690".into(), net.into(), Side::Debit),
                ("1763".into(), stated.into(), Side::Debit),
                ("2700".into(), "53.94".into(), Side::Credit),
            ]
        );
        let expansion = &draft.vat_expansions()[0];
        assert_eq!(expansion.source_vat().unwrap().amount_str(), stated);
        assert!(matches!(
            verify(&draft).unwrap(),
            VatRecompute::Verified { .. }
        ));
    }

    // A stated figure equal to the derived one is the plain expansion, byte for byte.
    let same = vat_expand_with_role_table(
        &input("53.94", domestic_standard(), Some("10.96")),
        chart(),
        vat_account_role_table(),
    )
    .unwrap();
    assert_eq!(same, derived);
    assert!(same.vat_expansions()[0].source_vat().is_none());
}

#[test]
fn an_invoice_vat_beyond_a_cent_is_refused_with_both_figures_and_the_difference() {
    for (stated, difference) in [("10.98", "0.02"), ("10.94", "-0.02"), ("11.50", "0.54")] {
        let error = vat_expand_with_role_table(
            &input("53.94", domestic_standard(), Some(stated)),
            chart(),
            vat_account_role_table(),
        )
        .unwrap_err();
        assert_eq!(error.error_code(), "VAT_SOURCE_OUTSIDE_ROUNDING");
        let message = error.to_string();
        for part in [stated, "10.96", difference, "53.94", "25.5"] {
            assert!(message.contains(part), "{part} missing from: {message}");
        }
    }
    for malformed in ["-0.01", "10.955", "53.94"] {
        let error = vat_expand(&input("53.94", domestic_standard(), Some(malformed)));
        assert!(error.is_err(), "{malformed}");
    }
}

/// Passenger transport was taxed at 0 % from January to April 2023. Nothing is
/// rounded at 0 %, so a stated cent is not rounding and is refused.
#[test]
fn at_a_zero_rate_only_a_zero_invoice_vat_is_accepted() {
    let treatment = VatTreatment::DomesticInput {
        rate_class: "domestic-passenger-transport".into(),
    };
    let mut zero = expand_input("12.00", "7300", "2700", treatment, "2023-02-15");
    zero.source_vat = Some(eur_money("0.00"));
    let draft = vat_expand(&zero).unwrap();
    assert!(draft.vat_expansions()[0].source_vat().is_none());
    let mut cent = zero.clone();
    cent.source_vat = Some(eur_money("0.01"));
    let error = vat_expand(&cent).unwrap_err();
    assert_eq!(error.error_code(), "VAT_SOURCE_OUTSIDE_ROUNDING");
    assert!(
        error.to_string().contains("permitted rounding is 0.00"),
        "{error}"
    );
}

#[test]
fn an_invoice_vat_on_a_treatment_without_invoice_vat_is_refused() {
    for treatment in [
        VatTreatment::NoVat,
        reverse_charge(ReverseChargeScope::EuGoods),
        domestic_half_deductible(),
    ] {
        let error = vat_expand(&input("100.00", treatment.clone(), Some("0.00"))).unwrap_err();
        assert_eq!(error.error_code(), "VAT_STRUCTURE", "{treatment:?}");
    }
}

/// The tolerance's premise, checked exhaustively: for every net up to 200 euros at
/// every rate in the table, an invoice whose VAT is the net's VAT rounded half up
/// is never more than one cent from the figure derived from its gross.
#[test]
fn a_correctly_rounded_invoice_is_always_within_a_cent_of_the_gross_derived_figure() {
    let tolerance: Decimal = SOURCE_VAT_TOLERANCE.parse().unwrap();
    for percent in ["25.5", "24", "14", "13.5", "10", "0"] {
        let percent: Decimal = percent.parse().unwrap();
        for cents in 1..=20_000i64 {
            let net = Decimal::new(cents, 2);
            let vat = round_eur(net * percent / Decimal::from(100));
            let gross = net + vat;
            let derived = round_eur(gross * percent / (Decimal::from(100) + percent));
            assert!(
                (vat - derived).abs() <= tolerance,
                "net {net} at {percent} %: invoice {vat}, derived {derived}"
            );
        }
    }
}

/// Goods at 25.5 % and an invoicing fee without VAT, on one voucher: each line is
/// what it would be as a receipt of its own, and one contra leg carries the total.
#[test]
fn a_multi_line_receipt_composes_its_lines_and_reproduces_from_provenance() {
    let draft = vat_expand_lines_with_role_table(
        &lines_input(vec![
            line("125.50", "4000", domestic_standard(), None),
            line("4.90", "7690", VatTreatment::NoVat, None),
            line("12.40", "4000", domestic_standard(), Some("2.53")),
        ]),
        chart(),
        vat_account_role_table(),
    )
    .unwrap();
    assert_eq!(
        amounts(&draft),
        [
            ("4000".into(), "100.00".into(), Side::Debit),
            ("1763".into(), "25.50".into(), Side::Debit),
            ("7690".into(), "4.90".into(), Side::Debit),
            ("4000".into(), "9.87".into(), Side::Debit),
            ("1763".into(), "2.53".into(), Side::Debit),
            ("2700".into(), "142.80".into(), Side::Credit),
        ]
    );
    let lines = draft.vat_expansions();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].generated_vat_legs()[0].posting_index, 1);
    assert!(lines[1].generated_vat_legs().is_empty());
    assert_eq!(lines[2].generated_vat_legs()[0].posting_index, 4);
    // round(12.40 × 25.5 / 125.5) = 2.52; the invoice's 2.53 is recorded.
    assert_eq!(lines[2].source_vat().unwrap().amount_str(), "2.53");
    assert!(lines[0].source_vat().is_none());
    let stored = serde_json::to_value(&draft).unwrap();
    assert!(stored.get("vat_expansion").is_none());
    assert_eq!(stored["vat_expansion_lines"].as_array().unwrap().len(), 3);

    match verify(&draft).unwrap() {
        VatRecompute::VerifiedLines { treatments } => assert_eq!(treatments.len(), 3),
        other => panic!("expected VerifiedLines, got {other:?}"),
    }

    // A changed posting no longer reproduces.
    let mut postings = draft.postings().to_vec();
    postings[0].amount = eur_money("100.01");
    postings[5].amount = eur_money("142.81");
    let tampered = VoucherDraft::new(
        draft.document_date(),
        draft.posting_date(),
        draft.description().to_string(),
        postings,
        None,
    )
    .unwrap()
    .with_vat_expansion_lines(lines.to_vec())
    .unwrap();
    assert_eq!(verify(&tampered).unwrap_err().error_code(), "VAT_STRUCTURE");
}

#[test]
fn a_multi_line_receipt_names_the_line_it_refuses() {
    let error = vat_expand_lines_with_role_table(
        &lines_input(vec![
            line("125.50", "4000", domestic_standard(), None),
            line("12.40", "4000", domestic_standard(), Some("2.60")),
        ]),
        chart(),
        vat_account_role_table(),
    )
    .unwrap_err();
    assert_eq!(error.error_code(), "VAT_SOURCE_OUTSIDE_ROUNDING");
    assert!(error.to_string().contains("lines[1]"), "{error}");

    let one = vat_expand_lines_with_role_table(
        &lines_input(vec![line("125.50", "4000", domestic_standard(), None)]),
        chart(),
        vat_account_role_table(),
    )
    .unwrap_err();
    assert_eq!(one.error_code(), "VAT_STRUCTURE");
}

/// The stored forms are canonical: one line is `vat_expansion`, both members or a
/// one-element line list are refused on read.
#[test]
fn the_stored_expansion_forms_are_exclusive() {
    let draft = vat_expand_lines_with_role_table(
        &lines_input(vec![
            line("125.50", "4000", domestic_standard(), None),
            line("4.90", "7690", VatTreatment::NoVat, None),
        ]),
        chart(),
        vat_account_role_table(),
    )
    .unwrap();
    let mut value = serde_json::to_value(&draft).unwrap();
    let lines = value["vat_expansion_lines"].clone();
    value["vat_expansion"] = lines[0].clone();
    assert!(serde_json::from_value::<VoucherDraft>(value.clone()).is_err());
    value.as_object_mut().unwrap().remove("vat_expansion");
    value["vat_expansion_lines"] = serde_json::Value::Array(vec![lines[0].clone()]);
    assert!(serde_json::from_value::<VoucherDraft>(value).is_err());
}
