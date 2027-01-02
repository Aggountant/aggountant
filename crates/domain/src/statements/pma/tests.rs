use super::*;
use aggountant_model::{AccountId, Posting, Side, VoucherDraft};

fn chart() -> Vec<Account> {
    #[derive(Deserialize)]
    struct Chart {
        accounts: Vec<Account>,
    }
    serde_json::from_str::<Chart>(include_str!("../../../../ledger/data/fi-general-2026.json"))
        .unwrap()
        .accounts
}

fn compute(legs: &[(&str, i64, i64)]) -> Result<Statements, DomainError> {
    let day = Date::parse("2026-03-31").unwrap();
    let chart_version = policy().charts[0].clone();
    let postings = legs
        .iter()
        .flat_map(|&(id, debit, credit)| {
            [(debit, Side::Debit), (credit, Side::Credit)]
                .into_iter()
                .filter(move |(amount, _)| *amount != 0)
                .map(move |(amount, side)| Posting {
                    account: AccountId::new(id).unwrap(),
                    amount: Money::new(Decimal::from(amount), eur()),
                    side,
                    vat_code: None,
                })
        })
        .collect();
    let draft = VoucherDraft::new(day, day, "Synthetic example".into(), postings, None).unwrap();
    let voucher = VoucherBody::from_draft(&draft, 1, chart_version.clone()).unwrap();
    compute_statements(
        &FiscalYear::calendar(2026).unwrap(),
        None,
        &[voucher],
        &chart(),
        kpa_policy(),
        StatementProvenance {
            chart_version,
            policy_set: "synthetic".into(),
            kpa_policy_version: statutory_policy_version().into(),
        },
    )
}

fn figures<'a>(rows: impl IntoIterator<Item = &'a StatementRow>) -> Vec<(&'a str, &'a str)> {
    rows.into_iter()
        .map(|r| (r.row_id.as_str(), r.amount.as_str()))
        .collect()
}

#[test]
fn service_company_vat_refund_and_bank_overdraft() {
    let s = compute(&[
        ("2000", 0, 2500),
        ("1910", 5010, 12550), // share capital and bank movements
        ("4400", 10000, 0),
        ("1763", 2550, 2550), // purchase and input VAT clearing
        ("3020", 0, 2000),
        ("2939", 2550, 510), // sale and net VAT receivable
    ])
    .unwrap();
    assert_eq!(
        figures(&s.income),
        [
            ("IS-1", "2000.00"),
            ("IS-5", "10000.00"),
            ("IS-5b", "10000.00"),
            ("IS-9", "-8000.00"),
            ("IS-11", "-8000.00"),
            ("IS-15", "-8000.00"),
        ]
    );
    assert_eq!(
        figures(&s.balance),
        [
            ("BS-A", "2040.00"),
            ("BS-A-B", "2040.00"),
            ("BS-A-BII", "2040.00"),
            ("BS-A-BII5", "2040.00"),
            ("BS-L", "2040.00"),
            ("BS-LA", "-5500.00"),
            ("BS-LAI", "2500.00"),
            ("BS-LAVI", "-8000.00"),
            ("BS-LD", "7540.00"),
            ("BS-LD3", "7540.00"),
        ]
    );
    assert_eq!(s.assets_total, "2040.00");
    assert_eq!(s.equity_liabilities_total, "2040.00");
    assert!(s.balanced);
    let notice = s.maturity_notice.as_ref().unwrap();
    assert_eq!(notice.code, "STATEMENTS_MATURITY_ASSUMED_CURRENT");
    assert_eq!(
        notice
            .accounts
            .iter()
            .map(|a| (a.account.as_str(), a.row_id.as_str(), a.amount.as_str()))
            .collect::<Vec<_>>(),
        [
            ("1910", "BS-LD3", "7540.00"),
            ("2939", "BS-A-BII5", "2040.00"),
        ]
    );
    assert!(notice.long_term_accounts.is_empty());
    let micro = s.abridged_micro().unwrap();
    assert_eq!(
        figures(micro.income),
        [
            ("IS-1", "2000.00"),
            ("IS-5", "10000.00"),
            ("IS-9", "-8000.00"),
            ("IS-11", "-8000.00"),
            ("IS-15", "-8000.00"),
        ]
    );
    assert_eq!(
        figures(micro.balance),
        [
            ("BS-A", "2040.00"),
            ("BS-A-B", "2040.00"),
            ("BS-A-BII", "2040.00"),
            ("BS-L", "2040.00"),
            ("BS-LA", "-5500.00"),
            ("BS-LAI", "2500.00"),
            ("BS-LAVI", "-8000.00"),
            ("BS-LD", "7540.00"),
        ]
    );
}

#[test]
fn equipment_depreciation_financing_appropriations_and_direct_taxes() {
    let s = compute(&[
        ("2000", 0, 2500),
        ("2050", 0, 1000),
        ("2250", 0, 500),
        ("2500", 0, 4000),
        ("2600", 0, 1000),
        ("1910", 15310, 5600),
        ("3020", 0, 6300),
        ("8000", 0, 10),
        ("8300", 150, 0),
        ("1150", 5000, 0),
        ("1160", 0, 1250),
        ("6000", 1250, 0),
        ("8800", 250, 0),
        ("2300", 0, 250),
        ("8820", 150, 0),
        ("2350", 0, 150),
        ("8900", 400, 0),
        ("8950", 50, 0),
    ])
    .unwrap();
    assert_eq!(
        figures(&s.income),
        [
            ("IS-1", "6300.00"),
            ("IS-7", "1250.00"),
            ("IS-7a", "1250.00"),
            ("IS-9", "5050.00"),
            ("IS-10", "-140.00"),
            ("IS-10d", "10.00"),
            ("IS-10g", "150.00"),
            ("IS-11", "4910.00"),
            ("IS-12", "400.00"),
            ("IS-12a", "250.00"),
            ("IS-12b", "150.00"),
            ("IS-13", "400.00"),
            ("IS-14", "50.00"),
            ("IS-15", "4060.00"),
        ]
    );
    assert_eq!(
        figures(&s.balance),
        [
            ("BS-A", "13460.00"),
            ("BS-A-A", "3750.00"),
            ("BS-A-AII", "3750.00"),
            ("BS-A-AII3", "3750.00"),
            ("BS-A-B", "9710.00"),
            ("BS-A-BIV", "9710.00"),
            ("BS-L", "13460.00"),
            ("BS-LA", "8060.00"),
            ("BS-LAI", "2500.00"),
            ("BS-LAIV", "1000.00"),
            ("BS-LAIV1", "1000.00"),
            ("BS-LAV", "500.00"),
            ("BS-LAVI", "4060.00"),
            ("BS-LB", "400.00"),
            ("BS-LB1", "250.00"),
            ("BS-LB2", "150.00"),
            ("BS-LD", "5000.00"),
            ("BS-LD3", "5000.00"),
        ]
    );
    let debt = s
        .balance
        .iter()
        .find(|r| r.row_id == "BS-LD")
        .unwrap()
        .presentation
        .as_ref()
        .unwrap();
    assert_eq!(debt.long_term.as_deref(), Some("4000.00"));
    assert_eq!(debt.short_term.as_deref(), Some("1000.00"));
    let notice = s.maturity_notice.as_ref().unwrap();
    assert_eq!(
        notice
            .accounts
            .iter()
            .map(|a| a.account.as_str())
            .collect::<Vec<_>>(),
        ["2600"]
    );
    assert_eq!(
        notice
            .long_term_accounts
            .iter()
            .map(|a| (a.account.as_str(), a.row_id.as_str(), a.amount.as_str()))
            .collect::<Vec<_>>(),
        [("2500", "BS-LD3", "4000.00")]
    );
    assert!(
        notice.message.contains("instalment") && notice.message.contains("short-term"),
        "{}",
        notice.message
    );
    assert!(s.balanced);
}

#[test]
fn wages_and_two_kinds_of_employer_cost() {
    let s = compute(&[
        ("1910", 12500, 4500),
        ("2000", 0, 2500),
        ("3020", 0, 10000),
        ("5000", 4500, 0),
        ("5100", 500, 0),
        ("5400", 800, 0),
        ("5500", 200, 0),
        ("2770", 0, 700),
        ("2780", 0, 200),
        ("2760", 0, 600),
    ])
    .unwrap();
    assert_eq!(
        figures(&s.income),
        [
            ("IS-1", "10000.00"),
            ("IS-6", "6000.00"),
            ("IS-6a", "5000.00"),
            ("IS-6b", "1000.00"),
            ("IS-6ba", "800.00"),
            ("IS-6bb", "200.00"),
            ("IS-9", "4000.00"),
            ("IS-11", "4000.00"),
            ("IS-15", "4000.00"),
        ]
    );
    assert_eq!(
        figures(&s.balance),
        [
            ("BS-A", "8000.00"),
            ("BS-A-B", "8000.00"),
            ("BS-A-BIV", "8000.00"),
            ("BS-L", "8000.00"),
            ("BS-LA", "6500.00"),
            ("BS-LAI", "2500.00"),
            ("BS-LAVI", "4000.00"),
            ("BS-LD", "1500.00"),
            ("BS-LD10", "900.00"),
            ("BS-LD11", "600.00"),
        ]
    );
    assert!(s.balanced);
}

#[test]
fn every_bundled_account_has_one_compatible_row_or_a_named_refusal() {
    for account in chart() {
        let id = account.id.as_str();
        let row = policy()
            .rows
            .iter()
            .find(|r| r.accounts.iter().any(|a| a == id));
        if let Some(row) = row {
            assert!(row.accepts(account.kind), "{id} maps to the wrong side");
        } else {
            assert!(
                policy().refused.contains_key(id),
                "missing PMA mapping for {id}"
            );
        }
    }
}

#[test]
fn receivable_and_payable_accounts_are_recognised_from_the_layout() {
    for account in ["1250", "1700", "1710", "1730", "2500", "2700", "2740"] {
        assert!(
            is_receivable_or_payable_account(account),
            "{account} is a receivable or payable account"
        );
    }
    // Legitimately opposite-side accounts (VAT, accruals, overdraft), contra
    // assets, cash and other balance-sheet accounts are not this finding.
    for account in [
        "1130", "1160", "1750", "1763", "1900", "1910", "2760", "2939",
    ] {
        assert!(
            !is_receivable_or_payable_account(account),
            "{account} is not a wrong-sign receivable or payable"
        );
    }
}

#[test]
fn generic_impairment_does_not_reduce_operating_result_by_guess() {
    let error = compute(&[("1910", 0, 1000), ("1800", 1000, 500), ("6100", 500, 0)]).unwrap_err();
    let message = error.to_string();
    assert!(message.contains("account 6100"));
    // Chart A does not contain the newer specific accounts, so it is not told
    // to post to an account its chart does not have.
    assert!(!message.contains("6110"), "{message}");
}

#[test]
fn accepts_only_reversals_with_an_explicit_destination() {
    let s = compute(&[
        ("1763", 0, 20),
        ("1750", 0, 30),
        ("2760", 40, 0),
        ("1910", 10, 0),
    ])
    .unwrap();
    let rows = figures(&s.balance);
    assert!(rows.contains(&("BS-A-BII7", "40.00")));
    assert!(rows.contains(&("BS-LD10", "20.00")));
    assert!(rows.contains(&("BS-LD11", "30.00")));
    for (account, debit, credit, other) in [
        ("1900", 0, 1, ("1910", 1, 0)),
        ("8600", 0, 1, ("1910", 1, 0)),
        ("9999", 1, 0, ("3000", 0, 1)),
    ] {
        let error = compute(&[(account, debit, credit), other]).unwrap_err();
        assert!(error.to_string().contains(account), "{error}");
    }
}

#[test]
fn investments_are_not_listed_as_receivables_in_the_maturity_notice() {
    // 1700 trade receivable, 1800/1810 are financial securities (B III), not
    // receivables (B II), even though their row ids share the BS-A-BII prefix.
    let s = compute(&[
        ("2000", 0, 1700),
        ("1700", 500, 0),
        ("1800", 1000, 0),
        ("1810", 200, 0),
    ])
    .unwrap();
    let notice = s.maturity_notice.as_ref().unwrap();
    let accounts: Vec<&str> = notice.accounts.iter().map(|a| a.account.as_str()).collect();
    assert_eq!(accounts, ["1700"]);
    assert!(notice.long_term_accounts.is_empty());
}

#[test]
fn edition_a_maturity_notice_text_is_frozen() {
    let s = compute(&[("2000", 0, 1000), ("2500", 0, 2000), ("1910", 3000, 0)]).unwrap();
    let notice = s.maturity_notice.as_ref().unwrap();
    assert_eq!(
        notice.message,
        "The listed current balances are presented as due within one year of fiscal year-end based on their accounts, and the listed long-term balances as due after one year. Check the due dates before approving. Reclassify any long-term portion of a current balance to a suitable long-term account of the same nature, and reclassify the instalment of a long-term balance due within one year to a suitable short-term account. If the chart lacks a suitable account (for example for long-term trade receivables), arrange its separate statutory presentation with the preparer; do not move it to an unrelated account."
    );
}

#[test]
fn a_long_term_balance_is_listed_and_gets_the_instalment_reminder() {
    let s = compute(&[("2000", 0, 1000), ("2500", 0, 2000), ("1910", 3000, 0)]).unwrap();
    let notice = s.maturity_notice.as_ref().unwrap();
    assert!(notice.accounts.is_empty());
    assert_eq!(
        notice
            .long_term_accounts
            .iter()
            .map(|a| (a.account.as_str(), a.amount.as_str()))
            .collect::<Vec<_>>(),
        [("2500", "2000.00")]
    );
    let message = &notice.message;
    for needle in ["long-term", "instalment", "within one year", "short-term"] {
        assert!(message.contains(needle), "missing {needle}: {message}");
    }
}

#[test]
fn a_leaf_row_that_carries_its_own_postings_is_not_a_subtotal_and_rows_sum() {
    // 1120/1130 map to BS-A-AII2, which has an empty lease placeholder child. Its
    // own posting must not be hidden behind subtotal=true; the same holds for
    // 8000 on IS-10d and 1100 on BS-A-AII1.
    let s = compute(&[
        ("2000", 0, 20000),
        ("1910", 20000, 0),
        ("1120", 5000, 0),
        ("1130", 0, 1000),
        ("1150", 4000, 0),
        ("1160", 0, 500),
        ("1100", 2000, 0),
        ("2500", 0, 9500),
        ("8000", 300, 0),
        ("3020", 0, 300),
    ])
    .unwrap();
    let subtotal = |statement: &[StatementRow], id: &str| -> bool {
        statement
            .iter()
            .find(|r| r.row_id == id)
            .unwrap_or_else(|| panic!("missing row {id}"))
            .presentation
            .as_ref()
            .unwrap()
            .subtotal
    };
    assert!(!subtotal(&s.balance, "BS-A-AII2"));
    assert!(!subtotal(&s.income, "IS-10d"));
    assert!(!subtotal(&s.balance, "BS-A-AII1"));
    // Summing the non-subtotal rows of each side gives the statement totals.
    let mut leaf_assets = Decimal::ZERO;
    let mut leaf_funding = Decimal::ZERO;
    for row in &s.balance {
        let presentation = row.presentation.as_ref().unwrap();
        if presentation.subtotal {
            continue;
        }
        let amount: Decimal = row.amount.parse().unwrap();
        match row.nature {
            RowNature::Assets => leaf_assets += amount,
            RowNature::EquityLiabilities => leaf_funding += amount,
            _ => panic!("non-balance row {}", row.row_id),
        }
    }
    assert_eq!(statement_amount_str(leaf_assets), s.assets_total);
    assert_eq!(
        statement_amount_str(leaf_funding),
        s.equity_liabilities_total
    );
}

const A_VERSION: &str =
    "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b";
const B_VERSION: &str =
    "fi-general-2026@a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06";

fn a_accounts() -> Vec<Account> {
    #[derive(Deserialize)]
    struct Chart {
        accounts: Vec<Account>,
    }
    serde_json::from_str::<Chart>(include_str!("../../../../ledger/data/fi-general-2026.json"))
        .unwrap()
        .accounts
}

fn b_accounts() -> Vec<Account> {
    #[derive(Deserialize)]
    struct Chart {
        accounts: Vec<Account>,
    }
    serde_json::from_str::<Chart>(include_str!(
        "../../../../ledger/data/fi-general-2026-02.json"
    ))
    .unwrap()
    .accounts
}

fn retained() -> aggountant_model::AccountId {
    aggountant_model::AccountId::new("2250").unwrap()
}

fn prove(
    source: &Policy,
    destination: &Policy,
    source_accounts: &[Account],
    destination_accounts: &[Account],
    source_retained: &aggountant_model::AccountId,
    destination_retained: &aggountant_model::AccountId,
) -> Result<(), DomainError> {
    verify_extension_with_policies(
        source,
        destination,
        A_VERSION,
        B_VERSION,
        source_accounts,
        destination_accounts,
        source_retained,
        destination_retained,
    )
}

#[test]
fn pma_proof_accepts_the_bundled_extension_and_refuses_every_changed_dimension() {
    let source = legacy_policy().clone();
    let destination = policy().clone();
    let a = a_accounts();
    let b = b_accounts();
    prove(&source, &destination, &a, &b, &retained(), &retained())
        .expect("bundled extension proves");

    // Old account mapping moved to another compatible row.
    let mut moved = destination.clone();
    let old_row = moved
        .rows
        .iter_mut()
        .find(|row| row.accounts.iter().any(|account| account == "1700"))
        .unwrap();
    old_row.accounts.retain(|account| account != "1700");
    moved
        .rows
        .iter_mut()
        .find(|row| row.id == "BS-A-BII4")
        .unwrap()
        .accounts
        .push("1700".into());
    assert!(prove(&source, &moved, &a, &b, &retained(), &retained()).is_err());

    // Row definition changed.
    let mut relabelled = destination.clone();
    relabelled
        .rows
        .iter_mut()
        .find(|row| row.id == "IS-8")
        .unwrap()
        .label = "Muutettu".into();
    assert!(prove(&source, &relabelled, &a, &b, &retained(), &retained()).is_err());

    // Refusal reason changed for an old refused account.
    let mut refusal = destination.clone();
    refusal
        .refused
        .insert("6100".into(), "another reason".into());
    assert!(prove(&source, &refusal, &a, &b, &retained(), &retained()).is_err());
    // A refusal alternative that is not a mapped destination account.
    let mut bad_hint = destination.clone();
    bad_hint
        .refusal_alternatives
        .insert("4100".into(), vec!["9999".into()]);
    assert!(prove(&source, &bad_hint, &a, &b, &retained(), &retained()).is_err());

    // Contra and opposite treatments changed for old accounts.
    let mut contra = destination.clone();
    contra.contra.retain(|account| account != "1130");
    assert!(prove(&source, &contra, &a, &b, &retained(), &retained()).is_err());
    let mut opposite = destination.clone();
    opposite.opposite.remove("2760");
    assert!(prove(&source, &opposite, &a, &b, &retained(), &retained()).is_err());

    // Old maturity treatment changed; a new account put on a row without maturity disclosure.
    let mut maturity = destination.clone();
    maturity.long_term.retain(|account| account != "2500");
    assert!(prove(&source, &maturity, &a, &b, &retained(), &retained()).is_err());
    let mut bad_long = destination.clone();
    bad_long.long_term.push("1210".into());
    assert!(prove(&source, &bad_long, &a, &b, &retained(), &retained()).is_err());

    // A new account without a compatible row.
    let mut extra = b.clone();
    extra.push(Account {
        id: AccountId::new("9990").unwrap(),
        name: "Synthetic unmapped".into(),
        kind: aggountant_model::AccountKind::Expense,
    });
    assert!(prove(&source, &destination, &a, &extra, &retained(), &retained()).is_err());
    let mut wrong_kind = b.clone();
    wrong_kind
        .iter_mut()
        .find(|account| account.id.as_str() == "7791")
        .unwrap()
        .kind = aggountant_model::AccountKind::Income;
    assert!(prove(
        &source,
        &destination,
        &a,
        &wrong_kind,
        &retained(),
        &retained()
    )
    .is_err());

    // Duplicate account mapping.
    let mut duplicate = destination.clone();
    duplicate
        .rows
        .iter_mut()
        .find(|row| row.id == "IS-13")
        .unwrap()
        .accounts
        .push("7791".into());
    assert!(prove(&source, &duplicate, &a, &b, &retained(), &retained()).is_err());

    // Retained earnings must stay on the retained row; current-year result stays refused.
    let other = AccountId::new("2000").unwrap();
    assert!(prove(&source, &destination, &a, &b, &retained(), &other).is_err());
    let mut current_result = destination.clone();
    current_result.refused.remove("2251");
    assert!(prove(&source, &current_result, &a, &b, &retained(), &retained()).is_err());
}

#[test]
fn proposed_additions_map_to_the_checked_rows_and_maturity_terms() {
    let expected = [
        ("1210", "BS-A-AIII3", false),
        ("1220", "BS-A-AIII4", false),
        ("1240", "BS-A-AIII2", false),
        ("1701", "BS-A-BII1", true),
        ("1711", "BS-A-BII4", true),
        ("1720", "BS-A-BII3", false),
        ("1721", "BS-A-BII3", true),
        ("1722", "BS-A-BII2", false),
        ("1723", "BS-A-BII2", true),
        ("1751", "BS-A-BII7", false),
        ("2030", "BS-LAIV2", false),
        ("2510", "BS-LD-subordinated", true),
        ("2520", "BS-LD9", true),
        ("2521", "BS-LD8", true),
        ("2522", "BS-LD5", true),
        ("2523", "BS-LD6", true),
        ("2610", "BS-LD-subordinated", false),
        ("2730", "BS-LD9", false),
        ("2731", "BS-LD8", false),
        ("2741", "BS-LD10", false),
        ("2761", "BS-LD11", false),
        ("4110", "IS-5ab", false),
        ("4200", "IS-2", false),
        ("4300", "IS-3", false),
        ("6110", "IS-7b", false),
        ("6120", "IS-7c", false),
        ("7791", "IS-8", false),
        ("7792", "IS-8", false),
        ("8001", "IS-10d", false),
        ("8020", "IS-10b", false),
        ("8030", "IS-10a", false),
        ("8040", "IS-10c", false),
        ("8041", "IS-10c-group", false),
        ("8050", "IS-10d-group", false),
        ("8310", "IS-10g", false),
        ("8320", "IS-10g-group", false),
        ("8360", "IS-10e", false),
        ("8370", "IS-10f", false),
        ("8840", "IS-12c", false),
        ("8910", "IS-13", false),
    ];
    let p = policy();
    let b = b_accounts();
    for (id, row_id, long_term) in expected {
        let account = b.iter().find(|account| account.id.as_str() == id).unwrap();
        let row = find_row(p, id).unwrap_or_else(|| panic!("missing PMA row for {id}"));
        assert_eq!(row.id, row_id, "{id}");
        assert!(row.accepts(account.kind), "{id}");
        assert_eq!(p.long_term.iter().any(|a| a == id), long_term, "{id}");
        assert!(!p.contra.iter().any(|a| a == id), "{id}");
        assert!(!p.opposite.contains_key(id), "{id}");
        assert!(!p.refused.contains_key(id), "{id}");
    }
    assert!(p.charts.contains(&B_VERSION.to_string()));
    assert!(p.charts.contains(&A_VERSION.to_string()));
    assert!(!p.refused.contains_key("7791"));
    assert!(!p.refused.contains_key("8020"));
    assert!(p.refused.contains_key("4100"));
    assert!(p.refused.contains_key("6100"));
    assert!(p.refused.contains_key("8010"));
    assert_eq!(p.refusal_alternatives["4100"], ["4110", "4200"]);
    assert_eq!(
        p.refusal_alternatives["6100"],
        ["6110", "6120", "8360", "8370"]
    );
    assert_eq!(
        p.refusal_alternatives["8010"],
        ["8001", "8020", "8030", "8040", "8041"]
    );
}

#[test]
fn statements_sealed_before_comparisons_keep_their_exact_bytes() {
    let statements = compute(&[("1910", 2500, 0), ("2000", 0, 2500)]).unwrap();
    let bytes = statements.canonical_bytes();
    assert!(!String::from_utf8_lossy(&bytes).contains("comparison"));
    let decoded: Statements = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(decoded.comparison, None);
    assert_eq!(decoded.canonical_bytes(), bytes);
    assert_eq!(decoded.statements_hash(), statements.statements_hash());
}

#[test]
fn a_shown_memo_child_does_not_add_to_its_parent_or_mark_it_subtotal() {
    let rows = [
        Row {
            id: "IS-10d".into(),
            label: "Other interest income".into(),
            nature: RowNature::Revenue,
            parent: Some("IS-10".into()),
            accounts: vec![],
            required: false,
            running: false,
            detail: false,
        },
        Row {
            id: "IS-10d-group".into(),
            label: "From group companies".into(),
            nature: RowNature::Revenue,
            parent: Some("IS-10d".into()),
            accounts: vec![],
            required: false,
            running: false,
            detail: false,
        },
    ];
    let mut figures: BTreeMap<&str, Figure> = BTreeMap::new();
    figures.insert(
        "IS-10d-group",
        Figure {
            amount: Decimal::from(1000),
            long: Decimal::ZERO,
            visible: true,
            subtotal: false,
        },
    );
    fold(&mut figures, rows.iter());
    assert_eq!(figures.get("IS-10d").unwrap().amount, Decimal::ZERO);
    assert!(!figures.get("IS-10d").unwrap().subtotal);
    assert_eq!(
        figures.get("IS-10d-group").unwrap().amount,
        Decimal::from(1000)
    );
}

#[test]
fn statements_sealed_before_maturity_and_comparison_changes_keep_bytes_and_hash() {
    // Current projection with both current and long-term balances gives the newer
    // notice shape; removing `long_term_accounts` reconstructs an old sealed set.
    let statements = compute(&[
        ("1910", 4500, 0),
        ("1700", 500, 0),
        ("2000", 0, 3000),
        ("2500", 0, 2000),
    ])
    .unwrap();
    let current = String::from_utf8(statements.canonical_bytes()).unwrap();
    let key = "\"long_term_accounts\":";
    let key_at = current.find(key).expect("long-term notice field");
    let comma_at = current[..key_at].rfind(',').expect("field separator");
    let bracket_at = current[key_at..].find('[').unwrap() + key_at;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut end = None;
    for (offset, ch) in current[bracket_at..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(bracket_at + offset + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let end = end.expect("closing array bracket");
    let old_bytes = format!("{}{}", &current[..comma_at], &current[end..]).into_bytes();
    assert!(!String::from_utf8_lossy(&old_bytes).contains("long_term_accounts"));
    assert!(!String::from_utf8_lossy(&old_bytes).contains("comparison"));

    let decoded: Statements = serde_json::from_slice(&old_bytes).unwrap();
    assert_eq!(decoded.canonical_bytes(), old_bytes);
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(&old_bytes);
    assert_eq!(decoded.statements_hash(), hex::encode(digest.finalize()));
}

#[test]
fn maturity_schedule_splits_trade_receivables_and_payables_and_refuses_overrides() {
    use crate::statements::{
        build_maturity_supplement, entered_statement_comparison, MaturityPeriod, MaturitySchedule,
        MaturityScheduleEntry, MATURITY_SCHEDULE_VERSION,
    };
    let eur = Currency::new("EUR").unwrap();
    let schedule = |period, row_id: &str, long: &str| MaturitySchedule {
        version: MATURITY_SCHEDULE_VERSION,
        entries: vec![MaturityScheduleEntry {
            period,
            row_id: row_id.into(),
            long_term: Money::parse(long, eur.clone()).unwrap(),
            source: "Synthetic agreement".into(),
        }],
    };
    let before = compute(&[("1700", 10000, 0), ("2000", 0, 10000)]).unwrap();
    let original_bytes = before.canonical_bytes();
    assert!(before.maturity.is_none());
    let supplement = build_maturity_supplement(
        &before,
        Some(&schedule(MaturityPeriod::Current, "BS-A-BII1", "6000.00")),
        &[],
        None,
    )
    .unwrap()
    .unwrap();
    assert_eq!(supplement.rows[0].row_id, "BS-A-BII1");
    assert_eq!(supplement.rows[0].long_term, "6000.00");
    assert_eq!(before.canonical_bytes(), original_bytes);
    assert_eq!(
        before
            .balance
            .iter()
            .find(|r| r.row_id == "BS-A-BII1")
            .unwrap()
            .amount,
        "10000.00"
    );

    // A generic payable row also needs evidenced maturity, and the derived
    // liability total carries the sum without changing the statement amount.
    let payable = compute(&[("1910", 10000, 0), ("2700", 0, 10000)]).unwrap();
    let supplement = build_maturity_supplement(
        &payable,
        Some(&schedule(MaturityPeriod::Current, "BS-LD6", "4000.00")),
        &[],
        None,
    )
    .unwrap()
    .unwrap();
    assert!(supplement
        .rows
        .iter()
        .any(|r| r.row_id == "BS-LD6" && r.long_term == "4000.00"));
    assert!(supplement
        .rows
        .iter()
        .any(|r| r.row_id == "BS-LD" && r.long_term == "4000.00"));
    // The verified aggregate is recomputed from leaf rows next year, not passed
    // as a subtotal input that would be refused.
    let mut sealed_payable = payable.clone();
    sealed_payable.maturity = Some(supplement.clone());
    let prior_rows =
        crate::statements::verify_maturity_supplement(&sealed_payable, &supplement).unwrap();
    assert!(prior_rows.iter().all(|r| r.row_id != "BS-LD"));
    let mut next_payable = payable.clone();
    next_payable.maturity = None;
    next_payable.comparison = Some(StatementComparison::Entered(
        ComparisonFigures::from_statements(&payable, None),
    ));
    let next_supplement = build_maturity_supplement(&next_payable, None, &prior_rows, None)
        .unwrap()
        .unwrap();
    assert!(next_supplement
        .rows
        .iter()
        .any(|r| r.period == MaturityPeriod::Entered && r.row_id == "BS-LD6"));

    // A row the chart already classifies long-term cannot be overridden.
    let classified = compute(&[("1910", 2000, 0), ("2500", 0, 2000)]).unwrap();
    let error = build_maturity_supplement(
        &classified,
        Some(&schedule(MaturityPeriod::Current, "BS-LD3", "1000.00")),
        &[],
        None,
    )
    .unwrap_err();
    assert!(error
        .to_string()
        .contains("already has a classified long-term portion"));

    // The amount is bounded by the row balance; zero is an explicit confirmation.
    assert!(build_maturity_supplement(
        &before,
        Some(&schedule(MaturityPeriod::Current, "BS-A-BII1", "10000.01")),
        &[],
        None,
    )
    .is_err());
    let zero = build_maturity_supplement(
        &before,
        Some(&schedule(MaturityPeriod::Current, "BS-A-BII1", "0.00")),
        &[],
        None,
    )
    .unwrap()
    .unwrap();
    assert_eq!(zero.rows[0].long_term, "0.00");

    // An entered comparison may schedule its previous year's unresolved row.
    let rows = vec![
        ("IS-15".to_string(), Decimal::ZERO),
        ("BS-A".to_string(), Decimal::from(10000)),
        ("BS-A-B".to_string(), Decimal::from(10000)),
        ("BS-A-BII1".to_string(), Decimal::from(10000)),
        ("BS-L".to_string(), Decimal::from(10000)),
        ("BS-LA".to_string(), Decimal::from(10000)),
        ("BS-LAI".to_string(), Decimal::from(10000)),
    ];
    let mut entered = before.clone();
    entered.comparison = Some(entered_statement_comparison(2025, None, &rows).unwrap());
    let supplement = build_maturity_supplement(
        &entered,
        Some(&schedule(MaturityPeriod::Entered, "BS-A-BII1", "5000.00")),
        &[],
        None,
    )
    .unwrap()
    .unwrap();
    assert!(supplement.rows.iter().any(|r| {
        r.period == MaturityPeriod::Entered && r.row_id == "BS-A-BII1" && r.long_term == "5000.00"
    }));
    // Entered-period split is refused when there is no entered comparison.
    let error = build_maturity_supplement(
        &before,
        Some(&schedule(MaturityPeriod::Entered, "BS-A-BII1", "5000.00")),
        &[],
        None,
    )
    .unwrap_err();
    assert!(error.to_string().contains("entered comparison"));
}
