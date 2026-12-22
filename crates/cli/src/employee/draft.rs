use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

use aggountant_domain::{workplace::Relationship, TaxCard};
use aggountant_ledger::{MissingReason, PaymentKind};
use aggountant_model::{Date, Iban};
use serde::{Deserialize, Serialize};

use super::{form::Field, io_error, CliError, Path};

#[derive(Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Draft {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paid: Option<PaymentKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relationship: Option<Relationship>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<Date>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part_owner: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_card: Option<TaxCard>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why_iban: Option<MissingReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why_tax_card: Option<MissingReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed_by: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) ask: Vec<Field>,
}

impl Draft {
    pub fn validate(&self) -> Result<(), CliError> {
        if [self.name.as_deref(), self.confirmed_by.as_deref()]
            .into_iter()
            .flatten()
            .any(|text| !name_ok(text))
            || self.relationship == Some(Relationship::Contractor)
            || self.tax_card.as_ref().is_some_and(|card| {
                !tax_input_ok(&card.withholding_pct) || card.validate().is_err()
            })
            || self.ask.contains(&Field::Save)
        {
            return Err(CliError::user("INVALID_EMPLOYEE_DRAFT", "invalid name, confirmer, relationship, tax card, or requested field; drafts must not contain a HETU or IBAN"));
        }
        Ok(())
    }
}

pub(super) fn tax_input_ok(text: &str) -> bool {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, "0"));
    (1..=3).contains(&whole.len())
        && (1..=2).contains(&fraction.len())
        && whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
}

pub(super) fn name_ok(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= 60 && !sensitive_text(text)
}

pub(super) fn sensitive_text(text: &str) -> bool {
    if text
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return true;
    }
    let candidate = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase();
    let b = candidate.as_bytes();
    // Reject identifier-shaped input even when its checksum is wrong. The
    // account shape also covers ungrouped BBANs with letters via the checksum.
    // A code without its final check character is already identifying.
    b.windows(10).any(|s| {
        s[..6].iter().all(u8::is_ascii_digit)
            && b"-+ABCDEFYXWVU".contains(&s[6])
            && s[7..10].iter().all(u8::is_ascii_digit)
    }) || (0..b.len().saturating_sub(5)).any(|i| {
        let s = &b[i..];
        if !s[..2].iter().all(u8::is_ascii_uppercase) || !s[2..4].iter().all(u8::is_ascii_digit) {
            return false;
        }
        let n = s
            .iter()
            .take(34)
            .take_while(|c| c.is_ascii_alphanumeric())
            .count();
        s[2..n].iter().filter(|c| c.is_ascii_digit()).count() >= 8
            || (6..=n).any(|end| std::str::from_utf8(&s[..end]).is_ok_and(|s| Iban::new(s).is_ok()))
    })
}

pub(super) fn validate_id(id: &str) -> Result<(), CliError> {
    if id.trim() != id
        || id.is_empty()
        || id.len() > 100
        || sensitive_text(id)
        || !id.chars().any(char::is_alphanumeric)
        || !id
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '\'' | '’'))
    {
        return Err(CliError::user("INVALID_EMPLOYEE_ID", "use a name or short identifier (letters, digits, spaces, apostrophes, '.', '_' or '-'), not a HETU or IBAN"));
    }
    Ok(())
}

pub(super) struct Drafts(PathBuf);

impl Drafts {
    pub fn new(home: &Path) -> Self {
        Self(home.join("intake/employee-drafts"))
    }

    fn path(&self, id: &str) -> PathBuf {
        // Reversible and case-preserving on case-insensitive filesystems. It
        // also keeps raw names, shell characters and separators out of paths.
        use std::fmt::Write as _;
        let mut name = String::new();
        for b in id.bytes() {
            write!(name, "{b:02x}").expect("writing to String");
        }
        self.0.join(format!("{name}.json"))
    }

    pub fn ids(&self) -> Result<Vec<String>, CliError> {
        let entries = match fs::read_dir(&self.0) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_error(e)),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let entry = entry.map_err(io_error)?;
            let filename = entry.file_name();
            let Some(name) = filename.to_str().and_then(|s| s.strip_suffix(".json")) else {
                continue;
            };
            if name.len() % 2 != 0 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            let bytes = (0..name.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&name[i..i + 2], 16).expect("hex filename"))
                .collect();
            if let Ok(id) = String::from_utf8(bytes) {
                if validate_id(&id).is_ok() && self.path(&id) == entry.path() {
                    ids.push(id);
                }
            }
        }
        ids.sort();
        Ok(ids)
    }

    pub fn read(&self, id: &str) -> Result<Option<Draft>, CliError> {
        if validate_id(id).is_err() {
            return Ok(None);
        } // a legacy automation id
        match fs::read(self.path(id)) {
            Ok(bytes) => {
                let draft: Draft = serde_json::from_slice(&bytes).map_err(|_| {
                    CliError::system(
                        "EMPLOYEE_DRAFT_CORRUPT",
                        "the employee draft cannot be read; discard it and prepare a new draft",
                    )
                })?;
                draft.validate()?;
                Ok(Some(draft))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_error(e)),
        }
    }

    pub fn discard(&self, id: &str) -> Result<bool, CliError> {
        validate_id(id)?;
        match fs::remove_file(self.path(id)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io_error(e)),
        }
    }

    pub fn write(&self, id: &str, draft: &Draft) -> Result<(), CliError> {
        validate_id(id)?;
        draft.validate()?;
        let mut dirs = fs::DirBuilder::new();
        dirs.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dirs.mode(0o700);
        }
        dirs.create(&self.0).map_err(io_error)?;
        // The root ignore file may predate drafts. Install the local rule
        // before any private content, following the expense-claim draft store.
        let ignore = self.0.join(".gitignore");
        let contents = match fs::read_to_string(&ignore) {
            Ok(old) => old,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(io_error(e)),
        };
        if contents.lines().last() != Some("*") {
            self.atomic(&ignore, format!("{contents}\n*\n").as_bytes())?;
        }
        let bytes = serde_json::to_vec_pretty(draft).expect("draft serializes");
        self.atomic(&self.path(id), &bytes)
    }

    fn atomic(&self, target: &Path, bytes: &[u8]) -> Result<(), CliError> {
        let mut file = tempfile::NamedTempFile::new_in(&self.0).map_err(io_error)?;
        file.write_all(bytes).map_err(io_error)?;
        file.as_file().sync_all().map_err(io_error)?;
        file.persist(target).map_err(|e| io_error(e.error))?;
        Ok(())
    }
}
