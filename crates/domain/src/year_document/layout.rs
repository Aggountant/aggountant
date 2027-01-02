//! The order a reader sums in: a group's heading, its parts indented under it,
//! then its total. The statement rows come total first, as the decree lists them;
//! this only places them and never computes an amount.

use super::{DocumentRow, MaturityPart};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LineKind {
    Heading,
    Row,
    /// The total of a group inside a statement.
    Total,
    /// A main result or the total of a main balance-sheet group.
    Main,
    /// The last line of a statement.
    Final,
}

#[derive(Debug)]
pub(super) struct Line<'a> {
    pub kind: LineKind,
    pub level: u8,
    pub key: Option<&'a str>,
    pub label: String,
    pub explanation: Option<&'a str>,
    /// Current and previous figure; `None` twice on a heading.
    pub values: [Option<&'a str>; 2],
}

const LIABILITIES: &str = "BS-LD";
/// The rows that end a statement.
const FINAL: [&str; 3] = ["IS-15", "BS-A", "BS-L"];

pub(super) fn lines(rows: &[DocumentRow]) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    for row in rows.iter().filter(|row| parent_of(rows, row).is_none()) {
        place(rows, row, 0, &mut out);
    }
    out
}

fn parent_of<'a>(rows: &'a [DocumentRow], row: &DocumentRow) -> Option<&'a DocumentRow> {
    let parent = row.parent.as_deref()?;
    rows.iter().find(|candidate| candidate.key == parent)
}

fn is_maturity_total(row: &DocumentRow) -> bool {
    row.subtotal && row.maturity.is_some()
}

fn place<'a>(rows: &'a [DocumentRow], row: &'a DocumentRow, level: u8, out: &mut Vec<Line<'a>>) {
    let of_row = || {
        rows.iter()
            .filter(|child| child.parent.as_deref() == Some(row.key.as_str()))
    };
    let parts: Vec<&DocumentRow> = of_row()
        .filter(|child| !child.memo && !is_maturity_total(child))
        .collect();
    let is_final = FINAL.contains(&row.row_id.as_str());

    if parts.is_empty() {
        // A micro layout hides the individual liability rows, not their
        // known due-date split. Keep the projected subtotals with figures.
        if row.row_id == LIABILITIES && row.maturity.is_none() {
            for total in of_row().filter(|child| is_maturity_total(child)) {
                if [total.current.as_deref(), total.previous.as_deref()]
                    .into_iter()
                    .flatten()
                    .any(|value| value != "0,00")
                {
                    out.push(line(total, LineKind::Row, level + 1, total.label.clone()));
                }
            }
        }
        // A running result has no parts of its own: it sums everything above it.
        let kind = match (is_final, row.subtotal && !row.memo) {
            (true, _) => LineKind::Final,
            (false, true) => LineKind::Main,
            (false, false) => LineKind::Row,
        };
        out.push(line(row, kind, level, row.label.clone()));
    } else if is_final {
        // The whole side of the balance sheet: its heading is the table's own.
        place_parts(rows, row, &parts, level, out);
        out.push(line(
            row,
            LineKind::Final,
            level,
            format!("{} yhteensä", row.label),
        ));
    } else {
        // A main group of the balance sheet closes with a line of its own weight.
        let main = level == 0 && row.row_id.starts_with("BS-");
        // The total of a group with one part would repeat that part's figure.
        let repeats = parts.len() == 1
            && parts[0].current == row.current
            && parts[0].previous == row.previous;
        let heading = out.len();
        out.push(Line {
            kind: LineKind::Heading,
            level,
            key: None,
            label: row.label.clone(),
            explanation: None,
            values: [None, None],
        });
        place_parts(rows, row, &parts, level + 1, out);
        if main {
            out.push(line(
                row,
                LineKind::Main,
                level,
                format!("{} yhteensä", row.label),
            ));
        } else if repeats {
            out[heading].key = Some(&row.key);
            out[heading].explanation = row.explanation.as_deref();
        } else {
            out.push(line(
                row,
                LineKind::Total,
                level + 1,
                format!("{} yhteensä", row.label),
            ));
        }
    }
    for memo in of_row().filter(|child| child.memo) {
        out.push(line(memo, LineKind::Row, level + 1, memo.label.clone()));
    }
}

/// Receivables and liabilities are listed by when they fall due, as the decree's
/// balance sheet does, but only when that is known for every one of them.
fn place_parts<'a>(
    rows: &'a [DocumentRow],
    group: &'a DocumentRow,
    parts: &[&'a DocumentRow],
    level: u8,
    out: &mut Vec<Line<'a>>,
) {
    let known = parts.iter().all(|part| part.maturity.is_some());
    let has_long = parts
        .iter()
        .any(|part| part.maturity == Some(MaturityPart::LongTerm));
    if known && (has_long || group.row_id == LIABILITIES) {
        let names = if group.row_id == LIABILITIES {
            ["Pitkäaikainen vieras pääoma", "Lyhytaikainen vieras pääoma"]
        } else {
            ["Pitkäaikaiset saamiset", "Lyhytaikaiset saamiset"]
        };
        for (due, label) in [MaturityPart::LongTerm, MaturityPart::Current]
            .into_iter()
            .zip(names)
        {
            let due_parts: Vec<&&DocumentRow> = parts
                .iter()
                .filter(|part| part.maturity == Some(due))
                .collect();
            if due_parts.is_empty() {
                continue;
            }
            let total = rows.iter().find(|row| {
                is_maturity_total(row)
                    && row.maturity == Some(due)
                    && row.parent.as_deref() == Some(group.key.as_str())
            });
            // Only the liabilities have a stated total for each part.
            let only_group = due_parts.len() == parts.len();
            let shown_total = total.filter(|_| !only_group && due_parts.len() > 1);
            out.push(Line {
                kind: LineKind::Heading,
                level,
                key: total
                    .filter(|_| shown_total.is_none())
                    .map(|total| total.key.as_str()),
                label: label.to_string(),
                explanation: total
                    .filter(|_| shown_total.is_none())
                    .and_then(|total| total.explanation.as_deref()),
                values: [None, None],
            });
            for part in due_parts {
                place(rows, part, level + 1, out);
            }
            if let Some(total) = shown_total {
                out.push(line(
                    total,
                    LineKind::Total,
                    level + 1,
                    format!("{label} yhteensä"),
                ));
            }
        }
        return;
    }
    for part in parts {
        let before = out.len();
        place(rows, part, level, out);
        // Beside a row whose due dates are unknown, a split row says which part it is.
        if part.key != part.row_id {
            if let (Some(line), Some(due)) = (out.get_mut(before), part.maturity) {
                line.label = format!(
                    "{} ({})",
                    line.label,
                    match due {
                        MaturityPart::LongTerm => "pitkäaikainen",
                        MaturityPart::Current => "lyhytaikainen",
                    }
                );
            }
        }
    }
}

fn line(row: &DocumentRow, kind: LineKind, level: u8, label: String) -> Line<'_> {
    Line {
        kind,
        level,
        key: Some(&row.key),
        label,
        explanation: row.explanation.as_deref(),
        values: [row.current.as_deref(), row.previous.as_deref()],
    }
}
