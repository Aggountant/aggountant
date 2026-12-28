//! Slice 1 of bundled chart-edition activation: freeze A and prepare B without a
//! selector. An old home survives `home upgrade` with identical statements,
//! reports, hashes and selected chart; B is staged as snapshot and frozen role
//! sidecar; mutated staged material and conflicting tables are refused.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use aggountant_domain::{vat_expand, PolicySet, VatExpandInput, VatTreatment};
use aggountant_ledger::{
    FiscalYearState, Ledger, MonthlyReportOptions, UpgradeResource, UpgradeState,
};
use aggountant_model::{
    AccountId, Currency, Date, Money, OpeningBalanceSource, PeriodId, Posting, Side, VoucherDraft,
};
use sha2::{Digest, Sha256};

const A_VERSION: &str =
    "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b";
const B_VERSION: &str =
    "fi-general-2026@212addbd06cac86fc0f7600cd8d43de8317fa14aaf806e8a0544c6520e7e302e";
const A_DIGEST: &str = "dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b";
const B_DIGEST: &str = "212addbd06cac86fc0f7600cd8d43de8317fa14aaf806e8a0544c6520e7e302e";
const B_SIDECAR: &str = include_str!(
    "../../data/chart-roles/212addbd06cac86fc0f7600cd8d43de8317fa14aaf806e8a0544c6520e7e302e.json"
);
const STATEMENT_ROLES: &str = include_str!("../../data/statement-account-roles.json");

fn reference(home: &Path) -> PathBuf {
    home.join("masterdata").join("reference")
}

fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.insert(
                    path.strip_prefix(dir).unwrap().to_path_buf(),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    files
}

fn eur() -> Currency {
    Currency::new("EUR").unwrap()
}

fn seal(ledger: &Ledger, date: &str, debit: &str, credit: &str, amount: &str, key: &str) -> u64 {
    let day = Date::parse(date).unwrap();
    let posting = |account: &str, side| Posting {
        account: AccountId::new(account).unwrap(),
        amount: Money::parse(amount, eur()).unwrap(),
        side,
        vat_code: None,
    };
    let draft = VoucherDraft::new(
        day,
        day,
        format!("Synthetic {key}"),
        vec![posting(debit, Side::Debit), posting(credit, Side::Credit)],
        None,
    )
    .unwrap();
    ledger
        .seal(
            &draft,
            &aggountant_ledger::SealRequest {
                natural_key: key.into(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap()
        .number
}

fn seal_vat_purchase(ledger: &Ledger, key: &str) -> u64 {
    let day = Date::parse("2026-02-15").unwrap();
    let draft = vat_expand(&VatExpandInput {
        amount: Money::parse("125.50", eur()).unwrap(),
        net_account: AccountId::new("7690").unwrap(),
        contra_account: AccountId::new("1910").unwrap(),
        treatment: VatTreatment::DomesticInput {
            rate_class: "domestic-standard".into(),
        },
        document_date: day,
        posting_date: day,
        description: "Synthetic VAT purchase".into(),
        attachment_ref: None,
        source_vat: None,
    })
    .unwrap();
    ledger
        .seal(
            &draft,
            &aggountant_ledger::SealRequest {
                natural_key: key.into(),
                actor: "test".into(),
                policy_set: PolicySet::default(),
            },
        )
        .unwrap()
        .number
}

fn seal_fiscal_year(ledger: &Ledger, year: i32) {
    for quarter in 1..=4 {
        let period = PeriodId::new(year, quarter).unwrap();
        let authority = ledger
            .begin_close(&period, &format!("close-{period}"), "test")
            .unwrap();
        ledger.seal_period(&period, &authority, "test").unwrap();
    }
    let view = ledger
        .seal_year(
            year,
            &format!("{year:064x}"),
            &Default::default(),
            &format!("close-year-{year}"),
            "test",
        )
        .unwrap();
    assert_eq!(view.state, FiscalYearState::Sealed);
}

/// A snapshot of every observable projection the old home must preserve across
/// upgrade: selected version, seed statement/package hashes, a monthly report and
/// the VAT evidence.
fn evidence(ledger: &Ledger) -> Vec<String> {
    let mut out = vec![
        ledger.chart_version().unwrap(),
        format!("accounts={}", ledger.chart_list(None).unwrap().len()),
    ];
    for year in [2025, 2026] {
        let package = ledger
            .close_package_hash_for_year(year, "synthetic-policy", &"a".repeat(64))
            .unwrap();
        out.push(format!("package-{year}={package}"));
    }
    let february = PeriodId::parse("2026-02").unwrap();
    let report = ledger
        .monthly_statements_report(&february, "Esimerkki Oy", MonthlyReportOptions::default())
        .unwrap();
    out.push(format!(
        "report={}",
        hex::encode(Sha256::digest(serde_json::to_vec(&report).unwrap()))
    ));
    let figures = ledger
        .derive_vat_filing_figures(&february, &ledger.period_vouchers(&february).unwrap())
        .unwrap();
    out.push(format!(
        "vat={}:{}:{}:{:?}",
        figures.sales_vat.amount_str(),
        figures.purchase_vat.amount_str(),
        figures.fields.rows().len(),
        figures.fields
    ));
    let opening = ledger
        .fiscal_year_data(2027)
        .unwrap()
        .opening_balance
        .unwrap();
    out.push(format!("opening={:?}", opening));
    let verify = ledger.verify().unwrap();
    assert!(verify.ok);
    out.push(format!(
        "verify={}:{}:{}",
        verify.voucher_count, verify.head_number, verify.head_hash
    ));
    out
}

/// A golden old home: the layout an earlier init/upgrade left before B existed,
/// with an external opening, two sealed years, nonzero carry, monthly report and
/// VAT evidence.
fn golden_old_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        // Remove the additive B staging to recreate the old home layout.
        let reference = reference(home.path());
        fs::remove_file(reference.join(format!("chart-snapshots/{B_DIGEST}.json"))).unwrap();
        fs::remove_dir_all(reference.join("chart-roles")).unwrap();

        // External opening at the turn of 2025, then a sealed 2025 and 2026.
        seal(
            &ledger,
            "2024-12-31",
            "1910",
            "2000",
            "2500.00",
            "external-opening",
        );
        seal(
            &ledger,
            "2025-03-31",
            "1910",
            "3000",
            "1000.00",
            "sale-2025",
        );
        seal_fiscal_year(&ledger, 2025);
        seal_vat_purchase(&ledger, "vat-purchase-2026");
        seal(
            &ledger,
            "2026-03-31",
            "1910",
            "3000",
            "1600.00",
            "sale-2026",
        );
        seal_fiscal_year(&ledger, 2026);
    }
    home
}

#[test]
fn golden_old_home_survives_upgrade_byte_for_byte() {
    let home = golden_old_home();
    let reference_root = reference(home.path());
    let before_reference = tree(&reference_root);
    let before_evidence = {
        let ledger = Ledger::open(home.path()).unwrap();
        assert_eq!(ledger.chart_version().unwrap(), A_VERSION);
        assert_eq!(ledger.chart_list(None).unwrap().len(), 98);
        // The running formula for the old legacy evidence hash stays whole-file.
        let opening = ledger
            .fiscal_year_data(2027)
            .unwrap()
            .opening_balance
            .unwrap();
        let OpeningBalanceSource::PriorFiscalYear {
            role_policy_hash, ..
        } = opening.source()
        else {
            panic!("expected prior-year opening");
        };
        assert_eq!(
            role_policy_hash.to_hex(),
            hex::encode(Sha256::digest(STATEMENT_ROLES.as_bytes()))
        );
        evidence(&ledger)
    };

    // Dry-run stages exactly the additive B material and writes nothing.
    let plan = Ledger::upgrade_masterdata(home.path(), false).unwrap();
    let created: Vec<_> = plan
        .items
        .iter()
        .filter(|item| item.state == UpgradeState::Create)
        .map(|item| (item.resource, item.path.clone()))
        .collect();
    assert_eq!(
        created,
        vec![
            (
                UpgradeResource::ChartSnapshot,
                format!("chart-snapshots/{B_DIGEST}.json")
            ),
            (
                UpgradeResource::ChartRoleSidecar,
                format!("chart-roles/{B_DIGEST}.json")
            ),
        ]
    );
    assert!(plan.masterdata_check.is_none());
    assert_eq!(
        tree(&reference_root),
        before_reference,
        "dry-run wrote nothing"
    );

    let applied = Ledger::upgrade_masterdata(home.path(), true).unwrap();
    assert!(applied.masterdata_check.is_none());
    assert_eq!(applied.base_chart_version, A_VERSION);
    let after = tree(&reference_root);
    for (path, bytes) in &before_reference {
        assert_eq!(&after[path], bytes, "{} unchanged", path.display());
    }
    let fresh = tempfile::tempdir().unwrap();
    {
        let _ = crate::legacy_a_home::init_a_home(fresh.path());
    }
    assert_eq!(
        after[Path::new(&format!("chart-snapshots/{B_DIGEST}.json"))],
        fs::read(reference(fresh.path()).join(format!("chart-snapshots/{B_DIGEST}.json"))).unwrap(),
        "B snapshot is the same frozen content a fresh staging writes"
    );
    assert_eq!(
        after[Path::new(&format!("chart-roles/{B_DIGEST}.json"))],
        B_SIDECAR.as_bytes()
    );
    assert_eq!(
        after.len(),
        before_reference.len() + 2,
        "only B snapshot and its sidecar were added"
    );

    // The previous build reads the unchanged root files and validates the extra
    // content-addressed snapshot; this build reopens with identical evidence.
    let reopened = Ledger::open(home.path()).unwrap();
    assert_eq!(reopened.chart_version().unwrap(), A_VERSION);
    assert_eq!(reopened.chart_list(None).unwrap().len(), 98);
    assert_eq!(evidence(&reopened), before_evidence);
    // A second upgrade is a no-op.
    let again = Ledger::upgrade_masterdata(home.path(), true).unwrap();
    assert!(again
        .items
        .iter()
        .all(|item| item.state == UpgradeState::Present));
    assert_eq!(tree(&reference_root), after);
}

#[test]
fn fresh_init_stages_b_and_home_upgrade_is_a_noop() {
    let home = tempfile::tempdir().unwrap();
    let ledger = Ledger::init(home.path()).unwrap();
    assert_eq!(ledger.chart_version().unwrap(), B_VERSION);
    assert_eq!(ledger.chart_list(None).unwrap().len(), 134);
    let reference = reference(home.path());

    // A fresh home boots on B through the strict v2 selector with base B and
    // empty changes, so a pre-schedule reader's whole-file fence still refuses.
    let selector: serde_json::Value =
        serde_json::from_slice(&fs::read(reference.join("chart_version")).unwrap()).unwrap();
    assert_eq!(selector["schema_version"], 2);
    assert_eq!(selector["base"], B_VERSION);
    assert_eq!(selector["changes"], serde_json::json!([]));

    for digest in [A_DIGEST, B_DIGEST] {
        assert!(
            reference
                .join(format!("chart-snapshots/{digest}.json"))
                .is_file(),
            "snapshot {digest}"
        );
    }
    let sidecar_path = reference.join(format!("chart-roles/{B_DIGEST}.json"));
    assert_eq!(fs::read(&sidecar_path).unwrap(), B_SIDECAR.as_bytes());
    assert!(!reference
        .join(format!("chart-roles/{A_DIGEST}.json"))
        .exists());
    let sidecar: serde_json::Value =
        serde_json::from_slice(&fs::read(&sidecar_path).unwrap()).unwrap();
    assert_eq!(sidecar["schema_version"], 1);
    assert_eq!(sidecar["chart_version"], B_VERSION);
    assert_eq!(sidecar["retained_earnings_account"], "2250");
    assert_eq!(sidecar["vat"]["charts"].as_array().unwrap().len(), 1);
    assert_eq!(sidecar["vat"]["charts"][0]["chart_version"], B_VERSION);
    assert_eq!(sidecar["settlement"]["charts"].as_array().unwrap().len(), 1);
    assert_eq!(
        sidecar["settlement"]["charts"][0]["chart_version"],
        B_VERSION
    );

    // The root tables are B-only for a fresh B home, identical in meaning to
    // B's frozen sidecar; an existing A home keeps its A-only root tables.
    for file in ["vat-account-roles.json", "settlement-account-roles.json"] {
        let table: serde_json::Value =
            serde_json::from_slice(&fs::read(reference.join(file)).unwrap()).unwrap();
        let charts = table["charts"].as_array().unwrap();
        assert_eq!(charts.len(), 1, "{file}");
        assert_eq!(charts[0]["chart_version"], B_VERSION, "{file}");
    }

    let plan = Ledger::upgrade_masterdata(home.path(), false).unwrap();
    assert!(plan
        .items
        .iter()
        .all(|item| item.state == UpgradeState::Present));
    let applied = Ledger::upgrade_masterdata(home.path(), true).unwrap();
    assert!(applied
        .items
        .iter()
        .all(|item| item.state == UpgradeState::Present));
    assert!(applied.masterdata_check.is_none());
    assert_eq!(applied.base_chart_version, B_VERSION);
    assert!(Ledger::open(home.path()).unwrap().verify().unwrap().ok);
}

#[test]
fn interrupted_staging_keeps_old_selection_usable_and_retry_fills_only_missing() {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        seal(&ledger, "2026-03-14", "7690", "1910", "100.00", "receipt");
    }
    let reference = reference(home.path());
    // Snapshot installed, sidecar missing: the old selection still opens.
    fs::remove_dir_all(reference.join("chart-roles")).unwrap();
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(ledger.chart_version().unwrap(), A_VERSION);
    assert!(ledger.verify().unwrap().ok);

    let plan = Ledger::upgrade_masterdata(home.path(), false).unwrap();
    let created: Vec<_> = plan
        .items
        .iter()
        .filter(|item| item.state == UpgradeState::Create)
        .map(|item| (item.resource, item.path.clone()))
        .collect();
    assert_eq!(
        created,
        vec![(
            UpgradeResource::ChartRoleSidecar,
            format!("chart-roles/{B_DIGEST}.json")
        )]
    );
    let applied = Ledger::upgrade_masterdata(home.path(), true).unwrap();
    assert!(applied.masterdata_check.is_none());
    assert_eq!(
        fs::read(reference.join(format!("chart-roles/{B_DIGEST}.json"))).unwrap(),
        B_SIDECAR.as_bytes()
    );
    Ledger::open(home.path()).unwrap();
}

#[test]
fn malformed_or_conflicting_staged_material_is_refused() {
    // Mutated B sidecar meaning.
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let sidecar_path = reference(home.path()).join(format!("chart-roles/{B_DIGEST}.json"));
    let mut sidecar: serde_json::Value =
        serde_json::from_slice(&fs::read(&sidecar_path).unwrap()).unwrap();
    sidecar["vat"]["charts"][0]["reverse_charge_targets"]
        .as_array_mut()
        .unwrap()
        .retain(|target| target["scope"] != "eu-goods");
    fs::write(&sidecar_path, serde_json::to_vec_pretty(&sidecar).unwrap()).unwrap();
    let err = Ledger::open(home.path()).map(|_| ()).unwrap_err();
    assert_eq!(err.error_code(), "MASTERDATA_CORRUPT");
    assert!(err.to_string().contains("registered edition"), "{err}");

    // Mutated B snapshot content does not match its content address.
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let snapshot_path = reference(home.path()).join(format!("chart-snapshots/{B_DIGEST}.json"));
    let raw = fs::read_to_string(&snapshot_path).unwrap();
    fs::write(&snapshot_path, raw.replace("Pankkitili", "Käyttötili")).unwrap();
    let err = Ledger::open(home.path()).map(|_| ()).unwrap_err();
    assert_eq!(err.error_code(), "MASTERDATA_CORRUPT");

    // Root table and sidecar disagree about the same version.
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let reference = reference(home.path());
    let roles_path = reference.join("vat-account-roles.json");
    let mut root: serde_json::Value =
        serde_json::from_slice(&fs::read(&roles_path).unwrap()).unwrap();
    let mut b_chart = sidecar["vat"]["charts"][0].clone();
    b_chart["reverse_charge_targets"]
        .as_array_mut()
        .unwrap()
        .retain(|target| target["scope"] != "eu-goods");
    root["charts"].as_array_mut().unwrap().push(b_chart);
    fs::write(&roles_path, serde_json::to_vec_pretty(&root).unwrap()).unwrap();
    let err = Ledger::open(home.path()).map(|_| ()).unwrap_err();
    assert_eq!(err.error_code(), "MASTERDATA_CORRUPT");
    assert!(err.to_string().contains("conflicting VAT roles"), "{err}");
}

#[test]
fn custom_and_retired_home_tables_are_left_or_extended_as_before() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let reference = reference(home.path());
    // A company-owned VAT role file with the same meaning, different bytes.
    let roles_path = reference.join("vat-account-roles.json");
    let roles: serde_json::Value = serde_json::from_slice(&fs::read(&roles_path).unwrap()).unwrap();
    let company = serde_json::to_vec(&roles).unwrap();
    fs::write(&roles_path, &company).unwrap();
    let sidecar_before = fs::read(reference.join(format!("chart-roles/{B_DIGEST}.json"))).unwrap();

    let applied = Ledger::upgrade_masterdata(home.path(), true).unwrap();
    assert!(applied.masterdata_check.is_none());
    assert_eq!(
        fs::read(&roles_path).unwrap(),
        company,
        "custom table untouched"
    );
    assert_eq!(
        fs::read(reference.join(format!("chart-roles/{B_DIGEST}.json"))).unwrap(),
        sidecar_before,
        "frozen B sidecar untouched"
    );
    Ledger::open(home.path()).unwrap();

    // The one sanctioned in-place extension still applies to legacy A only.
    let retired = include_str!("../../data/retired-vat-account-roles/before-eu-goods.json");
    fs::write(&roles_path, retired).unwrap();
    let plan = Ledger::upgrade_masterdata(home.path(), false).unwrap();
    let vat_item = plan
        .items
        .iter()
        .find(|item| item.resource == UpgradeResource::VatAccountRoles)
        .unwrap();
    assert_eq!(vat_item.state, UpgradeState::Update);
    let applied = Ledger::upgrade_masterdata(home.path(), true).unwrap();
    assert!(applied.masterdata_check.is_none());
    let updated: serde_json::Value =
        serde_json::from_slice(&fs::read(&roles_path).unwrap()).unwrap();
    assert_eq!(updated["charts"].as_array().unwrap().len(), 1);
    assert_eq!(updated["charts"][0]["chart_version"], A_VERSION);
    assert_eq!(
        fs::read(reference.join(format!("chart-roles/{B_DIGEST}.json"))).unwrap(),
        sidecar_before
    );
    Ledger::open(home.path()).unwrap();
}

#[test]
fn b_statement_roles_use_the_canonical_sidecar_projection_hash() {
    let home = tempfile::tempdir().unwrap();
    crate::legacy_a_home::init_a_home(home.path());
    let reference = reference(home.path());
    // Make B the active bootstrap in the slice-1 format (single version).
    fs::write(
        reference.join("chart-of-accounts.json"),
        include_str!("../../data/fi-general-2026-02.json"),
    )
    .unwrap();
    fs::write(reference.join("chart_version"), format!("{B_VERSION}\n")).unwrap();
    for file in ["vat-account-roles.json", "settlement-account-roles.json"] {
        let raw = fs::read_to_string(reference.join(file)).unwrap();
        fs::write(reference.join(file), raw.replace(A_VERSION, B_VERSION)).unwrap();
    }
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(ledger.chart_version().unwrap(), B_VERSION);
    assert_eq!(ledger.chart_list(None).unwrap().len(), 134);

    // Seal a B year with a new-only income account and open the next year.
    seal(&ledger, "2026-03-14", "1910", "8020", "100.00", "b-income");
    seal_fiscal_year(&ledger, 2026);
    let opening = ledger
        .fiscal_year_data(2027)
        .unwrap()
        .opening_balance
        .unwrap();
    let OpeningBalanceSource::PriorFiscalYear {
        role_policy_hash, ..
    } = opening.source()
    else {
        panic!("expected prior-year opening");
    };
    let projection = serde_json::json!({
        "schema_version": 1,
        "chart_version": B_VERSION,
        "retained_earnings_account": "2250"
    });
    let expected = hex::encode(Sha256::digest(
        aggountant_wire::canonical_bytes(&projection).unwrap(),
    ));
    assert_eq!(role_policy_hash.to_hex(), expected);
    assert!(
        opening
            .postings()
            .iter()
            .any(|posting| posting.account.as_str() == "2250"),
        "B retains through 2250 from its sidecar"
    );
}

#[test]
fn conflicting_home_role_table_blocks_sidecar_install_without_breaking_old_selection() {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        seal(&ledger, "2026-03-14", "7690", "1910", "100.00", "receipt");
    }
    let reference = reference(home.path());
    fs::remove_dir_all(reference.join("chart-roles")).unwrap();
    let roles_path = reference.join("vat-account-roles.json");
    let mut root: serde_json::Value =
        serde_json::from_slice(&fs::read(&roles_path).unwrap()).unwrap();
    let mut b_chart =
        serde_json::from_str::<serde_json::Value>(B_SIDECAR).unwrap()["vat"]["charts"][0].clone();
    b_chart["reverse_charge_targets"]
        .as_array_mut()
        .unwrap()
        .retain(|target| target["scope"] != "eu-goods");
    root["charts"].as_array_mut().unwrap().push(b_chart);
    let company_root = serde_json::to_vec_pretty(&root).unwrap();
    fs::write(&roles_path, &company_root).unwrap();
    // The old A selection still opens before the upgrade.
    Ledger::open(home.path()).unwrap();

    let plan = Ledger::upgrade_masterdata(home.path(), false).unwrap();
    let sidecar = plan
        .items
        .iter()
        .find(|item| item.resource == UpgradeResource::ChartRoleSidecar)
        .unwrap();
    assert_eq!(sidecar.state, UpgradeState::Unavailable);
    assert!(sidecar
        .detail
        .as_deref()
        .unwrap()
        .contains("conflicting VAT roles"));
    assert!(plan.masterdata_check.is_none());

    let applied = Ledger::upgrade_masterdata(home.path(), true).unwrap();
    assert!(applied.masterdata_check.is_none());
    assert!(!reference
        .join(format!("chart-roles/{B_DIGEST}.json"))
        .exists());
    assert_eq!(fs::read(&roles_path).unwrap(), company_root);
    let ledger = Ledger::open(home.path()).unwrap();
    assert_eq!(ledger.chart_version().unwrap(), A_VERSION);
    assert!(ledger.verify().unwrap().ok);
}

#[test]
fn balance_only_prior_year_on_company_chart_keeps_legacy_role_hash() {
    let home = tempfile::tempdir().unwrap();
    {
        let ledger = crate::legacy_a_home::init_a_home(home.path());
        let reference = reference(home.path());
        let chart_path = reference.join("chart-of-accounts.json");
        let mut chart: serde_json::Value =
            serde_json::from_slice(&fs::read(&chart_path).unwrap()).unwrap();
        chart["chart"] = serde_json::json!("company-chart");
        let canonical = aggountant_wire::canonical_bytes(&chart).unwrap();
        let version = format!("company-chart@{}", hex::encode(Sha256::digest(canonical)));
        let chart_bytes = serde_json::to_vec_pretty(&chart).unwrap();
        fs::write(&chart_path, &chart_bytes).unwrap();
        fs::write(reference.join("chart_version"), format!("{version}\n")).unwrap();
        let digest = version.rsplit_once('@').unwrap().1;
        fs::write(
            reference
                .join("chart-snapshots")
                .join(format!("{digest}.json")),
            &chart_bytes,
        )
        .unwrap();
        for file in ["vat-account-roles.json", "settlement-account-roles.json"] {
            let raw = fs::read_to_string(reference.join(file)).unwrap();
            fs::write(reference.join(file), raw.replace(A_VERSION, &version)).unwrap();
        }
        drop(ledger);
        let ledger = Ledger::open(home.path()).unwrap();
        assert_eq!(ledger.chart_version().unwrap(), version);
        seal(&ledger, "2025-01-05", "1910", "2000", "5000.00", "capital");
        seal_fiscal_year(&ledger, 2025);
        let opening = ledger
            .fiscal_year_data(2026)
            .unwrap()
            .opening_balance
            .unwrap();
        let OpeningBalanceSource::PriorFiscalYear {
            role_policy_hash, ..
        } = opening.source()
        else {
            panic!("expected prior-year opening");
        };
        assert_eq!(
            role_policy_hash.to_hex(),
            hex::encode(Sha256::digest(STATEMENT_ROLES.as_bytes())),
            "a balance-only prior year needs no retained-earnings role"
        );
    }
}
