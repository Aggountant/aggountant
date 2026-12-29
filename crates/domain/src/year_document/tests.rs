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
        comparison,
        income_tax: None,
    }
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
    statements(2026, None, income, balance, Some(comparison))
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
            None,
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
            None,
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
    statements(2026, None, income, balance, Some(comparison))
}

fn normalize(text: &str) -> String {
    text.replace('\u{a0}', " ")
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
    let doc = build_year_document(&fiscal_year, Some(&s), false, Vec::new(), Vec::new()).unwrap();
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
    assert!(doc.points.is_empty(), "{:?}", doc.points);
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
    assert!(html.contains("1.1.–31.12.2025"));
    assert!(html.contains("Liitetiedot eivät sisälly"));
    assert!(html.contains(r#"id="tulos""#));
    assert!(html.contains(r#"id="tase""#));
}

#[test]
fn long_example_matches_prototype_and_flags_unresolved_loan_split() {
    let fiscal_year = FiscalYear::calendar(2026).unwrap();
    let s = long_example();
    let doc = build_year_document(&fiscal_year, Some(&s), false, Vec::new(), Vec::new()).unwrap();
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
    // The loan receivable's total is shown with a named blocker, never split by
    // guessing 4,000 / 4,000 or 0.
    assert_eq!(
        doc_row(&doc, "BS-A-BII4").current.as_deref(),
        Some("8\u{a0}000,00")
    );
    assert_eq!(
        doc_row(&doc, "BS-A-BII4").previous.as_deref(),
        Some("12\u{a0}000,00")
    );
    assert!(
        doc.points
            .iter()
            .any(|p| p.key == "maturity-split:BS-A-BII4"),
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
        asema.contains("41 427,39") && asema.contains("negatiivinen"),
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
    let doc =
        build_year_document(&fiscal_year, Some(&first), false, Vec::new(), Vec::new()).unwrap();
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
    )
    .unwrap();
    assert_eq!(doc.comparison.kind, DocumentComparisonKind::Missing);
    let summary = doc.summary.as_ref().unwrap();
    let lead = normalize(&summary.lead_text);
    assert!(lead.contains("Yhtiöllä ei ollut liikevaihtoa."), "{lead}");
    assert!(lead.contains("Kulut olivat tuottoja suuremmat."), "{lead}");
    assert!(normalize(&summary.three[0].text).contains("vertailutieto puuttuu"));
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
    let doc = build_year_document(&fiscal_year, Some(&s), false, Vec::new(), Vec::new()).unwrap();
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
    let doc =
        build_year_document(&fiscal_year, Some(&entered), false, Vec::new(), Vec::new()).unwrap();
    assert_eq!(doc.comparison.kind, DocumentComparisonKind::Entered);
    assert!(
        doc.points
            .iter()
            .any(|p| p.key.starts_with("maturity-split:BS-LD11")),
        "{:?}",
        doc.points
    );

    let doc = build_year_document(
        &fiscal_year,
        None,
        true,
        vec![DocumentBlocker {
            key: "previous-year-not-sealed:2025".into(),
            title: "Edellinen tilikausi 2025 on sinetöimättä".into(),
            detail: "Avaavia saldoja ei voi laskea.".into(),
        }],
        Vec::new(),
    )
    .unwrap();
    assert!(!doc.statements_available);
    assert!(doc.summary.is_none());
    assert_eq!(doc.points.len(), 1);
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
    let doc = build_year_document(&fiscal_year, Some(&s), true, Vec::new(), Vec::new()).unwrap();
    let asema = normalize(&doc.summary.as_ref().unwrap().three[1].text);
    assert!(asema.contains("vieras pääoma 5 000,00"), "{asema}");
    assert!(
        asema.contains("muu rahoitus") && asema.contains("400,00"),
        "{asema}"
    );
    assert!(!asema.contains("velkaa 5 400,00"), "{asema}");
}

#[test]
fn render_escapes_labels_and_omits_scripts_and_network_use() {
    let fiscal_year = FiscalYear::calendar(2026).unwrap();
    let mut s = short_example();
    s.income[0].label = "A & <script>alert(1)</script>".into();
    let doc = build_year_document(&fiscal_year, Some(&s), false, Vec::new(), Vec::new()).unwrap();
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
    let err =
        build_year_document(&fiscal_year, Some(&s), false, Vec::new(), Vec::new()).unwrap_err();
    assert_eq!(err.error_code(), "DOCUMENT_UNSUPPORTED");
    let mut s = short_example();
    s.income[0].presentation = None;
    let err =
        build_year_document(&fiscal_year, Some(&s), false, Vec::new(), Vec::new()).unwrap_err();
    assert!(err.to_string().contains("IS-1"));
}
