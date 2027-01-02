//! Form state, separate from terminal events and drawing. The field set never
//! changes: only applicability, status, focus and contents do.
use aggountant_domain::{
    workplace::{ClaimantFact, FactBody, FactChange, FactEntry, FactKind, NewFact},
    TaxCard,
};
use aggountant_ledger::{EmployeeState, PaymentDeclaration, PaymentKind};
use aggountant_model::{Date, FinnishPersonId};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use super::{
    draft::{name_ok, tax_input_ok, Draft},
    mask_hetu, mask_iban, safe_id_output, CliError, Language,
};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(usize)]
pub(super) enum Field {
    Name,
    Paid,
    Relationship,
    ValidFrom,
    PartOwner,
    Hetu,
    Iban,
    WhyIban,
    TaxCard,
    WhyTaxCard,
    ConfirmedBy,
    Save,
}
use Field::*;

pub(super) const FIELDS: [Field; 12] = [
    Name,
    Paid,
    Relationship,
    ValidFrom,
    PartOwner,
    Hetu,
    Iban,
    WhyIban,
    TaxCard,
    WhyTaxCard,
    ConfirmedBy,
    Save,
];

impl Field {
    pub fn label(self, l: Language) -> &'static str {
        let (fi, en) = match self {
            Name => ("Nimi", "Name"),
            Paid => ("Maksetaan", "Paid"),
            Relationship => ("Suhde yhtiöön", "Relationship"),
            ValidFrom => ("Voimassa alkaen", "Valid from"),
            PartOwner => ("Pääomaosakas", "Part-owner"),
            Hetu => ("Henkilötunnus", "Identity code"),
            Iban => ("Tilinumero", "IBAN"),
            WhyIban => ("Tili puuttuu", "No account"),
            TaxCard => ("Ennakonpidätys", "Withholding"),
            WhyTaxCard => ("Kortti puuttuu", "No tax card"),
            ConfirmedBy => ("Vahvistaja", "Confirmed by"),
            Save => ("Tallenna rekisteriin", "Save to register"),
        };
        l.text(fi, en)
    }

    pub fn explanation(self, l: Language) -> &'static str {
        let (fi, en) = match self {
            Name => (
                "Nimestä tunnistat, kenen tietoja muokkaat.",
                "The name identifies whose record you are editing.",
            ),
            Paid => (
                "Ratkaisee, tarvitaanko tilinumero ja verokortti.",
                "Determines whether an account and tax card are needed.",
            ),
            Relationship => (
                "Korvausten laskenta tarvitsee tiedon suhteesta yhtiöön.",
                "Expense claims need the relationship to the company.",
            ),
            ValidFrom => (
                "Mistä päivästä alkaen tieto on voimassa?",
                "The first day these facts apply.",
            ),
            PartOwner => (
                "Tulorekisteri: Osakasasemassa maksajaan.",
                "Incomes Register: part-owner of the payer.",
            ),
            Hetu => (
                "Tulorekisteri yksilöi tulonsaajan henkilötunnuksella.",
                "The Incomes Register identifies the payee by this code.",
            ),
            Iban => (
                "Palkan maksutili. Matkakorvauksiin sitä ei tarvita.",
                "The account for wages. Not needed for travel expenses.",
            ),
            WhyIban => (
                "Palkkaa ei voi maksaa ennen kuin tilinumero on annettu.",
                "Payroll needs an account before wages can be paid.",
            ),
            TaxCard => (
                "Verokortin prosentti. Matkakorvauksiin sitä ei tarvita.",
                "Tax card percentage. Not needed for travel expenses.",
            ),
            WhyTaxCard => (
                "Palkkaa ei voi laskea ennen kuin verokortti on annettu.",
                "Payroll needs the tax card to compute wages.",
            ),
            ConfirmedBy => (
                "Kenen vahvistamana tiedot kirjataan?",
                "Whose confirmation is recorded for the claimant facts?",
            ),
            Save => (
                "Enter tallentaa; ↑ palaa kenttiin.",
                "Enter saves; ↑ returns to the fields.",
            ),
        };
        l.text(fi, en)
    }

    // The tags are the serialized values; the labels are the two terminal locales.
    pub fn choices(self) -> &'static [(&'static str, &'static str, &'static str)] {
        match self {
            Paid => &[
                ("wage", "palkkaa", "wages"),
                (
                    "travel_only",
                    "vain matkakorvauksia",
                    "travel expenses only",
                ),
            ],
            Relationship => &[
                ("employee", "työntekijä", "employee"),
                ("managing_director", "toimitusjohtaja", "managing director"),
                ("board_member", "hallituksen jäsen", "board member"),
                ("unpaid_owner", "palkaton osakas", "unpaid owner"),
                (
                    "other_fee_recipient",
                    "muu palkkion saaja",
                    "other fee recipient",
                ),
            ],
            PartOwner => &[("no", "ei", "no"), ("yes", "kyllä", "yes")],
            WhyIban | WhyTaxCard => &[
                ("later", "saan sen myöhemmin", "available later"),
                ("no_wages_yet", "palkkaa ei makseta vielä", "no wages yet"),
            ],
            _ => &[],
        }
    }

    pub fn secret(self) -> bool {
        matches!(self, Hetu | Iban)
    }
}

pub(super) struct Form {
    pub id: String,
    record: Option<EmployeeState>,
    draft: Option<Draft>,
    need_relationship: bool,
    need_owner: bool,
    v: [String; FIELDS.len()],
    erase_iban: bool,
    deferred: [bool; FIELDS.len()],
    asked: Vec<Field>,
}

impl Form {
    pub fn new(
        id: String,
        record: Option<EmployeeState>,
        draft: Option<Draft>,
        facts: &[ClaimantFact],
    ) -> Self {
        let has_fact = |kind| {
            facts
                .iter()
                .any(|fact| fact.change.entry().is_some_and(|e| e.body.kind() == kind))
        };
        let d = draft.as_ref();
        let r = record.as_ref();
        let mut v = std::array::from_fn(|_| String::new());
        v[Name as usize] = d
            .and_then(|d| d.name.as_ref())
            .or_else(|| r.map(|r| &r.name))
            .cloned()
            .unwrap_or_default();
        let payment = r.and_then(|r| r.payment);
        v[Paid as usize] = tag(d.and_then(|d| d.paid).or_else(|| payment.map(|p| p.kind)));
        v[Relationship as usize] = tag(d.and_then(|d| d.relationship));
        v[ValidFrom as usize] = d
            .and_then(|d| d.valid_from)
            .map(|d| d.to_string())
            .unwrap_or_default();
        v[PartOwner as usize] = d
            .and_then(|d| d.part_owner)
            .map(|v| if v { "yes" } else { "no" }.into())
            .unwrap_or_default();
        v[TaxCard as usize] = d
            .and_then(|d| d.tax_card.as_ref())
            .or_else(|| r.and_then(|r| r.tax_card.as_ref()))
            .map(|t| t.withholding_pct.clone())
            .unwrap_or_default();
        v[WhyIban as usize] = tag(d
            .and_then(|d| d.why_iban)
            .or_else(|| payment.and_then(|p| p.why_iban)));
        v[WhyTaxCard as usize] = tag(d
            .and_then(|d| d.why_tax_card)
            .or_else(|| payment.and_then(|p| p.why_tax_card)));
        v[ConfirmedBy as usize] = d.and_then(|d| d.confirmed_by.clone()).unwrap_or_default();
        Self {
            asked: d.map(|d| d.ask.clone()).unwrap_or_default(),
            id,
            record,
            draft,
            need_relationship: !has_fact(FactKind::Relationship),
            need_owner: !has_fact(FactKind::PartOwner),
            v,
            erase_iban: false,
            deferred: [false; FIELDS.len()],
        }
    }

    fn code<T: DeserializeOwned>(&self, f: Field) -> Option<T> {
        serde_json::from_value(serde_json::Value::String(self.value(f).into())).ok()
    }

    pub fn check_draft_facts(&self) -> Result<(), CliError> {
        if self.draft.as_ref().is_some_and(|d| {
            (!self.need_relationship && d.relationship.is_some())
                || (!self.need_owner && d.part_owner.is_some())
                || (!self.first_facts() && (d.valid_from.is_some() || d.confirmed_by.is_some()))
                || d.ask.iter().any(|&f| match f {
                    Relationship => !self.need_relationship,
                    PartOwner => !self.need_owner,
                    ValidFrom | ConfirmedBy => !self.first_facts(),
                    _ => false,
                })
        }) {
            return Err(CliError::user("EMPLOYEE_CLAIMANT_ALREADY_RECORDED",
                "the draft targets claimant facts that are already recorded; use claimant for changes, and discard or replace the draft"));
        }
        Ok(())
    }

    fn first_facts(&self) -> bool {
        self.need_relationship || self.need_owner
    }
    fn wages(&self) -> bool {
        self.code::<PaymentKind>(Paid) == Some(PaymentKind::Wages)
    }
    pub fn value(&self, f: Field) -> &str {
        &self.v[f as usize]
    }
    fn kept(&self, f: Field) -> Option<&str> {
        let record = self.record.as_ref()?;
        match f {
            Hetu => Some(record.hetu.as_str()),
            Iban if !self.erase_iban => record.iban.as_deref().filter(|s| !s.trim().is_empty()),
            _ => None,
        }
    }

    pub fn has(&self, f: Field) -> bool {
        !self.value(f).is_empty() || self.kept(f).is_some()
    }
    pub fn title(&self) -> &str {
        let name = safe_id_output(self.value(Name));
        if name.is_empty() {
            &self.id
        } else {
            name
        }
    }

    pub fn origin(&self, l: Language) -> &str {
        if self.record.is_some() {
            l.text("rekisterissä", "registered")
        } else if self.draft.is_some() {
            l.text("luonnos", "draft")
        } else {
            l.text("uusi", "new")
        }
    }

    pub fn inactive(&self, f: Field, l: Language) -> Option<&'static str> {
        let history = l.text("Muuta: claimant", "Edit: claimant");
        let not_wages = l.text("Ei palkkaa", "Not for travel");
        match f {
            Relationship if !self.need_relationship => Some(history),
            PartOwner if !self.need_owner => Some(history),
            ValidFrom | ConfirmedBy if !self.first_facts() => Some(history),
            WhyIban | WhyTaxCard if !self.wages() => Some(if self.has(Paid) {
                not_wages
            } else {
                l.text("Valitse maksu", "Choose payment")
            }),
            WhyIban if self.has(Iban) => Some(l.text("Tili annettu", "Account provided")),
            WhyTaxCard if self.has(TaxCard) => Some(l.text("Kortti annettu", "Tax card provided")),
            _ => None,
        }
    }

    pub fn error(&self, f: Field, l: Language) -> Option<&'static str> {
        let v = v_or(self.value(f), self.kept(f))?;
        let invalid = match f {
            Name | ConfirmedBy if !name_ok(v) => l.text(
                "Anna nimi, älä tunnusta tai tiliä.",
                "Enter a name, not a code or account.",
            ),
            ValidFrom if parse_date(v).is_none() => l.text(
                "Anna päivä, esim. 1.1.2026.",
                "Enter a date, e.g. 2026-01-01.",
            ),
            Hetu if FinnishPersonId::new(v).is_err() => {
                l.text("Tarkista henkilötunnus.", "Check the identity code.")
            }
            Iban if v.starts_with("FI") && v.len() != 18 => l.text(
                "Suomen IBANissa on 18 merkkiä.",
                "A Finnish IBAN has 18 characters.",
            ),
            Iban if aggountant_model::Iban::new(v).is_err() => {
                l.text("Tarkista tilinumero.", "Check the IBAN.")
            }
            TaxCard if parse_tax(v).is_none() => l.text(
                "Anna prosentti 0–100, esim. 20,5.",
                "Enter 0–100, e.g. 20.5.",
            ),
            _ => return None,
        };
        Some(invalid)
    }

    pub fn set(&mut self, f: Field, value: String) {
        self.v[f as usize] = value;
    }

    pub fn remove_old_iban(&mut self) {
        self.erase_iban = true;
        self.set(Iban, String::new());
    }

    pub fn select(&mut self, f: Field, delta: isize) {
        let choices = f.choices();
        if choices.is_empty() {
            return;
        }
        let current = choices.iter().position(|(tag, _, _)| *tag == self.value(f));
        let n = choices.len();
        let index = current.map_or(if delta < 0 { n - 1 } else { 0 }, |i| {
            (i as isize + delta).rem_euclid(n as isize) as usize
        });
        self.set(f, choices[index].0.into());
    }

    pub fn accept(&mut self, f: Field, l: Language) -> Result<(), &'static str> {
        if self.inactive(f, l).is_some() {
            return Ok(());
        }
        if let Some(error) = self.error(f, l) {
            return Err(error);
        }
        if !self.has(f) {
            if matches!(f, Iban | TaxCard) {
                self.deferred[f as usize] = true;
            } else {
                return Err(l.text("Tämä tarvitaan.", "This is required."));
            }
        }
        self.asked.retain(|ask| *ask != f);
        Ok(())
    }

    pub fn missing(&self) -> Vec<Field> {
        FIELDS
            .into_iter()
            .filter(|&f| {
                if self.inactive(f, Language::En).is_some() || f == Save {
                    return false;
                }
                if self.error(f, Language::En).is_some() {
                    return true;
                }
                if self.has(f) {
                    return false;
                }
                match f {
                    Iban | TaxCard => {
                        let reason = if f == Iban { WhyIban } else { WhyTaxCard };
                        self.wages() && !self.deferred[f as usize] && !self.has(reason)
                    }
                    WhyIban | WhyTaxCard => {
                        self.deferred[if f == WhyIban { Iban } else { TaxCard } as usize]
                    }
                    _ => true,
                }
            })
            .collect()
    }

    pub fn next(&self) -> Option<Field> {
        self.asked
            .iter()
            .copied()
            .find(|f| self.inactive(*f, Language::En).is_none())
            .or_else(|| self.missing().into_iter().next())
    }

    pub fn status(&self, f: Field, l: Language) -> Option<&'static str> {
        self.inactive(f, l)
            .or_else(|| self.error(f, l))
            .or_else(|| match f {
                Hetu | Iban if self.kept(f).is_some() && self.value(f).is_empty() => Some(l.text(
                    "Tyhjä pitää nykyisen arvon.",
                    "Blank keeps the current value.",
                )),
                Iban | TaxCard if !self.wages() => Some(l.text(
                    "Tyhjä käy matkakorvauksiin.",
                    "Optional for travel expenses.",
                )),
                Iban | TaxCard if self.value(f).is_empty() => Some(l.text(
                    "Tyhjä: valitse puuttumisen syy.",
                    "If blank, choose a reason.",
                )),
                _ => None,
            })
    }

    pub fn display(&self, f: Field, l: Language, active: bool, reveal: bool) -> String {
        if let Some(reason) = self.inactive(f, l) {
            return reason.into();
        }
        let v = self.value(f);
        if f.secret() {
            if active && (!v.is_empty() || self.kept(f).is_none()) {
                let size: usize = if f == Hetu { 11 } else { 18 };
                let typed = v.chars().count();
                let filled = if reveal {
                    v.into()
                } else {
                    "•".repeat(typed)
                };
                return filled + &"_".repeat(size.saturating_sub(typed));
            }
            return if f == Hetu {
                v_or(v, self.kept(f)).map(mask_hetu)
            } else {
                v_or(v, self.kept(f)).map(mask_iban)
            }
            .unwrap_or_else(|| "–".into());
        }
        if !f.choices().is_empty() {
            let choice = f
                .choices()
                .iter()
                .find(|(tag, _, _)| *tag == v)
                .map(|(_, fi, en)| l.text(fi, en))
                .unwrap_or_else(|| l.text("valitse", "choose"));
            return if active {
                format!("‹ {choice} ›")
            } else {
                choice.into()
            };
        }
        if aggountant_model::contains_sensitive_identifier(v) {
            "••••".into()
        } else if active {
            v.into()
        } else if v.is_empty() {
            "–".into()
        } else if f == TaxCard && parse_tax(v).is_some() {
            format!("{} %", l.text(&v.replace('.', ","), &v.replace(',', ".")))
        } else {
            v.into()
        }
    }

    pub fn confirmer(&self) -> Option<&str> {
        self.first_facts()
            .then(|| self.value(ConfirmedBy))
            .filter(|v| !v.is_empty())
    }

    pub fn submission(&self) -> Result<(EmployeeState, Vec<NewFact>), CliError> {
        let invalid = || {
            CliError::user(
                "EMPLOYEE_EDIT_INCOMPLETE",
                "complete all required fields before saving",
            )
        };
        let kind = self.code(Paid).ok_or_else(invalid)?;
        if !self.missing().is_empty() {
            return Err(invalid());
        }
        let iban = v_or(self.value(Iban), self.kept(Iban)).map(str::to_owned);
        let tax_card = parse_tax(self.value(TaxCard));
        let state = EmployeeState {
            employee_id: self.id.clone(),
            name: self.value(Name).trim().into(),
            hetu: v_or(self.value(Hetu), self.kept(Hetu))
                .ok_or_else(invalid)?
                .into(),
            payment: Some(PaymentDeclaration {
                kind,
                why_iban: (self.wages() && iban.is_none())
                    .then(|| self.code(WhyIban))
                    .flatten(),
                why_tax_card: (self.wages() && tax_card.is_none())
                    .then(|| self.code(WhyTaxCard))
                    .flatten(),
            }),
            iban,
            tax_card,
        };
        let mut facts = Vec::new();
        if !self.first_facts() {
            return Ok((state, facts));
        }
        let valid_from = parse_date(self.value(ValidFrom)).ok_or_else(invalid)?;
        let fact = |body| NewFact {
            employee_id: self.id.clone(),
            confirmed_by: self.value(ConfirmedBy).trim().into(),
            change: FactChange::Assert(FactEntry {
                workplace_municipality: None,
                valid_from,
                valid_to: None,
                body,
            }),
            evidence_hash: None,
            supersedes: None,
        };
        if self.need_relationship {
            facts.push(fact(FactBody::Relationship {
                relationship: self.code(Relationship).ok_or_else(invalid)?,
            }));
        }
        if self.need_owner {
            facts.push(fact(FactBody::PartOwner {
                part_owner: self.value(PartOwner) == "yes",
            }));
        }
        Ok((state, facts))
    }

    pub fn public_changes(&self) -> Option<Draft> {
        let r = self.record.as_ref();
        let old = self.draft.as_ref();
        let value = |f| {
            (!self.value(f).is_empty() && self.error(f, Language::En).is_none())
                .then(|| self.value(f).trim().to_owned())
        };
        let tax = parse_tax(self.value(TaxCard));
        let payment = r.and_then(|r| r.payment);
        let mut draft = Draft {
            name: value(Name).filter(|v| r.is_none_or(|r| r.name != *v)),
            paid: self
                .code(Paid)
                .filter(|k| payment.is_none_or(|p| p.kind != *k)),
            relationship: self.code(Relationship).filter(|_| self.need_relationship),
            valid_from: parse_date(self.value(ValidFrom)).filter(|_| self.first_facts()),
            part_owner: match self.value(PartOwner) {
                "yes" if self.need_owner => Some(true),
                "no" if self.need_owner => Some(false),
                _ => None,
            },
            tax_card: tax.filter(|t| r.and_then(|r| r.tax_card.as_ref()) != Some(t)),
            why_iban: self.code(WhyIban).filter(|reason| {
                self.wages()
                    && self.kept(Iban).is_none()
                    && payment.and_then(|p| p.why_iban) != Some(*reason)
            }),
            why_tax_card: self.code(WhyTaxCard).filter(|reason| {
                self.wages()
                    && !self.has(TaxCard)
                    && payment.and_then(|p| p.why_tax_card) != Some(*reason)
            }),
            confirmed_by: value(ConfirmedBy).filter(|_| self.first_facts()),
            ask: old.map(|d| d.ask.clone()).unwrap_or_default(),
        };
        // If a non-secret edit was left incomplete/invalid, retain the previous
        // draft value, not that invalid edit and not a silent deletion.
        if let Some(old) = old {
            let incomplete = |f| self.value(f).is_empty() || self.error(f, Language::En).is_some();
            if incomplete(Name) {
                draft.name.clone_from(&old.name);
            }
            if self.error(TaxCard, Language::En).is_some() {
                draft.tax_card.clone_from(&old.tax_card);
            }
            if incomplete(ValidFrom) {
                draft.valid_from = old.valid_from;
            }
            if incomplete(ConfirmedBy) {
                draft.confirmed_by.clone_from(&old.confirmed_by);
            }
        }
        (old.map_or(draft != Draft::default(), |old| old != &draft)).then_some(draft)
    }
}

fn tag(value: Option<impl Serialize>) -> String {
    value
        .and_then(|v| serde_json::to_value(v).ok())
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn v_or<'a>(typed: &'a str, kept: Option<&'a str>) -> Option<&'a str> {
    if typed.is_empty() {
        kept
    } else {
        Some(typed)
    }
}

fn parse_tax(text: &str) -> Option<TaxCard> {
    let normalized = text.replace(',', ".");
    let card = TaxCard {
        withholding_pct: normalized,
    };
    (tax_input_ok(&card.withholding_pct) && card.validate().is_ok()).then_some(card)
}

fn parse_date(text: &str) -> Option<Date> {
    if let Ok(date) = Date::parse(text) {
        return Some(date);
    }
    let mut parts = text.split('.');
    let (d, m, y) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some()
        || !(1..=2).contains(&d.len())
        || !(1..=2).contains(&m.len())
        || y.len() != 4
        || !d
            .bytes()
            .chain(m.bytes())
            .chain(y.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Date::parse(&format!("{y}-{m:0>2}-{d:0>2}")).ok()
}
