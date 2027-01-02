//! A home as the pre-default-change `init` wrote it: A bootstrap, the legacy
//! single-version selector, A-only root role tables, both staged snapshots and
//! B's frozen sidecar. Used by tests that specifically exercise A -> B
//! activation or upgrading an old home.

use std::fs;
use std::path::Path;

use aggountant_domain::{SettlementAccountRoleTable, VatAccountRoleTable};
use aggountant_ledger::Ledger;

pub const A_VERSION: &str =
    "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b";

pub fn init_a_home(home: &Path) -> Ledger {
    let _ = Ledger::init(home).unwrap();
    let reference = home.join("masterdata").join("reference");
    fs::write(
        reference.join("chart-of-accounts.json"),
        include_str!("../../data/fi-general-2026.json"),
    )
    .unwrap();
    fs::write(reference.join("chart_version"), format!("{A_VERSION}\n")).unwrap();
    let vat = VatAccountRoleTable::bundled().for_chart(A_VERSION).unwrap();
    let mut vat_bytes = serde_json::to_string_pretty(&vat).unwrap();
    vat_bytes.push('\n');
    fs::write(reference.join("vat-account-roles.json"), vat_bytes).unwrap();
    let settlement = SettlementAccountRoleTable::bundled()
        .for_chart(A_VERSION)
        .unwrap();
    let mut settlement_bytes = serde_json::to_string_pretty(&settlement).unwrap();
    settlement_bytes.push('\n');
    fs::write(
        reference.join("settlement-account-roles.json"),
        settlement_bytes,
    )
    .unwrap();
    Ledger::open(home).unwrap()
}
