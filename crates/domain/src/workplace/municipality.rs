use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use super::{refuse, ClaimantRefusal, Place, RefusalCode};
use crate::travel::fi::is_country_code;

type Municipality = (&'static str, &'static str, &'static str);

static MUNICIPALITIES_BY_NAME: LazyLock<BTreeMap<String, Municipality>> = LazyLock::new(|| {
    let rows: Vec<(&str, &str, &str)> =
        serde_json::from_str(include_str!("../../data/fi-municipalities.json"))
            .expect("bundled Finnish municipality list");
    let mut names = BTreeMap::new();
    for row @ (code, fi, sv) in rows {
        let mut insert = |name: &str| {
            let previous = names.insert(name.to_lowercase(), row);
            assert!(
                previous.is_none_or(|previous| previous == row),
                "ambiguous bundled municipality name: {name}"
            );
        };
        insert(fi);
        insert(sv);
        // Statistics Finland's Finnish label for 478 also includes its Swedish name.
        if code == "478" {
            insert("Maarianhamina");
        }
    }
    names
});

fn finnish_municipality(name: &str) -> Option<Municipality> {
    MUNICIPALITIES_BY_NAME
        .get(&name.trim().to_lowercase())
        .copied()
}

/// The explicitly confirmed locality of a place abroad, not parsed from a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForeignLocality {
    pub country: String,
    pub locality: String,
    #[serde(default)]
    pub confirm_finnish_name: bool,
}

/// The location identity shown after recording a place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum ResolvedMunicipality {
    Finnish {
        finnish_code: &'static str,
        name_fi: &'static str,
        name_sv: &'static str,
    },
    Foreign {
        country: String,
        locality: String,
    },
}

impl From<ResolvedMunicipality> for WorkplaceMunicipality {
    fn from(resolved: ResolvedMunicipality) -> Self {
        match resolved {
            ResolvedMunicipality::Finnish { finnish_code, .. } => {
                Self::FinnishCode(finnish_code.into())
            }
            ResolvedMunicipality::Foreign { country, .. } => Self::ForeignCountry(country),
        }
    }
}

/// Derived when recording a workplace, not a second location supplied by the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkplaceMunicipality {
    FinnishCode(String),
    ForeignCountry(String),
}

impl Place {
    pub fn resolve_municipality(&self) -> Result<ResolvedMunicipality, ClaimantRefusal> {
        resolve(
            self.municipality.as_deref(),
            self.foreign.as_ref(),
            &self.place_id,
        )
    }
}

fn resolve(
    municipality: Option<&str>,
    foreign: Option<&ForeignLocality>,
    place_id: &str,
) -> Result<ResolvedMunicipality, ClaimantRefusal> {
    let problem = |message| {
        refuse(
            RefusalCode::MunicipalityUnknown,
            format!("place {place_id:?}: {message}"),
        )
    };
    match (municipality, foreign) {
        (Some(name), None) => match finnish_municipality(name) {
            Some((finnish_code, name_fi, name_sv)) => Ok(ResolvedMunicipality::Finnish {
                finnish_code,
                name_fi,
                name_sv,
            }),
            None => Err(problem(format!(
                "municipality {name:?} does not resolve; use the official Finnish or Swedish \
                 municipality name, not the postal district. For a place abroad, record a place \
                 with separate foreign.country and foreign.locality fields and correct any \
                 workplace entry that names the old place"
            ))),
        },
        (None, Some(foreign)) => {
            let country = &foreign.country;
            let locality = foreign.locality.trim();
            if !is_country_code(country) || matches!(country.as_str(), "FI" | "AX") {
                return Err(problem(format!("foreign country {country:?} must be a non-Finnish uppercase country code; use municipality for mainland Finland or Åland")));
            }
            if locality.is_empty() {
                return Err(problem("foreign.locality must not be blank".into()));
            }
            if let Some((code, fi, sv)) = finnish_municipality(locality) {
                if !foreign.confirm_finnish_name {
                    return Err(problem(format!(
                        "foreign locality {locality:?} matches Finnish municipality {code} ({fi} / {sv}); \
                         use municipality for a place in Finland, or set foreign.confirm_finnish_name \
                         to true only after the user confirms this is a place in {country}"
                    )));
                }
            }
            Ok(ResolvedMunicipality::Foreign {
                country: country.clone(),
                locality: locality.into(),
            })
        }
        _ => Err(problem(
            "provide either municipality or foreign (country and locality), not both".into(),
        )),
    }
}

pub(super) fn recorded_or_legacy(
    place: &Place,
    recorded: Option<&WorkplaceMunicipality>,
) -> Result<WorkplaceMunicipality, ClaimantRefusal> {
    match recorded {
        Some(recorded @ WorkplaceMunicipality::FinnishCode(_)) => Ok(recorded.clone()),
        // A country alone never proves that the place was recorded as explicitly foreign.
        Some(WorkplaceMunicipality::ForeignCountry(_)) | None => {
            place.resolve_municipality().map(Into::into)
        }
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
                secondary.place_id,
                secondary.municipality.as_deref().unwrap_or(""),
                primary.place_id,
                primary.municipality.as_deref().unwrap_or("")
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
                assert_eq!(finnish_municipality(&name).unwrap().0, code);
            }
        }
    }

    #[test]
    fn resolves_official_names_and_explicit_foreign_localities_only() {
        let domestic = |name| resolve(Some(name), None, "office").map(WorkplaceMunicipality::from);
        for (name, code) in [
            ("Helsinki", "091"),
            ("  HELSINGFORS\t", "091"),
            ("Esbo", "049"),
            ("Mariehamn", "478"),
            ("Maarianhamina", "478"),
            ("  KÖKAR  ", "318"),
        ] {
            assert_eq!(
                domestic(name).unwrap(),
                WorkplaceMunicipality::FinnishCode(code.into())
            );
        }
        for name in [
            "Helsinkki",
            "Tampereen kaupunki",
            "Stockholm",
            "SE:Stockholm",
            "St:Michel",
        ] {
            assert_eq!(
                domestic(name).unwrap_err().code,
                RefusalCode::MunicipalityUnknown
            );
        }
        let abroad = |country: &str, locality: &str, confirm_finnish_name| {
            resolve(
                None,
                Some(&ForeignLocality {
                    country: country.into(),
                    locality: locality.into(),
                    confirm_finnish_name,
                }),
                "office",
            )
        };
        assert_eq!(
            abroad("SE", "Stockholm", false).unwrap(),
            ResolvedMunicipality::Foreign {
                country: "SE".into(),
                locality: "Stockholm".into()
            }
        );
        for (country, locality) in [
            ("SE", " "),
            ("ZZ", "Stockholm"),
            ("FI", "Helsinki"),
            ("AX", "Mariehamn"),
            ("SE", " helsingFORS "),
            ("SE", "Helsinki"),
        ] {
            assert_eq!(
                abroad(country, locality, false).unwrap_err().code,
                RefusalCode::MunicipalityUnknown
            );
        }
        assert!(abroad("SE", "Helsinki", true).is_ok());
    }
}
