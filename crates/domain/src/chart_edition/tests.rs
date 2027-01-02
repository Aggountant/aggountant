use super::*;
use crate::statements::{
    compute_statements, entered_statement_comparison, kpa_policy, kpa_policy_for_chart,
    kpa_policy_version_for_chart, validate_kpa_policy, RowNature, StatementComparison,
    StatementProvenance, StatementRow, Statements,
};
use aggountant_model::{
    AccountId, Currency, Date, FiscalYear, Money, Posting, Side, VoucherBody, VoucherDraft,
};
use rust_decimal::Decimal;
use serde::Deserialize;

const A_VERSION: &str =
    "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b";
const B_VERSION: &str =
    "fi-general-2026@a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06";

const A_JSON: &str = include_str!("../../../ledger/data/fi-general-2026.json");
const B_JSON: &str = include_str!("../../../ledger/data/fi-general-2026-02.json");

fn eur() -> Currency {
    Currency::new("EUR").expect("EUR")
}

fn accounts(json: &str) -> Vec<Account> {
    #[derive(Deserialize)]
    struct Chart {
        accounts: Vec<Account>,
    }
    serde_json::from_str::<Chart>(json).unwrap().accounts
}

fn retained() -> AccountId {
    AccountId::new("2250").unwrap()
}

fn tables(version: &str) -> (VatAccountRoleTable, SettlementAccountRoleTable) {
    (
        VatAccountRoleTable::bundled().for_chart(version).unwrap(),
        SettlementAccountRoleTable::bundled()
            .for_chart(version)
            .unwrap(),
    )
}

fn mutate_table<T: serde::Serialize>(
    table: &T,
    mutate: impl FnOnce(&mut serde_json::Value),
) -> String {
    let mut value = serde_json::to_value(table).unwrap();
    mutate(&mut value);
    serde_json::to_string(&value).unwrap()
}

#[allow(clippy::too_many_arguments)]
fn proof(
    source_accounts: &[Account],
    source_vat: &VatAccountRoleTable,
    source_settlement: &SettlementAccountRoleTable,
    source_retained: &AccountId,
    destination_accounts: &[Account],
    destination_vat: &VatAccountRoleTable,
    destination_settlement: &SettlementAccountRoleTable,
    destination_retained: &AccountId,
) -> Result<(), DomainError> {
    verify_additive_edition(
        A_VERSION,
        source_accounts,
        source_vat,
        source_settlement,
        source_retained,
        B_VERSION,
        destination_accounts,
        destination_vat,
        destination_settlement,
        destination_retained,
    )
}

fn baseline() -> (
    Vec<Account>,
    VatAccountRoleTable,
    SettlementAccountRoleTable,
    Vec<Account>,
    VatAccountRoleTable,
    SettlementAccountRoleTable,
) {
    let (a_vat, a_settle) = tables(A_VERSION);
    let (b_vat, b_settle) = tables(B_VERSION);
    (
        accounts(A_JSON),
        a_vat,
        a_settle,
        accounts(B_JSON),
        b_vat,
        b_settle,
    )
}

#[test]
fn bundled_registry_proves_a_to_b_and_pins_the_versions() {
    assert_eq!(accounts(A_JSON).len(), 98);
    assert_eq!(accounts(B_JSON).len(), 138);
    let (a, av, aset, b, bv, bset) = baseline();
    proof(&a, &av, &aset, &retained(), &b, &bv, &bset, &retained())
        .expect("registered pair proves");
    // Every namespace character of the digest is pinned in the bundled data.
    let (_, _) = (A_VERSION, B_VERSION);
}

#[test]
fn proof_refuses_a_chart_that_is_not_a_strict_unchanged_superset() {
    let (a, av, aset, b, bv, bset) = baseline();
    let refuse = |changed: Vec<Account>| {
        let error = proof(
            &a,
            &av,
            &aset,
            &retained(),
            &changed,
            &bv,
            &bset,
            &retained(),
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("removes old account")
                || error.contains("changes old account")
                || error.contains("strict superset")
                || error.contains("duplicate account"),
            "{error}"
        );
    };
    // Not strictly larger.
    refuse(a.clone());
    // Old account removed.
    let mut removed = b.clone();
    removed.retain(|account| account.id.as_str() != "1910");
    refuse(removed);
    // Old name changed.
    let mut renamed = b.clone();
    renamed
        .iter_mut()
        .find(|account| account.id.as_str() == "1910")
        .unwrap()
        .name = "Käyttötili".into();
    refuse(renamed);
    // Old kind changed.
    let mut kind = b.clone();
    kind.iter_mut()
        .find(|account| account.id.as_str() == "1700")
        .unwrap()
        .kind = AccountKind::Liability;
    refuse(kind);
    // Duplicate id.
    let mut duplicate = b.clone();
    duplicate.push(duplicate[0].clone());
    refuse(duplicate);
}

#[test]
fn proof_refuses_changed_or_missing_vat_roles() {
    let (a, av, aset, b, bv, bset) = baseline();
    // Missing eu-goods target.
    let json = mutate_table(&bv, |value| {
        value["charts"][0]["reverse_charge_targets"]
            .as_array_mut()
            .unwrap()
            .retain(|target| target["scope"] != "eu-goods");
    });
    let changed = VatAccountRoleTable::from_json(&json).unwrap();
    assert!(proof(
        &a,
        &av,
        &aset,
        &retained(),
        &b,
        &changed,
        &bset,
        &retained()
    )
    .is_err());

    // Changed mistag guard.
    let json = mutate_table(&bv, |value| {
        value["charts"][0]["mistag_guards"][0]["account"] = serde_json::json!("7020");
    });
    let changed = VatAccountRoleTable::from_json(&json).unwrap();
    assert!(proof(
        &a,
        &av,
        &aset,
        &retained(),
        &b,
        &changed,
        &bset,
        &retained()
    )
    .is_err());

    // Incomplete coverage.
    let json = mutate_table(&bv, |value| {
        value["charts"][0]["accounts"]
            .as_array_mut()
            .unwrap()
            .retain(|role| role["role"] != "tagged-only");
        value["charts"][0]["reverse_charge_targets"] = serde_json::json!([]);
        value["charts"][0]["domestic_input_account"] = serde_json::json!("1763");
    });
    let changed = VatAccountRoleTable::from_json(&json).unwrap();
    assert!(proof(
        &a,
        &av,
        &aset,
        &retained(),
        &b,
        &changed,
        &bset,
        &retained()
    )
    .is_err());

    // New account carrying a VAT role.
    let json = mutate_table(&bv, |value| {
        value["charts"][0]["accounts"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"account": "1210", "role": "input-vat"}));
    });
    let changed = VatAccountRoleTable::from_json(&json).unwrap();
    assert!(proof(
        &a,
        &av,
        &aset,
        &retained(),
        &b,
        &changed,
        &bset,
        &retained()
    )
    .is_err());
}

#[test]
fn proof_refuses_missing_changed_or_new_settlement_roles() {
    let (a, av, aset, b, bv, bset) = baseline();
    // Missing settlement evidence is refused and points at upgrade.
    let missing = SettlementAccountRoleTable::empty();
    let error = proof(&a, &av, &aset, &retained(), &b, &bv, &missing, &retained())
        .unwrap_err()
        .to_string();
    assert!(error.contains("home upgrade"), "{error}");

    // Changed settlement set.
    let json = mutate_table(&bset, |value| {
        value["charts"][0]["accounts"] = serde_json::json!(["1910"]);
    });
    let changed = SettlementAccountRoleTable::from_json(&json).unwrap();
    assert!(proof(&a, &av, &aset, &retained(), &b, &bv, &changed, &retained()).is_err());

    // New account carrying a settlement role.
    let json = mutate_table(&bset, |value| {
        value["charts"][0]["accounts"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!("1210"));
    });
    let changed = SettlementAccountRoleTable::from_json(&json).unwrap();
    let error = proof(&a, &av, &aset, &retained(), &b, &bv, &changed, &retained())
        .unwrap_err()
        .to_string();
    assert!(error.contains("new account 1210"), "{error}");
}

#[test]
fn proof_refuses_retained_result_changes_and_unrefused_current_result() {
    let (a, av, aset, b, bv, bset) = baseline();
    assert!(proof(&a, &av, &aset, &retained(), &b, &bv, &bset, &retained()).is_ok());
    // Different retained account (still equity, but not on the retained-earnings row).
    let other = AccountId::new("2000").unwrap();
    assert!(proof(&a, &av, &aset, &retained(), &b, &bv, &bset, &other).is_err());
    // Current-year result account is never a role target.
    let current = AccountId::new("2251").unwrap();
    assert!(proof(&a, &av, &aset, &current, &b, &bv, &bset, &current).is_err());
    // Non-equity account.
    let liability = AccountId::new("1910").unwrap();
    assert!(proof(&a, &av, &aset, &liability, &b, &bv, &bset, &liability).is_err());
    // Source and destination role disagreement.
    assert!(proof(&a, &av, &aset, &retained(), &b, &bv, &bset, &other).is_err());
}

#[test]
fn proof_refuses_new_account_without_one_compatible_pma_and_kpa_destination() {
    let (a, av, aset, b, bv, bset) = baseline();
    // Extra unmapped account.
    let mut extra = b.clone();
    extra.push(Account {
        id: AccountId::new("9990").unwrap(),
        name: "Synthetic unmapped".into(),
        kind: AccountKind::Expense,
    });
    assert!(proof(&a, &av, &aset, &retained(), &extra, &bv, &bset, &retained()).is_err());
    // Kind incompatible with its PMA row (IS-8 is an expense row).
    let mut wrong_kind = b.clone();
    wrong_kind
        .iter_mut()
        .find(|account| account.id.as_str() == "7791")
        .unwrap()
        .kind = AccountKind::Income;
    assert!(proof(
        &a,
        &av,
        &aset,
        &retained(),
        &wrong_kind,
        &bv,
        &bset,
        &retained()
    )
    .is_err());
    // Kind incompatible with its KPA row (financial income row is revenue).
    let mut wrong_income = b.clone();
    wrong_income
        .iter_mut()
        .find(|account| account.id.as_str() == "8020")
        .unwrap()
        .kind = AccountKind::Expense;
    assert!(proof(
        &a,
        &av,
        &aset,
        &retained(),
        &wrong_income,
        &bv,
        &bset,
        &retained()
    )
    .is_err());
}

#[test]
fn kpa_b_policy_is_scoped_to_b_and_keeps_legacy_for_third_party_charts() {
    assert_eq!(kpa_policy().version, "2026-01");
    let b_policy = kpa_policy_for_chart(B_VERSION);
    assert_eq!(b_policy.version, "2026-02");
    assert_eq!(kpa_policy_version_for_chart(B_VERSION), "2026-02");
    assert_eq!(kpa_policy_version_for_chart("third-party@1"), "2026-01");

    for (row_id, account) in [
        ("IS-2", "4200"),
        ("IS-3", "4300"),
        ("IS-RAHOITUS-TUOTOT", "8001"),
        ("IS-RAHOITUS-TUOTOT", "8020"),
        ("IS-RAHOITUS-TUOTOT", "8030"),
        ("IS-RAHOITUS-TUOTOT", "8040"),
        ("IS-RAHOITUS-TUOTOT", "8041"),
        ("IS-RAHOITUS-TUOTOT", "8050"),
        ("IS-RAHOITUS-KULUT", "8310"),
        ("IS-RAHOITUS-KULUT", "8320"),
        ("IS-RAHOITUS-KULUT", "8360"),
        ("IS-RAHOITUS-KULUT", "8370"),
        ("IS-12c", "8840"),
        ("IS-TULOVEROT", "8910"),
    ] {
        let row = b_policy
            .rows
            .iter()
            .find(|row| row.row_id == row_id)
            .unwrap();
        assert!(
            row.accounts.iter().any(|a| a == account),
            "{account} missing from {row_id}"
        );
    }
    assert_eq!(
        crate::statements::row_for_account(
            b_policy,
            crate::statements::StatementKind::Balance,
            "2030"
        )
        .unwrap()
        .row_id,
        "BS-OMA-PAAOMA"
    );
    // The legacy policy is unchanged.
    assert!(!kpa_policy()
        .rows
        .iter()
        .any(|row| row.accounts.iter().any(|a| a == "8020")));
}

#[test]
fn proof_refuses_kpa_row_and_addition_drift() {
    let a = accounts(A_JSON);
    let b = accounts(B_JSON);
    let source = kpa_policy();
    let destination = kpa_policy_for_chart(B_VERSION);

    // Uncovered addition: B's financial income row loses the explicit 8020 entry.
    let mut uncovered = destination.clone();
    uncovered
        .rows
        .iter_mut()
        .find(|row| row.row_id == "IS-RAHOITUS-TUOTOT")
        .unwrap()
        .accounts
        .retain(|account| account != "8020");
    assert!(verify_kpa_extension(source, &uncovered, &a, &b).is_err());

    // Changed old row definition.
    let mut relabelled = destination.clone();
    relabelled
        .rows
        .iter_mut()
        .find(|row| row.row_id == "IS-LIIKEVAIHTO")
        .unwrap()
        .label = "Myynti (muutettu)".into();
    assert!(verify_kpa_extension(source, &relabelled, &a, &b).is_err());

    // Old account mapping moved: give old 3000 a more specific row in B.
    let mut moved = destination.clone();
    moved
        .rows
        .iter_mut()
        .find(|row| row.row_id == "IS-MUUT-TUOTOT")
        .unwrap()
        .accounts
        .push("3000".into());
    assert!(verify_kpa_extension(source, &moved, &a, &b).is_err());

    // A non-addition account prefix appears on a row.
    let mut stray = destination.clone();
    stray
        .rows
        .iter_mut()
        .find(|row| row.row_id == "IS-TULOVEROT")
        .unwrap()
        .accounts
        .push("9999".into());
    assert!(verify_kpa_extension(source, &stray, &a, &b).is_err());

    // New account has the wrong kind for its row.
    let mut wrong = b.clone();
    wrong
        .iter_mut()
        .find(|account| account.id.as_str() == "8020")
        .unwrap()
        .kind = AccountKind::Expense;
    assert!(verify_kpa_extension(source, destination, &a, &wrong).is_err());
}

#[test]
fn kpa_b_policy_covers_every_b_chart_account() {
    let b = accounts(B_JSON);
    let policy = kpa_policy_for_chart(B_VERSION);
    validate_kpa_policy(policy).unwrap();
    for account in &b {
        let statement = if matches!(account.kind, AccountKind::Income | AccountKind::Expense) {
            crate::statements::StatementKind::Income
        } else {
            crate::statements::StatementKind::Balance
        };
        let row = crate::statements::row_for_account(policy, statement, account.id.as_str())
            .unwrap_or_else(|| panic!("KPA B policy misses {}", account.id));
        let ok = matches!(
            (account.kind, row.nature),
            (AccountKind::Income, RowNature::Revenue)
                | (AccountKind::Expense, RowNature::Expense)
                | (AccountKind::Asset, RowNature::Assets)
                | (
                    AccountKind::Liability | AccountKind::Equity,
                    RowNature::EquityLiabilities
                )
        );
        assert!(
            ok,
            "{} ({:?}) maps to incompatible row {}",
            account.id, account.kind, row.row_id
        );
    }
}

fn voucher(number: u64, chart_version: &str, legs: &[(&str, i64, i64)]) -> VoucherBody {
    let day = Date::parse("2026-06-30").unwrap();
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
    VoucherBody::from_draft(&draft, number, chart_version.into()).unwrap()
}

fn b_statements_result(legs: &[(&str, i64, i64)]) -> Result<Statements, DomainError> {
    let chart = accounts(B_JSON);
    let policy = kpa_policy_for_chart(B_VERSION);
    compute_statements(
        &FiscalYear::calendar(2026).unwrap(),
        None,
        &[voucher(1, B_VERSION, legs)],
        &chart,
        policy,
        StatementProvenance {
            chart_version: B_VERSION.into(),
            policy_set: "synthetic".into(),
            kpa_policy_version: crate::statements::statutory_policy_version().into(),
        },
    )
}

fn b_statements(legs: &[(&str, i64, i64)]) -> Statements {
    b_statements_result(legs).unwrap()
}

fn figures<'a>(rows: impl IntoIterator<Item = &'a StatementRow>) -> Vec<(&'a str, &'a str)> {
    rows.into_iter()
        .map(|row| (row.row_id.as_str(), row.amount.as_str()))
        .collect()
}

#[test]
fn b_pma_rendering_covers_new_accounts_maturity_and_both_impairment_signs() {
    let s = b_statements(&[
        ("2000", 0, 1000),
        ("1910", 1644, 0),
        ("1210", 100, 0),
        ("1220", 50, 0),
        ("1701", 200, 0),
        ("1720", 40, 0),
        ("1721", 60, 0),
        ("1751", 30, 0),
        ("2510", 0, 300),
        ("2520", 0, 200),
        ("2610", 0, 100),
        ("2730", 0, 50),
        ("2741", 0, 25),
        ("2761", 0, 15),
        ("7791", 10, 0),
        ("7792", 20, 0),
        ("3020", 0, 500),
        ("8020", 0, 30),
        ("8310", 5, 0),
        ("8360", 7, 0),
        ("8370", 3, 0),
        ("8900", 40, 0),
        ("8910", 11, 0),
    ]);
    let rows = figures(&s.balance);
    assert!(rows.contains(&("BS-A-AIII3", "100.00")), "{rows:?}");
    assert!(rows.contains(&("BS-A-AIII4", "50.00")), "{rows:?}");
    assert!(rows.contains(&("BS-A-BII1", "200.00")), "{rows:?}");
    assert!(rows.contains(&("BS-A-BII3", "100.00")), "{rows:?}");
    assert!(rows.contains(&("BS-A-BII7", "30.00")), "{rows:?}");
    assert!(rows.contains(&("BS-LD-subordinated", "400.00")), "{rows:?}");
    assert!(rows.contains(&("BS-LD9", "250.00")), "{rows:?}");
    assert!(rows.contains(&("BS-LD10", "25.00")), "{rows:?}");
    assert!(rows.contains(&("BS-LD11", "15.00")), "{rows:?}");

    let income = figures(&s.income);
    assert!(income.contains(&("IS-8", "30.00")), "{income:?}");
    assert!(income.contains(&("IS-10b", "30.00")), "{income:?}");
    assert!(income.contains(&("IS-10g", "5.00")), "{income:?}");
    assert!(income.contains(&("IS-10e", "7.00")), "{income:?}");
    assert!(income.contains(&("IS-10f", "3.00")), "{income:?}");
    assert!(income.contains(&("IS-13", "51.00")), "{income:?}");

    // Maturity splits: long-term receivables and debts show their noncurrent part;
    // short-term accounts remain in the current notice.
    let by_id = |id: &str| s.balance.iter().find(|row| row.row_id == id).unwrap();
    assert_eq!(
        by_id("BS-A-BII1")
            .presentation
            .as_ref()
            .unwrap()
            .long_term
            .as_deref(),
        Some("200.00")
    );
    assert_eq!(
        by_id("BS-A-BII3")
            .presentation
            .as_ref()
            .unwrap()
            .long_term
            .as_deref(),
        Some("60.00")
    );
    let liabilities = by_id("BS-LD").presentation.as_ref().unwrap();
    assert_eq!(liabilities.long_term.as_deref(), Some("500.00"));
    assert_eq!(liabilities.short_term.as_deref(), Some("190.00"));
    let current = s.maturity_notice.as_ref().unwrap();
    let current_accounts: Vec<_> = current
        .accounts
        .iter()
        .map(|a| a.account.as_str())
        .collect();
    assert!(current_accounts.contains(&"1720"));
    assert!(current_accounts.contains(&"2610"));
    assert!(current_accounts.contains(&"2730"));
    assert!(current_accounts.contains(&"2741"));
    assert!(current_accounts.contains(&"2761"));
    assert!(!current_accounts.contains(&"1701"));
    assert!(!current_accounts.contains(&"1721"));
    assert!(!current_accounts.contains(&"2510"));
    assert!(!current_accounts.contains(&"2520"));

    // Impairment reversals keep their sign on the same rows.
    let reversed = b_statements(&[
        ("2000", 0, 1000),
        ("1910", 1000, 0),
        ("8360", 0, 7),
        ("8370", 0, 3),
        ("1910", 10, 0),
    ]);
    let reversed_rows = figures(&reversed.income);
    assert!(
        reversed_rows.contains(&("IS-10e", "-7.00")),
        "{reversed_rows:?}"
    );
    assert!(
        reversed_rows.contains(&("IS-10f", "-3.00")),
        "{reversed_rows:?}"
    );
}

#[test]
fn b_reserve_fund_row_shows_when_used_stays_hidden_at_zero_and_entered_comparison_uses_it() {
    let shown = b_statements(&[("1910", 1500, 0), ("2000", 0, 1250), ("2030", 0, 250)]);
    let balance = figures(&shown.balance);
    assert!(balance.contains(&("BS-LAIV2", "250.00")), "{balance:?}");
    assert!(balance.contains(&("BS-LAIV", "250.00")), "{balance:?}");
    assert!(shown.balanced);

    let zero = b_statements(&[("1910", 1000, 0), ("2000", 0, 1000)]);
    let zero_rows = figures(&zero.balance);
    assert!(
        !zero.balance.iter().any(|row| row.row_id == "BS-LAIV2"),
        "{zero_rows:?}"
    );
    assert!(
        !zero.balance.iter().any(|row| row.row_id == "BS-LAIV"),
        "{zero_rows:?}"
    );

    let comparison = entered_statement_comparison(
        2025,
        None,
        &[
            ("BS-A-BIV".into(), Decimal::from(1500)),
            ("BS-LAI".into(), Decimal::from(1250)),
            ("BS-LAIV2".into(), Decimal::from(250)),
        ],
    )
    .unwrap();
    let StatementComparison::Entered(entered) = comparison else {
        panic!("expected entered comparison");
    };
    let entered_balance = figures(&entered.balance);
    assert!(
        entered_balance.contains(&("BS-LAIV2", "250.00")),
        "{entered_balance:?}"
    );
    assert_eq!(entered.assets_total, "1500.00");
    assert_eq!(entered.equity_liabilities_total, "1500.00");
}

#[test]
fn b_refuses_generic_accounts_and_names_the_specific_accounts_in_its_chart() {
    for (account, expected) in [
        ("4100", "4110 or 4200"),
        ("6100", "6110 or 6120 or 8360 or 8370"),
        ("8010", "8001 or 8020 or 8030 or 8040 or 8041"),
    ] {
        let error = b_statements_result(&[
            ("2000", 0, 1000),
            ("1910", 1000, 0),
            (account, 10, 0),
            ("1910", 0, 10),
        ])
        .unwrap_err()
        .to_string();
        assert!(error.contains(&format!("account {account}")), "{error}");
        assert!(
            error.contains(expected),
            "{account} refusal must name {expected}: {error}"
        );
    }
}

#[test]
fn b_statements_cover_stock_production_impairment_group_contribution_and_memo_rows() {
    let s = b_statements(&[
        ("2000", 0, 2000),
        ("1910", 1600, 0),
        ("1500", 200, 0),
        ("1150", 100, 0),
        ("1530", 100, 0),
        // Stock changes and production for own use, in the normal direction.
        ("4110", 100, 0),
        ("1500", 0, 100),
        ("1520", 250, 0),
        ("4200", 0, 250),
        ("1520", 120, 0),
        ("4300", 0, 120),
        // Impairments of operating assets and of current assets.
        ("6110", 40, 0),
        ("1150", 0, 40),
        ("6120", 15, 0),
        ("1530", 0, 15),
        // Group income and expenses, including the "of which" portions.
        ("1910", 450, 0),
        ("8030", 0, 300),
        ("8040", 0, 80),
        ("8041", 0, 20),
        ("8050", 0, 50),
        ("8320", 10, 0),
        ("1910", 0, 10),
        ("8840", 60, 0),
        ("1910", 0, 60),
        // Group receivables and debts, with their maturity portions.
        ("1240", 400, 0),
        ("1910", 0, 400),
        ("1722", 200, 0),
        ("1910", 0, 200),
        ("1723", 150, 0),
        ("1910", 0, 150),
        ("1910", 500, 0),
        ("2521", 0, 500),
        ("1910", 100, 0),
        ("2731", 0, 100),
    ]);
    let income = figures(&s.income);
    for expected in [
        ("IS-2", "250.00"),
        ("IS-3", "120.00"),
        ("IS-5ab", "100.00"),
        ("IS-7b", "40.00"),
        ("IS-7c", "15.00"),
        ("IS-9", "215.00"),
        ("IS-10a", "300.00"),
        ("IS-10c", "100.00"),
        ("IS-10c-group", "20.00"),
        ("IS-10d-group", "50.00"),
        ("IS-10g", "10.00"),
        ("IS-10g-group", "10.00"),
        ("IS-10", "440.00"),
        ("IS-11", "655.00"),
        ("IS-12c", "60.00"),
        ("IS-15", "595.00"),
    ] {
        assert!(
            income.contains(&expected),
            "missing {expected:?}: {income:?}"
        );
    }
    // A memo row is disclosed inside its parent, not omitted from it.
    let row_amount = |rows: &[StatementRow], id: &str| {
        rows.iter()
            .find(|row| row.row_id == id)
            .map(|row| row.amount.clone())
    };
    assert_eq!(row_amount(&s.income, "IS-10c").as_deref(), Some("100.00"));
    assert_eq!(row_amount(&s.income, "IS-10d").as_deref(), Some("50.00"));
    assert_eq!(row_amount(&s.income, "IS-10g").as_deref(), Some("10.00"));

    let balance = figures(&s.balance);
    for expected in [
        ("BS-A-AIII2", "400.00"),
        ("BS-A-BII2", "350.00"),
        ("BS-LD8", "600.00"),
        ("BS-A", "3195.00"),
        ("BS-L", "3195.00"),
    ] {
        assert!(
            balance.contains(&expected),
            "missing {expected:?}: {balance:?}"
        );
    }
    let by_id = |id: &str| s.balance.iter().find(|row| row.row_id == id).unwrap();
    assert_eq!(
        by_id("BS-A-BII2")
            .presentation
            .as_ref()
            .unwrap()
            .long_term
            .as_deref(),
        Some("150.00")
    );
    let liabilities = by_id("BS-LD").presentation.as_ref().unwrap();
    assert_eq!(liabilities.long_term.as_deref(), Some("500.00"));
    assert_eq!(liabilities.short_term.as_deref(), Some("100.00"));
    let notice = s.maturity_notice.as_ref().unwrap();
    let current: Vec<_> = notice.accounts.iter().map(|a| a.account.as_str()).collect();
    let long: Vec<_> = notice
        .long_term_accounts
        .iter()
        .map(|a| a.account.as_str())
        .collect();
    assert_eq!(current, ["1722", "2731"]);
    assert_eq!(long, ["1723", "2521"]);
    assert!(!notice
        .accounts
        .iter()
        .chain(&notice.long_term_accounts)
        .any(|a| a.account == "1240"));
}

#[test]
fn entered_comparison_accepts_an_offsetting_financial_memo_disclosure() {
    let comparison = entered_statement_comparison(
        2025,
        None,
        &[
            ("IS-10d".into(), Decimal::ZERO),
            ("IS-10d-group".into(), Decimal::from(50)),
            ("IS-15".into(), Decimal::ZERO),
            ("BS-A-BIV".into(), Decimal::from(1000)),
            ("BS-LAI".into(), Decimal::from(1000)),
        ],
    )
    .unwrap();
    let StatementComparison::Entered(entered) = comparison else {
        panic!("expected entered comparison");
    };
    let memo = entered
        .income
        .iter()
        .find(|row| row.row_id == "IS-10d-group")
        .expect("memo disclosure");
    assert_eq!(memo.amount, "50.00");
    if let Some(parent) = entered.income.iter().find(|row| row.row_id == "IS-10d") {
        assert_eq!(parent.amount, "0.00");
    }
}

#[test]
fn b_long_term_accounts_posted_alone_map_to_their_rows_side_and_split() {
    for (id, name, kind, row_id, debit_legs) in [
        (
            "1711",
            "Pitkäaikaiset lainasaamiset",
            AccountKind::Asset,
            "BS-A-BII4",
            true,
        ),
        (
            "2522",
            "Pitkäaikaiset saadut ennakot",
            AccountKind::Liability,
            "BS-LD5",
            false,
        ),
        (
            "2523",
            "Pitkäaikaiset ostovelat",
            AccountKind::Liability,
            "BS-LD6",
            false,
        ),
    ] {
        let chart = accounts(B_JSON);
        let account = chart
            .iter()
            .find(|account| account.id.as_str() == id)
            .unwrap_or_else(|| panic!("missing {id}"));
        assert_eq!(account.name, name);
        assert_eq!(account.kind, kind);
        let amount = 500;
        let legs: Vec<(&str, i64, i64)> = if debit_legs {
            vec![(id, amount, 0), ("2000", 0, amount)]
        } else {
            vec![("1910", amount, 0), (id, 0, amount)]
        };
        let s = b_statements(&legs);
        let row = s
            .balance
            .iter()
            .find(|row| row.row_id == row_id)
            .unwrap_or_else(|| panic!("missing row {row_id} for {id}"));
        assert_eq!(row.amount, "500.00", "{id}");
        let presentation = row.presentation.as_ref().unwrap();
        assert_eq!(presentation.long_term.as_deref(), Some("500.00"), "{id}");
        let notice = s.maturity_notice.as_ref().unwrap();
        assert!(
            !notice.accounts.iter().any(|item| item.account == id),
            "{id} is long-term, not current"
        );
        assert!(
            notice
                .long_term_accounts
                .iter()
                .any(|item| item.account == id && item.row_id == row_id && item.amount == "500.00"),
            "{id} missing from the notice's long-term list: {:?}",
            notice.long_term_accounts
        );
        // Wrong-side posting is refused instead of silently reclassifying.
        let reversed: Vec<(&str, i64, i64)> = legs
            .into_iter()
            .map(|(account, debit, credit)| (account, credit, debit))
            .collect();
        let error = b_statements_result(&reversed).unwrap_err().to_string();
        assert!(error.contains(id), "{error}");
        assert!(error.contains("opposite side"), "{error}");
    }
}

#[test]
fn b_stock_change_impairment_and_group_contribution_reversals_keep_their_signs() {
    let s = b_statements(&[
        ("2000", 0, 1000),
        ("1910", 800, 0),
        ("1500", 100, 0),
        ("1520", 100, 0),
        // Inventory increase reduces the materials expense; finished stock
        // decrease reduces the revenue.
        ("1500", 50, 0),
        ("4110", 0, 50),
        ("4200", 20, 0),
        ("1520", 0, 20),
        // Impairment reversals reduce the same expense rows.
        ("1150", 10, 0),
        ("6110", 0, 10),
        ("1530", 5, 0),
        ("6120", 0, 5),
        // A group contribution received is a credit balance on the same row.
        ("1910", 15, 0),
        ("8840", 0, 15),
    ]);
    let income = figures(&s.income);
    for expected in [
        ("IS-2", "-20.00"),
        ("IS-5ab", "-50.00"),
        ("IS-7b", "-10.00"),
        ("IS-7c", "-5.00"),
        ("IS-12c", "-15.00"),
    ] {
        assert!(
            income.contains(&expected),
            "missing {expected:?}: {income:?}"
        );
    }
}

#[test]
fn b_memo_parent_stays_visible_when_its_balances_offset() {
    let s = b_statements(&[
        ("2000", 0, 1000),
        ("1910", 1000, 0),
        ("8000", 50, 0),
        ("1910", 0, 50),
        ("1910", 50, 0),
        ("8050", 0, 50),
    ]);
    let rows = figures(&s.income);
    assert!(
        rows.contains(&("IS-10d", "0.00")),
        "zero-valued parent must remain visible beside its nonzero memo: {rows:?}"
    );
    assert!(rows.contains(&("IS-10d-group", "50.00")), "{rows:?}");
    assert!(rows.contains(&("IS-10", "0.00")), "{rows:?}");
}

#[test]
fn b_abridged_micro_keeps_the_separate_capital_loan_presentation() {
    let s = b_statements(&[
        ("2000", 0, 1000),
        ("1910", 1000, 0),
        ("2510", 0, 300),
        ("2610", 0, 100),
        ("1910", 400, 0),
        ("8020", 0, 30),
        ("1910", 30, 0),
    ]);
    let micro = s.abridged_micro().unwrap();
    let balance = figures(micro.balance);
    assert!(
        balance.contains(&("BS-LD-subordinated", "400.00")),
        "separate capital-loan detail must survive the abridged view: {balance:?}"
    );
    assert!(balance.contains(&("BS-LD", "400.00")), "{balance:?}");
}

#[test]
fn b_period_kpa_policy_maps_the_new_income_and_expense_accounts() {
    let chart = accounts(B_JSON);
    let policy = kpa_policy_for_chart(B_VERSION);
    let provenance = StatementProvenance {
        chart_version: B_VERSION.into(),
        policy_set: "synthetic".into(),
        kpa_policy_version: kpa_policy_version_for_chart(B_VERSION).into(),
    };
    let s = compute_statements(
        &FiscalYear::calendar(2026).unwrap(),
        None,
        &[voucher(
            1,
            B_VERSION,
            &[
                ("1910", 1000, 0),
                ("2000", 0, 552),
                ("3020", 0, 500),
                ("4200", 0, 25),
                ("4300", 0, 12),
                ("8001", 0, 9),
                ("8020", 0, 30),
                ("1910", 70, 0),
                ("8840", 6, 0),
                ("8310", 5, 0),
                ("8360", 7, 0),
                ("8370", 3, 0),
                ("8910", 11, 0),
                ("1910", 26, 0),
            ],
        )],
        &chart,
        policy,
        provenance,
    )
    .unwrap();
    let rows = figures(&s.income);
    assert!(rows.contains(&("IS-2", "25.00")), "{rows:?}");
    assert!(rows.contains(&("IS-3", "12.00")), "{rows:?}");
    assert!(rows.contains(&("IS-RAHOITUS-TUOTOT", "39.00")), "{rows:?}");
    assert!(rows.contains(&("IS-RAHOITUS-KULUT", "15.00")), "{rows:?}");
    assert!(rows.contains(&("IS-12c", "6.00")), "{rows:?}");
    assert!(rows.contains(&("IS-TULOVEROT", "11.00")), "{rows:?}");
}

#[test]
fn third_party_chart_sharing_a_new_number_does_not_inherit_b_mapping() {
    let mut third_party = accounts(A_JSON);
    third_party.push(Account {
        id: AccountId::new("8020").unwrap(),
        name: "Synthetic third-party account".into(),
        kind: AccountKind::Income,
    });
    let provenance = StatementProvenance {
        chart_version: "third-party@1".into(),
        policy_set: "synthetic".into(),
        kpa_policy_version: kpa_policy_version_for_chart("third-party@1").into(),
    };
    let error = compute_statements(
        &FiscalYear::calendar(2026).unwrap(),
        None,
        &[voucher(
            1,
            "third-party@1",
            &[("1910", 10, 0), ("8020", 0, 10)],
        )],
        &third_party,
        kpa_policy(),
        provenance,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("8020"), "{error}");
    assert!(error.contains("no KPA row"), "{error}");
}
