//! Display-time detection of personal identifiers in free text.
//!
//! Legacy automation and imported records may carry a personal identity code or
//! bank account in a name or id. Anything shown to an agent or printed in a
//! report masks such text rather than copying it; the usual input validation
//! is not enough for records that predate it.

use crate::{FinnishPersonId, Iban};

/// A control or bidirectional override character that must not reach output.
pub fn unsafe_display_char(c: char) -> bool {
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

/// Whether `text` looks like it contains an identity code or bank account, or
/// unsafe display characters. Legacy ids use the stricter checksum-valid test
/// in [`redact_identifier`] because dates and ordinary ids would otherwise
/// disappear.
pub fn contains_sensitive_identifier(text: &str) -> bool {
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

/// Whether a legacy id must be hidden from `employee list` output: only a
/// checksum-valid identifier or unsafe text.
pub fn redact_identifier(id: &str) -> bool {
    id.chars().any(unsafe_display_char)
        || has_hetu(&compact(id, false))
        || has_hetu_with_space(id)
        || has_iban(id, &compact(id, true))
}

/// The display form of free text that may hold a personal identifier.
pub fn safe_display(text: &str) -> &str {
    if contains_sensitive_identifier(text) {
        "[redacted]"
    } else {
        text
    }
}
