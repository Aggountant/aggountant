use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

use aggountant_domain::{workplace::Relationship, TaxCard};
use aggountant_ledger::{MissingReason, PaymentKind};
use aggountant_model::{Date, FinnishPersonId, Hash, Iban};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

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

pub(super) fn unsafe_display_char(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn dash(c: char) -> bool {
    matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}')
}

fn grouping_separator(c: char) -> bool {
    c.is_whitespace() || matches!(c, '.' | '_')
}

fn compact(text: &str, iban: bool) -> String {
    text.chars()
        .filter(|c| !grouping_separator(*c) && !(iban && dash(*c)))
        .map(|c| if dash(c) { '-' } else { c.to_ascii_uppercase() })
        .collect()
}

fn has_hetu(text: &str) -> bool {
    text.as_bytes().windows(11).any(|s| {
        s[..6].iter().all(u8::is_ascii_digit)
            && std::str::from_utf8(s).is_ok_and(|s| FinnishPersonId::new(s).is_ok())
    })
}

fn has_hetu_with_space(text: &str) -> bool {
    let words = text
        .split(|c: char| c.is_whitespace() || c == '_')
        .filter(|word| !word.is_empty());
    words.clone().zip(words.skip(1)).any(|(date, serial)| {
        date.len() == 6
            && date.bytes().all(|c| c.is_ascii_digit())
            && has_hetu(&format!("{date}-{}", compact(serial, false)))
    })
}

fn has_iban(text: &str, candidate: &str) -> bool {
    // Finnish accounts can be recognised inside a value by their fixed
    // length. Otherwise look at whole normalized tokens and at grouped
    // accounts beginning at a word boundary (e.g. after a person's name).
    candidate
        .as_bytes()
        .windows(18)
        .any(|s| s.starts_with(b"FI") && std::str::from_utf8(s).is_ok_and(|s| Iban::new(s).is_ok()))
        || candidate
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|s| (6..=34).contains(&s.len()) && Iban::new(s).is_ok())
        || text.char_indices().any(|(start, c)| {
            c.is_ascii_alphabetic()
                && (start == 0 || !text.as_bytes()[start - 1].is_ascii_alphanumeric())
                && has_iban_at_word(&text[start..])
        })
}

fn has_iban_at_word(text: &str) -> bool {
    let Some(header) = text.as_bytes().get(..4) else {
        return false;
    };
    if !(header[..2].iter().all(u8::is_ascii_alphabetic)
        && header[2..].iter().all(u8::is_ascii_digit))
    {
        return false;
    }
    let mut account = String::with_capacity(34);
    for c in text.chars().chain(std::iter::once('\0')) {
        if c.is_ascii_alphanumeric() {
            if account.len() == 34 {
                return false;
            }
            account.push(c.to_ascii_uppercase());
        } else {
            if account.len() >= 6 && Iban::new(account.as_str()).is_ok() {
                return true;
            }
            if !(grouping_separator(c) || dash(c)) {
                break;
            }
        }
    }
    false
}

// The legacy list cannot use the new-id heuristic: dates and ordinary ids
// would disappear. Only redact a checksum-valid identifier (or unsafe text).
pub(super) fn redact_id(id: &str) -> bool {
    id.chars().any(unsafe_display_char)
        || has_hetu(&compact(id, false))
        || has_hetu_with_space(id)
        || has_iban(id, &compact(id, true))
}

pub(super) fn sensitive_text(text: &str) -> bool {
    let person = compact(text, false);
    let account = compact(text, true);
    // Reject likely secrets in new ids/free text even with a wrong checksum
    // or an omitted check character. This is not a general-purpose detector.
    text.chars().any(unsafe_display_char)
        || person.as_bytes().windows(10).any(|s| {
            s[..6].iter().all(u8::is_ascii_digit)
                && b"-+ABCDEFYXWVU".contains(&s[6])
                && s[7..10].iter().all(u8::is_ascii_digit)
        })
        || has_hetu_with_space(text)
        || has_iban(text, &account)
        || account.as_bytes().windows(12).enumerate().any(|(i, s)| {
            s[..2].iter().all(u8::is_ascii_uppercase)
                && s[2..4].iter().all(u8::is_ascii_digit)
                && account.as_bytes()[i + 2..]
                    .iter()
                    .take(32)
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .filter(|c| c.is_ascii_digit())
                    .count()
                    >= 8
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
        // A pre-form id may exceed the filesystem's filename limit. The
        // registered id already lives in SQLite, so don't duplicate it here.
        if id.len() > 100 {
            let key = Hash::from_bytes(Sha256::digest(id).into());
            return self.0.join(format!("long-{key}.json"));
        }
        use std::fmt::Write as _;
        let mut name = String::new();
        for b in id.bytes() {
            write!(name, "{b:02x}").expect("writing to String");
        }
        self.0.join(format!("{name}.json"))
    }

    pub fn ids(&self, registered: &[String]) -> Result<Vec<String>, CliError> {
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
                if (validate_id(&id).is_ok() || registered.contains(&id))
                    && self.path(&id) == entry.path()
                {
                    ids.push(id);
                }
            }
        }
        for id in registered.iter().filter(|id| id.len() > 100) {
            if self.path(id).try_exists().map_err(io_error)? {
                ids.push(id.clone());
            }
        }
        ids.sort();
        Ok(ids)
    }

    pub fn read(&self, id: &str) -> Result<Option<Draft>, CliError> {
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
        match fs::remove_file(self.path(id)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io_error(e)),
        }
    }

    pub fn write(&self, id: &str, draft: &Draft) -> Result<(), CliError> {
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
