use super::*;
use crate::income_tax::{IncomeTaxComputation, RoundingAssumption, RuleStatus};
use crate::statements::StatementProvenance;
use aggountant_model::Date;

#[allow(clippy::too_many_arguments)]
fn statement_row(
    id: &str,
    label: &str,
    nature: RowNature,
    amount: &str,
    parent: Option<&str>,
    subtotal: bool,
    long_term: Option<&str>,
    short_term: Option<&str>,
) -> StatementRow {
    StatementRow {
        row_id: id.to_string(),
        label: label.to_string(),
        nature,
        amount: amount.to_string(),
        presentation: Some(crate::statements::PmaRowPresentation {
            parent: parent.map(str::to_string),
            subtotal,
            micro: false,
            long_term: long_term.map(str::to_string),
            short_term: short_term.map(str::to_string),
        }),
    }
}

fn label(id: &str) -> &'static str {
    crate::statements::pma_row_label(id).unwrap_or("?")
}

fn provenance() -> StatementProvenance {
    StatementProvenance {
        chart_version: "fi-general-2026@synthetic".into(),
        policy_set: "default".into(),
        kpa_policy_version: statutory_policy_version().to_string(),
    }
}

fn computed_zero_tax() -> StatementIncomeTax {
    StatementIncomeTax::Computed(Box::new(IncomeTaxComputation {
        tax_year: 2026,
        rate_percent: "20".into(),
        rate_reference: "synthetic".into(),
        rate_source: "synthetic".into(),
        rounding: RoundingAssumption {
            rule: "round-half-up-to-cent".into(),
            status: RuleStatus::Assumption,
            description: "synthetic".into(),
            source: "synthetic".into(),
            verified_on: Date::parse("2026-12-28").unwrap(),
        },
        profit_for_year: "800.00".into(),
        lines: vec![],
        taxable_income_before_losses: "800.00".into(),
        losses_used: "0.00".into(),
        taxable_income: "800.00".into(),
        tax: "0.00".into(),
        new_loss_carryforward: "0.00".into(),
        loss_carryforward_expires_after_year: None,
        prepayments: "0.00".into(),
        proposed_entry: None,
        hand_booked: None,
    }))
}

fn statements(
    year: i32,
    period: Option<StatementPeriod>,
    income: Vec<StatementRow>,
    balance: Vec<StatementRow>,
    comparison: Option<StatementComparison>,
) -> Statements {
    let result = if let Some(row) = income.iter().find(|r| r.row_id == "IS-15") {
        row.amount.clone()
    } else {
        "0.00".into()
    };
    let assets_total = balance
        .iter()
        .find(|r| r.row_id == "BS-A")
        .map(|r| r.amount.clone())
        .unwrap_or_else(|| "0.00".into());
    let equity_liabilities_total = balance
        .iter()
        .find(|r| r.row_id == "BS-L")
        .map(|r| r.amount.clone())
        .unwrap_or_else(|| "0.00".into());
    Statements {
        fiscal_year: year,
        period,
        income,
        balance,
        result,
        assets_total,
        equity_liabilities_total,
        balanced: true,
        opening_balance_source: None,
        provenance: provenance(),
        maturity_notice: None,
        maturity: None,
        comparison,
        income_tax: None,
    }
}

fn all_current_maturity(statements: &mut Statements, rows: &[&str]) {
    statements.maturity = Some(MaturitySupplement {
        version: crate::statements::MATURITY_SCHEDULE_VERSION,
        rows: rows
            .iter()
            .flat_map(|row_id| {
                [MaturityPeriod::Current, MaturityPeriod::Entered].map(|period| {
                    crate::statements::MaturitySupplementRow {
                        period,
                        row_id: (*row_id).to_string(),
                        long_term: "0.00".into(),
                        source: "Synthetic agreement: all due within one year".into(),
                    }
                })
            })
            .collect(),
    });
}

/// The short prototype example, transcribed from the prototype's figures (not
/// from the program's output). Expenses are stored normal-positive, as `pma.rs`
/// produces them; the display conversion negates them once.
fn short_example() -> Statements {
    let income = vec![
        statement_row(
            "IS-1",
            label("IS-1"),
            RowNature::Revenue,
            "80000.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-5",
            label("IS-5"),
            RowNature::Expense,
            "8000.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-8",
            label("IS-8"),
            RowNature::Expense,
            "11640.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-9",
            label("IS-9"),
            RowNature::Revenue,
            "60360.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-11",
            label("IS-11"),
            RowNature::Revenue,
            "60360.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-13",
            label("IS-13"),
            RowNature::Expense,
            "12072.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-15",
            label("IS-15"),
            RowNature::Revenue,
            "48288.00",
            None,
            true,
            None,
            None,
        ),
    ];
    let balance = vec![
        statement_row(
            "BS-A",
            label("BS-A"),
            RowNature::Assets,
            "78460.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-A-B",
            label("BS-A-B"),
            RowNature::Assets,
            "78460.00",
            Some("BS-A"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-A-BII",
            label("BS-A-BII"),
            RowNature::Assets,
            "9330.00",
            Some("BS-A-B"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-A-BII1",
            label("BS-A-BII1"),
            RowNature::Assets,
            "9330.00",
            Some("BS-A-BII"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-A-BIV",
            label("BS-A-BIV"),
            RowNature::Assets,
            "69130.00",
            Some("BS-A-B"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-L",
            label("BS-L"),
            RowNature::EquityLiabilities,
            "78460.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LA",
            label("BS-LA"),
            RowNature::EquityLiabilities,
            "74788.00",
            Some("BS-L"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LAI",
            label("BS-LAI"),
            RowNature::EquityLiabilities,
            "2500.00",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LAV",
            label("BS-LAV"),
            RowNature::EquityLiabilities,
            "24000.00",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LAVI",
            label("BS-LAVI"),
            RowNature::EquityLiabilities,
            "48288.00",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LD",
            label("BS-LD"),
            RowNature::EquityLiabilities,
            "3672.00",
            Some("BS-L"),
            true,
            None,
            Some("3672.00"),
        ),
        statement_row(
            "BS-LD11",
            label("BS-LD11"),
            RowNature::EquityLiabilities,
            "3672.00",
            Some("BS-LD"),
            false,
            None,
            None,
        ),
    ];
    let prior_income = vec![
        statement_row(
            "IS-1",
            label("IS-1"),
            RowNature::Revenue,
            "64000.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-5",
            label("IS-5"),
            RowNature::Expense,
            "33000.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-8",
            label("IS-8"),
            RowNature::Expense,
            "13500.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-9",
            label("IS-9"),
            RowNature::Revenue,
            "17500.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-11",
            label("IS-11"),
            RowNature::Revenue,
            "17500.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-13",
            label("IS-13"),
            RowNature::Expense,
            "3500.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-15",
            label("IS-15"),
            RowNature::Revenue,
            "14000.00",
            None,
            true,
            None,
            None,
        ),
    ];
    let prior_balance = vec![
        statement_row(
            "BS-A",
            label("BS-A"),
            RowNature::Assets,
            "30275.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-A-B",
            label("BS-A-B"),
            RowNature::Assets,
            "30275.00",
            Some("BS-A"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-A-BII",
            label("BS-A-BII"),
            RowNature::Assets,
            "6275.00",
            Some("BS-A-B"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-A-BII1",
            label("BS-A-BII1"),
            RowNature::Assets,
            "6275.00",
            Some("BS-A-BII"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-A-BIV",
            label("BS-A-BIV"),
            RowNature::Assets,
            "24000.00",
            Some("BS-A-B"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-L",
            label("BS-L"),
            RowNature::EquityLiabilities,
            "30275.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LA",
            label("BS-LA"),
            RowNature::EquityLiabilities,
            "26500.00",
            Some("BS-L"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LAI",
            label("BS-LAI"),
            RowNature::EquityLiabilities,
            "2500.00",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LAV",
            label("BS-LAV"),
            RowNature::EquityLiabilities,
            "10000.00",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LAVI",
            label("BS-LAVI"),
            RowNature::EquityLiabilities,
            "14000.00",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LD",
            label("BS-LD"),
            RowNature::EquityLiabilities,
            "3775.00",
            Some("BS-L"),
            true,
            None,
            Some("3775.00"),
        ),
        statement_row(
            "BS-LD11",
            label("BS-LD11"),
            RowNature::EquityLiabilities,
            "3775.00",
            Some("BS-LD"),
            false,
            None,
            None,
        ),
    ];
    let comparison = StatementComparison::Sealed(ComparisonFigures {
        fiscal_year: 2025,
        period: None,
        income: prior_income,
        balance: prior_balance,
        result: "14000.00".into(),
        assets_total: "30275.00".into(),
        equity_liabilities_total: "30275.00".into(),
        balanced: true,
        message: None,
    });
    let mut s = statements(2026, None, income, balance, Some(comparison));
    all_current_maturity(&mut s, &["BS-LD11"]);
    s
}

/// The long prototype example with loans, negative equity and the split bank
/// loan; figures are transcribed from the prototype independently.
fn long_example() -> Statements {
    let income = vec![
        statement_row(
            "IS-1",
            label("IS-1"),
            RowNature::Revenue,
            "1124612.75",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-2",
            label("IS-2"),
            RowNature::Revenue,
            "-14224.45",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-4",
            label("IS-4"),
            RowNature::Revenue,
            "8400.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-5",
            label("IS-5"),
            RowNature::Expense,
            "530642.08",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-5aa",
            label("IS-5aa"),
            RowNature::Expense,
            "402763.18",
            Some("IS-5"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-5ab",
            label("IS-5ab"),
            RowNature::Expense,
            "9582.50",
            Some("IS-5"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-5b",
            label("IS-5b"),
            RowNature::Expense,
            "118296.40",
            Some("IS-5"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-6",
            label("IS-6"),
            RowNature::Expense,
            "434850.37",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-6a",
            label("IS-6a"),
            RowNature::Expense,
            "361480.00",
            Some("IS-6"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-6ba",
            label("IS-6ba"),
            RowNature::Expense,
            "62138.41",
            Some("IS-6"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-6bb",
            label("IS-6bb"),
            RowNature::Expense,
            "11231.96",
            Some("IS-6"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-7a",
            label("IS-7a"),
            RowNature::Expense,
            "38919.03",
            Some("IS-7"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-8",
            label("IS-8"),
            RowNature::Expense,
            "186427.29",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-9",
            label("IS-9"),
            RowNature::Revenue,
            "-72050.47",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-10",
            label("IS-10"),
            RowNature::Revenue,
            "-15818.82",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-10d",
            label("IS-10d"),
            RowNature::Revenue,
            "118.62",
            Some("IS-10"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-10g",
            label("IS-10g"),
            RowNature::Expense,
            "15937.44",
            Some("IS-10"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-11",
            label("IS-11"),
            RowNature::Revenue,
            "-87869.29",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-15",
            label("IS-15"),
            RowNature::Revenue,
            "-87869.29",
            None,
            true,
            None,
            None,
        ),
    ];
    let balance = vec![
        statement_row(
            "BS-A",
            label("BS-A"),
            RowNature::Assets,
            "469532.87",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-A-B",
            label("BS-A-B"),
            RowNature::Assets,
            "248614.47",
            Some("BS-A"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-A-BII",
            label("BS-A-BII"),
            RowNature::Assets,
            "160261.70",
            Some("BS-A-B"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-A-BII1",
            label("BS-A-BII1"),
            RowNature::Assets,
            "142871.94",
            Some("BS-A-BII"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-A-BII4",
            label("BS-A-BII4"),
            RowNature::Assets,
            "8000.00",
            Some("BS-A-BII"),
            false,
            Some("4000.00"),
            None,
        ),
        statement_row(
            "BS-A-BIV",
            label("BS-A-BIV"),
            RowNature::Assets,
            "21437.82",
            Some("BS-A-B"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-L",
            label("BS-L"),
            RowNature::EquityLiabilities,
            "469532.87",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LA",
            label("BS-LA"),
            RowNature::EquityLiabilities,
            "-41427.39",
            Some("BS-L"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LAI",
            label("BS-LAI"),
            RowNature::EquityLiabilities,
            "8000.00",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LAIV1",
            label("BS-LAIV1"),
            RowNature::EquityLiabilities,
            "30000.00",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LAV",
            label("BS-LAV"),
            RowNature::EquityLiabilities,
            "8441.90",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LAVI",
            label("BS-LAVI"),
            RowNature::EquityLiabilities,
            "-87869.29",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LD",
            label("BS-LD"),
            RowNature::EquityLiabilities,
            "510960.26",
            Some("BS-L"),
            true,
            Some("162000.00"),
            Some("348960.26"),
        ),
        statement_row(
            "BS-LD-subordinated",
            label("BS-LD-subordinated"),
            RowNature::EquityLiabilities,
            "20000.00",
            Some("BS-LD"),
            false,
            Some("20000.00"),
            None,
        ),
        statement_row(
            "BS-LD3",
            label("BS-LD3"),
            RowNature::EquityLiabilities,
            "178000.00",
            Some("BS-LD"),
            false,
            Some("142000.00"),
            None,
        ),
        statement_row(
            "BS-LD5",
            label("BS-LD5"),
            RowNature::EquityLiabilities,
            "12400.00",
            Some("BS-LD"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LD6",
            label("BS-LD6"),
            RowNature::EquityLiabilities,
            "158734.28",
            Some("BS-LD"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LD10",
            label("BS-LD10"),
            RowNature::EquityLiabilities,
            "64318.77",
            Some("BS-LD"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LD11",
            label("BS-LD11"),
            RowNature::EquityLiabilities,
            "77507.21",
            Some("BS-LD"),
            false,
            None,
            None,
        ),
    ];
    let prior_income = vec![
        statement_row(
            "IS-1",
            label("IS-1"),
            RowNature::Revenue,
            "1318240.10",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-2",
            label("IS-2"),
            RowNature::Revenue,
            "6512.40",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-4",
            label("IS-4"),
            RowNature::Revenue,
            "3000.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-5",
            label("IS-5"),
            RowNature::Expense,
            "533585.16",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-5aa",
            label("IS-5aa"),
            RowNature::Expense,
            "441287.66",
            Some("IS-5"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-5ab",
            label("IS-5ab"),
            RowNature::Expense,
            "-4105.25",
            Some("IS-5"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-5b",
            label("IS-5b"),
            RowNature::Expense,
            "96402.75",
            Some("IS-5"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-6",
            label("IS-6"),
            RowNature::Expense,
            "479345.96",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-6a",
            label("IS-6a"),
            RowNature::Expense,
            "398204.00",
            Some("IS-6"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-6ba",
            label("IS-6ba"),
            RowNature::Expense,
            "68491.09",
            Some("IS-6"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-6bb",
            label("IS-6bb"),
            RowNature::Expense,
            "12650.87",
            Some("IS-6"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-7a",
            label("IS-7a"),
            RowNature::Expense,
            "46214.80",
            Some("IS-7"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-8",
            label("IS-8"),
            RowNature::Expense,
            "262881.32",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-9",
            label("IS-9"),
            RowNature::Revenue,
            "5725.26",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-10",
            label("IS-10"),
            RowNature::Revenue,
            "-15721.31",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-10d",
            label("IS-10d"),
            RowNature::Revenue,
            "84.90",
            Some("IS-10"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-10g",
            label("IS-10g"),
            RowNature::Expense,
            "15806.21",
            Some("IS-10"),
            false,
            None,
            None,
        ),
        statement_row(
            "IS-11",
            label("IS-11"),
            RowNature::Revenue,
            "-9996.05",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-15",
            label("IS-15"),
            RowNature::Revenue,
            "-9996.05",
            None,
            true,
            None,
            None,
        ),
    ];
    let prior_balance = vec![
        statement_row(
            "BS-A",
            label("BS-A"),
            RowNature::Assets,
            "582600.42",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-A-B",
            label("BS-A-B"),
            RowNature::Assets,
            "327775.89",
            Some("BS-A"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-A-BII",
            label("BS-A-BII"),
            RowNature::Assets,
            "188138.93",
            Some("BS-A-B"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-A-BII1",
            label("BS-A-BII1"),
            RowNature::Assets,
            "168236.18",
            Some("BS-A-BII"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-A-BII4",
            label("BS-A-BII4"),
            RowNature::Assets,
            "12000.00",
            Some("BS-A-BII"),
            false,
            Some("8000.00"),
            None,
        ),
        statement_row(
            "BS-A-BIV",
            label("BS-A-BIV"),
            RowNature::Assets,
            "48915.06",
            Some("BS-A-B"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-L",
            label("BS-L"),
            RowNature::EquityLiabilities,
            "582600.42",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LA",
            label("BS-LA"),
            RowNature::EquityLiabilities,
            "46441.90",
            Some("BS-L"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LAI",
            label("BS-LAI"),
            RowNature::EquityLiabilities,
            "8000.00",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LAIV1",
            label("BS-LAIV1"),
            RowNature::EquityLiabilities,
            "30000.00",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LAV",
            label("BS-LAV"),
            RowNature::EquityLiabilities,
            "18437.95",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LAVI",
            label("BS-LAVI"),
            RowNature::EquityLiabilities,
            "-9996.05",
            Some("BS-LA"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LD",
            label("BS-LD"),
            RowNature::EquityLiabilities,
            "536158.52",
            Some("BS-L"),
            true,
            Some("178000.00"),
            Some("358158.52"),
        ),
        statement_row(
            "BS-LD-subordinated",
            label("BS-LD-subordinated"),
            RowNature::EquityLiabilities,
            "0.00",
            Some("BS-LD"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LD3",
            label("BS-LD3"),
            RowNature::EquityLiabilities,
            "214000.00",
            Some("BS-LD"),
            false,
            Some("178000.00"),
            None,
        ),
        statement_row(
            "BS-LD5",
            label("BS-LD5"),
            RowNature::EquityLiabilities,
            "8600.00",
            Some("BS-LD"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LD6",
            label("BS-LD6"),
            RowNature::EquityLiabilities,
            "171476.40",
            Some("BS-LD"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LD10",
            label("BS-LD10"),
            RowNature::EquityLiabilities,
            "58902.13",
            Some("BS-LD"),
            false,
            None,
            None,
        ),
        statement_row(
            "BS-LD11",
            label("BS-LD11"),
            RowNature::EquityLiabilities,
            "83179.99",
            Some("BS-LD"),
            false,
            None,
            None,
        ),
    ];
    let comparison = StatementComparison::Sealed(ComparisonFigures {
        fiscal_year: 2025,
        period: None,
        income: prior_income,
        balance: prior_balance,
        result: "-9996.05".into(),
        assets_total: "582600.42".into(),
        equity_liabilities_total: "582600.42".into(),
        balanced: true,
        message: None,
    });
    let mut s = statements(2026, None, income, balance, Some(comparison));
    all_current_maturity(&mut s, &["BS-LD11"]);
    s
}

fn normalize(text: &str) -> String {
    text.replace('\u{a0}', " ")
}

fn point_keys(doc: &YearDocument) -> Vec<&str> {
    doc.points.iter().map(|point| point.key.as_str()).collect()
}

/// The table lines as a reader sees them: kind, indentation, name and this year's
/// figure (empty on a heading).
fn shown(rows: &[DocumentRow]) -> Vec<String> {
    layout::lines(rows)
        .iter()
        .map(|line| {
            let kind = match line.kind {
                layout::LineKind::Heading => "h",
                layout::LineKind::Row => "r",
                layout::LineKind::Total => "s",
                layout::LineKind::Main => "k",
                layout::LineKind::Final => "t",
            };
            normalize(&format!(
                "{kind}{} {} {}",
                line.level,
                line.label,
                line.values[0].unwrap_or("")
            ))
            .trim_end()
            .to_string()
        })
        .collect()
}

fn doc_row<'a>(doc: &'a YearDocument, key: &str) -> &'a DocumentRow {
    doc.income
        .iter()
        .chain(doc.balance.iter())
        .find(|row| row.key == key)
        .unwrap_or_else(|| panic!("missing row {key}"))
}

#[test]
fn format_uses_finnish_grouping_sign_and_decimal_comma() {
    assert_eq!(format_eur(Decimal::new(4828800, 2)), "48\u{a0}288,00");
    assert_eq!(format_eur(Decimal::new(-8786929, 2)), "−87\u{a0}869,29");
    assert_eq!(format_eur(Decimal::ZERO), "0,00");
}

#[test]
fn display_conversion_negates_expense_once_including_reversals() {
    let expense = statement_row(
        "IS-8",
        "Kulut",
        RowNature::Expense,
        "11640.00",
        None,
        false,
        None,
        None,
    );
    assert_eq!(display_amount(&expense).unwrap(), Decimal::new(-1164000, 2));
    let reversal = statement_row(
        "IS-8",
        "Kulut",
        RowNature::Expense,
        "-100.00",
        None,
        false,
        None,
        None,
    );
    assert_eq!(display_amount(&reversal).unwrap(), Decimal::new(10000, 2));
    let signed_net = statement_row(
        "IS-10",
        "Rahoituserät",
        RowNature::Revenue,
        "-15818.82",
        None,
        true,
        None,
        None,
    );
    assert_eq!(
        display_amount(&signed_net).unwrap(),
        Decimal::new(-1581882, 2)
    );
}

#[test]
fn short_example_matches_prototype_figures_and_sentences() {
    let fiscal_year = FiscalYear::calendar(2026).unwrap();
    let s = short_example();
    let doc =
        build_year_document(&fiscal_year, Some(&s), false, Vec::new(), Vec::new(), None).unwrap();
    assert_eq!(doc.comparison.kind, DocumentComparisonKind::Sealed);
    assert_eq!(doc.comparison.previous_year, Some(2025));
    assert_eq!(
        doc_row(&doc, "IS-1").current.as_deref(),
        Some("80\u{a0}000,00")
    );
    assert_eq!(
        doc_row(&doc, "IS-1").previous.as_deref(),
        Some("64\u{a0}000,00")
    );
    assert_eq!(
        doc_row(&doc, "IS-13").current.as_deref(),
        Some("−12\u{a0}072,00")
    );
    assert_eq!(
        doc_row(&doc, "IS-15").current.as_deref(),
        Some("48\u{a0}288,00")
    );
    assert_eq!(
        doc_row(&doc, "IS-15").previous.as_deref(),
        Some("14\u{a0}000,00")
    );
    assert_eq!(
        doc_row(&doc, "BS-A").current.as_deref(),
        Some("78\u{a0}460,00")
    );
    assert_eq!(
        doc_row(&doc, "BS-LA").current.as_deref(),
        Some("74\u{a0}788,00")
    );
    // Nothing is wrong with the figures, yet everything a signed document needs
    // and this draft lacks is counted.
    assert_eq!(
        point_keys(&doc),
        [
            "income-tax-check",
            "maturity-check",
            "company-details",
            "notes",
            "board-proposal",
            "place-and-date",
            "signers"
        ]
    );
    let summary = doc.summary.as_ref().unwrap();
    assert_eq!(summary.lead_word, "Tilikauden voitto");
    let lead = normalize(&summary.lead_text);
    assert!(
        lead.contains("80 000,00") && lead.contains("19 640,00") && lead.contains("12 072,00"),
        "{lead}"
    );
    let tulos = normalize(&summary.three[0].text);
    assert!(tulos.contains("14 000,00"), "{tulos}");
    let asema = normalize(&summary.three[1].text);
    assert!(
        asema.contains("78 460,00") && asema.contains("3 672,00") && asema.contains("74 788,00"),
        "{asema}"
    );
    let html = doc.render_html();
    assert!(html.contains("Luonnos"));
    assert!(!html.contains("<script"));
    assert!(html.contains("1.1.–31.12.2026"));
    assert!(html.contains("1.1.–<wbr/>31.12.2025"));
    assert!(html.contains("Liitetiedot eivät ole vielä mukana"));
    assert!(html.contains(r#"id="tulos""#));
    assert!(html.contains(r#"id="tase""#));
}

#[test]
fn long_example_matches_prototype_with_the_classified_loan_split() {
    let fiscal_year = FiscalYear::calendar(2026).unwrap();
    let s = long_example();
    let doc =
        build_year_document(&fiscal_year, Some(&s), false, Vec::new(), Vec::new(), None).unwrap();
    assert_eq!(
        doc_row(&doc, "IS-1").current.as_deref(),
        Some("1\u{a0}124\u{a0}612,75")
    );
    assert_eq!(
        doc_row(&doc, "IS-5").current.as_deref(),
        Some("−530\u{a0}642,08")
    );
    assert_eq!(
        doc_row(&doc, "IS-8").current.as_deref(),
        Some("−186\u{a0}427,29")
    );
    assert_eq!(
        doc_row(&doc, "IS-15").current.as_deref(),
        Some("−87\u{a0}869,29")
    );
    assert_eq!(
        doc_row(&doc, "IS-15").previous.as_deref(),
        Some("−9\u{a0}996,05")
    );
    assert_eq!(
        doc_row(&doc, "BS-A").current.as_deref(),
        Some("469\u{a0}532,87")
    );
    assert_eq!(
        doc_row(&doc, "BS-LA").current.as_deref(),
        Some("−41\u{a0}427,39")
    );
    assert_eq!(
        doc_row(&doc, "BS-LD3:long_term").current.as_deref(),
        Some("142\u{a0}000,00")
    );
    assert_eq!(
        doc_row(&doc, "BS-LD3:long_term").previous.as_deref(),
        Some("178\u{a0}000,00")
    );
    assert_eq!(
        doc_row(&doc, "BS-LD3:short_term").current.as_deref(),
        Some("36\u{a0}000,00")
    );
    assert_eq!(
        doc_row(&doc, "BS-LD3:short_term").previous.as_deref(),
        Some("36\u{a0}000,00")
    );
    // The prototype's split (4,000 current / 4,000 long now; 4,000 / 8,000
    // before) comes from the accounts and is shown without a schedule question.
    assert_eq!(
        doc_row(&doc, "BS-A-BII4:long_term").current.as_deref(),
        Some("4\u{a0}000,00")
    );
    assert_eq!(
        doc_row(&doc, "BS-A-BII4:long_term").previous.as_deref(),
        Some("8\u{a0}000,00")
    );
    assert_eq!(
        doc_row(&doc, "BS-A-BII4:short_term").current.as_deref(),
        Some("4\u{a0}000,00")
    );
    assert_eq!(
        doc_row(&doc, "BS-A-BII4:short_term").previous.as_deref(),
        Some("4\u{a0}000,00")
    );
    assert!(
        !doc.points
            .iter()
            .any(|p| p.key.starts_with("maturity-split:")),
        "{:?}",
        doc.points
    );
    let summary = doc.summary.as_ref().unwrap();
    assert_eq!(summary.lead_word, "Tilikauden tappio");
    let lead = normalize(&summary.lead_text);
    assert!(lead.contains("193 627,35"), "{lead}");
    assert!(lead.contains("Kulut olivat tuottoja suuremmat."), "{lead}");
    let asema = normalize(&summary.three[1].text);
    assert!(
        asema.contains("41 427,39") && asema.contains("miinuksella"),
        "{asema}"
    );
}

#[test]
fn sentences_hold_for_no_revenue_zero_tax_and_first_year() {
    let fiscal_year = FiscalYear::calendar(2026).unwrap();
    // Profit with zero tax and no tax row.
    let income = vec![
        statement_row(
            "IS-1",
            label("IS-1"),
            RowNature::Revenue,
            "1000.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-5",
            label("IS-5"),
            RowNature::Expense,
            "200.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-9",
            label("IS-9"),
            RowNature::Revenue,
            "800.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-11",
            label("IS-11"),
            RowNature::Revenue,
            "800.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-15",
            label("IS-15"),
            RowNature::Revenue,
            "800.00",
            None,
            true,
            None,
            None,
        ),
    ];
    let balance = vec![
        statement_row(
            "BS-A",
            label("BS-A"),
            RowNature::Assets,
            "800.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-L",
            label("BS-L"),
            RowNature::EquityLiabilities,
            "800.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LA",
            label("BS-LA"),
            RowNature::EquityLiabilities,
            "800.00",
            Some("BS-L"),
            true,
            None,
            None,
        ),
    ];
    let mut first = statements(
        2026,
        None,
        income.clone(),
        balance.clone(),
        Some(StatementComparison::FirstFiscalYear {
            message: "first".into(),
        }),
    );
    first.income_tax = Some(computed_zero_tax());
    let doc = build_year_document(
        &fiscal_year,
        Some(&first),
        false,
        Vec::new(),
        Vec::new(),
        None,
    )
    .unwrap();
    assert_eq!(doc.comparison.kind, DocumentComparisonKind::FirstFiscalYear);
    let summary = doc.summary.as_ref().unwrap();
    assert!(
        normalize(&summary.lead_text).contains("eikä tuloveroa ollut"),
        "{}",
        summary.lead_text
    );
    assert!(normalize(&summary.three[0].text).contains("ensimmäinen tilikausi"));
    let html = doc.render_html();
    assert!(
        !html.contains("31.12.2025"),
        "no previous column for a first year"
    );

    // An uncomputed tax is not reported as zero tax.
    let mut not_computed = statements(
        2026,
        None,
        income,
        balance,
        Some(StatementComparison::FirstFiscalYear {
            message: "first".into(),
        }),
    );
    not_computed.income_tax = Some(StatementIncomeTax::NotComputed {
        message: "not computed".into(),
    });
    let doc = build_year_document(
        &fiscal_year,
        Some(&not_computed),
        false,
        Vec::new(),
        Vec::new(),
        None,
    )
    .unwrap();
    let lead = normalize(&doc.summary.as_ref().unwrap().lead_text);
    assert!(lead.contains("Tuloveroa ei ole vielä laskettu."), "{lead}");
    assert!(!lead.contains("eikä tuloveroa ollut"), "{lead}");

    // No revenue, loss.
    let income = vec![
        statement_row(
            "IS-5",
            label("IS-5"),
            RowNature::Expense,
            "500.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-9",
            label("IS-9"),
            RowNature::Revenue,
            "-500.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-11",
            label("IS-11"),
            RowNature::Revenue,
            "-500.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "IS-15",
            label("IS-15"),
            RowNature::Revenue,
            "-500.00",
            None,
            true,
            None,
            None,
        ),
    ];
    let balance = vec![
        statement_row(
            "BS-A",
            label("BS-A"),
            RowNature::Assets,
            "0.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-L",
            label("BS-L"),
            RowNature::EquityLiabilities,
            "0.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LA",
            label("BS-LA"),
            RowNature::EquityLiabilities,
            "-500.00",
            Some("BS-L"),
            true,
            None,
            None,
        ),
    ];
    let no_revenue = statements(2026, None, income, balance, None);
    let doc = build_year_document(
        &fiscal_year,
        Some(&no_revenue),
        true,
        Vec::new(),
        Vec::new(),
        None,
    )
    .unwrap();
    assert_eq!(doc.comparison.kind, DocumentComparisonKind::Missing);
    let summary = doc.summary.as_ref().unwrap();
    let lead = normalize(&summary.lead_text);
    assert!(lead.contains("Yhtiöllä ei ollut liikevaihtoa."), "{lead}");
    assert!(lead.contains("Kulut olivat tuottoja suuremmat."), "{lead}");
    assert!(normalize(&summary.three[0].text).contains("Edellisen tilikauden luvut puuttuvat"));
}

#[test]
fn non_calendar_dates_use_actual_period_labels() {
    let start = Date::parse("2026-07-01").unwrap();
    let end = Date::parse("2027-06-30").unwrap();
    let fiscal_year = FiscalYear::new(start, end).unwrap();
    let prior_start = Date::parse("2025-07-01").unwrap();
    let prior_end = Date::parse("2026-06-30").unwrap();
    let income = vec![statement_row(
        "IS-1",
        label("IS-1"),
        RowNature::Revenue,
        "100.00",
        None,
        false,
        None,
        None,
    )];
    let balance = vec![
        statement_row(
            "BS-A",
            label("BS-A"),
            RowNature::Assets,
            "100.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-L",
            label("BS-L"),
            RowNature::EquityLiabilities,
            "100.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LA",
            label("BS-LA"),
            RowNature::EquityLiabilities,
            "100.00",
            Some("BS-L"),
            true,
            None,
            None,
        ),
    ];
    let prior_income = income.clone();
    let prior_balance = balance.clone();
    let comparison = StatementComparison::Sealed(ComparisonFigures {
        fiscal_year: 2026,
        period: Some(StatementPeriod {
            start: prior_start,
            end: prior_end,
        }),
        income: prior_income,
        balance: prior_balance,
        result: "100.00".into(),
        assets_total: "100.00".into(),
        equity_liabilities_total: "100.00".into(),
        balanced: true,
        message: None,
    });
    let s = statements(
        2027,
        Some(StatementPeriod { start, end }),
        income,
        balance,
        Some(comparison),
    );
    let doc =
        build_year_document(&fiscal_year, Some(&s), false, Vec::new(), Vec::new(), None).unwrap();
    assert_eq!(doc.comparison.current_income_label, "1.7.2026–30.6.2027");
    assert_eq!(doc.comparison.current_balance_label, "30.6.2027");
    assert_eq!(
        doc.comparison.previous_income_label.as_deref(),
        Some("1.7.2025–30.6.2026")
    );
    assert_eq!(
        doc.comparison.previous_balance_label.as_deref(),
        Some("30.6.2026")
    );
}

#[test]
fn entered_comparison_and_unavailable_statements_name_their_gaps() {
    let fiscal_year = FiscalYear::calendar(2026).unwrap();
    let s = short_example();
    let StatementComparison::Sealed(old) = s.comparison.clone().unwrap() else {
        unreachable!()
    };
    let mut entered = s.clone();
    entered.comparison = Some(StatementComparison::Entered(old));
    let doc = build_year_document(
        &fiscal_year,
        Some(&entered),
        false,
        Vec::new(),
        Vec::new(),
        None,
    )
    .unwrap();
    assert_eq!(doc.comparison.kind, DocumentComparisonKind::Entered);
    assert!(
        doc.points
            .iter()
            .any(|p| p.key.starts_with("maturity-split:BS-A-BII1")),
        "{:?}",
        doc.points
    );
    // Only the entered year is unknown: this year's part comes from the chart's
    // long-term trade-receivable account.
    let asked = doc
        .points
        .iter()
        .find(|p| p.key == "maturity-split:BS-A-BII1")
        .unwrap();
    assert!(asked.detail.contains("(31.12.2025)"), "{}", asked.detail);
    assert!(!asked.detail.contains("(31.12.2026)"), "{}", asked.detail);

    let doc = build_year_document(
        &fiscal_year,
        None,
        true,
        vec![DocumentBlocker {
            key: "previous-year-not-sealed:2025".into(),
            status: DocumentPointStatus::Tee,
            title: "Edellinen tilikausi 2025 on sinetöimättä".into(),
            detail: "Avaavia saldoja ei voi laskea.".into(),
        }],
        Vec::new(),
        None,
    )
    .unwrap();
    assert!(!doc.statements_available);
    assert!(doc.summary.is_none());
    assert_eq!(
        point_keys(&doc),
        [
            "previous-year-not-sealed:2025",
            "company-details",
            "notes",
            "board-proposal",
            "place-and-date",
            "signers"
        ]
    );
    let html = doc.render_html();
    assert!(html.contains("Lukuja ei voida vielä laskea"));
    assert!(html.contains("previous-year-not-sealed:2025"));
}

#[test]
fn position_summary_keeps_appropriations_and_provisions_out_of_debt() {
    let fiscal_year = FiscalYear::calendar(2026).unwrap();
    let income = vec![
        statement_row(
            "IS-1",
            label("IS-1"),
            RowNature::Revenue,
            "100.00",
            None,
            false,
            None,
            None,
        ),
        statement_row(
            "IS-15",
            label("IS-15"),
            RowNature::Revenue,
            "60.00",
            None,
            true,
            None,
            None,
        ),
    ];
    let balance = vec![
        statement_row(
            "BS-A",
            label("BS-A"),
            RowNature::Assets,
            "13460.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-L",
            label("BS-L"),
            RowNature::EquityLiabilities,
            "13460.00",
            None,
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LA",
            label("BS-LA"),
            RowNature::EquityLiabilities,
            "8060.00",
            Some("BS-L"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LB",
            label("BS-LB"),
            RowNature::EquityLiabilities,
            "400.00",
            Some("BS-L"),
            true,
            None,
            None,
        ),
        statement_row(
            "BS-LD",
            label("BS-LD"),
            RowNature::EquityLiabilities,
            "5000.00",
            Some("BS-L"),
            true,
            None,
            None,
        ),
    ];
    let s = statements(2026, None, income, balance, None);
    let doc =
        build_year_document(&fiscal_year, Some(&s), true, Vec::new(), Vec::new(), None).unwrap();
    let asema = normalize(&doc.summary.as_ref().unwrap().three[1].text);
    assert!(asema.contains("velkaa 5 000,00"), "{asema}");
    assert!(
        asema.contains("poistoeroa ja varauksia yhteensä 400,00"),
        "{asema}"
    );
    assert!(!asema.contains("velkaa 5 400,00"), "{asema}");
}

#[test]
fn render_escapes_labels_and_omits_scripts_and_network_use() {
    let fiscal_year = FiscalYear::calendar(2026).unwrap();
    let mut s = short_example();
    s.income[0].label = "A & <script>alert(1)</script>".into();
    let doc =
        build_year_document(&fiscal_year, Some(&s), false, Vec::new(), Vec::new(), None).unwrap();
    let html = doc.render_html();
    assert!(html.contains("A &amp; &lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!html.contains("<script"));
    assert!(!html.contains("http://") && !html.contains("https://"));
    assert!(!html.contains("src="));
}

#[test]
fn legacy_layout_or_missing_presentation_is_refused_by_name() {
    let fiscal_year = FiscalYear::calendar(2026).unwrap();
    let mut s = short_example();
    s.provenance.kpa_policy_version = "2026-01".into();
    let err = build_year_document(&fiscal_year, Some(&s), false, Vec::new(), Vec::new(), None)
        .unwrap_err();
    assert_eq!(err.error_code(), "DOCUMENT_UNSUPPORTED");
    let mut s = short_example();
    s.income[0].presentation = None;
    let err = build_year_document(&fiscal_year, Some(&s), false, Vec::new(), Vec::new(), None)
        .unwrap_err();
    assert!(err.to_string().contains("IS-1"));
}

/// The long example with the decree's lettered groups between, as the projection
/// gives them. The amounts are hand sums of the prototype's rows.
fn long_example_with_groups() -> Statements {
    let mut s = long_example();
    let Some(StatementComparison::Sealed(figures)) = s.comparison.as_mut() else {
        panic!("the long example has a sealed comparison");
    };
    // 402 763,18 + 9 582,50; 62 138,41 + 11 231,96; the one depreciation row.
    // 441 287,66 − 4 105,25; 68 491,09 + 12 650,87; the one depreciation row.
    for (rows, sums) in [
        (&mut s.income, ["412345.68", "73370.37", "38919.03"]),
        (&mut figures.income, ["437182.41", "81141.96", "46214.80"]),
    ] {
        for ((group, parent, parts), amount) in [
            ("IS-5a", Some("IS-5"), vec!["IS-5aa", "IS-5ab"]),
            ("IS-6b", Some("IS-6"), vec!["IS-6ba", "IS-6bb"]),
            ("IS-7", None, vec!["IS-7a"]),
        ]
        .into_iter()
        .zip(sums)
        {
            for row in rows
                .iter_mut()
                .filter(|r| parts.contains(&r.row_id.as_str()))
            {
                row.presentation.as_mut().unwrap().parent = Some(group.to_string());
            }
            let at = rows.iter().position(|r| r.row_id == parts[0]).unwrap();
            let row = statement_row(
                group,
                label(group),
                RowNature::Expense,
                amount,
                parent,
                true,
                None,
                None,
            );
            rows.insert(at, row);
        }
    }
    s
}

/// Kinds, indentation, order and figures as in the chosen prototype
/// (`?v=3&s=2&at=luonnos`), with one difference: a nested group with several
/// parts shows its total, because it is a row of the decree.
#[test]
fn long_example_places_parts_under_their_heading_and_totals_after_them() {
    let fiscal_year = FiscalYear::calendar(2026).unwrap();
    let doc = build_year_document(
        &fiscal_year,
        Some(&long_example_with_groups()),
        false,
        Vec::new(),
        Vec::new(),
        None,
    )
    .unwrap();
    assert_eq!(
        shown(&doc.income),
        [
            "r0 Liikevaihto 1 124 612,75",
            "r0 Valmiiden ja keskeneräisten tuotteiden varastojen muutos −14 224,45",
            "r0 Liiketoiminnan muut tuotot 8 400,00",
            "h0 Materiaalit ja palvelut",
            "h1 Aineet, tarvikkeet ja tavarat",
            "r2 Ostot tilikauden aikana −402 763,18",
            "r2 Varastojen muutos −9 582,50",
            "s2 Aineet, tarvikkeet ja tavarat yhteensä −412 345,68",
            "r1 Ulkopuoliset palvelut −118 296,40",
            "s1 Materiaalit ja palvelut yhteensä −530 642,08",
            "h0 Henkilöstökulut",
            "r1 Palkat ja palkkiot −361 480,00",
            "h1 Henkilösivukulut",
            "r2 Eläkekulut −62 138,41",
            "r2 Muut henkilösivukulut −11 231,96",
            "s2 Henkilösivukulut yhteensä −73 370,37",
            "s1 Henkilöstökulut yhteensä −434 850,37",
            "h0 Poistot ja arvonalentumiset",
            "r1 Suunnitelman mukaiset poistot −38 919,03",
            "r0 Liiketoiminnan muut kulut −186 427,29",
            "k0 Liikevoitto (-tappio) −72 050,47",
            "h0 Rahoitustuotot ja -kulut",
            "r1 Muut korko- ja rahoitustuotot 118,62",
            "r1 Korkokulut ja muut rahoituskulut −15 937,44",
            "s1 Rahoitustuotot ja -kulut yhteensä −15 818,82",
            "k0 Voitto (tappio) ennen tilinpäätössiirtoja ja veroja −87 869,29",
            "t0 Tilikauden voitto (tappio) −87 869,29",
        ]
    );
    let (funding, assets): (Vec<_>, Vec<_>) = doc
        .balance
        .iter()
        .cloned()
        .partition(|row| row.nature == RowNature::EquityLiabilities);
    let assets = shown(&assets);
    assert_eq!(assets.last().unwrap(), "t0 Vastaavaa yhteensä 469 532,87");
    let receivables = assets.iter().position(|l| l == "h1 Saamiset").unwrap();
    assert_eq!(
        assets[receivables..],
        [
            "h1 Saamiset",
            "h2 Pitkäaikaiset saamiset",
            "r3 Lainasaamiset 4 000,00",
            "h2 Lyhytaikaiset saamiset",
            "r3 Myyntisaamiset 142 871,94",
            "r3 Lainasaamiset 4 000,00",
            "s2 Saamiset yhteensä 160 261,70",
            "r1 Rahat ja pankkisaamiset 21 437,82",
            "k0 Vaihtuvat vastaavat yhteensä 248 614,47",
            "t0 Vastaavaa yhteensä 469 532,87",
        ]
    );
    let funding = shown(&funding);
    let debts = funding
        .iter()
        .position(|l| l == "h0 Vieras pääoma")
        .unwrap();
    assert_eq!(
        funding[debts..],
        [
            "h0 Vieras pääoma",
            "h1 Pitkäaikainen vieras pääoma",
            "r2 Pääomalainat 20 000,00",
            "r2 Lainat rahoituslaitoksilta 142 000,00",
            // 20 000 + 142 000
            "s2 Pitkäaikainen vieras pääoma yhteensä 162 000,00",
            "h1 Lyhytaikainen vieras pääoma",
            "r2 Lainat rahoituslaitoksilta 36 000,00",
            "r2 Saadut ennakot 12 400,00",
            "r2 Ostovelat 158 734,28",
            "r2 Muut velat 64 318,77",
            "r2 Siirtovelat 77 507,21",
            // 36 000 + 12 400 + 158 734,28 + 64 318,77 + 77 507,21
            "s2 Lyhytaikainen vieras pääoma yhteensä 348 960,26",
            "k0 Vieras pääoma yhteensä 510 960,26",
            "t0 Vastattavaa yhteensä 469 532,87",
        ]
    );
    // Every row of the statements is still on the page with its own figures.
    let html = doc.render_html();
    for row in doc.income.iter().chain(&doc.balance) {
        assert!(
            html.contains(row.current.as_deref().unwrap()),
            "{}",
            row.key
        );
        assert!(
            html.contains(row.previous.as_deref().unwrap()),
            "{}",
            row.key
        );
    }
}

#[test]
fn an_of_which_row_is_not_shown_as_a_part_of_a_sum() {
    let mut s = short_example();
    let place = s.income.iter().position(|r| r.row_id == "IS-9").unwrap() + 1;
    for (offset, (id, amount, parent, subtotal)) in [
        ("IS-10", "100.00", None, true),
        ("IS-10d", "100.00", Some("IS-10"), false),
        ("IS-10d-group", "60.00", Some("IS-10d"), true),
    ]
    .into_iter()
    .enumerate()
    {
        s.income.insert(
            place + offset,
            statement_row(
                id,
                label(id),
                RowNature::Revenue,
                amount,
                parent,
                subtotal,
                None,
                None,
            ),
        );
    }
    s.comparison = None;
    let fiscal_year = FiscalYear::calendar(2026).unwrap();
    let doc =
        build_year_document(&fiscal_year, Some(&s), true, Vec::new(), Vec::new(), None).unwrap();
    let lines = shown(&doc.income);
    let at = lines
        .iter()
        .position(|l| l == "h0 Rahoitustuotot ja -kulut")
        .unwrap();
    assert_eq!(
        lines[at..at + 3],
        [
            "h0 Rahoitustuotot ja -kulut",
            "r1 Muut korko- ja rahoitustuotot 100,00",
            "r2 Siitä samaan konserniin kuuluvilta yrityksiltä 60,00",
        ]
    );
}

#[test]
fn every_main_row_has_a_sentence_and_none_names_what_the_books_do_not_show() {
    let rows = crate::statements::pma_row_ids();
    let amounts = [Decimal::ONE, Decimal::ZERO, -Decimal::ONE];
    for (id, parent) in &rows {
        let group = rows
            .iter()
            .any(|(child, of)| of == &Some(*id) && !crate::statements::pma_row_is_memo(child));
        let equity = *parent == Some("BS-LA");
        // Under a parent that is itself explained, only lettered groups need one.
        let lettered = ["IS-5a", "IS-6b"].contains(id);
        for current in amounts {
            for previous in [None, Some(Decimal::ZERO)] {
                let sentence = explain::row(
                    id,
                    &explain::RowFacts {
                        current,
                        previous,
                        balance_date: "31.12.2026",
                    },
                );
                let main = (parent.is_none() || group || equity) && !lettered;
                assert!(sentence.is_some() || !main, "{id} has no sentence");
                let Some(sentence) = sentence else { continue };
                assert!(sentence.ends_with('.'), "{id}: {sentence}");
                for claim in [
                    "energia",
                    "kuljetu",
                    "luottotappio",
                    "pääosin",
                    "pankkilain",
                ] {
                    assert!(!sentence.to_lowercase().contains(claim), "{id}: {sentence}");
                }
            }
        }
    }
}

#[test]
fn a_sentence_follows_the_sign_of_the_rows_own_figures() {
    let say = |id: &str, current: i64, previous: Option<i64>| {
        explain::row(
            id,
            &explain::RowFacts {
                current: Decimal::from(current),
                previous: previous.map(Decimal::from),
                balance_date: "30.6.2027",
            },
        )
        .unwrap()
    };
    assert_eq!(say("IS-1", 5, None), "Myynti ilman arvonlisäveroa.");
    assert!(say("IS-1", 5, Some(4)).ends_with("Enemmän kuin edellisellä tilikaudella."));
    assert!(say("IS-1", 4, Some(5)).ends_with("Vähemmän kuin edellisellä tilikaudella."));
    assert!(say("IS-1", 5, Some(5)).ends_with("Yhtä paljon kuin edellisellä tilikaudella."));
    // The row alone does not tell whether the stock grew: a write-down of the
    // same stock is on another row.
    assert_eq!(say("IS-2", 1, None), say("IS-2", -1, None));
    for sign in [-1, 1] {
        assert!(say("BS-LA", sign, None).contains("poistoero"));
    }
    assert!(say("IS-9", -1, None).contains("tappiota"));
    assert!(!say("IS-9", 1, None).contains("tappiota"));
    assert!(say("IS-15", 1, None).starts_with("Voitto"));
    assert!(say("IS-15", -1, None).starts_with("Tappio"));
    assert!(say("IS-15", 0, None).contains("yhtä suuret"));
    assert!(say("BS-LA", -1, None).contains("eivät riitä"));
    assert!(!say("BS-LA", 1, None).contains("eivät riitä"));
    assert!(say("BS-LAV", 1, None).contains("voittoja, joita ei ole jaettu"));
    assert!(say("BS-LAV", -1, None).contains("enemmän tappiota"));
    assert!(say("BS-A-BIV", 1, None).contains("30.6.2027"));
}

#[test]
fn points_name_each_year_and_the_page_shows_no_codes() {
    let fiscal_year = FiscalYear::calendar(2026).unwrap();
    let warning = DocumentWarning {
        code: "CLOSE_YEAR_VAT_UNFILED".into(),
        message: "VAT return has not been filed for period(s) [2026-Q1]".into(),
        text: "ALV-ilmoitus puuttuu kaudelta 1–3/2026.".into(),
    };
    let mut first_edition = long_example();
    first_edition.provenance.chart_version =
        "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b".into();
    let clear_long = |rows: &mut [StatementRow]| {
        rows.iter_mut()
            .filter(|row| row.row_id == "BS-A-BII4")
            .for_each(|row| {
                if let Some(presentation) = row.presentation.as_mut() {
                    presentation.long_term = None;
                }
            });
    };
    clear_long(&mut first_edition.balance);
    match first_edition.comparison.as_mut() {
        Some(StatementComparison::Sealed(figures)) => clear_long(&mut figures.balance),
        _ => panic!("long example has a sealed comparison"),
    }
    let doc = build_year_document(
        &fiscal_year,
        Some(&first_edition),
        false,
        Vec::new(),
        vec![warning],
        None,
    )
    .unwrap();
    let split = doc
        .points
        .iter()
        .find(|point| point.key == "maturity-split:BS-A-BII4")
        .unwrap();
    assert!(
        normalize(&split.detail).contains("8 000,00 € (31.12.2026) ja 12 000,00 € (31.12.2025)"),
        "{}",
        split.detail
    );
    let check = doc
        .points
        .iter()
        .find(|point| point.key == "maturity-check")
        .unwrap();
    let detail = normalize(&check.detail);
    assert!(
        detail.contains(
            "Myöhemmin erääntyvät: Pääomalainat 20 000,00 € ja Lainat rahoituslaitoksilta 142 000,00 €."
        ),
        "{detail}"
    );
    assert!(!detail.contains("Lainasaamiset"), "{detail}");

    let html = doc.render_html();
    assert!(html.contains(&format!(
        "Ennen allekirjoitusta: <a href=\"#luonnos\">{} asiaa</a>.",
        doc.points.len()
    )));
    for point in &doc.points {
        assert_eq!(
            html.matches(&format!(r##"href="#kohta-{}""##, point.key))
                .count(),
            1
        );
        assert_eq!(
            html.matches(&format!(r#"id="kohta-{}""#, point.key))
                .count(),
            1
        );
    }
    let text = visible_text(&html);
    for code in ["BS-", "IS-", "CLOSE_YEAR", "VAT return", "2026-Q1", ".00"] {
        assert!(!text.contains(code), "{code} reaches the reader");
    }
}

/// The page without its style, tags and attributes.
fn visible_text(html: &str) -> String {
    let body = html.split_once("<body>").unwrap().1;
    let mut text = String::new();
    let mut in_tag = false;
    for ch in body.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => text.push(ch),
            _ => {}
        }
    }
    text
}
