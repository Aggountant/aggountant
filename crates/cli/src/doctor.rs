//! Offline self-diagnosis. Never call an opener that creates, recovers or migrates a store.

use std::fmt::Write as _;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use aggountant_broker::outbox::{Outbox, OUTBOX_SCHEMA_VERSION};
use aggountant_broker::{tulorekisteri as ir, vero_filing as vero};
use aggountant_ledger::{
    fiscal_path, pii_path, FiscalInspection, Ledger, FISCAL_STORE_SCHEMA_VERSION,
    PII_STORE_SCHEMA_VERSION,
};
use aggountant_model::Instant;
use aggountant_process::{ProcessEngine, RunDiagnostics};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::{json, Value};

use super::{
    config_path, environment_path, home_is_initialized, read_config, resolve_home, skill,
    tulorekisteri, vero_fi, Cli, ResolvedHome,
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
    fiscal: Option<FiscalInspection>,
    runs: Option<RunDiagnostics>,
}

// Order only matters where one check hands a read-only result to a later check.
const HOME_CHECKS: &[fn(&mut Context<'_>) -> Check] = &[
    fiscal_store,
    pii_store,
    outbox_store,
    artifacts,
    voucher_chain,
    chart,
    runs,
    filings,
    vero_profile,
    incomes_profile,
];

pub(super) fn run(cli: &Cli) -> Value {
    let (home, resolution) = resolve(cli);
    let mut checks = vec![resolution, skills()];
    // Keep the candidate path separate from the proof that this is a company home.
    let initialized = home
        .as_ref()
        .map(|home| home.value.as_path())
        .filter(|home| home_is_initialized(home));
    checks.push(match home.as_ref() {
        Some(_) if initialized.is_some() => Check::ok("home.initialized", "Company home is initialized."),
        Some(_) => Check::problem("home.initialized", Status::Fail, "No initialized company home at the selected location.",
            "Point --home at the existing books; use `aggountant init` only for a new company home."),
        None => Check::skipped("home.initialized", "home.resolution"),
    });
    let mut ctx = Context {
        home: initialized,
        fiscal: None,
        runs: None,
    };
    checks.extend(HOME_CHECKS.iter().map(|check| check(&mut ctx)));
    let count = |status| checks.iter().filter(|check| check.status == status).count();
    json!({
        "schema_version": 1,
        "summary": {"ok": count(Status::Ok), "warn": count(Status::Warn), "fail": count(Status::Fail)},
        "checks": checks,
    })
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

fn skills() -> Check {
    const ID: &str = "skill.sync";
    match skill::installed_drift() {
        Ok(drift) if drift.is_empty() => Check::ok(
            ID,
            "No drift in bundled skills at the default installation target.",
        ),
        Ok(drift) => Check::problem(
            ID,
            Status::Warn,
            format!(
                "Bundled skills missing files or differing from this binary: {}.",
                drift.join(", ")
            ),
            "Run `aggountant skill install` to refresh the default installation.",
        ),
        Err(_) => Check::problem(
            ID,
            Status::Warn,
            "The default skill installation target could not be resolved.",
            "Set a valid user home or check the installation at your explicit skill target.",
        ),
    }
}

fn fiscal_store(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "store.fiscal";
    let Some(home) = ctx.home else {
        return Check::skipped(ID, "home.initialized");
    };
    let snapshot = database(&fiscal_path(home), FISCAL_STORE_SCHEMA_VERSION).and_then(|conn| {
        conn.map(FiscalInspection::from_connection)
            .transpose()
            .map_err(|_| DatabaseProblem::Unreadable)
    });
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
    match database(&pii_path(home), PII_STORE_SCHEMA_VERSION) {
        Ok(Some(conn)) if Ledger::check_pii_snapshot(&conn).is_ok() => schema_ok(ID, PII_STORE_SCHEMA_VERSION),
        Ok(Some(_)) => DatabaseProblem::Unreadable.check(ID, PII_STORE_SCHEMA_VERSION),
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
    match database(&Outbox::path(home), OUTBOX_SCHEMA_VERSION) {
        Ok(Some(conn)) if Outbox::check_snapshot(&conn).is_ok() => {
            schema_ok(ID, OUTBOX_SCHEMA_VERSION)
        }
        Ok(Some(_)) => DatabaseProblem::Unreadable.check(ID, OUTBOX_SCHEMA_VERSION),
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
    match fiscal.verify() {
        Ok(report) => {
            ctx.fiscal = Some(fiscal);
            Check::ok(ID, format!("Voucher chain verifies ({} vouchers).", report.voucher_count))
        }
        Err(error) => Check::problem(ID, Status::Fail, format!("Voucher verification failed ({}).", error.error_code()),
            "Stop bookkeeping in this home; preserve it and check a known-good backup. Never edit sealed vouchers."),
    }
}

fn chart(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "ledger.chart_vat_roles";
    let Some(home) = ctx.home else {
        return Check::skipped(ID, "home.initialized");
    };
    match Ledger::check_masterdata(home) {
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
    match ProcessEngine::open(home).run_diagnostics(ctx.fiscal.as_ref()) {
        Ok(diagnostics) => {
            let check = if diagnostics.unreadable > 0 {
                Check::problem(ID, Status::Fail, format!("{} unfinished Runs; {} unreadable Run journals.", diagnostics.open, diagnostics.unreadable),
                    "Run `aggountant run list --open` locally to identify the journals; preserve and inspect them before continuing." )
            } else if diagnostics.open > 0 {
                Check::problem(
                    ID,
                    Status::Warn,
                    format!("{} unfinished Runs.", diagnostics.open),
                    "Run `aggountant run list --open` to see which Runs need attention.",
                )
            } else {
                Check::ok(ID, "No unfinished Runs.")
            };
            ctx.runs = Some(diagnostics);
            check
        }
        Err(_) => Check::problem(
            ID,
            Status::Fail,
            "Run journals could not be listed.",
            "Check access to the process store and run `aggountant run list --open` locally.",
        ),
    }
}

fn filings(ctx: &mut Context<'_>) -> Check {
    const ID: &str = "process.unknown_filings";
    const NEXT: &str = "Do not resend. Use `aggountant run list` and `aggountant run show` locally to identify the filing and find its status or reconciliation command.";
    let Some(runs) = ctx.runs.as_ref() else {
        return Check::skipped(ID, "process.open_runs");
    };
    if runs.unclassified_filings > 0 {
        Check::problem(
            ID,
            Status::Fail,
            format!(
                "{} filing effects could not be classified; {} have an unknown outcome.",
                runs.unclassified_filings, runs.unknown_filings
            ),
            NEXT,
        )
    } else if runs.unknown_filings > 0 {
        Check::problem(
            ID,
            Status::Warn,
            format!(
                "At least {} filing effects have an unknown outcome in the local records.",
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
    SideFiles,
    Schema(i32),
}

impl DatabaseProblem {
    fn check(&self, id: &'static str, expected: i32) -> Check {
        let (message, fix) = match *self {
            Self::Unreadable => ("SQLite database is unreadable or failed its integrity check.".into(),
                "Check local file access and inspect a verified backup before continuing."),
            Self::SideFiles => ("SQLite journal or WAL side files are present; no offline snapshot was opened.".into(),
                "Wait for commands using this home to finish, then rerun doctor. If side files remain, keep them and investigate SQLite recovery with a matching binary and a backup."),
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

fn database(path: &Path, expected: i32) -> Result<Option<Connection>, DatabaseProblem> {
    // SQLITE_OPEN_READ_ONLY alone may still create or touch WAL side files.
    // Immutable mode avoids that, but ignores the WAL. Refuse all journal side
    // files before reading so we never report success from a stale main DB.
    // Like the rest of the single-user home, this inspection assumes no other
    // command starts operating on the same home while doctor runs.
    fn no_side_files(path: &Path) -> Result<(), DatabaseProblem> {
        for suffix in ["-wal", "-shm", "-journal"] {
            let mut side = path.as_os_str().to_os_string();
            side.push(suffix);
            match fs::symlink_metadata(side) {
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(_) => return Err(DatabaseProblem::Unreadable),
                Ok(_) => return Err(DatabaseProblem::SideFiles),
            }
        }
        Ok(())
    }
    no_side_files(path)?;
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(DatabaseProblem::Unreadable),
        Ok(_) => {}
    }
    let path = fs::canonicalize(path).map_err(|_| DatabaseProblem::Unreadable)?;
    if !path.is_file() {
        return Err(DatabaseProblem::Unreadable);
    }
    no_side_files(&path)?;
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
    let conn = Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(|_| DatabaseProblem::Unreadable)?;
    // A diagnostic query may sort; keep SQLite's temporary state off disk too.
    conn.pragma_update(None, "temp_store", "MEMORY")
        .map_err(|_| DatabaseProblem::Unreadable)?;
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
    Ok(Some(conn))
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
        "summary: {} ok, {} warn, {} fail",
        summary["ok"], summary["warn"], summary["fail"]
    )
    .expect("writing to String");
    text
}
