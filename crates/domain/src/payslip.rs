//! The employee's payslip: the Maksu layout rendered from one computed wage.
//!
//! Pure and deterministic. Every figure comes from [`crate::hourly_pay::Output`]
//! or is formatting of a returned figure; no arithmetic is done here. The file
//! is a personal document, so text from the caller is validated against identity
//! codes and account numbers and escaped before it enters the HTML.

use std::fmt::Write as _;

use aggountant_model::{BusinessId, Date, FinnishPersonId, Iban};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::hourly_pay::{Output, PayBasis, PayLine};
use crate::DomainError;

const NBSP: char = '\u{a0}';

/// The caller-supplied payslip facts in the `payroll compute` input.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PayslipInput {
    #[serde(default)]
    pub employer: EmployerInput,
    #[serde(default)]
    pub employee: EmployeeInput,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmployerInput {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub business_id: Option<String>,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub contact: Option<String>,
    #[serde(default)]
    pub pension_insurer: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmployeeInput {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub number: Option<String>,
    /// Kept as text so a rejected date is refused by its field name without
    /// echoing its text, which could be a personal identifier entered by mistake.
    #[serde(default)]
    pub employment_start: Option<String>,
    #[serde(default)]
    pub employment_end: Option<String>,
}

/// What one home profile says about the employer.
#[derive(Debug, Clone)]
pub struct HomeProfileFacts {
    pub source: &'static str,
    pub business_id: Option<String>,
    pub contact: Option<String>,
}

/// What the home's existing profiles say about the employer, in priority order.
#[derive(Debug, Clone, Default)]
pub struct HomeEmployerFacts {
    pub profiles: Vec<HomeProfileFacts>,
}

/// The rendered document and the calculation identity that names it.
#[derive(Debug, Clone)]
pub struct RenderedPayslip {
    pub calculation_id: String,
    pub file_name: String,
    pub html: String,
}

struct Details {
    employer_name: String,
    business_id: String,
    address: String,
    contact: String,
    pension_insurer: String,
    employee_name: String,
    employee_number: String,
    employment_start: Date,
    employment_end: Option<Date>,
}

fn refuse(code: &'static str, message: impl Into<String>) -> DomainError {
    DomainError::HourlyPay {
        code,
        message: message.into(),
    }
}

fn missing(field: &str, what: &str) -> DomainError {
    refuse("PAYSLIP_FACT_MISSING", format!("{field}: {what}"))
}

fn invalid(field: &str, what: &str) -> DomainError {
    refuse("PAYSLIP_INPUT_INVALID", format!("{field}: {what}"))
}

#[derive(Clone, Copy)]
enum PrivateIdentifier {
    PersonalIdentityCode,
    BankAccountNumber,
}

impl PrivateIdentifier {
    fn description(self) -> &'static str {
        match self {
            Self::PersonalIdentityCode => "a personal identity code",
            Self::BankAccountNumber => "a bank account number (a valid IBAN)",
        }
    }
}

fn is_group_separator(c: char) -> bool {
    c.is_whitespace() || matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}')
}

fn skip_whitespace(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    i
}

fn skip_group_separator(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && is_group_separator(chars[i]) {
        i += 1;
    }
    i
}

fn is_hetu_marker(c: char) -> bool {
    matches!(
        c.to_ascii_uppercase(),
        '+' | '-' | 'A'..='F' | 'X' | 'Y' | 'W' | 'V' | 'U'
    )
}

fn validate_hetu_at_marker(chars: &[char], date_start: usize, marker_pos: usize) -> bool {
    if marker_pos >= chars.len() || !is_hetu_marker(chars[marker_pos]) {
        return false;
    }
    let marker = chars[marker_pos].to_ascii_uppercase();
    let serial_start = skip_group_separator(chars, marker_pos + 1);
    if serial_start + 3 > chars.len()
        || !chars[serial_start..serial_start + 3]
            .iter()
            .all(|c| c.is_ascii_digit())
    {
        return false;
    }
    let check_pos = serial_start + 3;
    if check_pos >= chars.len() || !chars[check_pos].is_ascii_alphanumeric() {
        return false;
    }
    let date: String = chars[date_start..date_start + 6].iter().collect();
    let serial: String = chars[serial_start..serial_start + 3].iter().collect();
    let check = chars[check_pos].to_ascii_uppercase();
    FinnishPersonId::new(format!("{date}{marker}{serial}{check}")).is_ok()
}

/// A valid Finnish personal identity code, with lowercase letters and grouping
/// spaces, hyphens or dashes accepted. The date and check character must hold,
/// so ordinary dates, phone numbers and Business IDs are not refused.
fn contains_personal_identity_code(value: &str) -> bool {
    let chars: Vec<char> = value
        .chars()
        .map(|c| match c {
            '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
            c => c,
        })
        .collect();
    for start in 0..chars.len() {
        if start + 6 > chars.len() {
            break;
        }
        if !chars[start..start + 6].iter().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let marker_pos = skip_whitespace(&chars, start + 6);
        if marker_pos < chars.len() {
            if validate_hetu_at_marker(&chars, start, marker_pos) {
                return true;
            }
            // A hyphen before a letter marker is a grouping separator, not the
            // century marker itself (010101-A-123N).
            if chars[marker_pos] == '-' {
                let next_marker = skip_group_separator(&chars, marker_pos + 1);
                if next_marker < chars.len() && validate_hetu_at_marker(&chars, start, next_marker)
                {
                    return true;
                }
            }
        }
        // A code typed without its separator (for example 010190900P).
        if start + 10 <= chars.len()
            && chars[start..start + 9].iter().all(|c| c.is_ascii_digit())
            && chars[start + 9].is_ascii_alphabetic()
            && (start + 10 == chars.len() || !chars[start + 10].is_ascii_alphanumeric())
        {
            let date: String = chars[start..start + 6].iter().collect();
            let serial: String = chars[start + 6..start + 9].iter().collect();
            let check = chars[start + 9].to_ascii_uppercase();
            if FinnishPersonId::new(format!("{date}-{serial}{check}")).is_ok() {
                return true;
            }
        }
    }
    false
}

fn iban_country_length(country: &str) -> Option<usize> {
    Some(match country {
        "AD" => 24,
        "AE" => 23,
        "AL" => 28,
        "AT" => 20,
        "AZ" => 28,
        "BA" => 20,
        "BE" => 16,
        "BG" => 22,
        "BH" => 22,
        "BI" => 27,
        "BR" => 29,
        "BY" => 28,
        "CH" => 21,
        "CR" => 22,
        "CY" => 28,
        "CZ" => 24,
        "DE" => 22,
        "DJ" => 27,
        "DK" => 18,
        "DO" => 28,
        "EE" => 20,
        "EG" => 29,
        "ES" => 24,
        "FI" => 18,
        "FK" => 18,
        "FO" => 18,
        "FR" => 27,
        "GB" => 22,
        "GE" => 22,
        "GI" => 23,
        "GL" => 18,
        "GR" => 27,
        "GT" => 28,
        "HN" => 28,
        "HR" => 21,
        "HU" => 28,
        "IE" => 22,
        "IL" => 23,
        "IQ" => 23,
        "IS" => 26,
        "IT" => 27,
        "JO" => 30,
        "KW" => 30,
        "KZ" => 20,
        "LB" => 28,
        "LC" => 32,
        "LI" => 21,
        "LT" => 20,
        "LU" => 20,
        "LV" => 21,
        "LY" => 25,
        "MC" => 27,
        "MD" => 24,
        "ME" => 22,
        "MK" => 19,
        "MN" => 20,
        "MR" => 27,
        "MT" => 31,
        "MU" => 30,
        "NI" => 28,
        "NL" => 18,
        "NO" => 15,
        "OM" => 23,
        "PK" => 24,
        "PL" => 28,
        "PS" => 29,
        "PT" => 25,
        "QA" => 29,
        "RO" => 24,
        "RS" => 22,
        "RU" => 33,
        "SA" => 24,
        "SC" => 31,
        "SD" => 18,
        "SE" => 24,
        "SI" => 19,
        "SK" => 24,
        "SM" => 27,
        "SO" => 23,
        "ST" => 25,
        "SV" => 28,
        "TL" => 23,
        "TN" => 24,
        "TR" => 26,
        "UA" => 29,
        "VA" => 22,
        "VG" => 24,
        "XK" => 20,
        "YE" => 30,
        _ => return None,
    })
}

/// Whether the text starts with a valid IBAN of a country that issues them, at
/// that country's length. Other text that happens to pass mod 97 is not one.
fn starts_with_iban(compact: &str) -> bool {
    compact
        .get(..2)
        .and_then(iban_country_length)
        .and_then(|length| compact.get(..length))
        .is_some_and(|iban| Iban::new(iban).is_ok())
}

fn iban_header_at(chars: &[char], start: usize) -> bool {
    let mut header = String::with_capacity(4);
    let mut j = start;
    while j < chars.len() && header.len() < 4 {
        let c = chars[j];
        if c.is_ascii_alphanumeric() {
            header.push(c.to_ascii_uppercase());
        } else if !is_group_separator(c) {
            return false;
        }
        j += 1;
    }
    let bytes = header.as_bytes();
    header.len() == 4
        && bytes[0].is_ascii_alphabetic()
        && bytes[1].is_ascii_alphabetic()
        && bytes[2].is_ascii_digit()
        && bytes[3].is_ascii_digit()
}

/// A bank account number as a valid IBAN (mod-97 check digits), contiguous or
/// grouped with spaces or hyphens, in either letter case. An IBAN-shaped value
/// whose check digits do not hold is not an account number and is allowed.
fn contains_bank_account_number(value: &str) -> bool {
    let chars: Vec<char> = value.chars().collect();
    for i in 0..chars.len() {
        if !chars[i].is_ascii_alphabetic() || !iban_header_at(&chars, i) {
            continue;
        }
        // The end of a word followed by a number is ordinary text, such as a
        // street ending in "tie 26". Inside a word only an unbroken header counts.
        let inside_word = i > 0 && chars[i - 1].is_alphabetic();
        if inside_word && !chars[i..i + 4].iter().all(char::is_ascii_alphanumeric) {
            continue;
        }
        let mut compact = String::new();
        let mut j = i;
        while j < chars.len() {
            let c = chars[j];
            if c.is_ascii_alphanumeric() {
                if compact.len() == 34 {
                    break;
                }
                compact.push(c.to_ascii_uppercase());
                j += 1;
            } else {
                if starts_with_iban(&compact) {
                    return true;
                }
                if is_group_separator(c) {
                    j += 1;
                } else {
                    break;
                }
            }
        }
        if starts_with_iban(&compact) {
            return true;
        }
    }
    false
}

/// A personal identity code or bank account number must not reach a payslip,
/// an output or an error. Refuse the field by name without echoing its value.
fn private_identifier(value: &str) -> Option<PrivateIdentifier> {
    if contains_personal_identity_code(value) {
        Some(PrivateIdentifier::PersonalIdentityCode)
    } else if contains_bank_account_number(value) {
        Some(PrivateIdentifier::BankAccountNumber)
    } else {
        None
    }
}

fn invalid_private(field: &str, kind: PrivateIdentifier) -> DomainError {
    invalid(
        field,
        &format!(
            "must not contain {}; remove it from this field",
            kind.description()
        ),
    )
}

fn text(value: &str, field: &str, max: usize) -> Result<String, DomainError> {
    if value.trim().is_empty() {
        return Err(missing(field, "the value is missing; give it in the input"));
    }
    if value.trim() != value || value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(invalid(
            field,
            &format!("must be trimmed printable text of at most {max} characters"),
        ));
    }
    if let Some(kind) = private_identifier(value) {
        return Err(invalid_private(field, kind));
    }
    Ok(value.to_string())
}

fn optional_input_text(value: Option<&String>) -> Option<&str> {
    value.map(String::as_str).filter(|v| !v.trim().is_empty())
}

fn business_id(value: &str, field: &str) -> Result<String, DomainError> {
    let value = value.trim();
    if let Some(kind) = private_identifier(value) {
        return Err(invalid_private(field, kind));
    }
    BusinessId::parse(value)
        .map(|id| id.as_str().to_string())
        .map_err(|_| {
            invalid(
                field,
                "must be a Business ID in the form 1234567-8 with a valid check digit",
            )
        })
}

fn resolve_details(
    calculation: &Output<'_>,
    input: Option<&PayslipInput>,
    home: &HomeEmployerFacts,
) -> Result<Details, DomainError> {
    let Some(input) = input else {
        return Err(missing(
            "payslip",
            "give the payslip object with the employer and employee details",
        ));
    };
    let employer = &input.employer;
    let employee = &input.employee;

    let employer_name = match optional_input_text(employer.name.as_ref()) {
        Some(value) => text(value, "payslip.employer.name", 120)?,
        None => {
            return Err(missing(
                "payslip.employer.name",
                "give the employer's name in the input",
            ))
        }
    };
    let address = match optional_input_text(employer.address.as_ref()) {
        Some(value) => text(value, "payslip.employer.address", 200)?,
        None => {
            return Err(missing(
                "payslip.employer.address",
                "give the employer's address in the input",
            ))
        }
    };
    let pension_insurer = match optional_input_text(employer.pension_insurer.as_ref()) {
        Some(value) => text(value, "payslip.employer.pension_insurer", 120)?,
        None => {
            return Err(missing(
                "payslip.employer.pension_insurer",
                "give the payment-year pension insurer's name in the input",
            ))
        }
    };
    let explicit_business_id = match optional_input_text(employer.business_id.as_ref()) {
        Some(value) => Some(business_id(value, "payslip.employer.business_id")?),
        None => None,
    };
    let matching_profiles: Vec<&HomeProfileFacts> = match &explicit_business_id {
        Some(selected) => home
            .profiles
            .iter()
            .filter(|profile| {
                profile
                    .business_id
                    .as_deref()
                    .is_some_and(|value| value.trim() == selected)
            })
            .collect(),
        None => {
            let mut distinct: Vec<String> = Vec::new();
            for profile in &home.profiles {
                let Some(value) = profile.business_id.as_deref().map(str::trim) else {
                    continue;
                };
                if value.is_empty() {
                    continue;
                }
                if !distinct.iter().any(|existing| existing == value) {
                    distinct.push(value.to_string());
                }
            }
            match distinct.as_slice() {
                [] => {
                    return Err(missing(
                        "payslip.employer.business_id",
                        "give the employer's Business ID in the input or configure it in .aggountant/tulorekisteri.json or vero-filing.json",
                    ))
                }
                [value] => home
                    .profiles
                    .iter()
                    .filter(|profile| {
                        profile
                            .business_id
                            .as_deref()
                            .is_some_and(|candidate| candidate.trim() == value)
                    })
                    .collect(),
                many => {
                    let sources: Vec<&str> = home
                        .profiles
                        .iter()
                        .filter(|profile| {
                            profile.business_id.as_deref().is_some_and(|value| {
                                !value.trim().is_empty() && many.iter().any(|id| id == value.trim())
                            })
                        })
                        .map(|profile| profile.source)
                        .collect();
                    return Err(refuse(
                        "PAYSLIP_FACT_CONFLICT",
                        format!(
                            "payslip.employer.business_id: the home's profiles disagree ({}); give the correct Business ID in the input",
                            sources.join(", ")
                        ),
                    ));
                }
            }
        }
    };
    let business_id = match explicit_business_id {
        Some(value) => value,
        None => {
            let value = matching_profiles
                .first()
                .and_then(|profile| profile.business_id.as_deref())
                .expect("a matching profile carries the selected business id");
            business_id(value, "payslip.employer.business_id")?
        }
    };
    let contact = match optional_input_text(employer.contact.as_ref()) {
        Some(value) => text(value, "payslip.employer.contact", 160)?,
        None => match matching_profiles
            .iter()
            .filter_map(|profile| profile.contact.as_deref())
            .find(|value| !value.trim().is_empty())
        {
            Some(value) => text(value, "payslip.employer.contact", 160)?,
            None => {
                return Err(missing(
                    "payslip.employer.contact",
                    "give the contact for questions in the input, or configure a contact in the home profile whose Business ID matches",
                ))
            }
        },
    };
    let employee_name = match optional_input_text(employee.name.as_ref()) {
        Some(value) => text(value, "payslip.employee.name", 120)?,
        None => {
            return Err(missing(
                "payslip.employee.name",
                "give the employee's name in the input",
            ))
        }
    };
    let employee_number = match optional_input_text(employee.number.as_ref()) {
        Some(value) => text(value, "payslip.employee.number", 40)?,
        None => {
            return Err(missing(
                "payslip.employee.number",
                "give the employer's own employee number in the input",
            ))
        }
    };
    let parse_employment_date =
        |value: Option<&String>, field: &str, what: &str| -> Result<Option<Date>, DomainError> {
            let Some(value) = optional_input_text(value) else {
                return Ok(None);
            };
            if let Some(kind) = private_identifier(value) {
                return Err(invalid_private(field, kind));
            }
            Date::parse(value)
                .map(Some)
                .map_err(|_| invalid(field, &format!("{what} must be a date in YYYY-MM-DD form")))
        };
    let employment_start = parse_employment_date(
        employee.employment_start.as_ref(),
        "payslip.employee.employment_start",
        "the employment start",
    )?
    .ok_or_else(|| {
        missing(
            "payslip.employee.employment_start",
            "give the employment start date in the input",
        )
    })?;
    let employment_end = parse_employment_date(
        employee.employment_end.as_ref(),
        "payslip.employee.employment_end",
        "the employment end",
    )?;
    if employment_start > calculation.earnings_end {
        return Err(invalid(
            "payslip.employee.employment_start",
            "must not be after the earnings period end",
        ));
    }
    if let Some(end) = employment_end {
        if end < employment_start {
            return Err(invalid(
                "payslip.employee.employment_end",
                "must not be before the employment start date",
            ));
        }
        if end < calculation.earnings_start {
            return Err(invalid(
                "payslip.employee.employment_end",
                "must not be before the earnings period start",
            ));
        }
    }
    if let Some(kind) = private_identifier(calculation.employee_label) {
        return Err(invalid_private("employee_label", kind));
    }
    if let Some(kind) = private_identifier(calculation.pay_reference) {
        return Err(invalid(
            "pay_reference",
            &format!(
                "contains {}; use a payment reference that is not an identity code or bank account number, so the payslip can be written under it",
                kind.description()
            ),
        ));
    }

    Ok(Details {
        employer_name,
        business_id,
        address,
        contact,
        pension_insurer,
        employee_name,
        employee_number,
        employment_start,
        employment_end,
    })
}

fn calculation_id(calculation: &Output<'_>) -> String {
    let mut value = serde_json::to_value(calculation).expect("a computed wage serializes to JSON");
    if let Some(object) = value.as_object_mut() {
        // The identity names the wage calculation, not the current book state
        // (sealed proposals, blockers, warnings) or the chart names on it.
        for key in [
            "voucher_proposals",
            "voucher_blocker",
            "warnings",
            "accounts",
        ] {
            object.remove(key);
        }
    }
    let bytes = serde_json::to_vec(&value).expect("a JSON value serializes to bytes");
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    // Short enough for a person to read aloud from the page. It only tells the
    // calculations under one pay reference apart; it proves nothing.
    hex::encode(&hasher.finalize()[..6])
}

fn format_decimal(raw: &str, min_decimals: usize) -> String {
    let (negative, rest) = if let Some(rest) = raw.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = raw.strip_prefix('+') {
        (false, rest)
    } else {
        (false, raw)
    };
    let (integer, fraction) = rest.split_once('.').unwrap_or((rest, ""));
    let mut fraction = fraction.trim_end_matches('0').to_string();
    while fraction.len() < min_decimals {
        fraction.push('0');
    }
    let is_zero = integer.chars().all(|c| c == '0') && fraction.chars().all(|c| c == '0');
    let mut grouped = String::new();
    let digits = integer.chars().count();
    for (i, ch) in integer.chars().enumerate() {
        if i > 0 && (digits - i) % 3 == 0 {
            grouped.push(NBSP);
        }
        grouped.push(ch);
    }
    let mut out = String::new();
    if negative && !is_zero {
        out.push('−');
    }
    out.push_str(&grouped);
    if !fraction.is_empty() {
        out.push(',');
        out.push_str(&fraction);
    }
    out
}

fn eur(raw: &str) -> String {
    format_decimal(raw, 2)
}

fn eur_negative(raw: &str) -> String {
    let unsigned = raw.strip_prefix('-').unwrap_or(raw);
    let (integer, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let is_zero = integer.chars().all(|c| c == '0') && fraction.chars().all(|c| c == '0');
    if is_zero {
        format_decimal("0", 2)
    } else {
        format!("−{}", format_decimal(unsigned, 2))
    }
}

fn pct(raw: &str, min_decimals: usize) -> String {
    format!("{}{NBSP}%", format_decimal(raw, min_decimals))
}

fn escape_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn full_date(date: Date) -> String {
    let d = date.inner();
    format!("{}.{}.{}", d.day(), d.month(), d.year())
}

fn date_range(start: Date, end: Date) -> String {
    let a = start.inner();
    let b = end.inner();
    if a.year() == b.year() && a.month() == b.month() {
        if a.day() == b.day() {
            format!("{}.{}.{}", a.day(), a.month(), a.year())
        } else {
            format!("{}.–{}.{}.{}", a.day(), b.day(), b.month(), b.year())
        }
    } else if a.year() == b.year() {
        format!(
            "{}.{}.–{}.{}.{}",
            a.day(),
            a.month(),
            b.day(),
            b.month(),
            b.year()
        )
    } else {
        format!("{}–{}", full_date(start), full_date(end))
    }
}

fn line_name(line: &PayLine) -> &'static str {
    match &line.basis {
        PayBasis::Hourly {
            supplement_percent: Some(_),
            ..
        } => "Sunnuntaityön lisä",
        PayBasis::Hourly { .. } => "Tuntipalkka",
        PayBasis::WholeWeeks { .. } => "Viikkopalkka",
        PayBasis::PartialWeek { .. } => "Viikkopalkka, vajaa viikko",
    }
}

fn weeks_phrase(weeks: &str) -> String {
    if weeks == "1" {
        "1 viikko".to_string()
    } else {
        format!("{} viikkoa", format_decimal(weeks, 0))
    }
}

fn formula(line: &PayLine) -> String {
    match &line.basis {
        PayBasis::Hourly {
            hours,
            hourly_eur,
            supplement_percent,
        } => {
            let mut text = format!(
                "{} t × {} €",
                format_decimal(hours, 0),
                format_decimal(hourly_eur, 2)
            );
            if let Some(percent) = supplement_percent {
                let _ = write!(text, " × {}", pct(percent, 0));
            }
            text
        }
        PayBasis::WholeWeeks { weeks, weekly_eur } => format!(
            "{} × {} €",
            weeks_phrase(weeks),
            format_decimal(weekly_eur, 2)
        ),
        PayBasis::PartialWeek {
            hours,
            agreed_hours,
            weekly_eur,
        } => format!(
            "{} € × {} t ÷ {} t",
            format_decimal(weekly_eur, 2),
            format_decimal(hours, 0),
            format_decimal(agreed_hours, 0)
        ),
    }
}

const STYLE: &str = r#"
:root {
  color-scheme: light;
  --paper: #f5f1e6; --card: #fffdf7; --ink: #1f2a33; --soft: #55606a;
  --edge: #d8d0bb; --margin: #b4493c; --tint: #f3eee0;
  --serif: "Iowan Old Style", "Palatino Linotype", Palatino, "Book Antiqua", Charter, "Bitstream Charter", Cambria, Georgia, serif;
  --sans: system-ui, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif;
}
@media (prefers-color-scheme: dark) {
  :root {
    color-scheme: dark;
    --paper: #161c21; --card: #1c242a; --ink: #e4ddcd; --soft: #a4aaa9;
    --edge: #3d4a54; --margin: #d0705f; --tint: #232d34;
  }
}
* { box-sizing: border-box; }
body { margin: 0; background: var(--paper); color: var(--ink); font: 16px/1.5 var(--serif); -webkit-text-size-adjust: 100%; }

.sheet { position: relative; width: 210mm; max-width: 100%; min-height: 297mm; margin: 0 auto; padding: 14mm 16mm 12mm 22mm;
  background: var(--card); border: 1px solid var(--edge); font-size: 15px; line-height: 1.45; }
.sheet::before { content: ""; position: absolute; top: 0; bottom: 0; left: 14mm; border-left: 1.5px solid var(--margin); }
.sheet :is(h1, h2, p, dl, dd, table) { margin: 0; }
.sheet h1, .sheet h2 { font-weight: 400; }
.sheet h2 { font-size: 19px; line-height: 1.25; padding-bottom: 4px; border-bottom: 1.5px solid var(--ink); }
.sheet section { margin-top: 22px; }
.soft { color: var(--soft); }
.num { font-variant-numeric: tabular-nums lining-nums; white-space: nowrap; }
.b { display: inline-block; }

.sheet table { width: 100%; border-collapse: collapse; }
.sheet th, .sheet td { text-align: left; font-weight: 400; vertical-align: baseline; padding: 5px 0; border-bottom: 1px dotted var(--edge); }
.sheet thead th { font: 600 12.5px/1.3 var(--sans); color: var(--soft); vertical-align: bottom; border-bottom: 1px solid var(--ink); }
.sheet .r { width: 1%; text-align: right; padding-left: 14px; font-variant-numeric: tabular-nums lining-nums; white-space: nowrap; }
.sheet tr.sum :is(th, td) { font-weight: 700; border-bottom: 1px solid var(--ink); }
.sheet tr.net :is(th, td) { font-weight: 700; font-size: 19px; border-bottom: 4px double var(--ink); padding: 8px 0 6px; }
.sheet tr.net .r { padding-left: 14px; }
.basis { display: block; color: var(--soft); font-size: 13.5px; }

.head { display: flex; justify-content: space-between; align-items: baseline; gap: 20px; }
.head .doc { font-size: 19px; }
.notice { border: 1px solid var(--ink); padding: 9px 13px; margin-top: 18px; }
.notice b { display: block; }

.facts { display: grid; grid-template-columns: 1fr 1fr; gap: 0 28px; }
.facts > div { display: grid; grid-template-columns: 8.6em 1fr; gap: 10px; padding: 4px 0; border-bottom: 1px dotted var(--edge); font-size: 14px; }
.facts dt { color: var(--soft); }
.sheet .foot { margin-top: 14px; font-size: 13.5px; color: var(--soft); }
.calc-id { overflow-wrap: anywhere; }

/* 1. Maksu */
.pay { margin-top: 26px; }
.pay h1 { font-size: 21px; }
.pay .big { font-size: 68px; line-height: 1.1; letter-spacing: -.02em; }
.why td p { font-size: 13.5px; color: var(--soft); max-width: 40em; }
.why th { font-weight: 600; }
.year { display: grid; grid-template-columns: repeat(5, auto); justify-content: space-between; gap: 6px 16px; padding-top: 8px; }
.year dt { font-size: 13px; color: var(--soft); }
.year dd { font-size: 16px; }

/* Phone: the sheet is the page */
@media screen and (max-width: 640px) {
  .sheet { width: 100%; min-height: 0; padding: 20px 16px 26px 24px; border-width: 1px 0; }
  .sheet::before { left: 11px; }
  .facts { grid-template-columns: 1fr; }
  .pay .big { font-size: 56px; }
  .year { grid-template-columns: 1fr; gap: 0; padding-top: 0; }
  .year div { display: flex; justify-content: space-between; padding: 5px 0; border-bottom: 1px dotted var(--edge); }
  .year dt { font-size: 15px; }
  .sheet .r { padding-left: 8px; }
}

/* One A4 page, black on white, whatever the screen theme is */
@page { size: A4; margin: 12mm 14mm 11mm 12mm; }
@media print {
  :root {
    color-scheme: light;
    --paper: #fff; --card: #fff; --ink: #000; --soft: #333; --edge: #888; --margin: #000; --tint: #fff;
  }
  html, body { background: #fff; }
  .sheet { width: auto; min-height: 0; margin: 0; padding: 0 1px 0 8mm; border: 0; font-size: 10.6pt; }
  .sheet::before { left: 2mm; border-left-width: .75pt; }
  .sheet { font-size: 9.6pt; line-height: 1.32; }
  .sheet section { margin-top: 13px; }
  .sheet h2 { font-size: 12pt; padding-bottom: 2px; }
  .sheet :is(th, td) { padding-top: 2.5px; padding-bottom: 2.5px; }
  .sheet tr.net :is(th, td) { font-size: 12.5pt; padding: 4px 0 3px; }
  .sheet tr.net .r { padding-left: 14px; }
  .basis, .why td p, .sheet .foot, .year dt, .facts > div { font-size: 8.6pt; }
  .sheet .foot { margin-top: 8px; }
  .facts > div { padding: 2px 0; }
  .year { padding-top: 4px; }
  .year dd { font-size: 10pt; }
  .notice { margin-top: 11px; padding: 5px 10px; }
  .pay { margin-top: 12px; }
  .pay .big { font-size: 38pt; }
  .maksu.sheet { font-size: 10.2pt; line-height: 1.32; }
  .maksu section { margin-top: 13px; }
  .maksu .basis { display: inline; margin-left: 8px; }
  .maksu :is(th, td) { padding-top: 2.8px; padding-bottom: 2.8px; }
  .maksu :is(.basis, .why td p, .foot, .year dt, .facts > div) { font-size: 9pt; }
  .sheet tr, .notice, .facts > div { break-inside: avoid; }
}
"#;

fn fact(label: &str, value: &str) -> String {
    format!("<div><dt>{label}</dt><dd>{value}</dd></div>")
}

fn num(value: &str) -> String {
    format!("<span class=\"num\">{value}</span>")
}

fn render_html(
    calculation: &Output<'_>,
    details: &Details,
    calculation_id: &str,
) -> Result<String, DomainError> {
    let ytd = calculation.year_totals_after.as_ref().ok_or_else(|| {
        missing(
            "year_totals_before",
            "the payslip needs the payment year's totals before this payment; give them in the input so the command can return the totals after it",
        )
    })?;
    let daily = calculation.daily_allowance_in_withholding.as_ref().ok_or_else(|| {
        missing(
            "daily_allowance_applies",
            "state whether the employee's daily allowance contribution applies so the payslip can say what the withholding includes",
        )
    })?;

    let employer_name = escape_html(&details.employer_name);
    let business_id = escape_html(&details.business_id);
    let address = escape_html(&details.address);
    let contact = escape_html(&details.contact);
    let pension_insurer = escape_html(&details.pension_insurer);
    let employee_name = escape_html(&details.employee_name);
    let employee_number = escape_html(&details.employee_number);
    let pay_reference = escape_html(calculation.pay_reference);
    let period = escape_html(&date_range(
        calculation.earnings_start,
        calculation.earnings_end,
    ));
    let paid = escape_html(&full_date(calculation.payment_date));
    let gross = eur(&calculation.gross.amount_str());
    let total_deductions = eur(&calculation.total_deductions.amount_str());
    let net = eur(&calculation.net.amount_str());

    let mut html = String::new();
    html.push_str("<!doctype html>\n<html lang=\"fi\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    let _ = writeln!(
        html,
        "<meta name=\"aggountant-calculation\" content=\"{}\">",
        escape_html(calculation_id)
    );
    let _ = writeln!(
        html,
        "<title>Palkkalaskelma · {}</title>",
        escape_html(&date_range(
            calculation.earnings_start,
            calculation.earnings_end
        ))
    );
    html.push_str("<style>");
    html.push_str(STYLE);
    html.push_str("</style>\n</head>\n<body>\n<article class=\"sheet maksu\">\n");
    let _ = writeln!(
        html,
        "  <div class=\"head\"><span class=\"doc\">{employer_name}</span><span class=\"doc\">Palkkalaskelma</span></div>"
    );
    let _ = writeln!(
        html,
        "  <div class=\"pay\"><h1>{employee_name}, sinulle maksetaan {}</h1><p class=\"big num\">{net}{NBSP}€</p><p>Työstä ajalta {}. Palkka {}{NBSP}€, vähennykset {}{NBSP}€.</p></div>",
        num(&paid),
        num(&period),
        num(&gross),
        num(&total_deductions),
    );

    if calculation.withholding.ceiling_crossed == Some(true) {
        let extra = calculation
            .withholding
            .bands
            .iter()
            .find(|band| band.kind == "additional")
            .map(|band| pct(&band.percent, 0))
            .unwrap_or_else(|| "?".to_string());
        let _ = writeln!(
            html,
            "  <div class=\"notice\"><b>Verokorttisi tuloraja ylittyi tässä maksussa.</b> Ylittävästä osasta pidätetään lisäprosentti {}, myös seuraavissa maksuissa. Jos prosentti on liian suuri, voit hakea uuden verokortin OmaVerosta ja antaa sen työnantajalle.</div>",
            num(&extra)
        );
    }

    html.push_str("  <section><h2>Mistä palkka tulee</h2><table><tbody>\n");
    for line in &calculation.pay_lines {
        let name = escape_html(line_name(line));
        let formula = escape_html(&formula(line));
        let amount = eur(&line.amount.amount_str());
        let _ = writeln!(
            html,
            "    <tr><td>{name}<span class=\"basis\">{formula}</span></td><td class=\"r\">{amount}</td></tr>"
        );
    }
    let _ = writeln!(
        html,
        "    <tr class=\"sum\"><th scope=\"row\">Palkka ennen vähennyksiä</th><td class=\"r\">{gross}</td></tr></tbody></table></section>"
    );

    let bands: Vec<_> = calculation
        .withholding
        .bands
        .iter()
        .filter(|band| !band.basis.amount().is_zero())
        .collect();
    let tax_text = if bands.len() > 1 {
        let parts: Vec<String> = bands
            .iter()
            .map(|band| {
                format!(
                    "{} × {} = {}",
                    num(&pct(&band.percent, 0)),
                    num(&format!("{}{NBSP}€", eur(&band.basis.amount_str()))),
                    num(&format!("{}{NBSP}€", eur(&band.amount.amount_str())))
                )
            })
            .collect();
        format!(
            "{}. Ensimmäinen osa mahtui tulorajaan, toinen ylitti sen.",
            parts.join(" ja ")
        )
    } else if let Some(band) = bands.first() {
        if band.kind == "no_card" {
            format!("Ei verokorttia, {} palkasta.", num(&pct(&band.percent, 0)))
        } else {
            let tax_name = if band.kind == "additional" {
                "lisäprosentti"
            } else {
                "perusprosentti"
            };
            format!(
                "Verokorttisi {tax_name}, {} palkasta.",
                num(&pct(&band.percent, 0))
            )
        }
    } else {
        return Err(refuse(
            "PAYSLIP_CALCULATION_UNSUPPORTED",
            "the calculation carries no withholding band to show on the payslip",
        ));
    };
    let daily_text = if daily.amount().is_zero() {
        "Sisältää sairausvakuutuksen sairaanhoitomaksun; päivärahamaksua ei pidätetä."
    } else {
        "Sisältää sairausvakuutuksen sairaanhoito- ja päivärahamaksun."
    };
    let tax_explanation = format!(
        "Vero, jonka työnantaja maksaa puolestasi Verohallinnolle. {tax_text} {daily_text}"
    );
    let why_row = |name: &str, amount: &str, explanation: &str| -> String {
        format!("<tr><td><b>{name}</b><p>{explanation}</p></td><td class=\"r\">{amount}</td></tr>")
    };
    let tax_amount = eur_negative(&calculation.withholding.amount.amount_str());
    let tyel_amount = eur_negative(&calculation.employee_tyel.amount_str());
    let unemployment_amount = eur_negative(&calculation.employee_unemployment.amount_str());
    let tyel_explanation = format!(
        "Sinun osuutesi työeläkevakuutuksesta, {} palkasta. Työnantaja maksaa oman osuutensa päälle.",
        num(&pct(calculation.employee_tyel_percent(), 2))
    );
    let unemployment_explanation = format!(
        "Sinun osuutesi työttömyysturvan rahoituksesta, {} palkasta. Menee Työllisyysrahastolle.",
        num(&pct(calculation.employee_unemployment_percent(), 0))
    );
    html.push_str(
        "  <section><h2>Mitä palkasta vähennetään ja miksi</h2><table class=\"why\"><tbody>\n",
    );
    let _ = writeln!(
        html,
        "    {}{}{}",
        why_row("Ennakonpidätys", &tax_amount, &tax_explanation),
        why_row("Työeläkemaksu", &tyel_amount, &tyel_explanation),
        why_row(
            "Työttömyysvakuutusmaksu",
            &unemployment_amount,
            &unemployment_explanation
        )
    );
    let _ = writeln!(
        html,
        "    <tr class=\"net\"><th scope=\"row\">Sinulle maksetaan</th><td class=\"r\">{net}{NBSP}€</td></tr></tbody></table></section>"
    );

    let year_title = if ytd.payments == 1 {
        format!("Vuonna {} yhteensä, ensimmäinen maksu", ytd.year)
    } else {
        format!("Vuonna {} yhteensä, {} maksua", ytd.year, ytd.payments)
    };
    let year_items = [
        ("Bruttopalkka", ytd.gross.amount_str()),
        ("Ennakonpidätys", ytd.withholding.amount_str()),
        ("Työeläkemaksu", ytd.tyel.amount_str()),
        ("Työttömyysvak.maksu", ytd.unemployment.amount_str()),
        ("Maksettu sinulle", ytd.net.amount_str()),
    ]
    .into_iter()
    .map(|(label, amount)| {
        format!(
            "<div><dt>{label}</dt><dd>{}{NBSP}€</dd></div>",
            eur(&amount)
        )
    })
    .collect::<String>();
    let _ = writeln!(
        html,
        "  <section><h2>{year_title}</h2><dl class=\"year num\">{year_items}</dl></section>"
    );

    let employment = match details.employment_end {
        Some(end) => format!(
            "{}–{}",
            num(&escape_html(&full_date(details.employment_start))),
            num(&escape_html(&full_date(end)))
        ),
        None => format!(
            "{} alkaen",
            num(&escape_html(&full_date(details.employment_start)))
        ),
    };
    let parties = [
        fact(
            "Työnantaja",
            &format!("{employer_name}, {}<br>{address}", num(&business_id)),
        ),
        fact(
            "Työntekijä",
            &format!("{employee_name}<br>työntekijänumero {employee_number}"),
        ),
        fact("Palkkakausi", &num(&period)),
        fact("Maksupäivä", &num(&paid)),
    ]
    .concat();
    let tax_card = if calculation.withholding.income_ceiling.is_some() {
        let basic = calculation
            .withholding
            .bands
            .iter()
            .find(|band| band.kind == "basic")
            .map(|band| pct(&band.percent, 0))
            .ok_or_else(|| {
                refuse(
                    "PAYSLIP_CALCULATION_UNSUPPORTED",
                    "the calculation carries no basic withholding band for the payslip",
                )
            })?;
        let extra = calculation
            .withholding
            .bands
            .iter()
            .find(|band| band.kind == "additional")
            .map(|band| pct(&band.percent, 0))
            .ok_or_else(|| {
                refuse(
                    "PAYSLIP_CALCULATION_UNSUPPORTED",
                    "the calculation carries no additional withholding band for the payslip",
                )
            })?;
        let valid_from = calculation.withholding.valid_from.ok_or_else(|| {
            refuse(
                "PAYSLIP_CALCULATION_UNSUPPORTED",
                "the calculation carries no tax-card validity for the payslip",
            )
        })?;
        let valid_to = calculation.withholding.valid_to.ok_or_else(|| {
            refuse(
                "PAYSLIP_CALCULATION_UNSUPPORTED",
                "the calculation carries no tax-card validity for the payslip",
            )
        })?;
        let validity = date_range(valid_from, valid_to);
        let card = format!(
            "{}, tulorajan yli {}<br>{}",
            num(&basic),
            num(&extra),
            num(&escape_html(&validity))
        );
        let ceiling = calculation
            .withholding
            .income_ceiling
            .as_ref()
            .ok_or_else(|| {
                refuse(
                    "PAYSLIP_CALCULATION_UNSUPPORTED",
                    "the calculation carries no tax-card ceiling for the payslip",
                )
            })?;
        let remaining = calculation
            .withholding
            .ceiling_remaining
            .as_ref()
            .ok_or_else(|| {
                refuse(
                    "PAYSLIP_CALCULATION_UNSUPPORTED",
                    "the calculation carries no ceiling balance for the payslip",
                )
            })?;
        let limit = format!(
            "{}{NBSP}€<br>jäljellä {}{NBSP}€",
            num(&eur(&ceiling.amount_str())),
            num(&eur(&remaining.amount_str()))
        );
        Some((card, limit))
    } else {
        let rate = bands
            .first()
            .map(|band| pct(&band.percent, 0))
            .unwrap_or_else(|| "?".to_string());
        Some((
            format!("Ei verokorttia<br>{} palkasta", num(&rate)),
            "Ei tulorajaa".to_string(),
        ))
    };
    let (card, limit) = tax_card.expect("tax card facts were built");
    let rest = [
        fact("Työsuhde", &employment),
        fact("Eläkevakuutus", &pension_insurer),
        fact("Verokortti", &card),
        fact("Tuloraja", &limit),
    ]
    .concat();
    let _ = writeln!(
        html,
        "  <section><h2>Laskelman tiedot</h2><dl class=\"facts\">{parties}{rest}</dl></section>"
    );
    let _ = writeln!(
        html,
        "  <p class=\"foot\">Vuosi luetaan maksupäivän mukaan. Säilytä laskelma: tarkista siitä palkkasi, verotuksesi ja työeläkeotteesi. Jos jokin ei täsmää, kysy: {contact}.<br>Laskelman tunniste: <span class=\"calc-id\">{} / {}</span></p>",
        pay_reference,
        escape_html(calculation_id)
    );
    html.push_str("</article>\n</body>\n</html>\n");
    Ok(html)
}

/// Resolve the payslip facts from the input and the home, then render the
/// payslip for this exact calculation.
pub fn render(
    calculation: &Output<'_>,
    input: Option<&PayslipInput>,
    home: &HomeEmployerFacts,
) -> Result<RenderedPayslip, DomainError> {
    let details = resolve_details(calculation, input, home)?;
    let calculation_id = calculation_id(calculation);
    let html = render_html(calculation, &details, &calculation_id)?;
    // The file name also carries a hash of the rendered facts, so changing the
    // employee, employer or other shown fact keeps the earlier payslip rather
    // than silently replacing it; the same facts still give the same file.
    let mut facts_hasher = Sha256::new();
    facts_hasher.update(html.as_bytes());
    let facts_id = hex::encode(&facts_hasher.finalize()[..6]);
    let file_name = format!(
        "{}-{}-{}.html",
        calculation.pay_reference, calculation_id, facts_id
    );
    Ok(RenderedPayslip {
        calculation_id,
        file_name,
        html,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finnish_numbers_use_a_comma_and_non_breaking_space() {
        assert_eq!(format_decimal("1234.50", 2), "1\u{a0}234,50");
        assert_eq!(format_decimal("1000", 2), "1\u{a0}000,00");
        assert_eq!(format_decimal("37.5", 0), "37,5");
        assert_eq!(format_decimal("7.30", 2), "7,30");
        assert_eq!(pct("7.30", 2), "7,30\u{a0}%");
        assert_eq!(pct("12.5", 0), "12,5\u{a0}%");
        assert_eq!(eur_negative("125.00"), "−125,00");
        assert_eq!(eur_negative("0.00"), "0,00");
    }

    #[test]
    fn html_escaping_covers_every_input_value() {
        assert_eq!(
            escape_html("<script>\"&'</script>"),
            "&lt;script&gt;&quot;&amp;&#39;&lt;/script&gt;"
        );
    }

    #[test]
    fn private_identifiers_are_recognised_without_echoing_them() {
        for value in [
            "010190\u{2013}900P",
            "010190\u{2212}900P",
            "131052-308T",
            "010101A123N",
            "010101-A-123N",
            "010101 - A - 123N",
            "010190-900P",
            "010190-900p",
            "010190900P",
            "010190 - 900P",
            "Aino 010190 - 900p",
        ] {
            assert!(
                matches!(
                    private_identifier(value),
                    Some(PrivateIdentifier::PersonalIdentityCode)
                ),
                "{value}"
            );
        }
        for value in [
            "FI2112345600000785",
            "FI21 1234 5600 0007 85",
            "FI 21 1234 5600 0007 85",
            "FI-21-1234-5600-0007-85",
            "FI21-1234-5600-0007-85",
            "tili fi21 1234 5600 0007 85",
            "tili fi21-1234-5600-0007-85",
            "FI2112345600000785202701",
            "GB82WEST12345698765432",
            "OM810180000001299123456",
            "tiliFI2112345600000785",
            "tiliFI21 1234 5600 0007 85",
        ] {
            assert!(
                matches!(
                    private_identifier(value),
                    Some(PrivateIdentifier::BankAccountNumber)
                ),
                "{value}"
            );
        }
        for value in [
            "PR20270108AINO01",
            // These pass mod 97 but are not account numbers.
            "PR20270716AINO01",
            "PR20270326AINO02",
            "PR20270813AINO01",
            "Esimerkkikatu 63 00100 Helsinki",
            "Mallitie 16 00100 Helsinki",
            "Mallitie 26 00100 Helsinki Suomi",
            "FI2112345600000786",
            "1234567-1",
            "2026-12-01",
            "1.12.2026",
            "010190-9001",
            "+358 40 1234567",
            "040-123 4567",
            "040123-4567",
            "010 190 900 palkka-asiat",
            "010190900 palkka-asiat",
            "Aino Mallikas",
        ] {
            assert!(
                private_identifier(value).is_none(),
                "ordinary text refused: {value}"
            );
        }
    }
}
