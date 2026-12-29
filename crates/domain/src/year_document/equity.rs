//! Changes in equity by component (PMA 1:1), from the postings. A movement
//! other than the year's own result has a reason the books do not state, so the
//! person who knows it explains each one.

use std::collections::{BTreeMap, BTreeSet};

use aggountant_model::Date;
use rust_decimal::Decimal;
use serde::Serialize;

use super::interview::{
    Answer, Answers, BeforeMoveEquity, EquityExplanation, EquityMovements, EquityReason,
    InterviewContext, InterviewIssue, Note, NoteTable, NoteTableRow, Question,
};
use super::{date_fi, format_eur, format_eur_unit, parse_amount};

/// One voucher's net effect on one equity component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EquityMovement {
    /// Stable over redraws of the same books; the answer refers to it.
    pub id: String,
    pub date: Date,
    pub row_id: String,
    /// Positive when the component grew.
    #[serde(serialize_with = "amount_text")]
    pub amount: Decimal,
    pub description: String,
    /// True for a movement before the books were moved into the program; the
    /// program knows the difference but not what happened in between.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub before_move: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct EquityPeriod {
    /// The components' opening balances; `None` when the books begin in the period.
    #[serde(serialize_with = "opening_text")]
    pub opening: Option<BTreeMap<String, Decimal>>,
    pub movements: Vec<EquityMovement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EquityBooks {
    pub current: EquityPeriod,
    /// The previous fiscal year, when it was kept in these books.
    pub previous: Option<EquityPeriod>,
}

pub(super) fn amount_text<S: serde::Serializer>(value: &Decimal, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(value)
}

fn opening_text<S: serde::Serializer>(
    value: &Option<BTreeMap<String, Decimal>>,
    s: S,
) -> Result<S::Ok, S::Error> {
    value
        .as_ref()
        .map(|rows| {
            rows.iter()
                .map(|(row, amount)| (row, amount.to_string()))
                .collect::<BTreeMap<_, _>>()
        })
        .serialize(s)
}

/// The equity component an account belongs to.
pub fn equity_row(account: &str) -> Option<&'static str> {
    crate::statements::pma_row_of_account(account).filter(|row| row.starts_with("BS-LA"))
}

const RETAINED: &str = "BS-LAV";
const RESULT: &str = "BS-LAVI";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Component {
    opening: Decimal,
    increases: Decimal,
    decreases: Decimal,
}

impl Component {
    fn of(
        period: &EquityPeriod,
        row: &str,
        opens: &BTreeSet<&str>,
        before_moves: &[BeforeMoveEquity],
    ) -> Self {
        let mut out = Self {
            opening: period
                .opening
                .as_ref()
                .and_then(|o| o.get(row).copied())
                .unwrap_or_default(),
            ..Self::default()
        };
        for m in period.movements.iter().filter(|m| m.row_id == row) {
            if let Some(gross) = before_moves.iter().find(|b| b.movement == m.id) {
                let increases = gross.increases.parse::<Decimal>().unwrap_or_default();
                let decreases = gross.decreases.parse::<Decimal>().unwrap_or_default();
                out.increases += increases;
                out.decreases -= decreases;
            } else if opens.contains(m.id.as_str()) {
                out.opening += m.amount;
            } else if m.amount.is_sign_negative() {
                out.decreases += m.amount;
            } else {
                out.increases += m.amount;
            }
        }
        out
    }

    fn closing(&self) -> Decimal {
        self.opening + self.increases + self.decreases
    }

    fn moved(&self) -> bool {
        !self.increases.is_zero() || !self.decreases.is_zero()
    }
}

impl InterviewContext<'_> {
    fn explanations<'b>(&self, active: &'b Answers) -> Option<&'b [EquityExplanation]> {
        match active.get(&Question::EquityMovements) {
            Some(Answer::EquityMovements(e)) => Some(&e.explanations),
            _ => None,
        }
    }

    pub(super) fn before_moves<'b>(&self, active: &'b Answers) -> &'b [BeforeMoveEquity] {
        match active.get(&Question::EquityMovements) {
            Some(Answer::EquityMovements(e)) => &e.before_move,
            _ => &[],
        }
    }

    pub(super) fn check_equity_explanations(
        &self,
        answer: &EquityMovements,
    ) -> Result<(), InterviewIssue> {
        let invalid = |message| InterviewIssue::invalid(Question::EquityMovements, message);
        let movements = self.equity.map_or(&[][..], |e| &e.current.movements);
        let mut seen = BTreeSet::new();
        let mut gross_seen = BTreeSet::new();
        for e in &answer.before_move {
            let m = movements
                .iter()
                .find(|m| m.id == e.movement && m.before_move && gross_seen.insert(m.id.clone()))
                .ok_or_else(|| invalid("Nimeä jokainen ennen siirtoa ollut muutos kerran."))?;
            let increases = parse_amount(&e.increases, "before_move.increases").map_err(|_| {
                invalid(
                    "Anna ennen siirtoa tehdyt lisäykset ja vähennykset positiivisina euromäärinä.",
                )
            })?;
            let decreases = parse_amount(&e.decreases, "before_move.decreases").map_err(|_| {
                invalid(
                    "Anna ennen siirtoa tehdyt lisäykset ja vähennykset positiivisina euromäärinä.",
                )
            })?;
            if increases.is_sign_negative()
                || decreases.is_sign_negative()
                || increases - decreases != m.amount
            {
                return Err(invalid(
                    "Ennen siirtoa tehtyjen lisäysten ja vähennysten eron on vastattava luettelossa näkyvää muutosta.",
                ));
            }
            if e.reason == EquityReason::OpeningBalance {
                return Err(invalid(
                    "Muutos tapahtui ennen kirjanpidon siirtoa. Kerro, mikä se oli; se ei ole avaus vaan tilikauden tapahtuma.",
                ));
            }
            let fits = match &e.reason {
                EquityReason::Dividend => {
                    !decreases.is_zero() && increases.is_zero() && m.row_id == RETAINED
                }
                EquityReason::CapitalReturn => {
                    !decreases.is_zero()
                        && increases.is_zero()
                        && matches!(m.row_id.as_str(), "BS-LAI" | "BS-LAIV1")
                }
                EquityReason::Investment => {
                    !increases.is_zero()
                        && decreases.is_zero()
                        && matches!(m.row_id.as_str(), "BS-LAI" | "BS-LAII" | "BS-LAIV1")
                }
                EquityReason::OpeningBalance => false,
                EquityReason::ErrorCorrection { text } | EquityReason::Other { text } => {
                    if text.trim().is_empty() || text.trim() != text {
                        return Err(invalid("Kuvaa, mistä oman pääoman muutos johtui."));
                    }
                    true
                }
            };
            if !fits {
                return Err(invalid(
                    "Selitys ei sovi kirjaukseen. Tarkista, kasvoiko vai pienenikö erä ja mikä oman pääoman erä muuttui.",
                ));
            }
            seen.insert(m.id.clone());
        }
        for e in &answer.explanations {
            let m = movements
                .iter()
                .find(|m| m.id == e.movement && seen.insert(m.id.clone()))
                .ok_or_else(|| invalid("Selitä jokainen lueteltu oman pääoman muutos kerran."))?;
            let grew = m.amount.is_sign_positive();
            if m.before_move && e.reason == EquityReason::OpeningBalance {
                return Err(invalid(
                    "Muutos tapahtui ennen kirjanpidon siirtoa. Kerro, mikä se oli; se ei ole avaus vaan tilikauden tapahtuma.",
                ));
            }
            let fits = match &e.reason {
                EquityReason::Dividend => !grew && m.row_id == RETAINED,
                EquityReason::CapitalReturn => {
                    !grew && matches!(m.row_id.as_str(), "BS-LAI" | "BS-LAIV1")
                }
                EquityReason::Investment => {
                    grew && matches!(m.row_id.as_str(), "BS-LAI" | "BS-LAII" | "BS-LAIV1")
                }
                EquityReason::OpeningBalance => !self.first(),
                EquityReason::ErrorCorrection { text } | EquityReason::Other { text } => {
                    if text.trim().is_empty() || text.trim() != text {
                        return Err(invalid("Kuvaa, mistä oman pääoman muutos johtui."));
                    }
                    true
                }
            };
            if !fits {
                return Err(invalid(
                    "Selitys ei sovi kirjaukseen. Tarkista, kasvoiko vai pienenikö erä ja mikä oman pääoman erä muuttui.",
                ));
            }
        }
        if seen.len() != movements.len() {
            return Err(invalid(
                "Selitä jokainen lueteltu oman pääoman muutos kerran.",
            ));
        }
        Ok(())
    }

    /// The table by component, once every movement in it has a reason. Refused
    /// when the components do not lead from the previous balance sheet to this one.
    pub(super) fn equity_note(&self, active: &Answers) -> Result<Option<Note>, InterviewIssue> {
        let (Some(statements), Some(books)) = (self.statements, self.equity) else {
            return Ok(None);
        };
        let explanations = self.explanations(active).unwrap_or_default();
        let before_moves = self.before_moves(active);
        if (!books.current.movements.is_empty()
            && explanations.is_empty()
            && before_moves.is_empty())
            || (self.previous().is_none() && !self.first())
        {
            return Ok(None);
        }
        let mismatch = |_| {
            InterviewIssue::invalid(
                Question::EquityMovements,
                "Oman pääoman kirjaukset eivät johda edellisen tilinpäätöksen luvuista tämän taseen lukuihin. Agentti selvittää eron kirjanpidosta.",
            )
        };
        let opens: BTreeSet<&str> = explanations
            .iter()
            .filter(|e| e.reason == EquityReason::OpeningBalance)
            .map(|e| e.movement.as_str())
            .collect();
        let nothing = BTreeSet::new();
        let has_previous = self.previous().is_some();
        let mut rows = Vec::new();
        let mut add = |label: String, total, current: Decimal, previous: Option<Decimal>| {
            let mut values = vec![Some(format_eur(current))];
            if has_previous {
                values.push(previous.map(format_eur));
            }
            rows.push(NoteTableRow {
                label,
                total,
                values,
            });
        };
        // A component that opened and closed at zero is not in the balance sheet,
        // but what happened to it in between still belongs here.
        let moved: BTreeSet<&str> = std::iter::once(&books.current)
            .chain(&books.previous)
            .flat_map(|p| {
                let opened = p.opening.iter().flatten();
                (p.movements.iter().map(|m| m.row_id.as_str())).chain(
                    opened
                        .filter(|(_, v)| !v.is_zero())
                        .map(|(row, _)| row.as_str()),
                )
            })
            .collect();
        for (row_id, label) in crate::statements::pma_equity_rows() {
            let shown = statements.balance.iter().find(|r| {
                r.row_id == row_id && !r.presentation.as_ref().is_some_and(|p| p.subtotal)
            });
            if row_id == "BS-LA" || row_id == RESULT || (shown.is_none() && !moved.contains(row_id))
            {
                continue;
            }
            let now = Component::of(&books.current, row_id, &opens, before_moves);
            let closing = shown.map_or(Ok(Decimal::ZERO), |r| {
                parse_amount(&r.amount, row_id).map_err(mismatch)
            })?;
            let before = self.previous_balance(row_id).map_err(mismatch)?;
            let carried = before
                + if row_id == RETAINED {
                    self.previous_balance(RESULT).map_err(mismatch)?
                } else {
                    Decimal::ZERO
                };
            if now.closing() != closing || now.opening != carried {
                return Err(mismatch(crate::DomainError::Statements(String::new())));
            }
            // The previous year's own opening and movements, when its books show
            // them and they lead to its balance sheet.
            let then = books
                .previous
                .as_ref()
                .filter(|p| p.opening.is_some())
                .map(|p| Component::of(p, row_id, &nothing, &[]))
                .filter(|c| c.closing() == before);
            if [now.opening, closing, before].iter().all(Decimal::is_zero)
                && !now.moved()
                && !then.is_some_and(|c| c.moved())
            {
                continue;
            }
            // Retained earnings also take in last year's result, so equal columns
            // are what "no changes" means to the reader.
            if closing == before && !now.moved() && then.is_some_and(|c| !c.moved()) {
                add(
                    format!("{}, ei muutoksia", label),
                    false,
                    closing,
                    Some(before),
                );
                continue;
            }
            add(
                format!("{}, tilikauden alussa", label),
                false,
                now.opening,
                then.map(|c| c.opening),
            );
            for (label, pick) in [
                ("Lisäykset", (|c| c.increases) as fn(&Component) -> Decimal),
                ("Vähennykset", |c| c.decreases),
            ] {
                let previous = then.as_ref().map(pick);
                if !pick(&now).is_zero() || previous.is_some_and(|v| !v.is_zero()) {
                    add(label.into(), false, pick(&now), previous);
                }
            }
            add(
                format!("{}, tilikauden lopussa", label),
                false,
                closing,
                Some(before),
            );
        }
        let result = self.current_balance(RESULT).map_err(mismatch)?;
        let previous_result = self.previous_balance(RESULT).map_err(mismatch)?;
        add(
            "Tilikauden voitto (tappio)".into(),
            false,
            result,
            Some(previous_result),
        );
        add(
            "Oma pääoma yhteensä, tilikauden lopussa".into(),
            true,
            self.current_balance("BS-LA").map_err(mismatch)?,
            Some(self.previous_balance("BS-LA").map_err(mismatch)?),
        );
        let mut sentences: Vec<String> = explanations
            .iter()
            .filter_map(|e| {
                let m = books
                    .current
                    .movements
                    .iter()
                    .find(|m| m.id == e.movement)?;
                let size = format_eur_unit(m.amount.abs());
                let day = date_fi(m.date);
                Some(match &e.reason {
                    EquityReason::OpeningBalance => return None,
                    EquityReason::Dividend => format!("Osinkoa on jaettu {size} ({day})."),
                    EquityReason::CapitalReturn => {
                        format!("Pääomaa on palautettu {size} ({day}).")
                    }
                    EquityReason::Investment => {
                        format!("Yhtiöön on sijoitettu omaa pääomaa {size} ({day}).")
                    }
                    EquityReason::ErrorCorrection { text } => format!(
                        "Aikaisempien tilikausien virheen oikaisu {} ({day}): {text}",
                        format_eur_unit(m.amount)
                    ),
                    EquityReason::Other { text } => {
                        format!("Muutos {} ({day}): {text}", format_eur_unit(m.amount))
                    }
                })
            })
            .collect();
        for b in before_moves {
            let Some(m) = books.current.movements.iter().find(|m| m.id == b.movement) else {
                continue;
            };
            let label = statements
                .balance
                .iter()
                .find(|r| r.row_id == m.row_id)
                .map_or("Oma pääoma", |r| r.label.as_str());
            let increases = format_eur_unit(
                parse_amount(&b.increases, "before_move.increases").unwrap_or_default(),
            );
            let decreases = format_eur_unit(
                parse_amount(&b.decreases, "before_move.decreases").unwrap_or_default(),
            );
            let inc = parse_amount(&b.increases, "before_move.increases").unwrap_or_default();
            let dec = parse_amount(&b.decreases, "before_move.decreases").unwrap_or_default();
            let reason = match &b.reason {
                EquityReason::Dividend if inc.is_zero() => {
                    format!("Osinkoa on jaettu {decreases} ennen kirjanpidon siirtoa.")
                }
                EquityReason::CapitalReturn if inc.is_zero() => {
                    format!("Pääomaa on palautettu {decreases} ennen kirjanpidon siirtoa.")
                }
                EquityReason::Investment if dec.is_zero() => {
                    format!(
                        "Yhtiöön on sijoitettu omaa pääomaa {increases} ennen kirjanpidon siirtoa."
                    )
                }
                EquityReason::ErrorCorrection { text } => {
                    format!("Ennen kirjanpidon siirtoa {label}: aikaisempien tilikausien virheen oikaisu, lisäykset {increases}, vähennykset {decreases}: {text}")
                }
                EquityReason::Other { text } => {
                    format!("Ennen kirjanpidon siirtoa {label}: lisäykset {increases}, vähennykset {decreases}: {text}")
                }
                EquityReason::Dividend => {
                    format!("Ennen kirjanpidon siirtoa {label}: osinkoa on jaettu {decreases} ja lisäyksiä {increases}.")
                }
                EquityReason::CapitalReturn => {
                    format!("Ennen kirjanpidon siirtoa {label}: pääomaa on palautettu {decreases} ja lisäyksiä {increases}.")
                }
                EquityReason::Investment => {
                    format!("Ennen kirjanpidon siirtoa {label}: omaa pääomaa on sijoitettu {increases} ja vähennyksiä {decreases}.")
                }
                EquityReason::OpeningBalance => continue,
            };
            sentences.push(reason);
        }
        let mut columns = vec![self.doc.comparison.current_income_label.clone()];
        if has_previous {
            columns.extend(self.doc.comparison.previous_income_label.clone());
        }
        Ok(Some(Note {
            id: "equity".into(),
            title: "Oman pääoman muutokset".into(),
            text: sentences.join(" "),
            table: Some(NoteTable { columns, rows }),
            question: (!explanations.is_empty() || !before_moves.is_empty())
                .then_some(Question::EquityMovements),
        }))
    }

    /// The movements as the owner reads them, with the id the answer refers to.
    pub(super) fn equity_movement_lines(&self) -> Vec<(String, String)> {
        let Some(books) = self.equity else {
            return Vec::new();
        };
        books
            .current
            .movements
            .iter()
            .map(|m| {
                let label = self
                    .statements
                    .and_then(|s| s.balance.iter().find(|r| r.row_id == m.row_id))
                    .map_or("Oma pääoma", |r| r.label.as_str());
                let verb = if m.amount.is_sign_negative() {
                    "pieneni"
                } else {
                    "kasvoi"
                };
                (
                    m.id.clone(),
                    if m.before_move {
                        format!(
                            "Ennen kirjanpidon siirtoa {}: {label} {verb} {}. Ohjelma ei tiedä, mitä siirtoa edeltäneellä kaudella tapahtui; kerro syy.",
                            date_fi(m.date),
                            format_eur_unit(m.amount.abs()),
                        )
                    } else {
                        format!(
                            "{}: {label} {verb} {}. Tositteella lukee ”{}”.",
                            date_fi(m.date),
                            format_eur_unit(m.amount.abs()),
                            m.description
                        )
                    },
                )
            })
            .collect()
    }
}
