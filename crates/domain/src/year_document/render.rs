//! The Selitys year-end draft rendered as one self-contained, XML-compatible HTML
//! file with inline CSS and no script or network use. The renderer prints the
//! values the document view already formatted; it adds nothing up itself.

use std::fmt::Write as _;

use super::layout::{lines, Line, LineKind};
use super::{DocumentComparisonKind, DocumentParagraph, DocumentPoint, DocumentRow, YearDocument};

fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn comparison_text(doc: &YearDocument) -> String {
    let previous = doc.comparison.previous_year.unwrap_or_default();
    match doc.comparison.kind {
        DocumentComparisonKind::Missing if doc.statements_available => {
            "Luvut puuttuvat. Luonnoksessa on vain tämän tilikauden luvut.".to_string()
        }
        DocumentComparisonKind::Missing => "Lukuja ei ole vielä saatu.".to_string(),
        DocumentComparisonKind::FirstFiscalYear => {
            "Tämä on yhtiön ensimmäinen tilikausi.".to_string()
        }
        DocumentComparisonKind::Sealed => {
            format!("Vuoden {previous} luvut tulevat päätetystä kirjanpidosta.")
        }
        DocumentComparisonKind::Reclassified => format!(
            "Vuoden {previous} luvut tulevat päätetystä kirjanpidosta. Ne on järjestetty samoille riveille kuin tämän tilikauden luvut."
        ),
        DocumentComparisonKind::Entered if doc.comparison.note.is_some() => format!(
            "Vuoden {previous} luvut on annettu aiemmasta tilinpäätöksestä. Ohjelma ei ole voinut verrata niitä kirjanpitoon, joten tarkista ne."
        ),
        DocumentComparisonKind::Entered => {
            format!("Vuoden {previous} luvut on annettu aiemmasta tilinpäätöksestä.")
        }
    }
}

/// A period may break after its dash on a phone.
fn breakable(period: &str) -> String {
    esc(period).replace('–', "–<wbr/>")
}

fn table_line(line: &Line<'_>, with_previous: bool) -> String {
    let class = match line.kind {
        LineKind::Heading => "h",
        LineKind::Row => "r",
        LineKind::Total => "s",
        LineKind::Main => "k",
        LineKind::Final => "t",
    };
    let id = line
        .key
        .map(|key| format!(r##" id="{}""##, esc(key)))
        .unwrap_or_default();
    let why = line
        .explanation
        .map(|text| format!(r##"<span class="why">{}</span>"##, esc(text)))
        .unwrap_or_default();
    let mut out = format!(
        r##"<tr{id} class="{class} l{}"><th scope="row">{}{why}</th>"##,
        line.level,
        esc(&line.label)
    );
    let columns = if with_previous { 2 } else { 1 };
    for value in line.values.iter().take(columns) {
        let _ = match (line.kind, value) {
            (LineKind::Heading, _) => write!(out, r##"<td class="n"></td>"##),
            (_, Some(value)) => write!(out, r##"<td class="n">{}</td>"##, esc(value)),
            (_, None) => write!(
                out,
                r##"<td class="n"><span class="missing">puuttuu</span></td>"##
            ),
        };
    }
    out.push_str("</tr>");
    out
}

fn statement_table(
    section_id: &str,
    title: &str,
    intro: &str,
    current_head: &str,
    previous_head: Option<&str>,
    rows: &[DocumentRow],
) -> String {
    let heads: String = [Some(current_head), previous_head]
        .into_iter()
        .flatten()
        .map(|head| format!(r##"<th scope="col" class="n">{}</th>"##, breakable(head)))
        .collect();
    let body: String = lines(rows)
        .iter()
        .map(|line| table_line(line, previous_head.is_some()))
        .collect();
    format!(
        r##"<section class="stmt-section" id="{}"><h2>{}</h2><p class="intro">{}</p><table class="stmt"><thead><tr><th scope="col">Euroa</th>{heads}</tr></thead><tbody>{body}</tbody></table></section>"##,
        esc(section_id),
        esc(title),
        esc(intro)
    )
}

fn three_item(item: &DocumentParagraph) -> String {
    let anchor = item.anchor.as_deref().unwrap_or("tulos");
    let link = match item.title.as_str() {
        "Asema" => "Tase",
        "Ehdotus" => "Lue lisää",
        _ => "Tuloslaskelma",
    };
    format!(
        r##"<li><b>{}.</b> {} <a href="#{}">{}</a></li>"##,
        esc(&item.title),
        esc(&item.text),
        esc(anchor),
        link
    )
}

fn note_table(table: &super::interview::NoteTable) -> String {
    let heads: String = table
        .columns
        .iter()
        .map(|head| format!(r##"<th scope="col" class="n">{}</th>"##, breakable(head)))
        .collect();
    let body: String = table
        .rows
        .iter()
        .map(|row| {
            let cells: String = row
                .values
                .iter()
                .map(|value| {
                    format!(
                        r##"<td class="n">{}</td>"##,
                        esc(value.as_deref().unwrap_or_default())
                    )
                })
                .collect();
            format!(
                r##"<tr class="{}"><th scope="row">{}</th>{cells}</tr>"##,
                if row.total { "k" } else { "r" },
                esc(&row.label)
            )
        })
        .collect();
    format!(
        r##"<table><thead><tr><th scope="col">Euroa</th>{heads}</tr></thead><tbody>{body}</tbody></table>"##
    )
}

/// The numbered slip of one point, shown again where the document will hold it.
fn point_slip(point: &DocumentPoint) -> String {
    format!(
        r##"<p class="open"><span class="no">{}</span> <b class="st">{}</b> {}</p>"##,
        point.number,
        point.status.fi(),
        esc(&point.title)
    )
}

pub fn render_draft(doc: &YearDocument) -> String {
    let mut out = String::new();
    out.push_str(
        r##"<!DOCTYPE html>
<html lang="fi">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width, initial-scale=1"/>
<link rel="icon" href="data:,"/>
<title>Tilinpäätöksen luonnos</title>
<style>
:root {
  color-scheme: light;
  --paper: #f5f1e6; --card: #fffdf7; --ink: #1f2a33; --soft: #55606a;
  --edge: #d8d0bb; --margin: #b4493c; --tint: #f8f3e6; --rule: rgba(80, 120, 140, .13);
  --serif: "Iowan Old Style", "Palatino Linotype", Palatino, "Book Antiqua", Charter, "Bitstream Charter", Cambria, Georgia, serif;
  --sans: system-ui, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif;
}
* { box-sizing: border-box; }
body { margin: 0; background: var(--paper); color: var(--ink); font: 16px/1.5 var(--serif); -webkit-text-size-adjust: 100%;
  background-image: repeating-linear-gradient(180deg, transparent 0, transparent calc(9mm - 1px), var(--rule) calc(9mm - 1px), var(--rule) 9mm); }
a { color: inherit; text-decoration-color: var(--margin); text-decoration-thickness: 1px; text-underline-offset: .2em; }
a:hover { color: var(--margin); }
a:focus-visible { outline: 2px solid var(--ink); outline-offset: 2px; }
.sheet { position: relative; width: 210mm; max-width: 100%; margin: 0 auto 24px; padding: 14mm 16mm 14mm 22mm;
  background: var(--card); border: 1px solid var(--edge); font-size: 15px; line-height: 1.45; }
.sheet::before { content: ""; position: absolute; top: 0; bottom: 0; left: 14mm; border-left: 1.5px solid var(--margin); }
.sheet :is(h1, h2, h3, p, dl, dd, table, ol, ul) { margin: 0; }
.sheet :is(h1, h2) { font-weight: 400; text-wrap: balance; }
.sheet h2 { font-size: 21px; line-height: 1.25; padding-bottom: 5px; border-bottom: 1.5px solid var(--ink); }
wbr { display: none; }
.sheet h3 { font-size: 15px; line-height: 1.35; font-weight: 700; }
.sheet section { margin-top: 28px; scroll-margin-top: 12px; }
.sheet :is(p + p, p + table, table + p, dl + p) { margin-top: 5px; }
.soft { color: var(--soft); }
.nw { white-space: nowrap; font-variant-numeric: tabular-nums lining-nums; }
.top { display: flex; justify-content: space-between; align-items: baseline; gap: 20px; font-size: 13.5px; color: var(--soft); }
.lead { margin-top: 26px; }
.lead h1 { font-size: 23px; line-height: 1.25; }
.big { font-size: 64px; line-height: 1.12; letter-spacing: -.02em; }
.intro { padding: 7px 0 8px; max-width: 40em; }
.open { border: 1px dashed var(--margin); background: var(--tint); padding: 6px 10px; }
.open b.st, .missing { color: var(--margin); }
.st, .missing { font: 600 12px/1.4 var(--sans); letter-spacing: .02em; }
.draft-banner { margin-top: 14px !important; }
.sheet table { width: 100%; border-collapse: collapse; }
.sheet :is(th, td) { text-align: left; font-weight: 400; vertical-align: baseline; padding: 4px 0; border-bottom: 1px dotted var(--edge); }
.sheet thead :is(th, td) { font: 600 12.5px/1.3 var(--sans); color: var(--soft); vertical-align: bottom; border-bottom: 1px solid var(--ink); }
.sheet .n { width: 1%; text-align: right; padding-left: 18px; font-variant-numeric: tabular-nums lining-nums; white-space: nowrap; }
.sheet tr.h > :is(th, td) { border-bottom: 0; padding-top: 9px; }
.sheet tr.h.l0 > th { font-weight: 700; }
.sheet tr.s > .n { border-top: 1px solid var(--ink); }
.sheet tr.k > :is(th, .n) { font-weight: 700; border-top: 1px solid var(--ink); border-bottom: 1px solid var(--ink); }
.sheet tr.t > :is(th, .n) { font-weight: 700; font-size: 1.1em; border-top: 1px solid var(--ink); border-bottom: 4px double var(--ink); padding-top: 7px; padding-bottom: 5px; }
.why { display: block; font-size: 13.5px; line-height: 1.4; color: var(--soft); max-width: 34em; font-weight: 400; }
.sheet tr.l1 > th { padding-left: 1.1em; }
.sheet tr.l2 > th { padding-left: 2.2em; }
.sheet tr.l3 > th { padding-left: 3.3em; }
.sheet tr.l4 > th { padding-left: 4.4em; }
.facts { display: grid; grid-template-columns: 1fr 1fr; gap: 0 28px; }
.facts > div { display: grid; grid-template-columns: 8.6em 1fr; gap: 10px; padding: 4px 0; border-bottom: 1px dotted var(--edge); }
.facts dt { color: var(--soft); }
.three { list-style: none; padding: 0; }
.three li { padding: 9px 0; border-bottom: 1px dotted var(--edge); }
.three b { font-weight: 700; }
.ask { list-style: none; padding: 0; }
.ask > li { display: grid; grid-template-columns: 2.4em 1fr; padding: 13px 0; border-bottom: 1px dotted var(--edge); }
.ask > li > div > * + * { margin-top: 4px; }
.ask .detail, .ask dl { font-size: 14px; }
.ask > li { break-inside: avoid; overflow-wrap: anywhere; }
.ask .cases { margin: 0; padding-left: 1.2em; }
.ask .cases li { padding: 1px 0; }
.ask dt, .ask .law { color: var(--soft); }
.ask .law { white-space: nowrap; }
.ask dl { display: grid; gap: 3px 8px; grid-template-columns: max-content 1fr; }
.note { break-inside: avoid; overflow-wrap: anywhere; }
.sheet .note + .note { margin-top: 12px; }
.sheet .note .n { overflow-wrap: normal; }
.no { display: inline-block; min-width: 1.75em; padding: 0 .4em; border: 1px solid var(--margin); border-radius: 1em; text-align: center; font: 600 12px/1.6 var(--sans); color: var(--margin); }
.warnings { list-style: none; padding: 0; }
.warnings li { padding: 6px 0; border-bottom: 1px dotted var(--edge); }
.left { padding-left: 1.6em; }
.left li { padding: 1px 0; }
@page { size: A4; margin: 13mm 14mm 17mm 12mm; }
@media screen and (max-width: 640px) {
  .sheet { width: 100%; padding: 20px 14px 26px 22px; border-width: 1px 0; font-size: 15px; }
  .sheet::before { left: 10px; }
  .draft-banner .left { display: none; }
  .facts { grid-template-columns: 1fr; }
  .sheet .n { padding-left: 9px; font-size: 13.5px; }
  .sheet tr.t > .n { font-size: 14px; }
  .sheet thead .n { white-space: normal; }
  wbr { display: inline; }
  .sheet tr.l1 > th { padding-left: .6em; }
  .sheet tr.l2 > th { padding-left: 1.2em; }
  .sheet tr.l3 > th { padding-left: 1.8em; }
  .sheet tr.l4 > th { padding-left: 2.4em; }
  .big { font-size: 46px; }
  .ask > li { grid-template-columns: 2.2em 1fr; }
  .ask dl { grid-template-columns: 1fr; }
  .ask dd + dt { margin-top: 4px; }
  .top { flex-wrap: wrap; gap: 0 16px; }
}
@media print {
  :root { color-scheme: light; --paper: #fff; --card: #fff; --ink: #000; --soft: #333; --edge: #888; --margin: #000; --tint: #fff; --rule: transparent; }
  html, body { background: #fff !important; }
  a { text-decoration: none; }
  .three a, .draft-banner .left { display: none; }
  .why, .ask .detail { font-size: 8.8pt; line-height: 1.28; }
  .sheet tr.h { break-after: avoid; }
  .sheet tr.h > :is(th, td) { padding-top: 6px; }
  .sheet tr.t > :is(th, .n) { padding-top: 4px; padding-bottom: 3px; }
  .sheet { width: auto; min-height: 0 !important; margin: 0 !important; padding: 4mm 1px 0 9mm; border: 0; background: none; font-size: 10pt; line-height: 1.34; }
  .sheet::before { display: block; left: 3mm; border-left: .75pt solid #000; }
    .sheet h2 { font-size: 14pt; break-after: avoid; }
  .sheet h3 { font-size: 10pt; break-after: avoid; }
  .sheet section { margin-top: 18px; }
  .sheet :is(th, td) { padding-top: 2.6px; padding-bottom: 2.6px; }
  .sheet thead :is(th, td) { font-size: 8pt; }
  .sheet thead { display: table-header-group; }
  .sheet tr, .facts > div, .open, .keep, .three li, .ask > li { break-inside: avoid; }
  .sheet table.stmt, .sheet section.stmt-section { break-inside: avoid; }
  .big { font-size: 40pt; }
  .lead { margin-top: 16px; }
  .lead h1 { font-size: 15pt; }
  .ask > li { padding: 8px 0; }
  @page { @top-right { content: "Luonnos · ei allekirjoitettavissa"; font: 600 8pt/1.2 system-ui, sans-serif; } @bottom-left { content: "Luonnos"; font: 8pt Georgia, serif; } }
}
</style>
</head>
<body>
<article class="sheet">
"##,
    );

    let _ = write!(
        out,
        r##"<div class="top"><span>Tilinpäätöksen luonnos</span><span>Tilikausi {}</span></div>"##,
        esc(&doc.comparison.current_income_label)
    );
    let point_count = doc.points.len();
    let count = if point_count == 1 {
        "1 asia".to_string()
    } else {
        format!("{point_count} asiaa")
    };
    let titles: String = doc
        .points
        .iter()
        .map(|point| {
            format!(
                r##"<li><a href="#kohta-{}">{}</a></li>"##,
                esc(&point.key),
                esc(&point.title)
            )
        })
        .collect();
    let warnings_note = match doc.warnings.len() {
        0 => String::new(),
        1 => r##"<p>Lisäksi on <a href="#huomautukset">1 huomautus</a>, joka kannattaa tarkistaa.</p>"##
            .to_string(),
        n => format!(
            r##"<p>Lisäksi on <a href="#huomautukset">{n} huomautusta</a>, jotka kannattaa tarkistaa.</p>"##
        ),
    };
    let _ = write!(
        out,
        r##"<div class="open draft-banner"><p><b class="st">Luonnos</b> Ei vielä allekirjoitettavissa. Ennen allekirjoitusta: <a href="#luonnos">{count}</a>.</p><ol class="left">{titles}</ol>{warnings_note}</div>"##,
    );

    if let Some(summary) = &doc.summary {
        let _ = write!(
            out,
            r##"<div class="lead"><h1>{} vuodelta {}</h1><p class="big nw">{} €</p><p>{}</p></div>"##,
            esc(&summary.lead_word),
            doc.year,
            esc(&summary.lead_amount),
            esc(&summary.lead_text)
        );
        let items: Vec<String> = summary.three.iter().map(three_item).collect();
        let _ = write!(
            out,
            r##"<section><h2>Mitä olet allekirjoittamassa</h2><ol class="three">{}</ol></section>"##,
            items.join("")
        );
    } else {
        let _ = write!(
            out,
            r##"<div class="lead"><h1>Tilinpäätöksen luonnos vuodelta {}</h1><p>Lukuja ei voida vielä laskea. Syyt ovat alla.</p></div>"##,
            doc.year
        );
    }

    let missing = r##"<span class="missing">Puuttuu</span>"##;
    let [name, id, domicile] = doc
        .company_identity
        .as_ref()
        .map(|facts| facts.each_ref().map(|s| esc(s)))
        .unwrap_or_else(|| {
            [
                missing.to_string(),
                missing.to_string(),
                missing.to_string(),
            ]
        });
    let rules = match doc.rules {
        Some(super::interview::Rules::Micro) => "<div><dt>Säännöt</dt><dd>Mikroyritys</dd></div>",
        Some(super::interview::Rules::Small) => "<div><dt>Säännöt</dt><dd>Pienyritys</dd></div>",
        None => "",
    };
    let tax = doc
        .tax
        .as_ref()
        .map(|tax| format!("<div><dt>Tulovero</dt><dd>{}</dd></div>", esc(&tax.text)))
        .unwrap_or_default();
    let people: String = doc
        .people
        .iter()
        .map(|[office, names]| {
            format!("<div><dt>{}</dt><dd>{}</dd></div>", esc(office), esc(names))
        })
        .collect();
    let _ = write!(
        out,
        r##"<section><h2>Yhtiö ja tilikausi</h2><dl class="facts"><div><dt>Nimi</dt><dd>{name}</dd></div><div><dt>Y-tunnus</dt><dd>{id}</dd></div><div><dt>Kotipaikka</dt><dd>{domicile}</dd></div><div><dt>Tilikausi</dt><dd>{}</dd></div><div><dt>Edellinen tilikausi</dt><dd>{}</dd></div>{rules}{people}{tax}</dl></section>"##,
        esc(&doc.comparison.current_income_label),
        esc(&comparison_text(doc))
    );

    let items: String = doc
        .points
        .iter()
        .map(|point| {
            let Some(card) = &point.interview else {
                return format!(
                    r##"<li id="kohta-{}"><span><span class="no">{}</span></span><div><h3>{}</h3><p class="detail"><b class="st missing">{}</b> {}</p></div></li>"##,
                    esc(&point.key),
                    point.number,
                    esc(&point.title),
                    point.status.fi(),
                    esc(&point.detail)
                );
            };
            let detail = if point.detail.is_empty() {
                String::new()
            } else {
                format!(r##"<p class="detail">{}</p>"##, esc(&point.detail))
            };
            let items: String = card
                .items
                .iter()
                .map(|item| format!("<li>{}</li>", esc(&item.text)))
                .collect();
            let items = if items.is_empty() {
                items
            } else {
                format!(r##"<ul class="cases">{items}</ul>"##)
            };
            let known = card
                .known
                .as_ref()
                .map(|known| format!("<dt>Kirjanpidosta</dt><dd>{}</dd>", esc(known)))
                .unwrap_or_default();
            let law = card
                .law
                .as_ref()
                .map(|law| format!(r##" <span class="law">({})</span>"##, esc(law)))
                .unwrap_or_default();
            format!(
                r##"<li id="kohta-{}"><span><span class="no">{}</span></span><div><h3>{}</h3>{detail}{items}<dl>{known}<dt>Miksi kysytään</dt><dd>{}{law}</dd><dt>Esimerkiksi</dt><dd><i>”{}”</i></dd></dl></div></li>"##,
                esc(&point.key),
                point.number,
                esc(&point.title),
                esc(&card.why),
                esc(&card.example),
            )
        })
        .collect();
    let how = if doc.points.iter().any(|p| p.interview.is_some()) {
        " Agentti näyttää, mitä vastauksestasi tulee tilinpäätökseen. Jos vastaus on ”ei”, siihen ei yleensä tule mitään. Esimerkit ovat keksittyjä."
    } else {
        ""
    };
    let _ = write!(
        out,
        r##"<section id="luonnos"><h2>{count} ennen allekirjoitusta</h2><p class="intro">Vastaa agentillesi omin sanoin, kohdan numero riittää viitteeksi.{how}</p><ol class="ask">{items}</ol></section>"##,
    );

    if !doc.warnings.is_empty() {
        let items: String = doc
            .warnings
            .iter()
            .map(|warning| format!("<li>{}</li>", esc(&warning.text)))
            .collect();
        let _ = write!(
            out,
            r##"<section id="huomautukset"><h2>Huomautukset</h2><ul class="warnings">{items}</ul></section>"##,
        );
    }

    if doc.statements_available {
        out.push_str(&statement_table(
            "tulos",
            "Tuloslaskelma",
            "Mitä yhtiö tienasi ja mihin raha meni. Miinusmerkki tarkoittaa kulua tai tappiota.",
            &doc.comparison.current_income_label,
            doc.comparison.previous_income_label.as_deref(),
            &doc.income,
        ));
        let assets: Vec<DocumentRow> = doc
            .balance
            .iter()
            .filter(|row| !matches!(row.nature, crate::RowNature::EquityLiabilities))
            .cloned()
            .collect();
        let funding: Vec<DocumentRow> = doc
            .balance
            .iter()
            .filter(|row| matches!(row.nature, crate::RowNature::EquityLiabilities))
            .cloned()
            .collect();
        out.push_str(&statement_table(
            "tase",
            "Tase: vastaavaa",
            "Mitä yhtiöllä oli tilikauden viimeisenä päivänä.",
            &doc.comparison.current_balance_label,
            doc.comparison.previous_balance_label.as_deref(),
            &assets,
        ));
        out.push_str(&statement_table(
            "tase-vastattavaa",
            "Tase: vastattavaa",
            "Kenelle varat kuuluvat: mikä on omistajien ja mikä velkaa.",
            &doc.comparison.current_balance_label,
            doc.comparison.previous_balance_label.as_deref(),
            &funding,
        ));
    }

    let slips = |keys: &[&str]| -> String {
        doc.points
            .iter()
            .filter(|point| keys.contains(&point.key.as_str()))
            .map(point_slip)
            .collect()
    };
    let note_markup = |note: &super::interview::Note| {
        let table = note.table.as_ref().map(note_table).unwrap_or_default();
        let text = if note.text.is_empty() {
            String::new()
        } else {
            format!("<p>{}</p>", esc(&note.text))
        };
        // The proposal's section heading already says what it is.
        let title = if note.id == "proposal" {
            String::new()
        } else {
            format!("<h3>{}</h3>", esc(&note.title))
        };
        format!(
            r##"<div class="note" id="liite-{}">{title}{table}{text}</div>"##,
            esc(&note.id)
        )
    };
    let notes: String = doc
        .notes
        .iter()
        .filter(|n| n.id != "proposal")
        .map(note_markup)
        .collect();
    let proposal: String = doc
        .notes
        .iter()
        .filter(|n| n.id == "proposal")
        .map(note_markup)
        .collect();
    let _ = write!(
        out,
        r##"<section id="liitteet"><h2>Liitetiedot</h2><p class="intro">{}</p>{}</section>
<section id="ehdotus" class="keep"><h2>Hallituksen ehdotus voitonkäytöstä</h2><p class="intro">Osakkeenomistajat päättävät ehdotuksesta, kun he vahvistavat tilinpäätöksen.</p>{}</section>
<section id="allekirjoitus" class="keep"><h2>Päiväys ja allekirjoitukset</h2><p class="intro">Allekirjoittajat vastaavat siitä, että tilinpäätös antaa oikean ja riittävän kuvan yhtiöstä. Luonnoksessa ei ole allekirjoituspaikkoja, jotta sitä ei allekirjoiteta vahingossa.</p>{}</section>
</article>
</body>
</html>
"##,
        esc(&doc.notes_message),
        format_args!("{}{notes}", slips(&["notes"])),
        format_args!("{}{proposal}", slips(&["board-proposal", "proposal"])),
        slips(&["place-and-date"]),
    );
    out
}
