//! Git-native reference / non-PII masterdata store (ADR-1 §Masterdata, revised
//! 2026-08-03). Reference masterdata — the chart of accounts, account kinds and
//! the content-hashed `chart_version` — is **read-mostly, reviewable,
//! non-personal** data: the sweet spot for the file-as-database ethos. It lives
//! as **plaintext files under the company home** so a human can `git diff`,
//! `git blame` and PR-review the chart, and `chart_version` is a hash over
//! inspectable bytes.
//!
//! This is the write path that replaces S1's seeded read-only SQLite masterdata
//! store: `init` writes the git-native tree once; `open` loads it for reading.
//!
//! ## On-disk layout (under `<home>/masterdata/`)
//!
//! ```text
//! masterdata/
//!   reference/                 <- git-native plaintext (this store)
//!     chart-of-accounts.json   <- one account per line, diffable
//!     chart_version            <- the active content-hashed version string
//!     vat-account-roles.json   <- exact-version VAT roles; activation gate
//!     settlement-account-roles.json <- exact-version bank / tax accounts (optional)
//!     chart-snapshots/         <- immutable documents addressed by full hash
//!       <sha256>.json
//!     README.md                <- "derived reference masterdata; PII lives elsewhere"
//! ```
//!
//! ## PII boundary (ADR-1 §Masterdata, F7 — deferred, NOT built here)
//!
//! PII masterdata (HETU, IBAN, tax cards, employee identity, `EmployeeState`)
//! must **not** land in git — git history is not erasable, so a GDPR erasure
//! cannot be satisfied at proportionate cost. It belongs in a **separate
//! encrypted SQLite database** (own file, own encryption boundary, coherent
//! `DELETE`/crypto-shred). That store is future work; the seam is kept clean by
//! confining this store to `reference/` and reserving the rest of `masterdata/`
//! (e.g. `masterdata/pii.sqlite`) for the erasable boundary.
//!
//! ## Fail-closed classification (ADR-1 binding constraint)
//!
//! What is plaintext must be a *positive* whitelist of known-safe fields, never
//! "everything except HETU/IBAN". Each account carries only `id`, `name` and
//! `kind`; the document also carries a `chart` id and a `chart_date` edition
//! marker (a validated ISO date — non-PII by construction). Names here come from
//! the bundled standard Finnish chart (no personal data). A user-added custom
//! account with a personal name would need an
//! explicit classification gate before it is safe as plaintext — that gate is
//! future work; the `reference_schema_is_a_positive_non_pii_whitelist` contract
//! test (`tests/it/masterdata.rs`) fails closed if the schema grows an unclassified
//! field, and a canary scan proves no HETU/IBAN reaches the git bytes.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use aggountant_domain::{
    verify_additive_edition, verify_equivalent_edition_roles, SettlementAccountRoleTable,
    VatAccountRoleTable, VatRoleTag,
};
use aggountant_model::{Account, AccountId, AccountKind, Date, PeriodId};

use crate::error::LedgerError;
use crate::store::MasterDataRefStore;

/// The bundled standard Finnish general chart of accounts (the single
/// maintainable source — edit the data file, not scattered code).
const DEFAULT_CHART_JSON: &str = include_str!("../../data/fi-general-2026.json");

/// The additive second edition of the same family. Its source file is immutable;
/// content changes create another edition instead of rewriting this one.
const SECOND_CHART_JSON: &str = include_str!("../../data/fi-general-2026-02.json");

/// The frozen role sidecar of the second edition, installed at
/// `reference/chart-roles/<digest>.json`.
const SECOND_CHART_ROLES_SIDECAR_JSON: &str = include_str!(
    "../../data/chart-roles/a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06.json"
);

/// Every chart edition this binary bundles, with its reviewed successor edge.
/// `init` adopts the first as its bootstrap, while `home upgrade` adds an immutable
/// snapshot of each to an existing home. A new edition is appended here and named
/// as the previous edition's successor, never replaces an entry.
struct BundledChart {
    json: &'static str,
    /// Index into `BUNDLED_CHARTS` of the reviewed additive successor, if any.
    successor: Option<usize>,
}

const BUNDLED_CHARTS: &[BundledChart] = &[
    BundledChart {
        json: DEFAULT_CHART_JSON,
        successor: Some(1),
    },
    BundledChart {
        json: SECOND_CHART_JSON,
        successor: None,
    },
];

/// Frozen single-edition role sidecars keyed by their content-addressed path.
const BUNDLED_ROLE_SIDECARS: &[&str] = &[SECOND_CHART_ROLES_SIDECAR_JSON];

const VAT_ROLES_FILE: &str = "vat-account-roles.json";

/// The VAT role files earlier releases' `init` wrote, byte for byte. A home whose
/// role file is still exactly one of these never edited it, so `home upgrade` may
/// replace it with the bundled table, but only while the bundled table merely adds
/// reverse-charge targets to it ([`VatAccountRoleTable::only_adds_reverse_charge_targets_to`]).
/// Append an entry whenever the bundled role bytes change; never remove one, or
/// homes that release wrote will report the file as `differs` forever.
const RETIRED_VAT_ROLE_FILES: &[&str] = &[include_str!(
    "../../data/retired-vat-account-roles/before-eu-goods.json"
)];

/// Optional: a home without it opens, and the VAT reconciliation then treats every
/// VAT payment and refund as untagged (fails closed) until `home upgrade` adds it.
const SETTLEMENT_ROLES_FILE: &str = "settlement-account-roles.json";

/// What the masterdata upgrade does with one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpgradeState {
    /// Missing; a dry-run would create it.
    Create,
    /// Missing before this run; the apply created it.
    Created,
    /// Already present with exactly the bundled bytes.
    Present,
    /// Present with exactly the bytes an earlier release wrote, which the bundled
    /// file only adds to; a dry-run would replace it with the bundled file.
    Update,
    /// Held an earlier release's bytes before this run; the apply replaced it.
    Updated,
    /// Present with other bytes; left untouched.
    Differs,
    /// Missing, but the bundled content cannot serve this home; not created.
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpgradeResource {
    ChartSnapshot,
    ChartRoleSidecar,
    VatAccountRoles,
    SettlementAccountRoles,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpgradeItem {
    pub resource: UpgradeResource,
    /// Relative to `<home>/masterdata/reference/`.
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart_version: Option<String>,
    pub state: UpgradeState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The recorded transition-log head of one affected period at activation.
/// An absent `period_heads` entry means the period's genesis (sequence 0, zero
/// hash). Rollback compares the current head against it so a close, reopen or
/// filing after activation cannot be silently bypassed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChartPeriodHead {
    pub seq: u64,
    pub hash: String,
}

/// One chart selection boundary: from the fiscal year labelled `year`, whose
/// fiscal year starts on `start`, the selected chart version is `version`.
/// Activation records the affected period transition heads (`period_heads`) and
/// the sorted filed-period ids (`filed_periods`) as rollback evidence. Absent
/// maps/lists are a legacy or hand-built boundary whose baseline is genesis/empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChartBoundary {
    pub year: i32,
    pub start: Date,
    pub version: String,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "deserialize_period_heads"
    )]
    pub period_heads: BTreeMap<String, ChartPeriodHead>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filed_periods: Vec<String>,
}

fn deserialize_period_heads<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, ChartPeriodHead>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct HeadsVisitor;
    impl<'de> serde::de::Visitor<'de> for HeadsVisitor {
        type Value = BTreeMap<String, ChartPeriodHead>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a map of period id to transition head with unique keys")
        }
        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            let mut heads = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, ChartPeriodHead>()? {
                if heads.insert(key.clone(), value).is_some() {
                    return Err(serde::de::Error::custom(format!(
                        "duplicate period_heads key {key:?}"
                    )));
                }
            }
            Ok(heads)
        }
    }
    deserializer.deserialize_map(HeadsVisitor)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChartScheduleFile {
    schema_version: u32,
    base: String,
    changes: Vec<ChartBoundary>,
}

/// The outcome of [`GitMasterDataRefStore::upgrade`].
#[derive(Debug)]
pub struct MasterdataUpgrade {
    pub applied: bool,
    /// The bootstrap chart edition the home's `chart-of-accounts.json` defines.
    pub base_chart_version: String,
    /// The selected later boundaries, strictly later than the base.
    pub chart_schedule: Vec<ChartBoundary>,
    pub items: Vec<UpgradeItem>,
    /// Why the home's masterdata would not open after the upgrade (dry-run: after
    /// the planned additions; apply: the real reopen), or `None` when it opens.
    pub masterdata_check: Option<LedgerError>,
}

/// The on-disk / hashed chart document. `deny_unknown_fields` so a hand-edited
/// file that adds an unclassified field fails the read path loudly.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChartFile {
    chart: String,
    /// Human-readable edition marker (ISO `YYYY-MM-DD` effective date of this
    /// chart edition) so a person can tell *which* edition a home carries
    /// without hashing bytes. Non-PII reference metadata; part of the content
    /// hash (see `compute_chart_version`), so an edition bump re-versions.
    chart_date: String,
    accounts: Vec<Account>,
}

/// A borrowed view serialized (via the wire encoder) to compute the content
/// hash without inventing a second on-disk shape for the hashed document.
#[derive(Serialize)]
struct ChartHashView<'a> {
    chart: &'a str,
    chart_date: &'a str,
    accounts: &'a [Account],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawChartRoleSidecar {
    schema_version: u32,
    chart_version: String,
    vat: serde_json::Value,
    settlement: serde_json::Value,
    retained_earnings_account: String,
}

/// One frozen chart-edition sidecar: the complete role metadata of one exact
/// version, installed separately from the home's legacy root tables.
#[derive(Debug, Clone)]
pub(crate) struct ChartRoleSidecar {
    pub(crate) chart_version: String,
    pub(crate) vat: VatAccountRoleTable,
    pub(crate) settlement: SettlementAccountRoleTable,
    pub(crate) retained_earnings_account: AccountId,
}

impl ChartRoleSidecar {
    fn parse(raw: &str, source: &str) -> Result<Self, LedgerError> {
        let doc: RawChartRoleSidecar = serde_json::from_str(raw).map_err(|error| {
            LedgerError::MasterDataCorrupt(format!(
                "chart role sidecar {source} is not a valid sidecar document: {error}"
            ))
        })?;
        if doc.schema_version != 1 {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart role sidecar {source} has unsupported schema_version {}",
                doc.schema_version
            )));
        }
        let chart_version = doc.chart_version;
        if !chart_version.contains('@') {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart role sidecar {source} chart_version {chart_version:?} is not name@digest"
            )));
        }
        let vat_json = serde_json::to_string(&doc.vat)
            .map_err(|error| LedgerError::Store(error.to_string()))?;
        let vat = VatAccountRoleTable::from_json(&vat_json).map_err(|error| {
            LedgerError::MasterDataCorrupt(format!(
                "chart role sidecar {source} VAT roles: {error}"
            ))
        })?;
        if vat.snapshots().len() != 1 || vat.snapshots()[0].chart_version() != chart_version {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart role sidecar {source} VAT roles must contain exactly chart_version {chart_version:?}"
            )));
        }
        let settlement_json = serde_json::to_string(&doc.settlement)
            .map_err(|error| LedgerError::Store(error.to_string()))?;
        let settlement =
            SettlementAccountRoleTable::from_json(&settlement_json).map_err(|error| {
                LedgerError::MasterDataCorrupt(format!(
                    "chart role sidecar {source} settlement roles: {error}"
                ))
            })?;
        if settlement.snapshots().len() != 1
            || settlement.snapshots()[0].chart_version() != chart_version
        {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart role sidecar {source} settlement roles must contain exactly chart_version {chart_version:?}"
            )));
        }
        let retained_earnings_account =
            AccountId::new(doc.retained_earnings_account).map_err(|error| {
                LedgerError::MasterDataCorrupt(format!(
                    "chart role sidecar {source} retained_earnings_account: {error}"
                ))
            })?;
        Ok(Self {
            chart_version,
            vat,
            settlement,
            retained_earnings_account,
        })
    }
}

#[derive(Debug)]
pub(crate) struct GitMasterDataRefStore {
    base_chart_version: String,
    /// Whether `chart_version` was a v2 selection document rather than the
    /// legacy single full version. Legacy reads stay available for old pins.
    selection_document: bool,
    /// Selected later boundaries, sorted strictly later. Empty means the single
    /// bootstrap edition.
    schedule: Vec<ChartBoundary>,
    /// Exact, immutable account semantics by content-addressed chart version.
    snapshots: BTreeMap<String, Vec<Account>>,
    /// Effective VAT roles: the home's root table plus the frozen sidecars of
    /// versions in the selected history, by exact chart version.
    vat_roles: VatAccountRoleTable,
    /// Effective settlement roles, by exact chart version; empty when the home has
    /// neither the root file nor a selected sidecar.
    settlement_roles: SettlementAccountRoleTable,
    /// Installed single-edition role sidecars, by exact chart version, validated
    /// against the registered editions even when not selected.
    chart_role_sidecars: BTreeMap<String, ChartRoleSidecar>,
}

impl GitMasterDataRefStore {
    /// Bootstrap the git-native reference masterdata tree under `dir`
    /// (`<home>/masterdata`). Writes the bundled standard chart + its
    /// content-hashed `chart_version` as plaintext, stages every bundled edition
    /// snapshot and role sidecar, and keeps the active chart on the bootstrap
    /// edition. **Fails clearly rather than clobbering** if the tree already
    /// exists (re-init safety).
    ///
    /// The whole `reference/` tree is published as a **unit**: all files are
    /// written into a private staging directory, fsynced, then the directory is
    /// atomically renamed into place. A crash mid-write leaves only an orphan
    /// staging dir (never a half-initialized `reference/`), and the rename is the
    /// single ownership gate — two racing initializers cannot both win, and the
    /// loser cannot clobber the winner.
    pub(crate) fn init(dir: &Path) -> Result<Self, LedgerError> {
        let reference = dir.join("reference");
        if reference.join("chart-of-accounts.json").exists() {
            return Err(already_initialized(&reference));
        }
        prove_registered_editions()?;

        // A fresh home boots on the newest registered edition (the additive B
        // edition) with a v2 selector whose base is B and whose changes are
        // empty, so a pre-schedule reader's whole-file fence still refuses it.
        // Legacy A homes keep A: upgrade chooses root tables by the home's own
        // bootstrap version, never by this binary's fresh default.
        let bundled = parse_bundled_charts()?;
        let bootstrap_index = BUNDLED_CHARTS.len() - 1;
        let bootstrap = &bundled[bootstrap_index];
        let chart = ChartFile {
            chart: bootstrap.chart.clone(),
            chart_date: bootstrap.chart_date.clone(),
            accounts: bootstrap.accounts.clone(),
        };
        let chart_version = bootstrap.chart_version.clone();
        let chart_bytes = render_chart_file(&chart.chart, &chart.chart_date, &chart.accounts);
        let selector_bytes = render_selector_document(&chart_version, &[])?;

        // Fail closed: never write a suspected HETU/IBAN token to plaintext
        // reference masterdata (ADR-1 binding constraint — enforced at write
        // time, not only in CI). The bundled chart is clean; this guards edits.
        if let Some(hit) = first_pii_token(&chart_bytes) {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "refusing to write a suspected PII token ({hit}) to plaintext \
                 reference masterdata — PII belongs in the erasable encrypted store"
            )));
        }

        let root_vat = VatAccountRoleTable::bundled()
            .for_chart(&chart_version)
            .ok_or_else(|| {
                LedgerError::Store(format!(
                    "bundled VAT roles have no entry for bootstrap chart {chart_version}"
                ))
            })?;
        let root_vat_bytes = render_vat_table_bytes(&root_vat)?;
        let root_settlement = SettlementAccountRoleTable::bundled()
            .for_chart(&chart_version)
            .ok_or_else(|| {
                LedgerError::Store(format!(
                    "bundled settlement roles have no entry for bootstrap chart {chart_version}"
                ))
            })?;
        let root_settlement_bytes = render_settlement_table_bytes(&root_settlement)?;
        let bundled_sidecars = bundled_sidecars()?;
        for sidecar in &bundled_sidecars {
            if let Some(hit) = first_pii_token(sidecar.bytes) {
                return Err(LedgerError::MasterDataCorrupt(format!(
                    "refusing to write a suspected PII token ({hit}) in chart role sidecar"
                )));
            }
        }

        fs::create_dir_all(dir).map_err(|e| LedgerError::Store(e.to_string()))?;
        let staging = dir.join(format!(
            ".reference.staging.{}.{}",
            std::process::id(),
            next_unique()
        ));
        // A leftover staging dir from a prior crash must not poison this run.
        let _ = fs::remove_dir_all(&staging);
        fs::create_dir_all(&staging).map_err(|e| LedgerError::Store(e.to_string()))?;

        let publish = || -> Result<(), LedgerError> {
            write_file_synced(
                &staging.join("chart-of-accounts.json"),
                chart_bytes.as_bytes(),
            )?;
            write_file_synced(&staging.join("chart_version"), selector_bytes.as_bytes())?;
            write_file_synced(&staging.join(VAT_ROLES_FILE), &root_vat_bytes)?;
            write_file_synced(&staging.join(SETTLEMENT_ROLES_FILE), &root_settlement_bytes)?;
            let snapshots = staging.join("chart-snapshots");
            fs::create_dir_all(&snapshots).map_err(|e| LedgerError::Store(e.to_string()))?;
            for edition in &bundled {
                let bytes =
                    render_chart_file(&edition.chart, &edition.chart_date, &edition.accounts);
                write_file_synced(
                    &staging.join(snapshot_path(&edition.chart_version)?),
                    bytes.as_bytes(),
                )?;
            }
            fsync_dir(&snapshots);
            if !bundled_sidecars.is_empty() {
                let role_dir = staging.join("chart-roles");
                fs::create_dir_all(&role_dir).map_err(|e| LedgerError::Store(e.to_string()))?;
                for sidecar in &bundled_sidecars {
                    write_file_synced(
                        &staging.join(sidecar_path(&sidecar.sidecar.chart_version)?),
                        sidecar.bytes.as_bytes(),
                    )?;
                }
                fsync_dir(&role_dir);
            }
            write_file_synced(&staging.join("README.md"), README.as_bytes())?;
            fsync_dir(&staging);
            Ok(())
        };
        if let Err(e) = publish() {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }

        // The atomic ownership gate. Renaming onto an existing non-empty
        // `reference/` fails (first-writer-wins); map that to a clean refusal.
        if let Err(e) = fs::rename(&staging, &reference) {
            let _ = fs::remove_dir_all(&staging);
            if reference.join("chart-of-accounts.json").exists() {
                return Err(already_initialized(&reference));
            }
            return Err(LedgerError::Store(format!(
                "failed to publish reference masterdata: {e}"
            )));
        }
        fsync_dir(dir);

        let snapshots: BTreeMap<String, Vec<Account>> = bundled
            .iter()
            .map(|edition| (edition.chart_version.clone(), edition.accounts.clone()))
            .collect();
        let sidecars: BTreeMap<String, ChartRoleSidecar> = bundled_sidecars
            .iter()
            .map(|sidecar| {
                (
                    sidecar.sidecar.chart_version.clone(),
                    sidecar.sidecar.clone(),
                )
            })
            .collect();
        validate_chart_vat_roles(std::slice::from_ref(&chart_version), &snapshots, &root_vat)?;
        validate_chart_settlement_roles(&snapshots, Some(&root_vat), &root_settlement)?;
        validate_registered_sidecars(&snapshots, &sidecars)?;
        check_role_table_conflicts(&root_vat, &root_settlement, &sidecars)?;
        let mut store = Self::from_chart(chart, chart_version, root_vat, root_settlement);
        store.selection_document = true;
        store.snapshots = snapshots;
        store.chart_role_sidecars = sidecars;
        Ok(store)
    }

    /// Load the git-native reference masterdata for reading. Errors clearly if
    /// the company home has not been initialized (`aggountant init`). Re-derives
    /// `chart_version` from the chart bytes and cross-checks it against the
    /// stored `chart_version` file, so a hand-edit that changes chart content
    /// without updating the version (or vice versa) is caught, not trusted.
    ///
    /// When the home only lacks a bundled file that `home upgrade` would add (a
    /// home written by an older `init`), the error names that command, so the
    /// agent upgrades instead of restoring or hand-writing the file.
    pub(crate) fn open(dir: &Path) -> Result<Self, LedgerError> {
        Self::open_unhinted(dir).map_err(|e| with_upgrade_hint(dir, e))
    }

    fn open_unhinted(dir: &Path) -> Result<Self, LedgerError> {
        let reference = dir.join("reference");
        prove_registered_editions()?;
        let (chart, base_version, schedule, selection_document) = read_active_chart(&reference)?;

        let role_path = reference.join(VAT_ROLES_FILE);
        let role_raw = fs::read_to_string(&role_path).map_err(|e| {
            LedgerError::MasterDataCorrupt(format!(
                "active chart has no readable VAT role metadata at {}: {e}",
                role_path.display()
            ))
        })?;
        let root_vat = parse_vat_roles(&role_raw)?;
        let root_settlement =
            read_settlement_roles(&reference)?.unwrap_or_else(SettlementAccountRoleTable::empty);

        let snapshots = read_snapshots(&reference)?;
        let sidecars = read_sidecars(&reference, &snapshots)?;
        let selected_versions = selection_versions(&base_version, &schedule);
        validate_selection_material(
            &base_version,
            &schedule,
            &selected_versions,
            &snapshots,
            &sidecars,
        )?;
        validate_registered_sidecars(&snapshots, &sidecars)?;
        check_role_table_conflicts(&root_vat, &root_settlement, &sidecars)?;
        let (vat_roles, settlement_roles) =
            effective_role_tables(&selected_versions, &root_vat, &root_settlement, &sidecars)?;
        validate_chart_vat_roles(&selected_versions, &snapshots, &vat_roles)?;
        validate_chart_settlement_roles(&snapshots, Some(&vat_roles), &settlement_roles)?;
        if !schedule.is_empty() {
            for version in &selected_versions {
                if settlement_roles.resolve(version).is_none() {
                    return Err(LedgerError::MasterDataCorrupt(format!(
                        "chart selection includes {version:?} but the home has no settlement-account roles for it; run `aggountant home upgrade --dry-run` then `--apply` to add the bundled roles, or give the chart's bank and tax accounts the role in {SETTLEMENT_ROLES_FILE}"
                    )));
                }
            }
        }
        verify_selected_edges(
            &base_version,
            &schedule,
            &snapshots,
            &vat_roles,
            &settlement_roles,
            &sidecars,
        )?;

        let mut store = Self::from_chart(chart, base_version, vat_roles, settlement_roles);
        store.selection_document = selection_document;
        store.schedule = schedule;
        store.snapshots = snapshots;
        store.chart_role_sidecars = sidecars;
        Ok(store)
    }

    /// Plan, and with `apply` perform, the masterdata upgrade of an existing home:
    /// add the bundled chart snapshots, the frozen role sidecars and the VAT and
    /// settlement role metadata a newer binary needs and an older `init` never
    /// wrote. It creates files that do not exist and replaces only a VAT role file
    /// that is still exactly what an earlier release wrote, when the bundled table
    /// only adds reverse-charge targets to it. The active chart, `chart_version`
    /// and every other existing file are left byte-identical; an existing file
    /// whose bytes differ from the bundled ones is reported and left alone, because
    /// it may be company-approved masterdata. Role metadata is added only when the
    /// bundled table activates the home's own active chart, so the active chart
    /// choice never changes.
    ///
    /// Works on a home that `open` refuses (that is the case it exists for), but
    /// refuses to plan at all when the active chart itself or an existing
    /// snapshot is unreadable or inconsistent: nothing is written then.
    pub(crate) fn upgrade(dir: &Path, apply: bool) -> Result<MasterdataUpgrade, LedgerError> {
        let reference = dir.join("reference");
        prove_registered_editions()?;
        let (active, active_version, schedule, _selection_document) =
            read_active_chart(&reference)?;
        let mut snapshots = read_snapshots(&reference)?;
        snapshots.insert(active_version.clone(), active.accounts);

        let mut items = Vec::new();
        // Create lists are kept separate so apply installs snapshots before sidecars.
        let mut snapshot_creates: Vec<(String, Vec<u8>)> = Vec::new();
        let mut root_creates: Vec<(String, Vec<u8>)> = Vec::new();
        let mut sidecar_creates: Vec<(String, Vec<u8>)> = Vec::new();
        let mut updates: Vec<(String, Vec<u8>, Vec<u8>)> = Vec::new();

        let bundled = parse_bundled_charts()?;
        for edition in &bundled {
            let path = snapshot_path(&edition.chart_version)?;
            let bytes = render_chart_file(&edition.chart, &edition.chart_date, &edition.accounts);
            let state = plan_file(&reference, &path, bytes.as_bytes())?;
            if state == UpgradeState::Create {
                snapshot_creates.push((path.clone(), bytes.into_bytes()));
            }
            snapshots
                .entry(edition.chart_version.clone())
                .or_insert_with(|| edition.accounts.clone());
            items.push(UpgradeItem {
                resource: UpgradeResource::ChartSnapshot,
                path,
                chart_version: Some(edition.chart_version.clone()),
                state,
                detail: None,
            });
        }

        // Root VAT roles: the legacy table of the home's own bootstrap edition.
        let root_vat = VatAccountRoleTable::bundled().for_chart(&active_version);
        let root_vat_bytes = root_vat.as_ref().map(render_vat_table_bytes).transpose()?;
        let plan_vat_bytes = match &root_vat_bytes {
            Some(bytes) => bytes.clone(),
            None => render_vat_table_bytes(VatAccountRoleTable::bundled())?,
        };
        let mut role_item = UpgradeItem {
            resource: UpgradeResource::VatAccountRoles,
            path: VAT_ROLES_FILE.to_string(),
            chart_version: None,
            state: plan_file(&reference, VAT_ROLES_FILE, &plan_vat_bytes)?,
            detail: None,
        };
        let roles = match (&root_vat, &root_vat_bytes, role_item.state) {
            (Some(root), Some(bytes), UpgradeState::Create) => {
                match validate_chart_vat_roles(
                    std::slice::from_ref(&active_version),
                    &snapshots,
                    root,
                ) {
                    Ok(()) => {
                        root_creates.push((VAT_ROLES_FILE.to_string(), bytes.clone()));
                        Ok(root.clone())
                    }
                    Err(e) => {
                        role_item.state = UpgradeState::Unavailable;
                        role_item.detail = Some(format!(
                            "the bundled VAT roles do not activate the active chart \
                             {active_version}; role metadata for this chart must come \
                             from the company's own chart import: {e}"
                        ));
                        Err(e)
                    }
                }
            }
            (None, _, UpgradeState::Create) => {
                role_item.state = UpgradeState::Unavailable;
                let detail = format!(
                    "the bundled VAT roles do not activate the active chart \
                     {active_version}; role metadata for this chart must come \
                     from the company's own chart import"
                );
                role_item.detail = Some(detail.clone());
                Err(LedgerError::MasterDataCorrupt(detail))
            }
            _ => {
                let raw = fs::read_to_string(reference.join(VAT_ROLES_FILE))
                    .map_err(|e| LedgerError::Store(e.to_string()))?;
                let roles = parse_vat_roles(&raw);
                let extended = role_item.state == UpgradeState::Differs
                    && root_vat
                        .as_ref()
                        .is_some_and(|root| retired_vat_roles_extended(&raw, root));
                if extended {
                    let root = root_vat.as_ref().expect("checked Some");
                    match validate_chart_vat_roles(
                        std::slice::from_ref(&active_version),
                        &snapshots,
                        root,
                    ) {
                        Ok(()) => {
                            role_item.state = UpgradeState::Update;
                            role_item.detail = Some(
                                "the file is exactly what an earlier aggountant release wrote; \
                                 the bundled file keeps every role in it and adds \
                                 reverse-charge targets"
                                    .to_string(),
                            );
                            updates.push((
                                VAT_ROLES_FILE.to_string(),
                                raw.into_bytes(),
                                root_vat_bytes.expect("checked Some"),
                            ));
                            Ok(root.clone())
                        }
                        Err(e) => {
                            role_item.detail = Some(format!(
                                "the file is an earlier release's role metadata, but the \
                                 bundled roles do not fit this home's charts: {e}; left \
                                 untouched"
                            ));
                            roles
                        }
                    }
                } else {
                    if role_item.state == UpgradeState::Differs {
                        role_item.detail = Some(match &roles {
                            Ok(existing) => differing_roles_detail(existing, &active_version),
                            Err(e) => format!("existing file is not valid role metadata: {e}"),
                        });
                    }
                    roles
                }
            }
        };
        items.push(role_item);

        // Root settlement roles: likewise the legacy table for the bootstrap edition.
        let root_settlement = SettlementAccountRoleTable::bundled().for_chart(&active_version);
        let root_settlement_bytes = root_settlement
            .as_ref()
            .map(render_settlement_table_bytes)
            .transpose()?;
        let plan_settlement_bytes = match &root_settlement_bytes {
            Some(bytes) => bytes.clone(),
            None => render_settlement_table_bytes(SettlementAccountRoleTable::bundled())?,
        };
        let mut settlement_item = UpgradeItem {
            resource: UpgradeResource::SettlementAccountRoles,
            path: SETTLEMENT_ROLES_FILE.to_string(),
            chart_version: None,
            state: plan_file(&reference, SETTLEMENT_ROLES_FILE, &plan_settlement_bytes)?,
            detail: None,
        };
        let settlement: Result<Option<SettlementAccountRoleTable>, LedgerError> = match (
            &root_settlement,
            &root_settlement_bytes,
            settlement_item.state,
        ) {
            (Some(root), Some(bytes), UpgradeState::Create) => {
                let fits = match roles.as_ref() {
                    Ok(roles) => validate_chart_settlement_roles(&snapshots, Some(roles), root)
                        .map_err(|e| e.to_string()),
                    Err(e) => Err(e.to_string()),
                };
                match fits {
                    Ok(()) => {
                        root_creates.push((SETTLEMENT_ROLES_FILE.to_string(), bytes.clone()));
                        Ok(Some(root.clone()))
                    }
                    Err(detail) => {
                        settlement_item.state = UpgradeState::Unavailable;
                        settlement_item.detail = Some(detail);
                        Ok(None)
                    }
                }
            }
            (None, _, UpgradeState::Create) => {
                settlement_item.state = UpgradeState::Unavailable;
                settlement_item.detail = Some(format!(
                    "the bundled settlement roles have no entry for the active chart \
                         {active_version}; give the company chart's bank and tax accounts \
                         the role in its own {SETTLEMENT_ROLES_FILE}"
                ));
                Ok(None)
            }
            (_, _, state) => {
                let existing = read_settlement_roles(&reference);
                if state == UpgradeState::Differs {
                    settlement_item.detail = Some(match &existing {
                        Ok(_) => "existing settlement roles differ from the bundled file; \
                                      left untouched"
                            .to_string(),
                        Err(e) => format!("existing file is not valid settlement roles: {e}"),
                    });
                }
                existing
            }
        };
        items.push(settlement_item);

        // Frozen single-edition role sidecars.
        let bundled_sidecars = bundled_sidecars()?;
        let planned_root_vat = roles.as_ref().ok();
        let planned_root_settlement = settlement.as_ref().ok().and_then(|table| table.as_ref());
        let mut sidecar_plan: Vec<(String, ChartRoleSidecar, &'static str)> = Vec::new();
        for bundled_sidecar in &bundled_sidecars {
            let version = &bundled_sidecar.sidecar.chart_version;
            let path = sidecar_path(version)?;
            let mut state = plan_file(&reference, &path, bundled_sidecar.bytes.as_bytes())?;
            let mut detail = (state == UpgradeState::Differs).then(|| {
                "existing role sidecar differs from the bundled one; left untouched".to_string()
            });
            let conflict = root_table_conflict(
                version,
                &bundled_sidecar.sidecar,
                planned_root_vat,
                planned_root_settlement,
            )?;
            if state == UpgradeState::Create {
                if let Some(conflict) = conflict {
                    state = UpgradeState::Unavailable;
                    detail = Some(format!("{conflict}; the missing sidecar was not installed"));
                } else {
                    sidecar_creates.push((path.clone(), bundled_sidecar.bytes.as_bytes().to_vec()));
                }
            }
            if state != UpgradeState::Unavailable {
                sidecar_plan.push((
                    version.clone(),
                    bundled_sidecar.sidecar.clone(),
                    bundled_sidecar.bytes,
                ));
            }
            items.push(UpgradeItem {
                resource: UpgradeResource::ChartRoleSidecar,
                path,
                chart_version: Some(version.clone()),
                state,
                detail,
            });
        }

        // Existing sidecars plus the planned bundled ones, checked like open would.
        let existing_sidecars = read_sidecars(&reference, &snapshots)?;
        let mut planned_sidecars = existing_sidecars;
        for (version, sidecar, _) in &sidecar_plan {
            planned_sidecars
                .entry(version.clone())
                .or_insert_with(|| sidecar.clone());
        }
        let selected_versions = selection_versions(&active_version, &schedule);
        let mut check = (|| -> Result<(), LedgerError> {
            let root_vat = roles?;
            let root_settlement = settlement?.unwrap_or_else(SettlementAccountRoleTable::empty);
            validate_selection_material(
                &active_version,
                &schedule,
                &selected_versions,
                &snapshots,
                &planned_sidecars,
            )?;
            validate_registered_sidecars(&snapshots, &planned_sidecars)?;
            check_role_table_conflicts(&root_vat, &root_settlement, &planned_sidecars)?;
            let (vat_roles, settlement_roles) = effective_role_tables(
                &selected_versions,
                &root_vat,
                &root_settlement,
                &planned_sidecars,
            )?;
            validate_chart_vat_roles(&selected_versions, &snapshots, &vat_roles)?;
            validate_chart_settlement_roles(&snapshots, Some(&vat_roles), &settlement_roles)?;
            if !schedule.is_empty() {
                for version in &selected_versions {
                    if settlement_roles.resolve(version).is_none() {
                        return Err(LedgerError::MasterDataCorrupt(format!(
                            "chart selection includes {version:?} but the home has no settlement-account roles for it"
                        )));
                    }
                }
            }
            verify_selected_edges(
                &active_version,
                &schedule,
                &snapshots,
                &vat_roles,
                &settlement_roles,
                &planned_sidecars,
            )?;
            Ok(())
        })();

        if apply {
            // Snapshots first: root roles and sidecars refer to them.
            for (path, bytes) in &snapshot_creates {
                create_new_file(&reference, path, bytes)?;
            }
            for (path, expected, bytes) in &updates {
                replace_file(&reference, path, expected, bytes)?;
            }
            for (path, bytes) in &root_creates {
                create_new_file(&reference, path, bytes)?;
            }
            for (path, bytes) in &sidecar_creates {
                create_new_file(&reference, path, bytes)?;
            }
            for item in &mut items {
                match item.state {
                    UpgradeState::Create => item.state = UpgradeState::Created,
                    UpgradeState::Update => item.state = UpgradeState::Updated,
                    _ => {}
                }
            }
            sync_reference_tree(&reference)?;
            check = Self::open(dir).map(|_| ());
        }
        Ok(MasterdataUpgrade {
            applied: apply,
            base_chart_version: active_version,
            chart_schedule: schedule,
            items,
            masterdata_check: check.err(),
        })
    }

    fn from_chart(
        mut chart: ChartFile,
        base_chart_version: String,
        vat_roles: VatAccountRoleTable,
        settlement_roles: SettlementAccountRoleTable,
    ) -> Self {
        // Canonical read order: by account id.
        chart.accounts.sort_by(|a, b| a.id.cmp(&b.id));
        let snapshots = BTreeMap::from([(base_chart_version.clone(), chart.accounts)]);
        GitMasterDataRefStore {
            base_chart_version,
            selection_document: false,
            schedule: Vec::new(),
            snapshots,
            vat_roles,
            settlement_roles,
            chart_role_sidecars: BTreeMap::new(),
        }
    }

    pub(crate) fn vat_roles(&self) -> &VatAccountRoleTable {
        &self.vat_roles
    }

    pub(crate) fn settlement_roles(&self) -> &SettlementAccountRoleTable {
        &self.settlement_roles
    }

    pub(crate) fn chart_base_version(&self) -> String {
        self.base_chart_version.clone()
    }

    pub(crate) fn is_selection_document(&self) -> bool {
        self.selection_document
    }

    pub(crate) fn chart_schedule(&self) -> &[ChartBoundary] {
        &self.schedule
    }

    pub(crate) fn chart_versions(&self) -> Vec<String> {
        selection_versions(&self.base_chart_version, &self.schedule)
    }

    pub(crate) fn chart_role_sidecar(&self, chart_version: &str) -> Option<&ChartRoleSidecar> {
        self.chart_role_sidecars.get(chart_version)
    }

    /// Validate a proposed later schedule against the installed snapshots,
    /// sidecars and effective role tables without writing anything. This is the
    /// same strict shape, chain, material, role and installed-edge proof `open`
    /// runs, so dry-run and publication judge the proposed selector identically.
    pub(crate) fn validate_proposed_schedule(
        &self,
        schedule: &[ChartBoundary],
    ) -> Result<(), LedgerError> {
        validate_chart_chain(&self.base_chart_version, schedule)?;
        let selected_versions = selection_versions(&self.base_chart_version, schedule);
        validate_selection_material(
            &self.base_chart_version,
            schedule,
            &selected_versions,
            &self.snapshots,
            &self.chart_role_sidecars,
        )?;
        let mut vat_roles = self.vat_roles.clone();
        let mut settlement_roles = self.settlement_roles.clone();
        for version in &selected_versions {
            let Some(sidecar) = self.chart_role_sidecars.get(version) else {
                continue;
            };
            if !vat_roles
                .snapshots()
                .iter()
                .any(|snapshot| snapshot.chart_version() == version)
            {
                vat_roles = vat_roles
                    .merged(&sidecar.vat)
                    .map_err(|error| proof_error("chart role sidecar merge failed", error))?;
            }
            if settlement_roles.resolve(version).is_none() {
                settlement_roles = settlement_roles
                    .merged(&sidecar.settlement)
                    .map_err(|error| proof_error("chart role sidecar merge failed", error))?;
            }
        }
        if !schedule.is_empty() {
            for version in &selected_versions {
                if settlement_roles.resolve(version).is_none() {
                    return Err(LedgerError::MasterDataCorrupt(format!(
                        "chart selection includes {version:?} but the home has no settlement-account roles for it; run `aggountant home upgrade --dry-run` then `--apply` to add the bundled roles"
                    )));
                }
            }
        }
        validate_chart_vat_roles(&selected_versions, &self.snapshots, &vat_roles)?;
        validate_chart_settlement_roles(&self.snapshots, Some(&vat_roles), &settlement_roles)?;
        verify_selected_edges(
            &self.base_chart_version,
            schedule,
            &self.snapshots,
            &vat_roles,
            &settlement_roles,
            &self.chart_role_sidecars,
        )
    }

    pub(crate) fn installed_snapshot_versions(&self) -> Vec<String> {
        self.snapshots.keys().cloned().collect()
    }

    pub(crate) fn installed_sidecar_versions(&self) -> Vec<String> {
        self.chart_role_sidecars.keys().cloned().collect()
    }

    pub(crate) fn bundled_sidecar(
        chart_version: &str,
    ) -> Result<Option<ChartRoleSidecar>, LedgerError> {
        Ok(bundled_sidecars()?
            .into_iter()
            .find(|sidecar| sidecar.sidecar.chart_version == chart_version)
            .map(|sidecar| sidecar.sidecar))
    }
}

/// Add the remedy to a `MASTERDATA_CORRUPT` from `open` when the upgrade planner
/// would create a file `open` needs (a chart snapshot or the VAT roles) and the
/// home would open after the planned additions. The plan is the one
/// `home upgrade --dry-run` shows, so the message never promises a file the
/// upgrade would refuse to add (`Unavailable`) or a repair it would not make. The optional settlement
/// roles do not make `open` fail, so their absence alone adds no hint.
fn with_upgrade_hint(dir: &Path, error: LedgerError) -> LedgerError {
    let LedgerError::MasterDataCorrupt(message) = error else {
        return error;
    };
    let missing: Vec<String> = match GitMasterDataRefStore::upgrade(dir, false) {
        // Only when the planned additions would make the home open again.
        Ok(plan) if plan.masterdata_check.is_none() => plan
            .items
            .into_iter()
            .filter(|item| {
                item.state == UpgradeState::Create
                    && matches!(
                        item.resource,
                        UpgradeResource::ChartSnapshot | UpgradeResource::VatAccountRoles
                    )
            })
            .map(|item| item.path)
            .collect(),
        _ => Vec::new(),
    };
    if missing.is_empty() {
        return LedgerError::MasterDataCorrupt(message);
    }
    LedgerError::MasterDataCorrupt(format!(
        "{message} — the home lacks bundled masterdata an older `init` did not write \
         ({}); run `aggountant home upgrade --dry-run` to see the plan, then \
         `aggountant home upgrade --apply`; do not restore or write the file by hand",
        missing.join(", ")
    ))
}

/// Read the bootstrap chart and `chart_version`. A legacy single full version is
/// accepted beside the recomputed bootstrap; a v2 schedule must name the same base
/// and a strictly later chain of reviewed successor editions. Snapshot and role
/// existence are checked by the caller so `upgrade` can plan missing material.
fn read_active_chart(
    reference: &Path,
) -> Result<(ChartFile, String, Vec<ChartBoundary>, bool), LedgerError> {
    let chart_path = reference.join("chart-of-accounts.json");
    if !chart_path.exists() {
        return Err(LedgerError::MasterDataNotInitialized(format!(
            "no reference masterdata at {} — run `aggountant init` first",
            chart_path.display()
        )));
    }

    let raw = fs::read_to_string(&chart_path).map_err(|e| LedgerError::Store(e.to_string()))?;
    let chart = parse_chart(&raw)?;
    let recomputed = compute_chart_version(&chart.chart, &chart.chart_date, &chart.accounts)?;

    // A present chart with a missing/unreadable version file is corrupt
    // masterdata (a user deletion or a foreign partial write), not a generic
    // backend I/O failure — surface it with the specific code.
    let version_path = reference.join("chart_version");
    let stored_raw = fs::read_to_string(&version_path).map_err(|e| {
        LedgerError::MasterDataCorrupt(format!(
            "chart present but {} is missing or unreadable: {e}",
            version_path.display()
        ))
    })?;
    let (base, changes, selection_document) =
        parse_selector_document(stored_raw.trim(), &version_path.display().to_string())?;
    if base != recomputed {
        return Err(LedgerError::MasterDataCorrupt(format!(
            "chart_version base {base:?} disagrees with the chart content \
             (recomputed {recomputed:?}) — the chart was edited without \
             re-deriving its content hash"
        )));
    }
    validate_chart_chain(&recomputed, &changes)?;
    Ok((chart, recomputed, changes, selection_document))
}

/// Parse `chart_version` text strictly: a legacy full version or the v2 schedule
/// document. The caller compares the base with the recomputed bootstrap version
/// and validates the chain.
pub(crate) fn parse_selector_document(
    stored: &str,
    source: &str,
) -> Result<(String, Vec<ChartBoundary>, bool), LedgerError> {
    let (base, changes, selection_document) = if stored.starts_with('{') || stored.starts_with('[')
    {
        let document: ChartScheduleFile = serde_json::from_str(stored).map_err(|e| {
            LedgerError::MasterDataCorrupt(format!(
                "{source} is not a valid chart selection document: {e}"
            ))
        })?;
        if document.schema_version != 2 {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "{source} has unsupported chart selection schema_version {}",
                document.schema_version
            )));
        }
        (document.base, document.changes, true)
    } else {
        (stored.to_string(), Vec::new(), false)
    };
    for change in &changes {
        validate_boundary_metadata(change)?;
    }
    Ok((base, changes, selection_document))
}

fn validate_boundary_metadata(change: &ChartBoundary) -> Result<(), LedgerError> {
    for (period, head) in &change.period_heads {
        if PeriodId::parse(period).is_err() {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart selection year {} has an invalid period_heads key {period:?}",
                change.year
            )));
        }
        if head.seq == 0 {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart selection year {} records genesis (seq 0) in period_heads; omit the period instead",
                change.year
            )));
        }
        if !is_lower_sha256_hex(&head.hash) {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart selection year {} has an invalid period_heads hash {:?} for {period}",
                change.year, head.hash
            )));
        }
    }
    let mut previous: Option<&str> = None;
    for period in &change.filed_periods {
        if PeriodId::parse(period).is_err() {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart selection year {} has an invalid filed_periods id {period:?}",
                change.year
            )));
        }
        if let Some(prev) = previous {
            if period.as_str() <= prev {
                return Err(LedgerError::MasterDataCorrupt(format!(
                    "chart selection year {} filed_periods must be sorted and unique ({prev:?} then {period:?})",
                    change.year
                )));
            }
        }
        previous = Some(period);
    }
    Ok(())
}

fn is_lower_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Render the strict v2 selector document deterministically with a trailing newline.
pub(crate) fn render_selector_document(
    base: &str,
    changes: &[ChartBoundary],
) -> Result<String, LedgerError> {
    let document = ChartScheduleFile {
        schema_version: 2,
        base: base.to_string(),
        changes: changes.to_vec(),
    };
    let mut text = serde_json::to_string_pretty(&document)
        .map_err(|e| LedgerError::Store(format!("chart selector render: {e}")))?;
    text.push('\n');
    Ok(text)
}

pub(crate) fn is_full_chart_version(version: &str) -> bool {
    let Some((name, digest)) = version.split_once('@') else {
        return false;
    };
    !name.is_empty()
        && !name.contains('@')
        && name.trim() == name
        && digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn validate_chart_chain(base: &str, changes: &[ChartBoundary]) -> Result<(), LedgerError> {
    let editions = parse_bundled_charts()?;
    let mut previous_version = base.to_string();
    let mut previous_year: Option<i32> = None;
    let mut previous_start: Option<Date> = None;
    for change in changes {
        if !is_full_chart_version(&change.version) {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart selection change for year {} names {:?}, which is not a full name@sha256 chart version",
                change.year, change.version
            )));
        }
        if let Some(year) = previous_year {
            if change.year <= year {
                return Err(LedgerError::MasterDataCorrupt(format!(
                    "chart selection boundaries must be strictly later, one per year: year {} follows year {year}",
                    change.year
                )));
            }
        }
        if let Some(start) = previous_start {
            if change.start <= start {
                return Err(LedgerError::MasterDataCorrupt(format!(
                    "chart selection boundary {} for year {} does not start after the previous boundary {start}",
                    change.start, change.year
                )));
            }
        }
        if change.version == previous_version {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart selection year {} repeats {previous_version:?} instead of selecting a reviewed successor",
                change.year
            )));
        }
        let source = editions
            .iter()
            .position(|edition| edition.chart_version == previous_version)
            .ok_or_else(|| {
                LedgerError::MasterDataCorrupt(format!(
                    "chart selection pairs {previous_version:?} with {:?}, an unreviewed or unregistered edition pair",
                    change.version
                ))
            })?;
        let successor = BUNDLED_CHARTS[source].successor.ok_or_else(|| {
            LedgerError::MasterDataCorrupt(format!(
                "chart selection year {} would move from {previous_version:?} to {:?}, which is not a reviewed forward successor",
                change.year, change.version
            ))
        })?;
        let expected = &editions[successor].chart_version;
        if &change.version != expected {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart selection year {} names {:?}, not the reviewed successor {expected:?} of {previous_version:?}",
                change.year, change.version
            )));
        }
        previous_version = change.version.clone();
        previous_year = Some(change.year);
        previous_start = Some(change.start);
    }
    Ok(())
}

fn selection_versions(base: &str, schedule: &[ChartBoundary]) -> Vec<String> {
    let mut versions = Vec::with_capacity(schedule.len() + 1);
    versions.push(base.to_string());
    versions.extend(schedule.iter().map(|change| change.version.clone()));
    versions
}

/// Every selected version needs its immutable snapshot; every later selection
/// boundary needs its installed frozen role sidecar. Upgrade plans the missing
/// files before applying the same check.
fn validate_selection_material(
    base: &str,
    schedule: &[ChartBoundary],
    selected_versions: &[String],
    snapshots: &BTreeMap<String, Vec<Account>>,
    sidecars: &BTreeMap<String, ChartRoleSidecar>,
) -> Result<(), LedgerError> {
    let base_snapshot = snapshot_path(base)?;
    if !snapshots.contains_key(base) {
        return Err(LedgerError::MasterDataCorrupt(format!(
            "chart selection base {base:?} has no immutable snapshot at {base_snapshot}; run `aggountant home upgrade --dry-run` then `--apply`"
        )));
    }
    for change in schedule {
        if !snapshots.contains_key(&change.version) {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart selection year {} names {:?}, whose immutable snapshot {} is missing; run `aggountant home upgrade --dry-run` then `--apply`",
                change.year,
                change.version,
                snapshot_path(&change.version)?
            )));
        }
        if !sidecars.contains_key(&change.version) {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart selection year {} names {:?}, whose frozen chart role sidecar is missing; run `aggountant home upgrade --dry-run` then `--apply`",
                change.year, change.version
            )));
        }
    }
    debug_assert_eq!(selected_versions.len(), schedule.len() + 1);
    Ok(())
}

/// Prove every selected adjacent edge from the home's actual installed
/// snapshots, effective role tables and retained-earnings roles. A company's
/// approved override of the bootstrap edition's roles must not be silently
/// reinterpreted by selecting a successor that was proven only against the
/// bundled bootstrap.
fn verify_selected_edges(
    base: &str,
    schedule: &[ChartBoundary],
    snapshots: &BTreeMap<String, Vec<Account>>,
    vat_roles: &VatAccountRoleTable,
    settlement_roles: &SettlementAccountRoleTable,
    sidecars: &BTreeMap<String, ChartRoleSidecar>,
) -> Result<(), LedgerError> {
    let mut source_version = base.to_string();
    for change in schedule {
        let destination_version = change.version.clone();
        let source_accounts = snapshots.get(&source_version).ok_or_else(|| {
            LedgerError::MasterDataCorrupt(format!(
                "chart selection source {source_version:?} has no immutable snapshot"
            ))
        })?;
        let destination_accounts = snapshots.get(&destination_version).ok_or_else(|| {
            LedgerError::MasterDataCorrupt(format!(
                "chart selection destination {destination_version:?} has no immutable snapshot"
            ))
        })?;
        let source_vat = vat_roles.for_chart(&source_version).ok_or_else(|| {
            LedgerError::MasterDataCorrupt(format!(
                "chart selection source {source_version:?} has no VAT role metadata"
            ))
        })?;
        let destination_vat = vat_roles.for_chart(&destination_version).ok_or_else(|| {
            LedgerError::MasterDataCorrupt(format!(
                "chart selection destination {destination_version:?} has no VAT role metadata"
            ))
        })?;
        let source_settlement = settlement_roles.for_chart(&source_version).ok_or_else(|| {
            LedgerError::MasterDataCorrupt(format!(
                "chart selection source {source_version:?} has no settlement-account roles"
            ))
        })?;
        let destination_settlement = settlement_roles
            .for_chart(&destination_version)
            .ok_or_else(|| {
                LedgerError::MasterDataCorrupt(format!(
                    "chart selection destination {destination_version:?} has no settlement-account roles"
                ))
            })?;
        let retained = |version: &str, accounts: &[Account]| -> Result<AccountId, LedgerError> {
            if let Some(sidecar) = sidecars.get(version) {
                return Ok(sidecar.retained_earnings_account.clone());
            }
            crate::legacy_retained_earnings_account(version, accounts)
        };
        let source_retained = retained(&source_version, source_accounts)?;
        let destination_retained = retained(&destination_version, destination_accounts)?;
        verify_additive_edition(
            &source_version,
            source_accounts,
            &source_vat,
            &source_settlement,
            &source_retained,
            &destination_version,
            destination_accounts,
            &destination_vat,
            &destination_settlement,
            &destination_retained,
        )
        .map_err(|error| {
            proof_error(
                &format!(
                    "installed chart selection edge {source_version} -> {destination_version} failed",
                ),
                error,
            )
        })?;
        source_version = destination_version;
    }
    Ok(())
}

fn effective_role_tables(
    selected_versions: &[String],
    root_vat: &VatAccountRoleTable,
    root_settlement: &SettlementAccountRoleTable,
    sidecars: &BTreeMap<String, ChartRoleSidecar>,
) -> Result<(VatAccountRoleTable, SettlementAccountRoleTable), LedgerError> {
    let mut vat = root_vat.clone();
    let mut settlement = root_settlement.clone();
    for version in selected_versions {
        let Some(sidecar) = sidecars.get(version) else {
            continue;
        };
        if !vat
            .snapshots()
            .iter()
            .any(|snapshot| snapshot.chart_version() == version)
        {
            vat = vat
                .merged(&sidecar.vat)
                .map_err(|error| proof_error("chart role sidecar merge failed", error))?;
        }
        if settlement.resolve(version).is_none() {
            settlement = settlement
                .merged(&sidecar.settlement)
                .map_err(|error| proof_error("chart role sidecar merge failed", error))?;
        }
    }
    Ok((vat, settlement))
}

fn parse_vat_roles(raw: &str) -> Result<VatAccountRoleTable, LedgerError> {
    VatAccountRoleTable::from_json(raw).map_err(|e| {
        LedgerError::MasterDataCorrupt(format!("invalid company-chart VAT roles: {e}"))
    })
}

/// Load every `chart-snapshots/<sha256>.json`, refusing a file whose content does
/// not hash to its name. A missing directory is an empty set (older homes).
fn read_snapshots(reference: &Path) -> Result<BTreeMap<String, Vec<Account>>, LedgerError> {
    let mut snapshots = BTreeMap::new();
    let snapshots_dir = reference.join("chart-snapshots");
    if !snapshots_dir.exists() {
        return Ok(snapshots);
    }
    for entry in fs::read_dir(&snapshots_dir).map_err(|e| LedgerError::Store(e.to_string()))? {
        let path = entry.map_err(|e| LedgerError::Store(e.to_string()))?.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let raw = fs::read_to_string(&path).map_err(|e| LedgerError::Store(e.to_string()))?;
        let snapshot = parse_chart(&raw)?;
        let version =
            compute_chart_version(&snapshot.chart, &snapshot.chart_date, &snapshot.accounts)?;
        let expected = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if version.rsplit_once('@').map(|(_, d)| d) != Some(expected) {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart snapshot {} does not match its content version {version}",
                path.display()
            )));
        }
        snapshots.insert(version, snapshot.accounts);
    }
    Ok(snapshots)
}

#[derive(Debug, Clone)]
struct BundledEdition {
    chart: String,
    chart_date: String,
    chart_version: String,
    accounts: Vec<Account>,
}

/// One bundled edition as `chart editions` reports it.
#[derive(Debug, Clone, Serialize)]
pub struct BundledEditionInfo {
    pub chart_version: String,
    pub chart: String,
    pub chart_date: String,
    pub account_count: usize,
}

pub(crate) fn bundled_edition_infos() -> Result<Vec<BundledEditionInfo>, LedgerError> {
    Ok(parse_bundled_charts()?
        .into_iter()
        .map(|edition| BundledEditionInfo {
            chart_version: edition.chart_version,
            chart: edition.chart,
            chart_date: edition.chart_date,
            account_count: edition.accounts.len(),
        })
        .collect())
}

/// The reviewed forward successor of `version`, if the bundled registry has one.
pub(crate) fn reviewed_successor(version: &str) -> Result<Option<String>, LedgerError> {
    let editions = parse_bundled_charts()?;
    let Some(index) = editions
        .iter()
        .position(|edition| edition.chart_version == version)
    else {
        return Ok(None);
    };
    Ok(BUNDLED_CHARTS[index]
        .successor
        .map(|next| editions[next].chart_version.clone()))
}

/// Whether `version` is one of the editions this binary bundles.
pub(crate) fn is_bundled_edition(version: &str) -> Result<bool, LedgerError> {
    Ok(parse_bundled_charts()?
        .iter()
        .any(|edition| edition.chart_version == version))
}

#[derive(Debug, Clone)]
struct BundledSidecar {
    sidecar: ChartRoleSidecar,
    bytes: &'static str,
}

fn parse_bundled_charts() -> Result<Vec<BundledEdition>, LedgerError> {
    let mut editions = Vec::new();
    for bundled in BUNDLED_CHARTS {
        let chart = parse_chart(bundled.json)?;
        let chart_version =
            compute_chart_version(&chart.chart, &chart.chart_date, &chart.accounts)?;
        editions.push(BundledEdition {
            chart: chart.chart,
            chart_date: chart.chart_date,
            chart_version,
            accounts: chart.accounts,
        });
    }
    Ok(editions)
}

fn bundled_sidecars() -> Result<Vec<BundledSidecar>, LedgerError> {
    let mut sidecars = Vec::new();
    for raw in BUNDLED_ROLE_SIDECARS {
        let sidecar = ChartRoleSidecar::parse(raw, "bundled chart role sidecar")?;
        sidecars.push(BundledSidecar {
            sidecar,
            bytes: raw,
        });
    }
    Ok(sidecars)
}

/// The VAT role file exactly as `init` wrote it for the default (first) edition.
#[cfg(test)]
fn bundled_vat_roles_bytes() -> Result<Vec<u8>, LedgerError> {
    let chart = parse_chart(DEFAULT_CHART_JSON)?;
    let version = compute_chart_version(&chart.chart, &chart.chart_date, &chart.accounts)?;
    let table = VatAccountRoleTable::bundled()
        .for_chart(&version)
        .ok_or_else(|| {
            LedgerError::Store(format!(
                "bundled VAT roles have no entry for default chart {version}"
            ))
        })?;
    render_vat_table_bytes(&table)
}

/// The settlement role file exactly as `init` wrote it for the default edition.
#[cfg(test)]
fn bundled_settlement_roles_bytes() -> Result<Vec<u8>, LedgerError> {
    let chart = parse_chart(DEFAULT_CHART_JSON)?;
    let version = compute_chart_version(&chart.chart, &chart.chart_date, &chart.accounts)?;
    let table = SettlementAccountRoleTable::bundled()
        .for_chart(&version)
        .ok_or_else(|| {
            LedgerError::Store(format!(
                "bundled settlement roles have no entry for default chart {version}"
            ))
        })?;
    render_settlement_table_bytes(&table)
}

fn render_vat_table_bytes(table: &VatAccountRoleTable) -> Result<Vec<u8>, LedgerError> {
    let mut bytes = serde_json::to_string_pretty(table)
        .map_err(|e| LedgerError::Store(format!("VAT role render: {e}")))?;
    bytes.push('\n');
    Ok(bytes.into_bytes())
}

fn render_settlement_table_bytes(
    table: &SettlementAccountRoleTable,
) -> Result<Vec<u8>, LedgerError> {
    let mut bytes = serde_json::to_string_pretty(table)
        .map_err(|e| LedgerError::Store(format!("settlement role render: {e}")))?;
    bytes.push('\n');
    Ok(bytes.into_bytes())
}

/// The home's settlement roles, or `None` when the file does not exist (a home
/// from before the file, or one whose own chart has no bundled roles).
fn read_settlement_roles(
    reference: &Path,
) -> Result<Option<SettlementAccountRoleTable>, LedgerError> {
    let path = reference.join(SETTLEMENT_ROLES_FILE);
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "settlement roles at {} are unreadable: {e}",
                path.display()
            )))
        }
    };
    SettlementAccountRoleTable::from_json(&raw)
        .map(Some)
        .map_err(|e| LedgerError::MasterDataCorrupt(format!("{}: {e}", path.display())))
}

/// `chart-snapshots/<digest>.json`, relative to `reference/`.
fn snapshot_path(chart_version: &str) -> Result<String, LedgerError> {
    let digest = chart_version
        .rsplit_once('@')
        .map(|(_, digest)| digest)
        .ok_or_else(|| LedgerError::MasterDataCorrupt("chart_version lacks @digest".into()))?;
    if digest.is_empty() {
        return Err(LedgerError::MasterDataCorrupt(format!(
            "chart_version {chart_version:?} has an empty digest"
        )));
    }
    Ok(format!("chart-snapshots/{digest}.json"))
}

/// `chart-roles/<digest>.json`, relative to `reference/`.
fn sidecar_path(chart_version: &str) -> Result<String, LedgerError> {
    let digest = chart_version
        .rsplit_once('@')
        .map(|(_, digest)| digest)
        .ok_or_else(|| LedgerError::MasterDataCorrupt("chart_version lacks @digest".into()))?;
    if digest.is_empty() {
        return Err(LedgerError::MasterDataCorrupt(format!(
            "chart_version {chart_version:?} has an empty digest"
        )));
    }
    Ok(format!("chart-roles/{digest}.json"))
}

/// Load every `chart-roles/<digest>.json`, refusing a sidecar whose named version
/// does not match its path, whose snapshot is missing, or whose shape is invalid.
fn read_sidecars(
    reference: &Path,
    snapshots: &BTreeMap<String, Vec<Account>>,
) -> Result<BTreeMap<String, ChartRoleSidecar>, LedgerError> {
    let mut sidecars = BTreeMap::new();
    let dir = reference.join("chart-roles");
    if !dir.exists() {
        return Ok(sidecars);
    }
    for entry in fs::read_dir(&dir).map_err(|e| LedgerError::Store(e.to_string()))? {
        let path = entry.map_err(|e| LedgerError::Store(e.to_string()))?.path();
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if name.starts_with('.') || path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let raw = fs::read_to_string(&path).map_err(|e| LedgerError::Store(e.to_string()))?;
        let sidecar = ChartRoleSidecar::parse(&raw, &path.display().to_string())?;
        let digest = sidecar
            .chart_version
            .rsplit_once('@')
            .map(|(_, digest)| digest)
            .unwrap_or_default();
        let expected = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if digest != expected {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart role sidecar {} does not match its content version {}",
                path.display(),
                sidecar.chart_version
            )));
        }
        if !snapshots.contains_key(&sidecar.chart_version) {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart role sidecar {} has no matching immutable chart snapshot for {}",
                path.display(),
                sidecar.chart_version
            )));
        }
        if sidecars
            .insert(sidecar.chart_version.clone(), sidecar)
            .is_some()
        {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "duplicate chart role sidecar for {}",
                path.display()
            )));
        }
    }
    Ok(sidecars)
}

fn proof_error(context: &str, error: impl std::fmt::Display) -> LedgerError {
    LedgerError::MasterDataCorrupt(format!("{context}: {error}"))
}

/// Validate installed sidecars against the registered editions: each must name a
/// registered version, resolve roles that agree with the frozen bundled sidecar
/// (ignoring only byte formatting), pass the chart validators, and have its
/// registered predecessor snapshot installed.
fn validate_registered_sidecars(
    snapshots: &BTreeMap<String, Vec<Account>>,
    sidecars: &BTreeMap<String, ChartRoleSidecar>,
) -> Result<(), LedgerError> {
    if sidecars.is_empty() {
        return Ok(());
    }
    let bundled = bundled_sidecars()?;
    let editions = parse_bundled_charts()?;
    for (version, sidecar) in sidecars {
        let registered = bundled
            .iter()
            .find(|item| &item.sidecar.chart_version == version)
            .ok_or_else(|| {
                LedgerError::MasterDataCorrupt(format!(
                    "chart role sidecar {version:?} is not a registered bundled edition"
                ))
            })?;
        let accounts = snapshots.get(version).ok_or_else(|| {
            LedgerError::MasterDataCorrupt(format!(
                "chart role sidecar {version:?} has no matching immutable chart snapshot"
            ))
        })?;
        validate_chart_vat_roles(
            std::slice::from_ref(&version.to_string()),
            snapshots,
            &sidecar.vat,
        )?;
        validate_chart_settlement_roles(snapshots, Some(&sidecar.vat), &sidecar.settlement)?;
        verify_equivalent_edition_roles(
            version,
            accounts,
            &sidecar.vat,
            &sidecar.settlement,
            &sidecar.retained_earnings_account,
            &registered.sidecar.vat,
            &registered.sidecar.settlement,
            &registered.sidecar.retained_earnings_account,
        )
        .map_err(|error| {
            proof_error(
                "installed role sidecar disagrees with registered edition",
                error,
            )
        })?;
        for (index, edge) in BUNDLED_CHARTS.iter().enumerate() {
            let Some(next) = edge.successor else {
                continue;
            };
            if &editions[next].chart_version == version
                && !snapshots.contains_key(&editions[index].chart_version)
            {
                return Err(LedgerError::MasterDataCorrupt(format!(
                    "chart role sidecar {version:?} has no installed predecessor snapshot {}",
                    editions[index].chart_version
                )));
            }
        }
    }
    Ok(())
}

fn root_table_conflict(
    version: &str,
    sidecar: &ChartRoleSidecar,
    vat: Option<&VatAccountRoleTable>,
    settlement: Option<&SettlementAccountRoleTable>,
) -> Result<Option<String>, LedgerError> {
    if let Some(root) = vat.and_then(|table| {
        table
            .snapshots()
            .iter()
            .find(|snapshot| snapshot.chart_version() == version)
    }) {
        let side_roles = sidecar
            .vat
            .resolve(version)
            .map_err(|error| proof_error("sidecar VAT roles", error))?;
        if !root.same_resolved_roles(side_roles) {
            return Ok(Some(format!(
                "chart {version:?} has conflicting VAT roles in the home table and its sidecar"
            )));
        }
    }
    if let Some(root) = settlement.and_then(|table| table.resolve(version)) {
        let side_accounts = sidecar.settlement.resolve(version).ok_or_else(|| {
            LedgerError::MasterDataCorrupt(format!(
                "chart {version:?} sidecar has no settlement roles to compare"
            ))
        })?;
        if root.accounts() != side_accounts.accounts() {
            return Ok(Some(format!(
                "chart {version:?} has conflicting settlement roles in the home table and its sidecar"
            )));
        }
    }
    Ok(None)
}

/// A home table and a role sidecar may both mention one version only when they
/// resolve to the same meaning; a conflict is refused, never silently preferred.
fn check_role_table_conflicts(
    vat: &VatAccountRoleTable,
    settlement: &SettlementAccountRoleTable,
    sidecars: &BTreeMap<String, ChartRoleSidecar>,
) -> Result<(), LedgerError> {
    for (version, sidecar) in sidecars {
        if let Some(conflict) = root_table_conflict(version, sidecar, Some(vat), Some(settlement))?
        {
            return Err(LedgerError::MasterDataCorrupt(conflict));
        }
    }
    Ok(())
}

/// Prove every registered bundled edition edge from the actual chart, role,
/// settlement, retained-result and statement-mapping data.
fn prove_registered_editions() -> Result<(), LedgerError> {
    let editions = parse_bundled_charts()?;
    let sidecars = bundled_sidecars()?;
    for (index, edge) in BUNDLED_CHARTS.iter().enumerate() {
        let Some(next_index) = edge.successor else {
            continue;
        };
        let source = &editions[index];
        let destination = &editions[next_index];
        let source_vat = VatAccountRoleTable::bundled()
            .for_chart(&source.chart_version)
            .ok_or_else(|| {
                LedgerError::MasterDataCorrupt(format!(
                    "registered source chart {} has no bundled VAT roles",
                    source.chart_version
                ))
            })?;
        let source_settlement = SettlementAccountRoleTable::bundled()
            .for_chart(&source.chart_version)
            .ok_or_else(|| {
                LedgerError::MasterDataCorrupt(format!(
                    "registered source chart {} has no bundled settlement roles",
                    source.chart_version
                ))
            })?;
        let source_retained =
            crate::legacy_retained_earnings_account(&source.chart_version, &source.accounts)?;
        let destination_sidecar = sidecars
            .iter()
            .find(|sidecar| sidecar.sidecar.chart_version == destination.chart_version)
            .ok_or_else(|| {
                LedgerError::MasterDataCorrupt(format!(
                    "registered destination chart {} has no frozen role sidecar",
                    destination.chart_version
                ))
            })?;
        let registered_vat = VatAccountRoleTable::bundled()
            .for_chart(&destination.chart_version)
            .ok_or_else(|| {
                LedgerError::MasterDataCorrupt(format!(
                    "registered destination chart {} has no bundled VAT roles",
                    destination.chart_version
                ))
            })?;
        let registered_settlement = SettlementAccountRoleTable::bundled()
            .for_chart(&destination.chart_version)
            .ok_or_else(|| {
                LedgerError::MasterDataCorrupt(format!(
                    "registered destination chart {} has no bundled settlement roles",
                    destination.chart_version
                ))
            })?;
        verify_equivalent_edition_roles(
            &destination.chart_version,
            &destination.accounts,
            &registered_vat,
            &registered_settlement,
            &destination_sidecar.sidecar.retained_earnings_account,
            &destination_sidecar.sidecar.vat,
            &destination_sidecar.sidecar.settlement,
            &destination_sidecar.sidecar.retained_earnings_account,
        )
        .map_err(|error| proof_error("bundled role registry and sidecar disagree", error))?;
        verify_additive_edition(
            &source.chart_version,
            &source.accounts,
            &source_vat,
            &source_settlement,
            &source_retained,
            &destination.chart_version,
            &destination.accounts,
            &destination_sidecar.sidecar.vat,
            &destination_sidecar.sidecar.settlement,
            &destination_sidecar.sidecar.retained_earnings_account,
        )
        .map_err(|error| proof_error("registered chart-edition proof failed", error))?;
    }
    Ok(())
}

/// Whether the upgrade would create `path` (relative to `reference/`), finds it
/// identical, or finds different bytes it must leave alone.
fn plan_file(reference: &Path, path: &str, bundled: &[u8]) -> Result<UpgradeState, LedgerError> {
    match fs::read(reference.join(path)) {
        Ok(existing) if existing == bundled => Ok(UpgradeState::Present),
        Ok(_) => Ok(UpgradeState::Differs),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(UpgradeState::Create),
        Err(e) => Err(LedgerError::Store(format!(
            "cannot read {}: {e}",
            reference.join(path).display()
        ))),
    }
}

/// Name the missing active role snapshot an existing, differing role file lacks,
/// so the user can see what the company chart import would have to supply.
fn differing_roles_detail(existing: &VatAccountRoleTable, active_version: &str) -> String {
    if existing.resolve(active_version).is_err() {
        format!(
            "existing role metadata differs from the bundled file and has no active roles \
             for active chart {active_version}; left untouched"
        )
    } else {
        "existing role metadata differs from the bundled file; left untouched".to_string()
    }
}

/// Whether `raw` is exactly an earlier release's bundled role file that `root`
/// only extends with reverse-charge targets. Only the legacy A bootstrap table
/// has this sanctioned extension; a later edition's roles are frozen in its
/// sidecar and never extended in place.
fn retired_vat_roles_extended(raw: &str, root: &VatAccountRoleTable) -> bool {
    RETIRED_VAT_ROLE_FILES.iter().any(|retired| {
        *retired == raw
            && VatAccountRoleTable::from_json(retired)
                .is_ok_and(|older| root.only_adds_reverse_charge_targets_to(&older))
    })
}

/// Replace one file whose bytes are still exactly `expected` with `bytes`: written
/// and fsynced under a private temporary name, then renamed over the target, so a
/// crash leaves either the old or the new file, never a half-written one. A file
/// that changed since the plan is refused, not overwritten.
fn replace_file(
    reference: &Path,
    path: &str,
    expected: &[u8],
    bytes: &[u8],
) -> Result<(), LedgerError> {
    let target = reference.join(path);
    let current = fs::read(&target).map_err(|e| LedgerError::Store(e.to_string()))?;
    if current != expected {
        return Err(LedgerError::Store(format!(
            "{} changed while the upgrade ran; nothing was replaced, re-run the upgrade",
            target.display()
        )));
    }
    let parent = target
        .parent()
        .ok_or_else(|| LedgerError::Store(format!("{} has no parent", target.display())))?;
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let temporary = parent.join(format!(
        ".{name}.upgrade.{}.{}",
        std::process::id(),
        next_unique()
    ));
    if let Err(e) = write_file_synced(&temporary, bytes) {
        let _ = fs::remove_file(&temporary);
        return Err(e);
    }
    if let Err(e) = fs::rename(&temporary, &target) {
        let _ = fs::remove_file(&temporary);
        return Err(LedgerError::Store(format!(
            "could not replace {} (it was left as it was; re-running the upgrade is safe): {e}",
            target.display()
        )));
    }
    sync_dir_strict(parent)?;
    Ok(())
}

/// Create one new file without ever replacing an existing one: the bytes are
/// written and fsynced under a private temporary name, then hard-linked into
/// place, which fails if the target exists. A crash leaves at most a temporary
/// file, never a half-written masterdata file.
fn create_new_file(reference: &Path, path: &str, bytes: &[u8]) -> Result<(), LedgerError> {
    let target = reference.join(path);
    let parent = target
        .parent()
        .ok_or_else(|| LedgerError::Store(format!("{} has no parent", target.display())))?;
    fs::create_dir_all(parent).map_err(|e| LedgerError::Store(e.to_string()))?;
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let temporary = parent.join(format!(
        ".{name}.upgrade.{}.{}",
        std::process::id(),
        next_unique()
    ));
    if let Err(e) = write_file_synced(&temporary, bytes) {
        let _ = fs::remove_file(&temporary);
        return Err(e);
    }
    let linked = fs::hard_link(&temporary, &target);
    let _ = fs::remove_file(&temporary);
    linked.map_err(|e| {
        LedgerError::Store(format!(
            "could not add {} (nothing existing was changed; re-running the upgrade is safe): {e}",
            target.display()
        ))
    })?;
    sync_dir_strict(parent)?;
    if parent != reference {
        sync_dir_strict(reference)?;
    }
    Ok(())
}

/// Activation gate joining the imported role document to the actual immutable chart
/// snapshots. Domain validation owns role-table semantics; this boundary owns the facts
/// only masterdata can prove: every tagged account exists with the right balance-sheet
/// kind, and every selected chart has both input- and sales-VAT coverage.
fn validate_chart_vat_roles(
    selected_chart_versions: &[String],
    snapshots: &BTreeMap<String, Vec<Account>>,
    roles: &VatAccountRoleTable,
) -> Result<(), LedgerError> {
    for role_snapshot in roles.snapshots() {
        let chart = snapshots
            .get(role_snapshot.chart_version())
            .ok_or_else(|| {
                LedgerError::MasterDataCorrupt(format!(
                    "VAT role snapshot {:?} has no matching immutable chart snapshot",
                    role_snapshot.chart_version()
                ))
            })?;
        for role in role_snapshot.accounts() {
            let account = chart
                .iter()
                .find(|account| account.id.as_str() == role.account())
                .ok_or_else(|| {
                    LedgerError::MasterDataCorrupt(format!(
                        "chart {:?} VAT role account {} is absent from the full chart snapshot",
                        role_snapshot.chart_version(),
                        role.account()
                    ))
                })?;
            let expected_kind = match role.role() {
                VatRoleTag::InputVat => AccountKind::Asset,
                VatRoleTag::ReverseChargeOutputVat | VatRoleTag::TaggedOnly => {
                    AccountKind::Liability
                }
            };
            if account.kind != expected_kind {
                return Err(LedgerError::MasterDataCorrupt(format!(
                    "chart {:?} VAT role account {} must be {:?}, got {:?}",
                    role_snapshot.chart_version(),
                    role.account(),
                    expected_kind,
                    account.kind
                )));
            }
        }
        for guard in role_snapshot.mistag_guards() {
            if !chart
                .iter()
                .any(|account| account.id.as_str() == guard.account())
            {
                return Err(LedgerError::MasterDataCorrupt(format!(
                    "chart {:?} VAT mistag account {} is absent from the full chart snapshot",
                    role_snapshot.chart_version(),
                    guard.account()
                )));
            }
        }
    }

    for active_chart_version in selected_chart_versions {
        let active = roles.resolve(active_chart_version).map_err(|e| {
            LedgerError::MasterDataCorrupt(format!(
                "chart {active_chart_version:?} VAT role activation failed: {e}"
            ))
        })?;
        let mut has_input = false;
        let mut has_sales = false;
        for role in active.accounts() {
            has_input |= role.role() == VatRoleTag::InputVat;
            has_sales |= matches!(
                role.role(),
                VatRoleTag::ReverseChargeOutputVat | VatRoleTag::TaggedOnly
            );
        }
        if !has_input || !has_sales {
            return Err(LedgerError::MasterDataCorrupt(format!(
                "chart {active_chart_version:?} VAT roles are incomplete: input-vat and sales/output-vat coverage are both required"
            )));
        }
    }
    Ok(())
}

/// Join the settlement roles to the immutable chart snapshots: every role account
/// exists in its chart with an asset or liability kind and carries no VAT role in
/// that chart. A VAT-role account would let a VAT reduction settle against VAT, and
/// an income, expense or equity account is never where VAT is paid or refunded.
fn validate_chart_settlement_roles(
    snapshots: &BTreeMap<String, Vec<Account>>,
    vat_roles: Option<&VatAccountRoleTable>,
    settlement: &SettlementAccountRoleTable,
) -> Result<(), LedgerError> {
    for role_snapshot in settlement.snapshots() {
        let version = role_snapshot.chart_version();
        let chart = snapshots.get(version).ok_or_else(|| {
            LedgerError::MasterDataCorrupt(format!(
                "settlement role snapshot {version:?} has no matching immutable chart snapshot"
            ))
        })?;
        let vat = vat_roles.and_then(|table| {
            table
                .snapshots()
                .iter()
                .find(|roles| roles.chart_version() == version)
        });
        for id in role_snapshot.accounts() {
            let account = chart
                .iter()
                .find(|account| account.id.as_str() == id)
                .ok_or_else(|| {
                    LedgerError::MasterDataCorrupt(format!(
                        "chart {version:?} settlement role account {id} is absent from the full \
                         chart snapshot"
                    ))
                })?;
            if !matches!(account.kind, AccountKind::Asset | AccountKind::Liability) {
                return Err(LedgerError::MasterDataCorrupt(format!(
                    "chart {version:?} settlement role account {id} must be an asset or \
                     liability account, got {:?}",
                    account.kind
                )));
            }
            if vat.is_some_and(|vat| vat.role_of(id).is_some()) {
                return Err(LedgerError::MasterDataCorrupt(format!(
                    "chart {version:?} settlement role account {id} is a VAT-role account"
                )));
            }
        }
    }
    Ok(())
}

impl MasterDataRefStore for GitMasterDataRefStore {
    fn list_accounts_at(&self, chart_version: &str) -> Result<Vec<Account>, LedgerError> {
        self.snapshots.get(chart_version).cloned().ok_or_else(|| {
            LedgerError::MasterDataCorrupt(format!(
                "immutable chart snapshot {chart_version:?} is unavailable"
            ))
        })
    }
}

/// Parse the chart document with the strict (deny-unknown-fields) shape and
/// sort its accounts by id, so both the hash and the written file are
/// deterministic regardless of source ordering.
fn parse_chart(json: &str) -> Result<ChartFile, LedgerError> {
    let mut chart: ChartFile =
        serde_json::from_str(json).map_err(|e| LedgerError::Store(format!("chart parse: {e}")))?;
    if chart.accounts.is_empty() {
        return Err(LedgerError::Store("chart has no accounts".to_string()));
    }
    // `chart_date` feeds the permanent content hash and is the field a human reads
    // to identify the edition — so a free-text value would let a typo (or a
    // personal note) become a legally-pinned edition marker, and would let two
    // spellings of the same date ("2026-01-01" vs "2026-1-1") mint different
    // `chart_version`s. Enforce the documented ISO shape at the single input funnel.
    validate_chart_date(&chart.chart_date)?;
    chart.accounts.sort_by(|a, b| a.id.cmp(&b.id));
    // Reject duplicate account ids (a hand-edit hazard the model can't catch).
    let mut seen = HashSet::new();
    for a in &chart.accounts {
        if !seen.insert(a.id.clone()) {
            return Err(LedgerError::Store(format!(
                "duplicate account id {} in chart",
                a.id
            )));
        }
    }
    Ok(chart)
}

/// Enforce that `chart_date` is a real ISO `YYYY-MM-DD` calendar date. Rejects
/// wrong length, misplaced separators, non-digits, and impossible month/day
/// values (leap years included) — so the hashed, human-read edition marker is
/// always a canonical, meaningful date rather than arbitrary text.
fn validate_chart_date(s: &str) -> Result<(), LedgerError> {
    let bad = |why: &str| {
        LedgerError::Store(format!(
            "chart_date {s:?} is not a valid ISO YYYY-MM-DD date ({why})"
        ))
    };
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return Err(bad("expected YYYY-MM-DD"));
    }
    let digits = |lo: usize, hi: usize| b[lo..hi].iter().all(u8::is_ascii_digit);
    if !digits(0, 4) || !digits(5, 7) || !digits(8, 10) {
        return Err(bad("non-digit in a date position"));
    }
    let num = |lo: usize, hi: usize| s[lo..hi].parse::<u32>().expect("digits parse");
    let (year, month, day) = (num(0, 4), num(5, 7), num(8, 10));
    if !(1..=12).contains(&month) {
        return Err(bad("month out of range"));
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let max_day = match month {
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if !(1..=max_day).contains(&day) {
        return Err(bad("day out of range for the month"));
    }
    Ok(())
}

/// `chart_version = "<chart>@<64 hex>"` — a stable content hash over the
/// canonical (ADR-2 JCS) bytes of the chart *document* (its id, edition
/// `chart_date`, and accounts). Reuses the fiscal wire encoder, so there is no
/// second hashing convention; the version is independent of the on-disk file's
/// human formatting and identifies exactly one chart edition + content. Bumping
/// `chart_date` (a new edition) therefore re-versions. Because the date is part
/// of the hashed preimage, an *accidental or partial* edit — the human
/// `chart_date` changed without re-deriving `chart_version`, or vice versa —
/// trips the `open` drift check (an internal-consistency guard, not
/// authentication: it does not stop someone who re-derives both in lockstep).
///
/// The **full** SHA-256 is retained: this string is pinned into every sealed
/// voucher as the chart it was recorded against, so it is a permanent content
/// address. Truncating would trade a legally-critical tamper-evidence property
/// for a few saved bytes.
fn compute_chart_version(
    chart: &str,
    chart_date: &str,
    accounts: &[Account],
) -> Result<String, LedgerError> {
    // Callers pass id-sorted accounts; sort defensively so the hash never
    // depends on input order even if a future caller forgets.
    let mut sorted = accounts.to_vec();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    let bytes = aggountant_wire::canonical_bytes(&ChartHashView {
        chart,
        chart_date,
        accounts: &sorted,
    })?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let digest = hasher.finalize();
    Ok(format!("{chart}@{}", hex::encode(digest)))
}

/// Render the chart file as human-diffable plaintext: one account per line, so a
/// single account added / removed / renamed is a single-line `git diff`. Valid
/// JSON (re-parsed by `open`); the content hash does not depend on this layout.
fn render_chart_file(chart: &str, chart_date: &str, accounts: &[Account]) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!(
        "  \"chart\": {},\n",
        serde_json::to_string(chart).expect("chart id serializes")
    ));
    out.push_str(&format!(
        "  \"chart_date\": {},\n",
        serde_json::to_string(chart_date).expect("chart_date serializes")
    ));
    out.push_str("  \"accounts\": [\n");
    for (i, acc) in accounts.iter().enumerate() {
        let line = serde_json::to_string(acc).expect("account serializes");
        out.push_str("    ");
        out.push_str(&line);
        if i + 1 < accounts.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("  ]\n}\n");
    out
}

/// The `ALREADY_INITIALIZED` refusal — shared by the pre-check and the
/// rename-lost-the-race path so the two report identically.
fn already_initialized(reference: &Path) -> LedgerError {
    LedgerError::AlreadyInitialized(format!(
        "reference masterdata already exists at {}",
        reference.join("chart-of-accounts.json").display()
    ))
}

/// A process-local monotonic counter for collision-free temp names, so two
/// threads in one process never stage into the same directory (PID alone is not
/// unique within a process — mirrors the artifact store's approach).
fn next_unique() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

/// Write one file inside a private staging directory and fsync it. No temp
/// dance is needed here (the whole staging dir is published atomically by the
/// caller's `rename`); durability of the bytes still wants the fsync.
fn write_file_synced(path: &Path, contents: &[u8]) -> Result<(), LedgerError> {
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|e| LedgerError::Store(e.to_string()))?;
    f.write_all(contents)
        .map_err(|e| LedgerError::Store(e.to_string()))?;
    f.sync_all()
        .map_err(|e| LedgerError::Store(e.to_string()))?;
    Ok(())
}

/// Best-effort directory durability (so a rename/creation survives a crash).
/// Directory fsync is not meaningful on every platform; failure to open the
/// directory as a file is not fatal.
fn fsync_dir(dir: &Path) {
    if let Ok(dirf) = File::open(dir) {
        let _ = dirf.sync_all();
    }
}

/// Directory durability with the error propagated, for the selector publication
/// and upgrade install paths where a lost directory entry must not look durable.
pub(crate) fn sync_dir_strict(dir: &Path) -> Result<(), LedgerError> {
    let dirf = File::open(dir).map_err(|e| {
        LedgerError::Store(format!(
            "could not open directory {} for sync: {e}",
            dir.display()
        ))
    })?;
    dirf.sync_all()
        .map_err(|e| LedgerError::Store(format!("could not sync directory {}: {e}", dir.display())))
}

/// Sync the selector directory and its parent after a publication or upgrade.
pub(crate) fn sync_reference_tree(reference: &Path) -> Result<(), LedgerError> {
    sync_dir_strict(reference)?;
    for child in ["chart-snapshots", "chart-roles"] {
        let path = reference.join(child);
        if path.is_dir() {
            sync_dir_strict(&path)?;
        }
    }
    if let Some(parent) = reference.parent() {
        if parent.is_dir() {
            sync_dir_strict(parent)?;
        }
    }
    Ok(())
}

/// Return the first suspected HETU/IBAN token in `s`, if any (fail-closed PII
/// canary — see the module docs). Kept deliberately conservative: it recognizes
/// Finnish IBAN (`FI` + 16 digits) and HETU (`ddmmyy` + century mark + `nnnc`)
/// shapes; a real classification gate for custom account authoring is future
/// work.
fn first_pii_token(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    if let Some(i) = (0..b.len().saturating_sub(17)).find(|&i| {
        b[i] == b'F' && b[i + 1] == b'I' && b[i + 2..i + 18].iter().all(u8::is_ascii_digit)
    }) {
        return Some(&s[i..i + 18]);
    }
    if let Some(i) = (0..b.len().saturating_sub(10)).find(|&i| {
        b[i..i + 6].iter().all(u8::is_ascii_digit)
            && matches!(b[i + 6], b'+' | b'-' | b'A' | b'B' | b'X' | b'Y')
            && b[i + 7..i + 10].iter().all(u8::is_ascii_digit)
            && (b[i + 10].is_ascii_digit() || b[i + 10].is_ascii_uppercase())
    }) {
        return Some(&s[i..i + 11]);
    }
    None
}

const README: &str = "\
# Reference masterdata (git-native, non-PII)

These files are **aggountant's git-native reference masterdata** (ADR-1 §Masterdata).
They are plaintext on purpose: commit them, `git diff` them, `git blame` them,
PR-review changes to the chart of accounts.

- `chart-of-accounts.json` — the chart of accounts (account number, name, kind),
  one account per line for clean diffs, plus a `chart_date` edition marker (ISO
  date) so you can tell which edition this is at a glance.
- `chart_version` — either one full content-hash version of the bootstrap chart, or a
  strict v2 selection document with `schema_version`, `base` and `changes` entries
  (`year`, `start`, `version`, `period_heads`, `filed_periods`). The base must equal
  the recomputed bootstrap version; each change selects a reviewed successor from a
  fiscal year's actual start, one strictly later boundary per year. `period_heads`
  records the affected period transition heads at activation (absent means genesis)
  and `filed_periods` the sorted affected filed-period ids, so rollback refuses when
  completed period or filing evidence changed. Every sealed voucher pins the exact
  version it was recorded against; readers and writers select by the voucher's posting
  date or fiscal year, never a latest default. `chart activate` and `chart rollback`
  write this file atomically through a synced unique sibling; orphan
  `.chart_version.tmp.*` files in this directory are ignored on read.
- `vat-account-roles.json` — reviewed VAT account roles keyed by the exact chart version.
  Adoption fails closed unless the active chart has complete, chart-valid role metadata.
- `settlement-account-roles.json` — the bank and tax accounts VAT is paid and refunded
  through, keyed by the exact chart version. The VAT reconciliation recognises a VAT
  payment or refund only by these accounts; without them it asks for each one to be
  checked.
- `chart-snapshots/<sha256>.json` — immutable copies used to resolve each voucher under
  the account kinds it actually sealed. Never overwrite a snapshot; chart evolution
  creates another content-addressed file.
- `chart-roles/<digest>.json` — frozen single-edition role metadata (VAT roles,
  settlement accounts and the retained-earnings account) for a newer bundled edition.
  It is installed additively beside the home's legacy root tables and never rewrites
  them; a home table and sidecar for one version must agree.

**No PII here.** Personal data (HETU, IBAN, tax cards, employee identity) never
lives in git — it goes in a separate, *erasable* encrypted store (GDPR). Do not
add personal names or identifiers to this tree.
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_retired_role_file_is_only_extended_by_the_bundled_table() {
        let chart = parse_chart(DEFAULT_CHART_JSON).unwrap();
        let version =
            compute_chart_version(&chart.chart, &chart.chart_date, &chart.accounts).unwrap();
        let root = VatAccountRoleTable::bundled().for_chart(&version).unwrap();
        for retired in RETIRED_VAT_ROLE_FILES {
            let older = VatAccountRoleTable::from_json(retired).unwrap();
            assert!(
                root.only_adds_reverse_charge_targets_to(&older),
                "the bundled VAT roles must keep every role of an earlier release's file"
            );
            assert!(retired_vat_roles_extended(retired, &root));
            assert_ne!(
                retired.as_bytes(),
                bundled_vat_roles_bytes().unwrap(),
                "a retired file is never the current bundled file"
            );
        }
        assert!(!bundled_settlement_roles_bytes().unwrap().is_empty());
    }

    #[test]
    fn registered_editions_prove_and_pin_both_bundled_versions() {
        prove_registered_editions().expect("bundled edition pair proves");
        let editions = parse_bundled_charts().unwrap();
        assert_eq!(editions.len(), 2);
        assert_eq!(
            editions[0].chart_version,
            "fi-general-2026@dd5d3f339cebfbc670f55cbd0942c775904c58523d9b07ad8eb48b589c79b63b"
        );
        assert_eq!(
            editions[1].chart_version,
            "fi-general-2026@a739233152b83a864b5224b8e2f164d96c49a922bc0805bb400d2433c7ad3a06"
        );
        assert_eq!(editions[0].accounts.len(), 98);
        assert_eq!(editions[1].accounts.len(), 138);
        let sidecars = bundled_sidecars().unwrap();
        assert_eq!(sidecars.len(), 1);
        assert_eq!(sidecars[0].sidecar.chart_version, editions[1].chart_version);
        // The root tables emitted for the current bootstrap stay A-only.
        let root_vat: VatAccountRoleTable = VatAccountRoleTable::from_json(
            std::str::from_utf8(&bundled_vat_roles_bytes().unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(root_vat.snapshots().len(), 1);
        assert_eq!(
            root_vat.snapshots()[0].chart_version(),
            editions[0].chart_version
        );
        let root_settlement: SettlementAccountRoleTable = SettlementAccountRoleTable::from_json(
            std::str::from_utf8(&bundled_settlement_roles_bytes().unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(root_settlement.snapshots().len(), 1);
        assert_eq!(
            root_settlement.snapshots()[0].chart_version(),
            editions[0].chart_version
        );
    }

    #[test]
    fn init_then_open_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("masterdata");

        let written = GitMasterDataRefStore::init(&md).unwrap();
        let reopened = GitMasterDataRefStore::open(&md).unwrap();

        assert_eq!(written.chart_base_version(), reopened.chart_base_version());
        let base = reopened.chart_base_version();
        assert_eq!(
            written.list_accounts_at(&base).unwrap(),
            reopened.list_accounts_at(&base).unwrap()
        );
        // The real chart is substantial, not the S1 5-account stub.
        let accounts = reopened.list_accounts_at(&base).unwrap();
        assert!(accounts.len() > 50);
        assert!(accounts
            .iter()
            .any(|account| account.id == AccountId::new("7690").unwrap()));
        assert!(!accounts
            .iter()
            .any(|account| account.id == AccountId::new("9999").unwrap()));
    }

    #[test]
    fn chart_version_is_deterministic_across_homes() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let va = GitMasterDataRefStore::init(&a.path().join("masterdata"))
            .unwrap()
            .chart_base_version();
        let vb = GitMasterDataRefStore::init(&b.path().join("masterdata"))
            .unwrap()
            .chart_base_version();
        assert_eq!(va, vb, "same chart content → same content hash");
        assert!(va.starts_with("fi-general-2026@"));
        // "<chart>@" + full 64 hex chars (32-byte SHA-256).
        assert_eq!(va.rsplit('@').next().unwrap().len(), 64);
    }

    #[test]
    fn init_refuses_to_clobber() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("masterdata");
        GitMasterDataRefStore::init(&md).unwrap();
        let err = GitMasterDataRefStore::init(&md).unwrap_err();
        assert_eq!(err.error_code(), "ALREADY_INITIALIZED");
    }

    #[test]
    fn open_before_init_is_a_clear_error() {
        let dir = tempfile::tempdir().unwrap();
        let err = GitMasterDataRefStore::open(&dir.path().join("masterdata")).unwrap_err();
        assert_eq!(err.error_code(), "MASTERDATA_NOT_INITIALIZED");
    }

    #[test]
    fn open_detects_chart_edited_without_reversioning() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("masterdata");
        GitMasterDataRefStore::init(&md).unwrap();

        // Hand-edit an account name but leave chart_version untouched.
        let chart_path = md.join("reference").join("chart-of-accounts.json");
        let raw = fs::read_to_string(&chart_path).unwrap();
        let tampered = raw.replace("Pankkitili", "Käyttötili");
        assert_ne!(raw, tampered, "the replacement must actually change bytes");
        fs::write(&chart_path, tampered).unwrap();

        let err = GitMasterDataRefStore::open(&md).unwrap_err();
        assert_eq!(err.error_code(), "MASTERDATA_CORRUPT");
    }

    #[test]
    fn missing_bundled_vat_roles_name_home_upgrade_but_a_hand_edit_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("masterdata");
        GitMasterDataRefStore::init(&md).unwrap();
        let reference = md.join("reference");
        fs::remove_file(reference.join(VAT_ROLES_FILE)).unwrap();
        let err = GitMasterDataRefStore::open(&md).unwrap_err();
        assert_eq!(err.error_code(), "MASTERDATA_CORRUPT");
        assert!(err.to_string().contains("home upgrade --dry-run"), "{err}");

        // Only the optional settlement roles missing: open succeeds, nothing to hint.
        GitMasterDataRefStore::upgrade(&md, true).unwrap();
        fs::remove_file(reference.join(SETTLEMENT_ROLES_FILE)).unwrap();
        GitMasterDataRefStore::open(&md).unwrap();

        // A VAT role file that is present but broken is not an upgrade case, even
        // when the upgrade would also add a missing chart snapshot.
        fs::write(reference.join(VAT_ROLES_FILE), "{}").unwrap();
        fs::remove_dir_all(reference.join("chart-snapshots")).unwrap();
        let err = GitMasterDataRefStore::open(&md).unwrap_err();
        assert_eq!(err.error_code(), "MASTERDATA_CORRUPT");
        assert!(!err.to_string().contains("home upgrade"), "{err}");
    }

    #[test]
    fn pii_canary_flags_hetu_and_iban_but_not_the_chart() {
        // The write-path guard that keeps HETU/IBAN out of plaintext masterdata.
        assert!(first_pii_token("maksaja 131052-308T tili").is_some());
        assert!(first_pii_token("IBAN FI2112345600000785 loppu").is_some());
        assert!(first_pii_token("A1 010101A123B end").is_some());
        // The real bundled chart is clean.
        let chart = parse_chart(DEFAULT_CHART_JSON).unwrap();
        let rendered = render_chart_file(&chart.chart, &chart.chart_date, &chart.accounts);
        assert_eq!(first_pii_token(&rendered), None);
        // A 4-digit account id must not trip the HETU/IBAN heuristic.
        assert_eq!(first_pii_token(r#"{"id":"1910","kind":"asset"}"#), None);
    }

    #[test]
    fn validate_chart_date_accepts_iso_and_rejects_junk() {
        assert!(validate_chart_date("2026-01-01").is_ok());
        assert!(validate_chart_date("2024-02-29").is_ok()); // leap day
        for bad in [
            "",
            "2026-1-1",             // unpadded
            "2026-01-01 ",          // trailing space
            "2026-01-01T00:00:00Z", // datetime
            "2026-13-01",           // month out of range
            "2026-00-01",           // month zero
            "2026-02-30",           // impossible day
            "2025-02-29",           // non-leap
            "2026-04-31",           // 30-day month
            "not-a-date",
            "20260-1-01",
            "note about a person",
        ] {
            assert!(validate_chart_date(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn parse_chart_rejects_a_malformed_chart_date() {
        let json = r#"{"chart":"c","chart_date":"2026-13-40","accounts":[{"id":"1000","name":"X","kind":"asset"}]}"#;
        let err = parse_chart(json).unwrap_err();
        assert_eq!(err.error_code(), "STORE_ERROR");
        assert!(format!("{err}").contains("chart_date"));
    }

    #[test]
    fn rendered_chart_file_is_reparseable_and_one_line_per_account() {
        let chart = parse_chart(DEFAULT_CHART_JSON).unwrap();
        let rendered = render_chart_file(&chart.chart, &chart.chart_date, &chart.accounts);
        // Re-parses (valid JSON, strict shape).
        let reparsed = parse_chart(&rendered).unwrap();
        assert_eq!(reparsed.accounts, chart.accounts);
        // One `{"id":...}` object line per account (diffability). The top-level
        // `{` opens with a bare brace, so account objects are `{"`.
        let account_lines = rendered
            .lines()
            .filter(|l| l.trim_start().starts_with("{\""))
            .count();
        assert_eq!(account_lines, chart.accounts.len());
    }
}
