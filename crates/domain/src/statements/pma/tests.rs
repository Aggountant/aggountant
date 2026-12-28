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
    assert!(error.to_string().contains("account 6100"));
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
