use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use super::{refuse, ClaimantRefusal, Place, RefusalCode};
use crate::travel::fi::is_country_code;

static CODES_BY_NAME: LazyLock<BTreeMap<String, &'static str>> = LazyLock::new(|| {
    let rows: Vec<(&str, &str, &str)> =
        serde_json::from_str(include_str!("../../data/fi-municipalities.json"))
            .expect("bundled Finnish municipality list");
    let mut names = BTreeMap::new();
    for (code, fi, sv) in rows {
        for name in [fi, sv] {
            insert_name(&mut names, name, code);
        }
        // Statistics Finland's Finnish label for 478 also includes its Swedish name.
        if code == "478" {
            insert_name(&mut names, "Maarianhamina", code);
        }
    }
    names
});

fn insert_name(names: &mut BTreeMap<String, &'static str>, name: &str, code: &'static str) {
    let previous = names.insert(name.to_lowercase(), code);
    assert!(
        previous.is_none_or(|previous| previous == code),
        "ambiguous bundled municipality name: {name}"
    );
}

/// Derived when recording a workplace, not a second location supplied by the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkplaceMunicipality {
    FinnishCode(String),
    ForeignCountry(String),
}

impl WorkplaceMunicipality {
    /// A legacy workplace assertion establishes a Finnish name only. An explicit
    /// foreign country and locality must be confirmed in a new assertion.
    pub(super) fn resolve(
        name: &str,
        place_id: &str,
        allow_foreign: bool,
    ) -> Result<Self, ClaimantRefusal> {
        if let Some(code) = CODES_BY_NAME.get(&name.trim().to_lowercase()) {
            return Ok(Self::FinnishCode((*code).into()));
        }
        if allow_foreign {
            if let Some((country, locality)) = name.trim().split_once(':') {
                let country = country.trim().to_ascii_uppercase();
                if is_country_code(&country)
                    && !matches!(country.as_str(), "FI" | "AX")
                    && !locality.trim().is_empty()
                {
                    return Ok(Self::ForeignCountry(country));
                }
            }
        }
        Err(refuse(
            RefusalCode::MunicipalityUnknown,
            format!(
                "place {place_id:?}: municipality {name:?} does not resolve; check the official \
                 Finnish or Swedish municipality name, not the postal district. For a place \
                 abroad, confirm the country and locality as COUNTRY:Locality (e.g. SE:Stockholm) \
                 and record or correct its workplace entry"
            ),
        ))
    }
}

pub(super) fn recorded_or_legacy(
    place: &Place,
    recorded: Option<&WorkplaceMunicipality>,
) -> Result<WorkplaceMunicipality, ClaimantRefusal> {
    match recorded {
        Some(recorded) => Ok(recorded.clone()),
        None => WorkplaceMunicipality::resolve(&place.municipality, &place.place_id, false),
    }
}

/// The one location test for a secondary workplace, on writes and on trips.
pub(super) fn check_secondary_location(
    secondary: &Place,
    secondary_identity: &WorkplaceMunicipality,
    primary: &Place,
    primary_identity: &WorkplaceMunicipality,
) -> Result<(), ClaimantRefusal> {
    use WorkplaceMunicipality::{FinnishCode, ForeignCountry};
    match (secondary_identity, primary_identity) {
        (FinnishCode(a), FinnishCode(b)) if a == b => Err(refuse(
            RefusalCode::SecondaryWorkplaceInvalid,
            format!(
                "secondary place {:?} ({}) and primary place {:?} ({}) are in the same \
                 municipality ({a}); a second regular place in the same municipality has role \
                 \"regular_other\" (VH/630/00.01.00/2026 4.1, 3.2)",
                secondary.place_id, secondary.municipality, primary.place_id, primary.municipality
            ),
        )),
        (ForeignCountry(_), ForeignCountry(_)) => Err(refuse(
            RefusalCode::ForeignWorkplacesNotCompared,
            format!(
                "aggountant does not compare two foreign workplaces ({:?} and {:?}); this is a \
                 limit of the program, not a judgement about tax treatment",
                secondary.place_id, primary.place_id
            ),
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_rows_have_distinct_three_digit_codes_and_nonempty_names() {
        let rows: Vec<(String, String, String)> =
            serde_json::from_str(include_str!("../../data/fi-municipalities.json")).unwrap();
        assert_eq!(rows.len(), 308);
        assert!(rows.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for (code, fi, sv) in rows {
            assert_eq!(code.len(), 3);
            assert!(code.bytes().all(|b| b.is_ascii_digit()));
            for name in [fi, sv] {
                assert!(!name.is_empty());
                assert_eq!(name.trim(), name);
                assert_eq!(CODES_BY_NAME[&name.to_lowercase()], code);
            }
        }
    }

    #[test]
    fn resolves_official_names_and_explicit_foreign_localities_only() {
        use WorkplaceMunicipality::{FinnishCode, ForeignCountry};
        let resolve =
            |name, allow_foreign| WorkplaceMunicipality::resolve(name, "office", allow_foreign);
        for (name, code) in [
            ("Helsinki", "091"),
            ("  HELSINGFORS\t", "091"),
            ("Esbo", "049"),
            ("Mariehamn", "478"),
            ("Maarianhamina", "478"),
            ("  KÖKAR  ", "318"),
        ] {
            assert_eq!(resolve(name, false).unwrap(), FinnishCode(code.into()));
        }
        assert_eq!(
            resolve(" se:Stockholm  ", true).unwrap(),
            ForeignCountry("SE".into())
        );
        for name in [
            "Helsinkki",
            "Tampereen kaupunki",
            "Stockholm",
            "SE: ",
            "ZZ:Stockholm",
            "FI:Helsinki",
            "AX:Mariehamn",
        ] {
            assert_eq!(
                resolve(name, true).unwrap_err().code,
                RefusalCode::MunicipalityUnknown
            );
        }
        assert!(resolve("SE:Stockholm", false).is_err());
    }
}
