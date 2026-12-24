//! Agent-facing drafts and masked views; the terminal is a separate input path.
use std::{io::IsTerminal, path::Path};

use aggountant_ledger::{EmployeeState, Ledger, LedgerError};
use clap::{Subcommand, ValueEnum};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::{existing_home, read_stdin_text, Cli, CliError};

mod draft;
mod form;
#[cfg(unix)]
mod terminal;

pub(crate) use draft::Draft;
use draft::Drafts;
use form::Form;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum Language {
    Fi,
    En,
}

impl Language {
    fn locale() -> Self {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|key| std::env::var(key).ok().filter(|v| !v.is_empty()))
            .filter(|locale| locale.split(['_', '-', '.', '@']).next() == Some("fi"))
            .map_or(Self::En, |_| Self::Fi)
    }

    fn text<'a>(self, fi: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::Fi => fi,
            Self::En => en,
        }
    }
}

#[derive(Subcommand, Debug)]
pub(crate) enum EmployeeCmd {
    /// Add (or replace) an employee from stdin JSON. Personal data goes only to
    /// the PII store; year-to-date earnings are not part of this input.
    #[command(after_help = crate::input_help::EMPLOYEE_ADD)]
    Add,
    /// Prepare a draft from stdin JSON without HETU or IBAN.
    #[command(after_help = crate::input_help::EMPLOYEE_DRAFT)]
    Draft {
        id: String,
        /// Delete a draft without editing the register. Does not read stdin.
        #[arg(long)]
        discard: bool,
    },
    /// Open the payee form on the alternate screen.
    ///
    /// Run directly rather than capturing output, to keep HETU and IBAN out
    /// of agent conversations by accident. The register is not encrypted.
    /// Esc or Ctrl-C keeps valid draft changes, not entered HETU or IBAN.
    Edit {
        id: Option<String>,
        /// Form language (otherwise selected from the locale).
        #[arg(long, value_enum)]
        lang: Option<Language>,
    },
    /// Show a masked employee record or draft. --tax-year includes derived YTD gross.
    ///
    /// Use --reveal directly rather than capturing output, to keep HETU and
    /// IBAN out of agent conversations by accident. The register is not encrypted.
    Show {
        #[arg(required_unless_present = "employee", conflicts_with = "employee")]
        id: Option<String>,
        /// Employee id (alternative to the positional id).
        #[arg(long)]
        employee: Option<String>,
        #[arg(long)]
        tax_year: Option<i32>,
        /// Temporarily show HETU and IBAN on the alternate screen (no --json or redirection).
        #[arg(long)]
        reveal: bool,
    },
    /// List registered and draft ids, masking ids that contain a valid HETU or IBAN.
    /// To inspect a masked legacy id, open `employee edit` without an id.
    List,
}

fn terminal_required(json: bool, code: &str, hint: &str) -> Result<(), CliError> {
    if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) || json {
        return Err(CliError::user(code, hint));
    }
    if !cfg!(unix)
        || std::env::var("TERM").map_or(true, |s| {
            matches!(
                s.split('-').next(),
                None | Some("" | "dumb" | "unknown" | "linux" | "vt100" | "vt220")
            )
        })
    {
        return Err(CliError::user(
            "EMPLOYEE_TERMINAL_UNSUPPORTED",
            "a terminal with an alternate screen is required; nothing was changed",
        ));
    }
    Ok(())
}

pub(crate) fn run(cmd: &EmployeeCmd, cli: &Cli) -> Result<Value, CliError> {
    // Refuse redirection before home resolution, draft reads or terminal setup.
    match cmd {
        EmployeeCmd::Edit { .. } => terminal_required(
            cli.json,
            "EDIT_NEEDS_TERMINAL",
            "employee edit needs terminal stdin and stdout and does not accept --json. To keep HETU and IBAN out of chat and command output, prepare a draft and give the person the edit command to run directly.",
        )?,
        EmployeeCmd::Show { reveal: true, .. } => terminal_required(
            cli.json,
            "REVEAL_NEEDS_TERMINAL",
            "employee show --reveal needs terminal stdin and stdout and does not accept --json. Run it directly rather than capturing its output.",
        )?,
        _ => {}
    }
    #[cfg(unix)]
    let mut tty = match cmd {
        EmployeeCmd::Edit { .. } | EmployeeCmd::Show { reveal: true, .. } => {
            Some(terminal::Terminal::open().map_err(io_error)?)
        }
        _ => None,
    };
    let home = existing_home(cli)?;
    let ledger = Ledger::open(&home)?;
    let drafts = Drafts::new(&home);
    match cmd {
        EmployeeCmd::Add => {
            let state: EmployeeState = sensitive_stdin("employee record")?;
            if let Err(invalid) = draft::validate_id(&state.employee_id) {
                if lookup(&ledger, &state.employee_id)?.is_none() {
                    return Err(invalid);
                }
            }
            ledger.upsert_employee(&state)?;
            Ok(json!({ "employee_id": id_output(&state.employee_id), "stored": true }))
        }
        EmployeeCmd::Draft { id, discard } => {
            let record = lookup(&ledger, id)?;
            if record.is_none() {
                draft::validate_id(id)?;
            }
            if *discard {
                return Ok(json!({"employee_id": id_output(id), "discarded": drafts.discard(id)?}));
            }
            let draft: Draft = sensitive_stdin("draft without HETU or IBAN")?;
            draft.validate()?;
            let form = form_with_record(&ledger, id, record, Some(draft.clone()))?;
            form.check_draft_facts()?;
            drafts.write(id, &draft)?;
            Ok(json!({"employee_id": id_output(id), "draft": draft_view(&draft, &form)}))
        }
        EmployeeCmd::Edit { id, lang } => {
            #[cfg(unix)]
            {
                edit(
                    tty.as_mut().expect("edit terminal"),
                    &ledger,
                    &drafts,
                    id.as_deref(),
                    lang.unwrap_or_else(Language::locale),
                )
            }
            #[cfg(not(unix))]
            {
                let _ = (id, lang);
                unreachable!("terminal gate refuses this platform")
            }
        }
        EmployeeCmd::Show {
            id,
            employee,
            tax_year,
            reveal,
        } => {
            let id = id
                .as_deref()
                .or(employee.as_deref())
                .expect("clap requires an id");
            let record = lookup(&ledger, id)?;
            let draft = if record.is_some() || draft::validate_id(id).is_ok() {
                drafts.read(id)?
            } else {
                None
            };
            let Some(mut out) = record.as_ref().map(masked).or_else(|| {
                draft.as_ref().map(|_| {
                    json!({
                        "employee_id": id, "registered": false
                    })
                })
            }) else {
                return Err(CliError::user(
                    "EMPLOYEE_NOT_FOUND",
                    "no registered employee or draft for that id",
                ));
            };
            if let Some(record) = record.as_ref() {
                if let Some(year) = tax_year {
                    out["tax_year"] = json!(year);
                    out["ytd_gross"] = json!(ledger.ytd_gross(id, *year)?);
                }
                if *reveal {
                    #[cfg(unix)]
                    {
                        let lang = Language::locale();
                        let tty = tty.as_mut().expect("reveal terminal");
                        let signal = terminal::reveal(tty, record, lang)?;
                        tty.restore().map_err(io_error)?;
                        let signal = tty.signal().or(signal);
                        out["exit_code"] = json!(exit_code(signal));
                        out["line"] =
                            json!(lang.text("Arvot on piilotettu.", "Values are hidden."));
                    }
                }
            } else if *reveal || tax_year.is_some() {
                return Err(CliError::user(
                    "EMPLOYEE_NOT_REGISTERED",
                    "the employee has only a draft",
                ));
            }
            if let Some(draft) = draft {
                let form = form_with_record(&ledger, id, record, Some(draft.clone()))?;
                out["draft"] = draft_view(&draft, &form);
            }
            Ok(out)
        }
        EmployeeCmd::List => {
            let registered = ledger.list_employees()?;
            let draft_ids = drafts.ids(&registered)?;
            Ok(json!({
                "employees": output_ids(&registered),
                "drafts": output_ids(&draft_ids),
            }))
        }
    }
}

fn sensitive_stdin<T: DeserializeOwned>(kind: &str) -> Result<T, CliError> {
    // serde's diagnostics can quote an unknown field, enum or wrongly typed
    // string. Never propagate one for employee JSON, even on invalid input.
    serde_json::from_str(&read_stdin_text()?).map_err(|e| {
        CliError::user(
            "INVALID_INPUT",
            format!(
                "invalid {kind} JSON at line {}, column {}; see --help",
                e.line(),
                e.column()
            ),
        )
    })
}

fn lookup(ledger: &Ledger, id: &str) -> Result<Option<EmployeeState>, CliError> {
    match ledger.get_employee(id) {
        Ok(state) => Ok(Some(state)),
        Err(LedgerError::EmployeeNotFound(_)) => Ok(None),
        Err(other) => Err(other.into()),
    }
}

fn form_with_record(
    ledger: &Ledger,
    id: &str,
    record: Option<EmployeeState>,
    draft: Option<Draft>,
) -> Result<Form, CliError> {
    let history = if record.is_some() {
        ledger.claimant_history(id)?.facts
    } else {
        Vec::new()
    };
    Ok(Form::new(id.to_string(), record, draft, &history))
}

fn load_form(ledger: &Ledger, id: &str, draft: Option<Draft>) -> Result<Form, CliError> {
    let form = form_with_record(ledger, id, lookup(ledger, id)?, draft)?;
    form.check_draft_facts()?;
    Ok(form)
}

fn draft_view(draft: &Draft, form: &Form) -> Value {
    let mut value = json!(draft);
    value["missing"] = json!(form.missing());
    value["next_command"] = json!(if draft::redact_id(&form.id) {
        "aggountant employee edit".into()
    } else {
        format!(
            "aggountant employee edit -- '{}'",
            form.id.replace('\'', "'\\''")
        )
    });
    value
}

// A legacy record may contain an empty or malformed value, so masking never
// assumes well-formed UTF-8 byte offsets or shows a short value in full.
fn mask_hetu(value: &str) -> String {
    format!(
        "••••••…{}",
        value
            .as_bytes()
            .get(10)
            .filter(|_| value.len() == 11)
            .copied()
            .filter(u8::is_ascii_alphanumeric)
            .map(char::from)
            .unwrap_or('•')
    )
}

fn mask_iban(value: &str) -> String {
    let b = value.as_bytes();
    if b.len() >= 8 && b.iter().all(u8::is_ascii_alphanumeric) {
        format!("{}…{}", &value[..4], &value[value.len() - 2..])
    } else {
        "••••…••".into()
    }
}

fn masked(record: &EmployeeState) -> Value {
    // Legacy automation may have put non-numeric text here. Do not copy it
    // (or a validation diagnostic quoting it) into an agent-facing view.
    let tax_card = record
        .tax_card
        .as_ref()
        .filter(|card| card.validate().is_ok());
    let mut value = json!({
        "employee_id": id_output(&record.employee_id),
        "name": safe_id_output(&record.name),
        "hetu": mask_hetu(&record.hetu),
        "iban": record.iban.as_deref().map(mask_iban),
        "tax_card": tax_card,
        "payment": record.payment,
        "registered": true,
        "masked": true,
    });
    if tax_card.is_none() && record.tax_card.is_some() {
        value["tax_card_invalid"] = json!(true);
    }
    value
}

// Automations historically accepted arbitrary ids and names. Do not copy a
// misplaced secret or terminal control sequence from one into human output.
fn safe_id_output(value: &str) -> &str {
    if draft::sensitive_text(value) {
        "[redacted]"
    } else {
        value
    }
}

fn id_output(id: &str) -> &str {
    if draft::redact_id(id) {
        "[redacted]"
    } else {
        id
    }
}

fn output_ids(ids: &[String]) -> Vec<&str> {
    ids.iter().map(|id| id_output(id)).collect()
}

#[cfg(unix)]
fn exit_code(signal: Option<u8>) -> u8 {
    signal.map_or(0, |n| 128 + n)
}

#[cfg(unix)]
fn edit(
    tty: &mut terminal::Terminal,
    ledger: &Ledger,
    drafts: &Drafts,
    id: Option<&str>,
    lang: Language,
) -> Result<Value, CliError> {
    use terminal::Completion;

    let mut options = ledger.list_employees()?;
    if let Some(id) = id.filter(|id| !options.iter().any(|known| known == id)) {
        draft::validate_id(id)?;
    }
    options.extend(drafts.ids(&options)?);
    options.sort();
    options.dedup();
    let outcome = terminal::edit(tty, id, &options, lang, |id| {
        load_form(ledger, id, drafts.read(id)?)
    })?;
    tty.restore().map_err(io_error)?;
    let outcome = if let Some(sig) = tty.signal() {
        Completion::Cancel {
            form: None,
            signal: Some(sig),
        }
    } else {
        outcome
    };
    match outcome {
        Completion::Save(form) => {
            let id = &form.id;
            let (state, facts) = form.submission()?;
            ledger.save_employee_edit(&state, &facts, aggountant_model::Instant::now())?;
            let clean = drafts.discard(id).is_ok();
            let mut out = masked(&state);
            out["exit_code"] = json!(exit_code(tty.signal()));
            out["line"] = json!(format!(
                "{}: {} · {} · {}{}",
                lang.text("Tallennettu", "Saved"),
                id_output(id),
                out["hetu"].as_str().unwrap_or("–"),
                out["iban"].as_str().unwrap_or("–"),
                if clean {
                    ""
                } else {
                    lang.text(
                        " · Luonnos jäi, poista se erikseen",
                        " · Draft still present; discard it separately",
                    )
                }
            ));
            Ok(out)
        }
        Completion::Cancel { form, signal } => {
            // Keyboard cancellation keeps only valid, non-secret corrections.
            // A process signal leaves the draft exactly as it was opened.
            if matches!(signal, None | Some(2)) {
                if let Some(form) = form {
                    if let Some(draft) = form.public_changes() {
                        drafts.write(&form.id, &draft)?;
                    }
                }
            }
            Ok(
                json!({"line": lang.text("Ei tallennettu rekisteriin.", "Not saved to the register."), "exit_code": exit_code(tty.signal().or(signal))}),
            )
        }
    }
}

pub(crate) fn human_line(cmd: &EmployeeCmd, value: &Value) -> String {
    let id = value["employee_id"].as_str().unwrap_or("");
    match cmd {
        EmployeeCmd::Add => format!("stored employee {id}"),
        EmployeeCmd::Draft { discard: true, .. } => {
            if value["discarded"] == true {
                format!("discarded draft {id}")
            } else {
                format!("no draft for {id}")
            }
        }
        EmployeeCmd::Draft { .. } => format!(
            "draft {id} · missing: {} · {}",
            value["draft"]["missing"],
            value["draft"]["next_command"].as_str().unwrap_or("")
        ),
        EmployeeCmd::List => format!(
            "employees: {} · drafts: {}",
            value["employees"], value["drafts"]
        ),
        EmployeeCmd::Edit { .. } | EmployeeCmd::Show { reveal: true, .. } => {
            value["line"].as_str().unwrap_or("").to_string()
        }
        EmployeeCmd::Show { .. } => {
            let mut lines = vec![format!("employee {id}")];
            if value["registered"] == true {
                lines.push(format!(
                    "{} · HETU {} · IBAN {}",
                    value["name"].as_str().unwrap_or(""),
                    value["hetu"].as_str().unwrap_or("–"),
                    value["iban"].as_str().unwrap_or("–")
                ));
            }
            if !value["draft"].is_null() {
                lines.push(format!(
                    "draft · missing: {} · {}",
                    value["draft"]["missing"],
                    value["draft"]["next_command"].as_str().unwrap_or("")
                ));
            }
            lines.join(" · ")
        }
    }
}

fn io_error(error: std::io::Error) -> CliError {
    CliError::system("IO_ERROR", error.to_string())
}
