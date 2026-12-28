use std::path::{Path, PathBuf};

use clap::{ArgGroup, Subcommand};
use serde_json::{json, Value};

use aggountant_ledger::{Ledger, LedgerError, UpgradeState};
use aggountant_process::ProcessEngine;

use crate::{doctor, CliError};

const HOME_UPGRADE_HELP: &str = r#"Run after updating aggountant. A newer binary can need masterdata an older
`init` never wrote: bundled chart snapshots, VAT account role metadata and
settlement account roles (the bank and tax accounts VAT is paid through).

  aggountant --home ./accounting --json home upgrade --dry-run
  aggountant --home ./accounting --json home upgrade --apply

The upgrade creates missing files under masterdata/reference/. It never
changes the active chart or chart_version. The one file it replaces is
vat-account-roles.json, and only while it is still byte for byte what an
earlier aggountant release wrote and the bundled file keeps every role in it,
adding reverse-charge targets (for example `eu-goods`); that entry has
`"action": "update"` and is listed under `updated` after --apply. Any other
file whose bytes differ from the bundled one (for example a company's own
role metadata) is listed under `skipped` with reason `differs` and left alone.
Role metadata is added only when the bundled roles cover the home's own
active chart; otherwise it is skipped as `unavailable`. A second run is a no-op.

`masterdata_opens` tells whether the home's masterdata opens afterwards (for
--dry-run: once the planned files are added); `masterdata_error` says why not.
Commit the new files in masterdata/reference/ with git: that is the record of
what the upgrade added."#;

const HOME_MIGRATE_HELP: &str = r#"Check and, when asked, migrate the company home's fiscal store after updating
aggountant. Every other command stops on an older fiscal schema with
STORE_MIGRATION_REQUIRED and names this command.

  aggountant --home ./accounting --json home migrate --dry-run
  aggountant --home ./accounting --json home migrate --apply

--dry-run reads the home through the same private-copy inspection as `doctor`
and writes nothing. Its output lists the pending schema steps (version, kind
and description), the backup destination, the unfinished runs by id, and the
unresolved submission attempts in the delivery outbox and in run journals.

--apply does the same inspection, backs up the whole company home, verifies
the backup, then runs all pending migrations in one transaction with foreign
keys off, checking foreign keys and the voucher chain before stamping the new
schema version. It reports the verified backup path. A current home is a
no-op.

BACKUP
The backup goes to a new directory outside the home. Without --backup-dir it
is a sibling of the home named <home-name>-backup-v<from>-to-v<to>; an
existing directory or a leftover .partial chooses the next suffix. --backup-dir
must name an existing directory outside the home. The backup contains the
whole home: fiscal.sqlite through SQLite's backup API (including uncheckpointed
WAL content), masterdata/pii.sqlite and integration/outbox/outbox.db through
the same API when present, plus copies of process/ run state and journals,
artifacts/, masterdata/, knowledge/, intake/, archive/, hidden files and .git/.
The backup is assembled as <path>.partial and renamed into place only after
opening and verifying every SQLite copy and the file tree.

FAILURE STAGES
  inspect       nothing was changed
  backup        staging is discarded; the home is unchanged
  verify_backup the copy is not promoted; the home is unchanged
  migrate       the verified backup is kept and the transaction rolls back,
                leaving the old store usable; run --apply again to retry"#;

#[derive(Subcommand, Debug)]
pub(crate) enum HomeCmd {
    /// Take in the masterdata a newer aggountant needs: add missing bundled chart
    /// snapshots, VAT role metadata and settlement roles, and extend an unedited
    /// VAT role file from an earlier release. `--dry-run` writes nothing.
    #[command(
        after_help = HOME_UPGRADE_HELP,
        group(ArgGroup::new("mode").required(true).args(["dry_run", "apply"]))
    )]
    Upgrade {
        /// List what would be added without writing anything.
        #[arg(long)]
        dry_run: bool,
        /// Add the missing files and extend an unedited earlier role file.
        #[arg(long)]
        apply: bool,
    },
    /// Check whether the fiscal store needs a migration and what it would do
    /// (`--dry-run`), or back up and verify the home and migrate it (`--apply`).
    #[command(
        after_help = HOME_MIGRATE_HELP,
        group(ArgGroup::new("mode").required(true).args(["dry_run", "apply"]))
    )]
    Migrate {
        /// Show whether the home needs a migration and what it would do, without writing.
        #[arg(long)]
        dry_run: bool,
        /// Back up and verify the home, then migrate the fiscal store.
        #[arg(long)]
        apply: bool,
        /// Put the verified backup in this existing directory (outside the home).
        #[arg(long, value_name = "DIR")]
        backup_dir: Option<PathBuf>,
    },
}

pub(crate) fn run(cmd: &HomeCmd, home: &Path) -> Result<Value, CliError> {
    match cmd {
        HomeCmd::Upgrade { apply, .. } => {
            let upgrade = Ledger::upgrade_masterdata(home, *apply)?;
            let mut planned = Vec::new();
            let mut existed = Vec::new();
            let mut skipped = Vec::new();
            for item in &upgrade.items {
                match item.state {
                    UpgradeState::Create
                    | UpgradeState::Created
                    | UpgradeState::Update
                    | UpgradeState::Updated => {
                        let action = match item.state {
                            UpgradeState::Create | UpgradeState::Created => "create",
                            _ => "update",
                        };
                        let mut would = json!({
                            "action": action,
                            "resource": item.resource,
                            "path": item.path,
                        });
                        if let Some(version) = &item.chart_version {
                            would["chart_version"] = json!(version);
                        }
                        if action == "update" {
                            if let Some(detail) = &item.detail {
                                would["detail"] = json!(detail);
                            }
                        }
                        planned.push(would);
                    }
                    UpgradeState::Present => existed.push(json!(item.path)),
                    UpgradeState::Differs | UpgradeState::Unavailable => skipped.push(json!({
                        "resource": item.resource,
                        "path": item.path,
                        "reason": item.state,
                        "detail": item.detail.as_deref().unwrap_or(
                            "existing file differs from the bundled one; left untouched"
                        ),
                    })),
                }
            }
            let mut value = json!({
                "schema_version": 1,
                "dry_run": !upgrade.applied,
                "home": home.display().to_string(),
                "masterdata_path": home.join("masterdata").join("reference").display().to_string(),
                "active_chart_version": upgrade.active_chart_version,
                "existed": existed,
                "skipped": skipped,
                "changed": upgrade.applied && !planned.is_empty(),
                "masterdata_opens": upgrade.masterdata_check.is_none(),
                "masterdata_error": upgrade.masterdata_check.as_ref().map(|e| json!({
                    "error_code": e.error_code(),
                    "message": e.to_string(),
                })),
            });
            if upgrade.applied {
                let paths = |action: &str| {
                    planned
                        .iter()
                        .filter(|p| p["action"] == action)
                        .map(|p| p["path"].clone())
                        .collect::<Vec<_>>()
                };
                value["created"] = json!(paths("create"));
                value["updated"] = json!(paths("update"));
            } else {
                value["would"] = json!(planned);
            }
            Ok(value)
        }
        HomeCmd::Migrate {
            dry_run,
            backup_dir,
            ..
        } => {
            let probe = doctor::probe_fiscal_schema(home).map_err(|problem| {
                problem
                    .cli_error()
                    .with_details(json!({"stage": "inspect"}))
            })?;
            let probe = probe.ok_or_else(|| {
                CliError::user(
                    "HOME_NOT_INITIALIZED",
                    "the fiscal database is missing from the selected home; nothing was changed",
                )
            })?;
            let plan = Ledger::fiscal_migration_plan(probe.version, probe.table_count > 0)
                .map_err(|error| migration_error(error, "inspect", None))?;
            let needs_migration = !plan.steps.is_empty();
            let planned_backup = if needs_migration {
                Some(
                    Ledger::migration_backup_path(
                        home,
                        backup_dir.as_deref(),
                        plan.from_version,
                        plan.to_version,
                    )
                    .map_err(|error| migration_error(error, "backup", None))?,
                )
            } else {
                if backup_dir.is_some() {
                    Ledger::migration_backup_path(
                        home,
                        backup_dir.as_deref(),
                        plan.from_version,
                        plan.to_version,
                    )
                    .map_err(|error| migration_error(error, "backup", None))?;
                }
                None
            };
            let unfinished_runs = unfinished_runs(home)?;
            let unresolved_submissions = unresolved_submissions(home)?;
            let mut value = json!({
                "schema_version": 1,
                "dry_run": *dry_run,
                "home": home.display().to_string(),
                "status": if needs_migration { "migration_needed" } else { "up_to_date" },
                "needs_migration": needs_migration,
                "migrated": false,
                "fiscal": {
                    "from_version": plan.from_version,
                    "to_version": plan.to_version,
                    "steps": serde_json::to_value(&plan.steps).expect("migration steps serialize"),
                },
                "backup": {
                    "required": needs_migration,
                    "path": planned_backup.as_ref().map(|path| path.display().to_string()),
                    "taken": false,
                    "verified": false,
                    "contents": if needs_migration { backup_contents() } else { Vec::<&str>::new() },
                },
                "unfinished_runs": unfinished_runs,
                "unresolved_submissions": unresolved_submissions,
            });
            if *dry_run || !needs_migration {
                return Ok(value);
            }
            let backup_path = Ledger::backup_home_for_migration(
                home,
                backup_dir.as_deref(),
                plan.from_version,
                plan.to_version,
            )
            .map_err(|error| {
                let stage = backup_error_stage(&error);
                migration_error(error, stage, planned_backup.as_deref())
            })?;
            value["backup"]["path"] = json!(backup_path.display().to_string());
            value["backup"]["taken"] = json!(true);
            let applied = match Ledger::migrate_fiscal_store(home) {
                Ok(applied) => applied,
                Err(error) => {
                    return Err(migration_error(error, "migrate", Some(&backup_path)));
                }
            };
            // The backup is verified by backup_home_for_migration before it is
            // promoted and before migration begins.
            value["backup"]["verified"] = json!(true);
            value["status"] = json!("migrated");
            value["migrated"] = json!(true);
            value["needs_migration"] = json!(false);
            value["fiscal"]["from_version"] = json!(applied.from_version);
            value["fiscal"]["to_version"] = json!(applied.to_version);
            value["fiscal"]["steps"] =
                serde_json::to_value(&applied.steps).expect("migration steps serialize");
            Ok(value)
        }
    }
}

fn backup_contents() -> Vec<&'static str> {
    vec![
        "fiscal.sqlite (SQLite backup, including WAL content)",
        "masterdata/pii.sqlite when present (SQLite backup)",
        "integration/outbox/outbox.db when present (SQLite backup)",
        "process/ (run state and journals)",
        "artifacts/",
        "masterdata/ and all other home files, including hidden files and .git/",
    ]
}

fn backup_error_stage(error: &LedgerError) -> &'static str {
    match error {
        LedgerError::BackupUnverified(_) => "verify_backup",
        LedgerError::BackupFailed(_) => "backup",
        _ => "backup",
    }
}

fn migration_error(error: LedgerError, stage: &str, backup_path: Option<&Path>) -> CliError {
    let cli: CliError = error.into();
    let mut details = json!({"stage": stage});
    if let Some(path) = backup_path {
        details["backup_path"] = json!(path.display().to_string());
    }
    cli.with_details(details)
}

fn unfinished_runs(home: &Path) -> Result<Vec<Value>, CliError> {
    let engine = ProcessEngine::open(home);
    let entries = engine.list_entries()?;
    Ok(entries
        .into_iter()
        .filter(aggountant_process::RunListEntry::is_open)
        .map(|entry| serde_json::to_value(&entry).expect("run list entry serializes"))
        .collect())
}

fn unresolved_submissions(home: &Path) -> Result<Vec<Value>, CliError> {
    let engine = ProcessEngine::open(home);
    let mut out = Vec::new();
    for row in engine.unresolved_submissions()? {
        out.push(json!({
            "source": "run",
            "run_id": row.run_id,
            "workflow": row.workflow,
            "period": row.period,
            "effect_key": row.effect_key,
            "effect_type": row.effect_type,
            "status": row.status,
            "outcome": "unknown",
            "code": row.error_code,
            "next_command": row.next_command,
            "message": row.message,
        }));
    }
    let rows = doctor::probe_outbox_unresolved(home).map_err(|problem| {
        problem
            .cli_error()
            .with_details(json!({"stage": "inspect"}))
    })?;
    for row in rows {
        out.push(json!({
            "source": "outbox",
            "service": row.service,
            "effect_key": row.effect_key,
            "attempt": row.attempt,
            "outcome": row.outcome,
            "code": row.code,
        }));
    }
    Ok(out)
}

pub(crate) fn human_line(cmd: &HomeCmd, value: &Value) -> String {
    match cmd {
        HomeCmd::Upgrade { .. } => {
            let count = |key: &str| value[key].as_array().map_or(0, Vec::len);
            let opens = match value["masterdata_error"]["error_code"].as_str() {
                None => "masterdata opens".to_string(),
                Some(code) => format!("masterdata still does not open ({code})"),
            };
            let dry_run = value["dry_run"] == true;
            let would = |action: &str| {
                value["would"].as_array().map_or(0, |items| {
                    items.iter().filter(|w| w["action"] == action).count()
                })
            };
            let (add, added, update, updated) = if dry_run {
                (
                    "would add",
                    would("create"),
                    "would update",
                    would("update"),
                )
            } else {
                ("added", count("created"), "updated", count("updated"))
            };
            let updates = if updated > 0 {
                format!(", {update} {updated}")
            } else {
                String::new()
            };
            format!(
                "{add} {added} file(s){updates}, {} already present, {} left untouched — {opens}",
                count("existed"),
                count("skipped"),
            )
        }
        HomeCmd::Migrate { .. } => {
            let runs = value["unfinished_runs"].as_array().map_or(0, Vec::len);
            let submissions = value["unresolved_submissions"]
                .as_array()
                .map_or(0, Vec::len);
            let from = &value["fiscal"]["from_version"];
            let to = &value["fiscal"]["to_version"];
            let steps = value["fiscal"]["steps"].as_array().map_or(0, Vec::len);
            let mut lines = match value["status"].as_str() {
                Some("migrated") => vec![format!(
                    "backed up the home to {} (verified) and migrated the fiscal store from v{from} to v{to} in {steps} step(s)",
                    value["backup"]["path"].as_str().unwrap_or("?")
                )],
                Some("migration_needed") if value["dry_run"] == true => vec![format!(
                    "would migrate the fiscal store from v{from} to v{to} in {steps} step(s); backup would be written to {}; {runs} unfinished run(s), {submissions} unresolved submission(s)",
                    value["backup"]["path"].as_str().unwrap_or("?")
                )],
                _ => vec![format!(
                    "fiscal store v{to} is current — no migration needed"
                )],
            };
            if value["status"] == "migration_needed" || value["dry_run"] == true {
                for run in value["unfinished_runs"].as_array().into_iter().flatten() {
                    let detail = match run["error"]["error_code"].as_str() {
                        Some(code) => format!("unreadable ({code})"),
                        None => format!(
                            "{} {} {}",
                            run["workflow"].as_str().unwrap_or("?"),
                            run["period"].as_str().unwrap_or("?"),
                            run["status"].as_str().unwrap_or("?")
                        ),
                    };
                    lines.push(format!(
                        "unfinished run {}: {detail}",
                        run["run_id"].as_str().unwrap_or("?")
                    ));
                }
                for submission in value["unresolved_submissions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    if submission["source"] == "run" {
                        lines.push(format!(
                            "unresolved submission in run {}: {} {} ({})",
                            submission["run_id"].as_str().unwrap_or("?"),
                            submission["effect_key"].as_str().unwrap_or("?"),
                            submission["outcome"].as_str().unwrap_or("?"),
                            submission["code"].as_str().unwrap_or("?"),
                        ));
                    } else {
                        lines.push(format!(
                            "unresolved submission {}/{} attempt {}: {} ({})",
                            submission["service"].as_str().unwrap_or("?"),
                            submission["effect_key"].as_str().unwrap_or("?"),
                            submission["attempt"],
                            submission["outcome"].as_str().unwrap_or("?"),
                            submission["code"].as_str().unwrap_or("?"),
                        ));
                    }
                }
            }
            lines.join("\n")
        }
    }
}
