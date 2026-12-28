//! Offline self-diagnosis. SQLite may recover only a private copy, never a home store.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use aggountant_broker::outbox::{Outbox, OUTBOX_SCHEMA_VERSION};
use aggountant_broker::{tulorekisteri as ir, vero_filing as vero};
use aggountant_ledger::{
    artifact_blob_path, fiscal_path, pii_path, FiscalInspection, Ledger, SealedAttachmentReference,
    FISCAL_STORE_SCHEMA_VERSION, PII_STORE_SCHEMA_VERSION,
};
use aggountant_model::{Hash, Instant};
use aggountant_process::{ProcessEngine, RunDiagnostics};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::{json, Value};

use super::{
    config_path, environment_path, home_has_reference_data, home_is_initialized, read_config,
    resolve_home, skill, tulorekisteri, vero_fi, Cli, CliError, ResolvedHome,
};

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Ok,
    Warn,
    Fail,
    Skipped,
}

#[derive(Serialize)]
struct Check {
    id: &'static str,
    status: Status,
    message: String,
    fix_suggestion: Option<&'static str>,
}

impl Check {
    fn ok(id: &'static str, message: impl Into<String>) -> Self {
        Self {
            id,
            status: Status::Ok,
            message: message.into(),
            fix_suggestion: None,
        }
    }

    fn problem(
        id: &'static str,
        status: Status,
        message: impl Into<String>,
        fix: &'static str,
    ) -> Self {
        Self {
            id,
            status,
            message: message.into(),
            fix_suggestion: Some(fix),
        }
    }

    fn skipped(id: &'static str, prerequisite: &'static str) -> Self {
        Self {
            id,
            status: Status::Skipped,
            message: format!("Not checked because {prerequisite} did not pass."),
            fix_suggestion: None,
        }
    }
}

struct Context<'a> {
    home: Option<&'a Path>,
    fiscal: Option<Inspection<FiscalInspection>>,
    runs: Option<RunDiagnostics>,
    runs_listing_failed: bool,
}

// Order only matters where one check hands a read-only result to a later check.
const CHECKS_BEFORE_VOUCHER_CHAIN: &[fn(&mut Context<'_>) -> Check] =
    &[fiscal_store, pii_store, outbox_store, artifacts];
const CHECKS_AFTER_VOUCHER_CHAIN: &[fn(&mut Context<'_>) -> Check] =
    &[chart, runs, filings, vero_profile, incomes_profile];

pub(super) fn run(cli: &Cli, skill_target: Option<&Path>) -> Result<Value, CliError> {
    if let Some(target) = skill_target {
        skill::validate_target(target, "--skill-target")?;
    }
    let (home, resolution) = resolve(cli);
    let mut checks = vec![resolution, skills(skill_target)];
    // Recognize a company home by its reference data even if the fiscal file
    // is missing. Otherwise a lost database would also hide the Run journals.
    let company = home
        .as_ref()
        .map(|home| home.value.as_path())
        .filter(|home| home_has_reference_data(home));
    checks.push(match home.as_ref() {
        Some(_) if company.is_some_and(home_is_initialized) => Check::ok("home.initialized", "Company home is initialized."),
        Some(_) if company.is_some() => Check::problem("home.initialized", Status::Fail, "Company home is incomplete or inaccessible.",
            "See store.fiscal for the database diagnosis; do not initialize over existing books."),
        Some(_) => Check::problem("home.initialized", Status::Fail, "No initialized company home at the selected location.",
            "Point --home at the existing books; use `aggountant init` only for a new company home."),
        None => Check::skipped("home.initialized", "home.resolution"),
    });
    let mut ctx = Context {
        home: company,
        fiscal: None,
        runs: None,
        runs_listing_failed: false,
    };
    for check in CHECKS_BEFORE_VOUCHER_CHAIN {
        checks.push(check(&mut ctx));
    }
    // Read the attachment references from the fiscal snapshot before the chain
    // check consumes it on failure; runs must keep seeing no books when the
    // chain does not verify.
    let (artifact_check, artifact_details) = referenced_artifacts(&ctx);
    checks.push(voucher_chain(&mut ctx));
    checks.push(artifact_check);
    checks.extend(
        CHECKS_AFTER_VOUCHER_CHAIN
            .iter()
            .map(|check| check(&mut ctx)),
    );
    let count = |status| checks.iter().filter(|check| check.status == status).count();
    Ok(json!({
        "schema_version": 1,
        "summary": {
            "ok": count(Status::Ok), "warn": count(Status::Warn),
            "fail": count(Status::Fail), "skipped": count(Status::Skipped),
        },
        "checks": checks,
        "artifact_references": artifact_details,
    }))
}

fn resolve(cli: &Cli) -> (Option<ResolvedHome>, Check) {
    const ID: &str = "home.resolution";
    match resolve_home(cli) {
        Ok(home) => {
            let reason = match home.source {
                "flag" => "--home",
                "env" => "$AGGOUNTANT_HOME",
                "file" => "the `home` key in the platform configuration",
                "discovered" => "the nearest .aggountant marker",
                _ => "the ./accounting fallback",
            };
            // The selected location is the one requested path. Do not echo the
            // platform or credential paths, and hide the user's home prefix.
            let path = std::path::absolute(&home.value).unwrap_or_else(|_| home.value.clone());
            let show = environment_path("HOME")
                .filter(|root| root.is_absolute())
                .and_then(|root| path.strip_prefix(root).ok())
                .map_or_else(|| path.clone(), |relative| Path::new("~").join(relative));
            let check = Check::ok(
                ID,
                format!(
                    "Home: {} (selected by {reason}).",
                    show.display().to_string().escape_debug()
                ),
            );
            (Some(home), check)
        }
        Err(error) => (
            None,
            Check::problem(
                ID,
                Status::Fail,
                format!("Could not resolve a company home ({}).", error.code),
                "Check `aggountant config show` locally or pass --home explicitly.",
            ),
        ),
    }
}

fn skills(target: Option<&Path>) -> Check {
    const ID: &str = "skill.sync";
    let (targets, location, refresh) = match target {
        Some(target) => (
            Ok(vec![target.to_path_buf()]),
            "the explicit installation target",
            "Use `aggountant skill install --target <DIR>` to refresh this installation.",
        ),
        None => (
            skill::default_targets(),
            "the default installation target",
            "Use `aggountant skill install` to refresh this installation.",
        ),
    };
    match targets.and_then(|targets| {
        for target in &targets {
            skill::validate_target(target, "--skill-target")?;
        }
        skill::installed_drift(&targets)
    }) {
        Ok(None) => Check::problem(
            ID,
            Status::Warn,
            format!("No installed aggountant skills found at {location}; other locations were not checked."),
            "Use `aggountant doctor --skill-target <DIR>` to check another installation.",
        ),
        Ok(Some(drift)) if drift.is_empty() => Check::ok(
            ID,
            format!("No drift in installed aggountant skills at {location}."),
        ),
        Ok(Some(drift)) => Check::problem(
            ID,
            Status::Warn,
            format!("Bundled skills at {location} missing files or differing from this binary: {}.", drift.join(", ")),
            refresh,
        ),
        Err(_) => Check::problem(
            ID,
            Status::Warn,
            format!("Could not inspect {location}; other locations were not checked."),
            "Check the directory or pass the installation directory with --skill-target.",
        ),
    }
}

fn fiscal_store(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "store.fiscal";
    let Some(home) = ctx.home else {
        return Check::skipped(ID, "home.initialized");
    };
    let snapshot = database(
        home,
        &fiscal_path(home),
        FISCAL_STORE_SCHEMA_VERSION,
        FiscalInspection::from_connection,
    );
    match snapshot {
        Ok(Some(fiscal)) => {
            ctx.fiscal = Some(fiscal);
            schema_ok(ID, FISCAL_STORE_SCHEMA_VERSION)
        }
        Ok(None) => Check::problem(
            ID,
            Status::Fail,
            "Fiscal database is missing.",
            "Find the original home or restore a verified backup.",
        ),
        Err(problem) => problem.check(ID, FISCAL_STORE_SCHEMA_VERSION),
    }
}

fn pii_store(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "store.pii";
    let Some(home) = ctx.home else {
        return Check::skipped(ID, "home.initialized");
    };
    match database(home, &pii_path(home), PII_STORE_SCHEMA_VERSION, |conn| Ledger::check_pii_snapshot(&conn)) {
        Ok(Some(_)) => schema_ok(ID, PII_STORE_SCHEMA_VERSION),
        Ok(None) => Check::problem(ID, Status::Warn, "Personal-data store is absent.",
            "If the home held employee or claimant data, check the backup before opening the home with another command."),
        Err(problem) => problem.check(ID, PII_STORE_SCHEMA_VERSION),
    }
}

fn outbox_store(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "store.outbox";
    let Some(home) = ctx.home else {
        return Check::skipped(ID, "home.initialized");
    };
    match database(home, &Outbox::path(home), OUTBOX_SCHEMA_VERSION, |conn| {
        Outbox::check_snapshot(&conn)
    }) {
        Ok(Some(_)) => schema_ok(ID, OUTBOX_SCHEMA_VERSION),
        Ok(None) => Check::ok(ID, "No delivery outbox present; it is created when needed."),
        Err(problem) => problem.check(ID, OUTBOX_SCHEMA_VERSION),
    }
}

fn artifacts(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "store.artifacts";
    let Some(home) = ctx.home else {
        return Check::skipped(ID, "home.initialized");
    };
    match fs::read_dir(home.join("artifacts")) {
        Ok(_) => Check::ok(ID, "Artifact directory opens."),
        Err(error) if error.kind() == ErrorKind::NotFound => Check::problem(
            ID,
            Status::Warn,
            "Artifact directory is absent.",
            "If the home held attachments, find or restore the artifact files before continuing.",
        ),
        Err(_) => Check::problem(
            ID,
            Status::Fail,
            "Artifact directory could not be opened.",
            "Check local file access or restore from a verified backup.",
        ),
    }
}

fn voucher_chain(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "ledger.voucher_chain";
    let Some(fiscal) = ctx.fiscal.take() else {
        return Check::skipped(ID, "store.fiscal");
    };
    match fiscal.value.verify() {
        Ok(report) => {
            ctx.fiscal = Some(fiscal);
            Check::ok(ID, format!("Voucher chain verifies ({} vouchers).", report.voucher_count))
        }
        Err(error) => Check::problem(ID, Status::Fail, format!("Voucher verification failed ({}).", error.error_code()),
            "Stop bookkeeping in this home; preserve it and check a known-good backup. Never edit sealed vouchers."),
    }
}

#[derive(Clone, Copy)]
enum BlobState {
    Present,
    Missing,
    Unjudged(&'static str),
}

fn blob_state(path: &Path) -> BlobState {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => BlobState::Present,
        Ok(_) => BlobState::Unjudged("blob path is not a regular file"),
        Err(error) if error.kind() == ErrorKind::NotFound => BlobState::Missing,
        Err(_) => BlobState::Unjudged("blob file could not be checked"),
    }
}

fn empty_artifact_references() -> Value {
    json!({
        "referenced_files": 0,
        "present_files": 0,
        "missing_files": 0,
        "affected_vouchers": [],
        "unjudged": [],
    })
}

fn referenced_artifacts(ctx: &Context<'_>) -> (Check, Value) {
    const ID: &str = "ledger.artifact_references";
    let Some(home) = ctx.home else {
        return (
            Check::skipped(ID, "home.initialized"),
            empty_artifact_references(),
        );
    };
    let Some(fiscal) = ctx.fiscal.as_ref() else {
        return (
            Check::skipped(ID, "store.fiscal"),
            empty_artifact_references(),
        );
    };
    let references = match fiscal.value.attachment_references() {
        Ok(references) => references,
        Err(error) => {
            return (
                Check::problem(
                    ID,
                    Status::Fail,
                    format!("Attachment references could not be read ({}).", error.error_code()),
                    "Wait for commands using this home to finish, then rerun doctor; if it still fails, inspect a verified backup.",
                ),
                empty_artifact_references(),
            )
        }
    };
    let mut states: BTreeMap<Hash, BlobState> = BTreeMap::new();
    let mut affected_vouchers: BTreeSet<u64> = BTreeSet::new();
    let mut unjudged: Vec<(u64, &'static str)> = Vec::new();
    for reference in references {
        match reference.reference {
            SealedAttachmentReference::Hash(hash) => {
                let state = *states
                    .entry(hash)
                    .or_insert_with(|| blob_state(&artifact_blob_path(home, &hash)));
                match state {
                    BlobState::Present => {}
                    BlobState::Missing => {
                        affected_vouchers.insert(reference.voucher_number);
                    }
                    BlobState::Unjudged(reason) => {
                        unjudged.push((reference.voucher_number, reason));
                    }
                }
            }
            SealedAttachmentReference::Unjudged(reason) => {
                unjudged.push((reference.voucher_number, reason));
            }
        }
    }
    unjudged.sort();
    let referenced_files = states.len();
    let present_files = states
        .values()
        .filter(|state| matches!(state, BlobState::Present))
        .count();
    let missing_files = states
        .values()
        .filter(|state| matches!(state, BlobState::Missing))
        .count();
    let affected_vouchers: Vec<u64> = affected_vouchers.into_iter().collect();
    let unjudged_json: Vec<Value> = unjudged
        .iter()
        .map(|(number, reason)| json!({"voucher_number": number, "reason": reason}))
        .collect();
    let fix = "Restore the missing files from a complete backup copy or the original home; keep sealed vouchers unchanged. For a reference that could not be judged, check the home with the binary that wrote it.";

    let mut parts = Vec::new();
    if missing_files > 0 {
        parts.push(format!(
            "{missing_files} of {referenced_files} attachment {} referenced by sealed vouchers {} missing ({} {} affected).",
            if referenced_files == 1 { "file" } else { "files" },
            if missing_files == 1 { "is" } else { "are" },
            affected_vouchers.len(),
            if affected_vouchers.len() == 1 { "voucher" } else { "vouchers" },
        ));
    }
    if !unjudged.is_empty() {
        let named = unjudged
            .iter()
            .take(5)
            .map(|(number, reason)| format!("voucher #{number}: {reason}"))
            .collect::<Vec<_>>()
            .join("; ");
        let more = if unjudged.len() > 5 {
            format!("; and {} more", unjudged.len() - 5)
        } else {
            String::new()
        };
        parts.push(format!(
            "{} attachment {} could not be judged ({named}{more}).",
            unjudged.len(),
            if unjudged.len() == 1 {
                "reference"
            } else {
                "references"
            },
        ));
    }
    let check = if parts.is_empty() {
        if referenced_files == 0 {
            Check::ok(ID, "No sealed voucher references an attachment file.")
        } else {
            Check::ok(
                ID,
                format!(
                    "All {referenced_files} attachment {} referenced by sealed vouchers {} present.",
                    if referenced_files == 1 { "file" } else { "files" },
                    if referenced_files == 1 { "is" } else { "are" },
                ),
            )
        }
    } else {
        if !affected_vouchers.is_empty() {
            parts.push("Affected voucher numbers are listed in `aggountant doctor --json`.".into());
        }
        Check::problem(ID, Status::Fail, parts.join(" "), fix)
    };
    let details = json!({
        "referenced_files": referenced_files,
        "present_files": present_files,
        "missing_files": missing_files,
        "affected_vouchers": affected_vouchers,
        "unjudged": unjudged_json,
    });
    (check, details)
}

fn chart(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "ledger.chart_vat_roles";
    let Some(home) = ctx.home else {
        return Check::skipped(ID, "home.initialized");
    };
    // Without a readable fiscal store the selection cannot be compared with the
    // fiscal years and sealed vouchers; store.fiscal has then already failed.
    let checked = Ledger::check_masterdata(home).and_then(|()| match &ctx.fiscal {
        Some(fiscal) => fiscal.value.verify_chart_selection(home),
        None => Ok(()),
    });
    match checked {
        Ok(()) => Check::ok(ID, "Active chart and VAT roles validated."),
        Err(error) => Check::problem(ID, Status::Fail, format!("Active chart or VAT roles could not be loaded ({}).", error.error_code()),
            "Run `aggountant home upgrade --dry-run` to check for bundled additions; otherwise inspect the chart against a verified backup."),
    }
}

fn runs(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "process.open_runs";
    let Some(home) = ctx.home else {
        return Check::skipped(ID, "home.initialized");
    };
    match ProcessEngine::open(home)
        .run_diagnostics(ctx.fiscal.as_ref().map(|snapshot| &snapshot.value))
    {
        Ok(diagnostics) => {
            let check = if diagnostics.unreadable > 0 {
                Check::problem(ID, Status::Fail, format!("{} unfinished runs; {} unreadable run journals.", diagnostics.open, diagnostics.unreadable),
                    "Run `aggountant run list --open` locally to identify the unreadable journals. Keep them as evidence: if a filing may have been sent, check OmaVero and resolve its outcome first or restore the journal; if none was sent, move the directory out of `process/runs` (for example to a backup outside the company home), then run doctor again. Restore a corrupt journal's home from a verified backup." )
            } else if diagnostics.open > 0 {
                Check::problem(
                    ID,
                    Status::Warn,
                    format!("{} unfinished runs.", diagnostics.open),
                    "Run `aggountant run list --open` to see which runs need attention.",
                )
            } else {
                Check::ok(ID, "No unfinished runs.")
            };
            ctx.runs = Some(diagnostics);
            check
        }
        Err(_) => {
            ctx.runs_listing_failed = true;
            Check::problem(
                ID,
                Status::Fail,
                "Run journals could not be listed.",
                "Check access to the process store and run `aggountant run list --open` locally; its error names the entry that could not be read.",
            )
        }
    }
}

fn filings(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "process.unknown_filings";
    const NEXT: &str = "Do not resend. Use `aggountant run list` and `aggountant run show` locally to identify the filing and find its status or reconciliation command.";
    let Some(runs) = ctx.runs.as_ref() else {
        if ctx.runs_listing_failed {
            return Check::problem(
                ID,
                Status::Fail,
                "Filing outcomes are unverified because the run journals could not be listed.",
                "Do not resend. Use `aggountant run list --open` locally to identify the unreadable entry, then restore access or keep the entry as evidence and move it before checking again.",
            );
        }
        return Check::skipped(ID, "process.open_runs");
    };
    let fiscal_note = if runs.filings_need_fiscal {
        " The books could not be consulted to settle the VAT outcome."
    } else {
        ""
    };
    if runs.unclassified_filings > 0 {
        Check::problem(
            ID,
            Status::Fail,
            format!(
                "{} filing effects could not be classified; {} have an unknown outcome.{fiscal_note}",
                runs.unclassified_filings, runs.unknown_filings
            ),
            NEXT,
        )
    } else if runs.unknown_filings > 0 {
        Check::problem(
            ID,
            Status::Warn,
            format!(
                "At least {} filing effects have an unknown outcome in the local records.{fiscal_note}",
                runs.unknown_filings
            ),
            NEXT,
        )
    } else if runs.unreadable > 0 {
        Check::skipped(ID, "process.open_runs")
    } else if runs.filings_need_fiscal {
        Check::skipped(ID, "ledger.voucher_chain")
    } else {
        Check::ok(ID, "Local records show no filing outcomes in doubt.")
    }
}

fn vero_profile(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "authority.vero_fi";
    const NEXT: &str =
        "Run `aggountant vero-fi status` locally to diagnose the profile and credentials.";
    let Some(home) = ctx.home else {
        return Check::skipped(ID, "home.initialized");
    };
    let profile = match vero::load_vero_profile(home) {
        Ok(Some(profile)) if profile.mode == vero::VeroFilingMode::Production => profile,
        Ok(_) => {
            return Check::ok(
                ID,
                "Direct Vero.fi filing is not configured or is disabled.",
            )
        }
        Err(_) => {
            return Check::problem(
                ID,
                Status::Fail,
                "Vero.fi filing profile is unreadable or invalid.",
                NEXT,
            )
        }
    };
    let credential = config_path()
        .and_then(|path| read_config(&path))
        .and_then(|config| vero_fi::resolve_credential_path(&config, None));
    let Ok(credential) = credential else {
        return Check::problem(
            ID,
            Status::Fail,
            "Vero.fi credential configuration could not be resolved.",
            NEXT,
        );
    };
    let result = vero::evaluate_vero_readiness(
        home,
        Ok(profile),
        credential.value.as_deref(),
        vero::VeroReadinessPurpose::ProductionFiling,
        Instant::now(),
    );
    readiness(
        ID,
        result.blockers.iter().map(|issue| issue.code),
        result.warnings.iter().map(|issue| issue.code),
        NEXT,
    )
}

fn incomes_profile(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "authority.tulorekisteri";
    const NEXT: &str =
        "Run `aggountant tulorekisteri status` locally to diagnose the profile and credentials.";
    let Some(home) = ctx.home else {
        return Check::skipped(ID, "home.initialized");
    };
    let profile = match ir::load_wage_profile(home) {
        Ok(Some(profile)) if profile.mode == "production" => profile,
        Ok(_) => {
            return Check::ok(
                ID,
                "Direct Incomes Register filing is not configured or is disabled.",
            )
        }
        Err(_) => {
            return Check::problem(
                ID,
                Status::Fail,
                "Incomes Register filing profile is unreadable or invalid.",
                NEXT,
            )
        }
    };
    let Ok(credential) = tulorekisteri::credential_path(Some(&profile)) else {
        return Check::problem(
            ID,
            Status::Fail,
            "Incomes Register credential configuration could not be resolved.",
            NEXT,
        );
    };
    let result = ir::evaluate_readiness(
        home,
        Ok(Some(profile)),
        credential.as_deref(),
        Instant::now(),
    );
    readiness(
        ID,
        result.blockers.iter().map(|issue| issue.code),
        std::iter::empty(),
        NEXT,
    )
}

fn readiness(
    id: &'static str,
    blockers: impl Iterator<Item = &'static str>,
    warnings: impl Iterator<Item = &'static str>,
    next: &'static str,
) -> Check {
    // Only the evaluator's fixed codes are safe to print; not its paths,
    // certificate metadata, messages, credentials, or company/contact fields.
    let blockers = blockers.collect::<Vec<_>>();
    let warnings = warnings.collect::<Vec<_>>();
    if !blockers.is_empty() {
        Check::problem(
            id,
            Status::Fail,
            format!(
                "Direct filing is not locally ready ({}).",
                blockers.join(", ")
            ),
            next,
        )
    } else if !warnings.is_empty() {
        Check::problem(
            id,
            Status::Warn,
            format!(
                "Direct filing is locally ready with warnings ({}).",
                warnings.join(", ")
            ),
            next,
        )
    } else {
        Check::ok(
            id,
            "Direct filing profile and credentials passed local readiness checks.",
        )
    }
}

fn schema_ok(id: &'static str, expected: i32) -> Check {
    Check::ok(
        id,
        format!("SQLite database opens; schema version {expected} matches this binary."),
    )
}

enum DatabaseProblem {
    Unreadable,
    SnapshotUnavailable,
    Changed,
    UnsupportedJournal,
    InvalidWalHeader,
    Schema(i32),
}

impl DatabaseProblem {
    fn check(&self, id: &'static str, expected: i32) -> Check {
        let (message, fix) = match *self {
            Self::Unreadable => ("SQLite database is unreadable or failed its integrity check.".into(),
                "Wait for commands using this home to finish and rerun doctor. If it still fails, check local file access and inspect a verified backup."),
            Self::SnapshotUnavailable => ("Could not make a private SQLite snapshot outside the company home.".into(),
                "Check read access, free space and that the system temporary directory is writable and outside the home; then rerun doctor."),
            Self::Changed => ("SQLite files changed during inspection; the store was not checked.".into(),
                "Wait for commands using this home to finish, then rerun doctor."),
            Self::UnsupportedJournal => ("SQLite side files could not be safely interpreted as a journal for a single store.".into(),
                "Keep the database and journal files together. Rerun doctor with the home idle; if it still fails, inspect a verified backup."),
            Self::InvalidWalHeader => ("SQLite WAL has an incomplete or invalid header; the store was not checked.".into(),
                "Keep the WAL with the database. Rerun doctor with the home idle; if it still fails, inspect a verified backup."),
            Self::Schema(actual) => (format!("SQLite schema version {actual} does not match this binary (expects {expected})."),
                if (1..expected).contains(&actual) {
                    "Back up the home before opening it with a normal command (for example `aggountant voucher verify`) to apply supported migrations."
                } else {
                    "Use the binary that supports this schema or consult a supported migration path. Do not edit the database version."
                }),
        };
        Check::problem(id, Status::Fail, message, fix)
    }
}

struct Inspection<T> {
    // Drop the reader before removing the private copy it may still be using.
    value: T,
    _copy: Option<tempfile::TempDir>,
}

#[derive(PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    unix: (u64, u64, i64, i64),
}

fn file_stamp(path: &Path) -> Result<Option<FileStamp>, DatabaseProblem> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        _ => return Err(DatabaseProblem::Unreadable),
    };
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt as _;
    Ok(Some(FileStamp {
        len: meta.len(),
        modified: meta.modified().map_err(|_| DatabaseProblem::Unreadable)?,
        #[cfg(unix)]
        unix: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
    }))
}

fn side_path(path: &Path, suffix: &str) -> PathBuf {
    let mut side = path.as_os_str().to_os_string();
    side.push(suffix);
    side.into()
}

fn database<T, E>(
    home: &Path,
    path: &Path,
    expected: i32,
    inspect: impl FnOnce(Connection) -> Result<T, E>,
) -> Result<Option<Inspection<T>>, DatabaseProblem> {
    let wal = side_path(path, "-wal");
    let journal = side_path(path, "-journal");
    // SHM is only an index. SQLite can rebuild it from the copied WAL.
    let stamps = || Ok([file_stamp(path)?, file_stamp(&wal)?, file_stamp(&journal)?]);
    let before = stamps()?;
    let has_wal = before[1].as_ref().is_some_and(|wal| wal.len != 0);
    let has_journal = before[2].is_some();
    if before[0].is_none() {
        return if has_wal || has_journal {
            Err(DatabaseProblem::Unreadable)
        } else {
            Ok(None)
        };
    }
    // The operator must keep the home idle. This detects incidental changes,
    // not a transactionally consistent backup in the presence of writers.
    let unchanged = || match stamps() {
        Ok(after) if after == before => Ok(()),
        _ => Err(DatabaseProblem::Changed),
    };
    let copy = if has_wal || has_journal {
        if has_wal && has_journal {
            return Err(DatabaseProblem::UnsupportedJournal);
        }
        let copy = private_copy_dir(home)?;
        let db = copy.path().join("snapshot.sqlite");
        copy_file(path, &db)?;
        if has_wal {
            let wal_copy = side_path(&db, "-wal");
            copy_file(&wal, &wal_copy)?;
            check_wal_header(&wal_copy)?;
        }
        if has_journal {
            let journal_copy = side_path(&db, "-journal");
            copy_file(&journal, &journal_copy)?;
            if references_super_journal(&journal_copy)
                .map_err(|_| DatabaseProblem::SnapshotUnavailable)?
            {
                return Err(DatabaseProblem::UnsupportedJournal);
            }
        }
        unchanged()?;
        Some(copy)
    } else {
        None
    };
    let conn = match &copy {
        Some(copy) => open_copy(&copy.path().join("snapshot.sqlite"), has_journal)?,
        // READ_ONLY alone can touch side files. No pages are missing from the
        // main DB when there is no rollback journal or nonempty WAL.
        None => immutable_connection(path)?,
    };
    let result = check_schema(&conn, expected, has_wal)
        .and_then(|()| inspect(conn).map_err(|_| DatabaseProblem::Unreadable));
    unchanged()?;
    Ok(Some(Inspection {
        value: result?,
        _copy: copy,
    }))
}

fn open_copy(path: &Path, recover_rollback: bool) -> Result<Connection, DatabaseProblem> {
    if recover_rollback {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|_| DatabaseProblem::Unreadable)?;
        // Reading the header takes SQLite's read lock, which triggers any hot
        // rollback recovery. Inspection itself still requires a read-only handle.
        conn.pragma_query_value(None, "schema_version", |row| row.get::<_, i32>(0))
            .map_err(|_| DatabaseProblem::Unreadable)?;
        conn.close().map_err(|_| DatabaseProblem::Unreadable)?;
    }
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| DatabaseProblem::Unreadable)
}

fn private_copy_dir(home: &Path) -> Result<tempfile::TempDir, DatabaseProblem> {
    let home = fs::canonicalize(home).map_err(|_| DatabaseProblem::SnapshotUnavailable)?;
    let parent =
        fs::canonicalize(std::env::temp_dir()).map_err(|_| DatabaseProblem::SnapshotUnavailable)?;
    if parent.starts_with(home) {
        return Err(DatabaseProblem::SnapshotUnavailable);
    }
    let mut builder = tempfile::Builder::new();
    builder.prefix("aggountant-doctor-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder
        .tempdir_in(parent)
        .map_err(|_| DatabaseProblem::SnapshotUnavailable)
}

fn copy_file(source: &Path, dest: &Path) -> Result<(), DatabaseProblem> {
    // Do not preserve source permissions: even a read-only home can be copied
    // and recovered, and access to the copy is confined to the private dir.
    (|| {
        io::copy(
            &mut fs::File::open(source)?,
            &mut fs::File::create_new(dest)?,
        )
    })()
    .map(|_| ())
    .map_err(|_| DatabaseProblem::SnapshotUnavailable)
}

fn check_wal_header(path: &Path) -> Result<(), DatabaseProblem> {
    // SQLite can silently ignore an unrecognizable WAL header and read the
    // older main file. Check just the header (SQLite fileformat §4.1–4.2);
    // let SQLite decide which frames belong to complete transactions.
    let mut header = [0; 32];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|error| match error.kind() {
            ErrorKind::UnexpectedEof => DatabaseProblem::InvalidWalHeader,
            _ => DatabaseProblem::SnapshotUnavailable,
        })?;
    let be_word = |offset| u32::from_be_bytes(header[offset..offset + 4].try_into().unwrap());
    let word = match be_word(0) {
        0x377f_0682 => u32::from_le_bytes,
        0x377f_0683 => u32::from_be_bytes,
        _ => return Err(DatabaseProblem::InvalidWalHeader),
    };
    let size = be_word(8);
    if !(512..=65_536).contains(&size) || !size.is_power_of_two() {
        return Err(DatabaseProblem::InvalidWalHeader);
    }
    let (mut s0, mut s1) = (0_u32, 0_u32);
    for &[a, b, c, d, e, f, g, h] in header[..24].as_chunks::<8>().0 {
        s0 = s0.wrapping_add(word([a, b, c, d])).wrapping_add(s1);
        s1 = s1.wrapping_add(word([e, f, g, h])).wrapping_add(s0);
    }
    if (s0, s1) != (be_word(24), be_word(28)) {
        return Err(DatabaseProblem::InvalidWalHeader);
    }
    Ok(())
}

fn references_super_journal(path: &Path) -> io::Result<bool> {
    // SQLite's rollback format ends with this magic when the journal has a
    // super-journal pathname. Recovery must not follow it out of the copy.
    // aggountant's stores never transact across ATTACHed databases.
    const MAGIC: [u8; 8] = [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7];
    let mut file = fs::File::open(path)?;
    if file.metadata()?.len() < MAGIC.len() as u64 {
        return Ok(false);
    }
    file.seek(SeekFrom::End(-8))?;
    let mut footer = [0; 8];
    file.read_exact(&mut footer)?;
    Ok(footer == MAGIC)
}

fn immutable_connection(path: &Path) -> Result<Connection, DatabaseProblem> {
    let path = fs::canonicalize(path).map_err(|_| DatabaseProblem::Unreadable)?;
    let mut uri = "file:".to_string();
    for &byte in path.as_os_str().as_encoded_bytes() {
        match byte {
            b'/' | b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'_' | b'-' => {
                uri.push(char::from(byte))
            }
            _ => write!(uri, "%{byte:02X}").expect("writing to String"),
        }
    }
    uri.push_str("?immutable=1");
    Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(|_| DatabaseProblem::Unreadable)
}

fn check_schema(conn: &Connection, expected: i32, has_wal: bool) -> Result<(), DatabaseProblem> {
    // A diagnostic query may sort; keep SQLite's temporary state off disk too.
    conn.pragma_update(None, "temp_store", "MEMORY")
        .map_err(|_| DatabaseProblem::Unreadable)?;
    if has_wal {
        let mode: String = conn
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .map_err(|_| DatabaseProblem::Unreadable)?;
        if mode != "wal" {
            return Err(DatabaseProblem::UnsupportedJournal);
        }
    }
    let actual: i32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|_| DatabaseProblem::Unreadable)?;
    if actual != expected {
        return Err(DatabaseProblem::Schema(actual));
    }
    let integrity: String = conn
        .pragma_query_value(None, "quick_check", |row| row.get(0))
        .map_err(|_| DatabaseProblem::Unreadable)?;
    if integrity != "ok" {
        return Err(DatabaseProblem::Unreadable);
    }
    Ok(())
}

pub(super) fn failed(value: &Value) -> bool {
    value["summary"]["fail"]
        .as_u64()
        .expect("doctor fail count")
        > 0
}

pub(super) fn human(value: &Value) -> String {
    let mut text = String::new();
    let checks = value["checks"].as_array().expect("doctor checks");
    for status in ["fail", "warn", "skipped", "ok"] {
        for check in checks.iter().filter(|check| check["status"] == status) {
            let id = check["id"].as_str().expect("check id");
            let message = check["message"].as_str().expect("check message");
            write!(text, "{} {id}: {message}", status.to_ascii_uppercase())
                .expect("writing to String");
            if let Some(fix) = check["fix_suggestion"].as_str() {
                write!(text, " {fix}").expect("writing to String");
            }
            text.push('\n');
        }
    }
    let summary = &value["summary"];
    write!(
        text,
        "summary: {} ok, {} warn, {} fail, {} skipped",
        summary["ok"], summary["warn"], summary["fail"], summary["skipped"]
    )
    .expect("writing to String");
    text
}
