//! The Selitys year-end draft rendered as one self-contained, XML-compatible HTML
//! file with inline CSS and no script or network use. The renderer prints the
//! values the document view already formatted; it adds nothing up itself.

use std::fmt::Write as _;

use super::{DocumentComparisonKind, DocumentParagraph, DocumentRow, YearDocument};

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
    let mut text = match doc.comparison.kind {
        DocumentComparisonKind::Missing => {
            if doc.statements_available {
                "Edellisen vuoden vertailutiedot puuttuvat. Luonnos näyttää vain kuluvan vuoden luvut."
                    .to_string()
            } else {
                "Edellisen vuoden vertailua ei voitu selvittää.".to_string()
            }
        }
        DocumentComparisonKind::FirstFiscalYear => {
            "Yhtiön ensimmäinen tilikausi; edellistä vuotta ei ole.".to_string()
        }
        DocumentComparisonKind::Sealed => format!(
            "Edellinen tilikausi {} on sinetöity kirjanpidossa.",
            doc.comparison.previous_year.unwrap_or_default()
        ),
        DocumentComparisonKind::Reclassified => format!(
            "Edellinen tilikausi {} on esitetty nykyisellä rivikaavalla laskemalla se uudelleen tileittäin.",
            doc.comparison.previous_year.unwrap_or_default()
        ),
        DocumentComparisonKind::Entered => format!(
            "Edellisen tilikauden {} luvut on annettu syötteessä hyväksyttyinä riveinä.",
            doc.comparison.previous_year.unwrap_or_default()
        ),
    };
    if let Some(note) = &doc.comparison.note {
        if matches!(
            doc.comparison.kind,
            DocumentComparisonKind::Reclassified | DocumentComparisonKind::Entered
        ) {
            text.push(' ');
            text.push_str(note);
        }
    }
    text
}

fn statement_table(
    section_id: &str,
    title: &str,
    first_col: &str,
    current_head: &str,
    previous_head: Option<&str>,
    rows: &[DocumentRow],
) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        r##"<section class="stmt-section" id="{}"><h2>{}</h2><table class="stmt"><thead><tr><th scope="col">{}</th><th scope="col" class="n">{}</th>"##,
        esc(section_id),
        esc(title),
        esc(first_col),
        esc(current_head)
    );
    if let Some(previous) = previous_head {
        let _ = write!(out, r##"<th scope="col" class="n">{}</th>"##, esc(previous));
    }
    out.push_str("</tr></thead><tbody>");
    for row in rows {
        let class = if row.subtotal { " class=\"s\"" } else { "" };
        let _ = write!(
            out,
            r##"<tr id="{}"{}><th scope="row" class="l{}">{}</th>"##,
            esc(&row.key),
            class,
            row.level,
            esc(&row.label)
        );
        match &row.current {
            Some(value) => {
                let _ = write!(out, r##"<td class="n">{}</td>"##, esc(value));
            }
            None => out.push_str(r##"<td class="n"><span class="missing">puuttuu</span></td>"##),
        }
        if previous_head.is_some() {
            match &row.previous {
                Some(value) => {
                    let _ = write!(out, r##"<td class="n">{}</td>"##, esc(value));
                }
                None => {
                    out.push_str(r##"<td class="n"><span class="missing">puuttuu</span></td>"##)
                }
            }
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table></section>");
    out
}

fn three_item(item: &DocumentParagraph) -> String {
    let anchor = item.anchor.as_deref().unwrap_or("tulos");
    let link = match item.title.as_str() {
        "Tulos" => "Tuloslaskelma",
        "Asema" => "Tase",
        "Ehdotus" => "Koko ehdotus",
        _ => "Katso luvut",
    };
    format!(
        r##"<li><b>{}. </b>{} <a href="#{}">{}</a></li>"##,
        esc(&item.title),
        esc(&item.text),
        esc(anchor),
        link
    )
}

fn warning_text(warning: &super::DocumentWarning) -> String {
    match warning.code.as_str() {
        "CLOSE_YEAR_NEGATIVE_EQUITY" => {
            "Oma pääoma on negatiivinen. Tarkista luvut; vuoden voi silti sinetöidä, jos luvut ovat oikein."
                .to_string()
        }
        "CLOSE_YEAR_VAT_UNFILED" => {
            let periods = warning
                .message
                .split_once('[')
                .and_then(|(_, rest)| rest.split_once(']').map(|(inside, _)| inside))
                .unwrap_or("");
            if periods.is_empty() {
                "Joidenkin kausien ALV-ilmoituksia ei ole ilmoitettu. Tarkista ja ilmoita puuttuvat ALV:t ennen vuoden sinetöintiä, jos luvut ovat lopulliset.".to_string()
            } else {
                format!(
                    "Kausien {periods} ALV-ilmoituksia ei ole ilmoitettu. Tarkista ja ilmoita puuttuvat ALV:t ennen vuoden sinetöintiä, jos luvut ovat lopulliset."
                )
            }
        }
        "CLOSE_YEAR_ASSET_OUTSIDE_REGISTER" => {
            let list = warning
                .message
                .split_once("balances: ")
                .and_then(|(_, rest)| rest.split_once("; the register").map(|(inside, _)| inside))
                .unwrap_or("");
            if list.is_empty() {
                "Hyödyketileillä, jotka eivät kuulu poistorekisterin piiriin, on saldoja. Tarkista, että saldot kuuluvat kyseisille tileille ja esitä ne liitetiedoissa ennen sinetöintiä.".to_string()
            } else {
                format!(
                    "Hyödyketileillä, jotka eivät kuulu poistorekisterin piiriin, on saldoja: {list}. Tarkista, että saldot kuuluvat kyseisille tileille ja esitä ne liitetiedoissa ennen sinetöintiä."
                )
            }
        }
        "CLOSE_YEAR_ASSET_NOT_DEPRECIATED" => {
            "Siirtyneelle hyödykkeelle, jolla ei ole luokkaa, ei ole kirjattu poistoa tänä vuonna. Tarkista hyödyke.".to_string()
        }
        "CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT" => {
            "Ensimmäiseksi tilikaudeksi merkityn vuoden avaavissa saldoissa on aiempien vuosien tulosta tai edellisten tilikausien voittoa. Tarkista, onko vertailu annettava.".to_string()
        }
        _ => warning.message.clone(),
    }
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
.sheet h2 { font-size: 21px; line-height: 1.25; }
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
.sheet tr.s > :is(th, .n) { font-weight: 700; border-top: 1px solid var(--ink); border-bottom: 1px solid var(--ink); }
.sheet tr.l1 > th { padding-left: 1.1em; }
.sheet tr.l2 > th { padding-left: 2.2em; }
.sheet tr.l3 > th { padding-left: 3.3em; }
.facts { display: grid; grid-template-columns: 1fr 1fr; gap: 0 28px; }
.facts > div { display: grid; grid-template-columns: 7.4em 1fr; gap: 10px; padding: 4px 0; border-bottom: 1px dotted var(--edge); }
.facts dt { color: var(--soft); }
.three { list-style: none; padding: 0; }
.three li { padding: 9px 0; border-bottom: 1px dotted var(--edge); }
.three b { font-weight: 700; }
.ask { list-style: none; padding: 0; }
.ask > li { display: grid; grid-template-columns: 2.4em 1fr; padding: 13px 0; border-bottom: 1px dotted var(--edge); }
.ask > li > div > * + * { margin-top: 4px; }
.ask dl { display: grid; grid-template-columns: 7.2em 1fr; gap: 3px 10px; font-size: 14px; }
.ask dt { color: var(--soft); }
.no { display: inline-block; min-width: 1.75em; padding: 0 .4em; border: 1px solid var(--margin); border-radius: 1em; text-align: center; font: 600 12px/1.6 var(--sans); color: var(--margin); }
.warnings { list-style: none; padding: 0; }
.warnings li { padding: 6px 0; border-bottom: 1px dotted var(--edge); }
.accounts { list-style: none; padding: 0; font-size: 14px; }
.accounts li { padding: 2px 0; }
.print-mark { display: none; }
@page { size: A4; margin: 13mm 14mm 17mm 12mm; }
@media screen and (max-width: 640px) {
  .sheet { width: 100%; padding: 20px 14px 26px 22px; border-width: 1px 0; font-size: 15px; }
  .sheet::before { left: 10px; }
  .facts { grid-template-columns: 1fr; }
  .sheet .n { padding-left: 9px; font-size: 12px; }
  .sheet :is(th, td) { font-size: 13px; }
  .sheet thead :is(th, td) { font-size: 10.5px; }
  .sheet tr.l1 > th { padding-left: .6em; }
  .sheet tr.l2 > th { padding-left: 1.2em; }
  .sheet tr.l3 > th { padding-left: 1.8em; }
  .big { font-size: 46px; }
  .ask > li { grid-template-columns: 2.2em 1fr; }
  .ask dl { grid-template-columns: 1fr; gap: 0; }
  .top { flex-wrap: wrap; gap: 0 16px; }
}
@media print {
  :root { color-scheme: light; --paper: #fff; --card: #fff; --ink: #000; --soft: #333; --edge: #888; --margin: #000; --tint: #fff; --rule: transparent; }
  html, body { background: #fff !important; }
  a { text-decoration: none; }
  .sheet { width: auto; min-height: 0 !important; margin: 0 !important; padding: 4mm 1px 0 9mm; border: 0; background: none; font-size: 10pt; line-height: 1.34; }
  .sheet::before { display: block; left: 3mm; border-left: .75pt solid #000; }
  .print-mark { display: none; }
  .sheet h2 { font-size: 14pt; break-after: avoid; }
  .sheet h3 { font-size: 10pt; break-after: avoid; }
  .sheet section { margin-top: 18px; }
  .sheet :is(th, td) { padding-top: 2.6px; padding-bottom: 2.6px; }
  .sheet thead :is(th, td) { font-size: 8pt; }
  .sheet thead { display: table-header-group; }
  .sheet tr, .facts > div, .note, .qa, .open, .keep, .three li, .ask > li { break-inside: avoid; }
  .sheet table.stmt, .sheet section.stmt-section { break-inside: avoid; }
  .sheet section.keep { break-inside: auto; }
  .big { font-size: 40pt; }
  .lead { margin-top: 16px; }
  .lead h1 { font-size: 15pt; }
  .ask > li { padding: 8px 0; }
  @page { @top-right { content: "Luonnos · ei allekirjoitettavissa"; font: 600 8pt/1.2 system-ui, sans-serif; } @bottom-left { content: "Luonnos"; font: 8pt Georgia, serif; } }
}
</style>
</head>
<body>
<div class="print-mark" aria-hidden="true">Luonnos · ei allekirjoitettavissa</div>
<article class="sheet">
"##,
    );

    let _ = write!(
        out,
        r##"<div class="top"><span>Tilinpäätöksen luonnos</span><span>Tilikausi {}</span></div>"##,
        esc(&doc.comparison.current_income_label)
    );
    let point_count = doc.points.len();
    let banner = if point_count > 0 {
        if point_count == 1 {
            r##"<a href="#luonnos">1 asia puuttuu ennen allekirjoitusta.</a>"##.to_string()
        } else {
            format!(
                r##"<a href="#luonnos">{point_count} asiaa puuttuu ennen allekirjoitusta.</a>"##
            )
        }
    } else {
        "Liitetiedot ja allekirjoitukset puuttuvat vielä.".to_string()
    };
    let _ = write!(
        out,
        r##"<p class="open draft-banner"><b class="st">Luonnos</b> Ei vielä allekirjoitettavissa. {banner}</p>"##,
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
            r##"<div class="lead"><h1>Tilinpäätöksen luonnos vuodelta {}</h1><p>Lukuja ei voida vielä laskea. Puuttuvat tiedot ja syyt on lueteltu alla.</p></div>"##,
            doc.year
        );
    }

    let _ = write!(
        out,
        r##"<section><h2>Yhtiö ja tilikausi</h2><dl class="facts"><div><dt>Yritys</dt><dd><span class="missing">Puuttuu</span> Yrityksen nimi ja Y-tunnus täydennetään vastausten myötä.</dd></div><div><dt>Tilikausi</dt><dd>{}</dd></div><div><dt>Vertailu</dt><dd>{}</dd></div></dl></section>"##,
        esc(&doc.comparison.current_income_label),
        esc(&comparison_text(doc))
    );

    if let Some(tax) = &doc.tax {
        let _ = write!(
            out,
            r##"<section><h2>Tulovero</h2><p>{}</p></section>"##,
            esc(&tax.text)
        );
    }

    if !doc.points.is_empty() {
        let mut items = String::new();
        for point in &doc.points {
            let _ = write!(
                items,
                r##"<li id="kohta-{}"><span><span class="no">{}</span></span><div><h3>{}</h3><dl><dt><span class="missing">{}</span></dt><dd>{}</dd></dl></div></li>"##,
                esc(&point.key),
                point.number,
                esc(&point.title),
                esc(&point.status),
                esc(&point.detail)
            );
        }
        let heading = if doc.points.len() == 1 {
            "1 asia, joka puuttuu ennen allekirjoitusta".to_string()
        } else {
            format!(
                "{} asiaa, jotka puuttuvat ennen allekirjoitusta",
                doc.points.len()
            )
        };
        let _ = write!(
            out,
            r##"<section id="luonnos"><h2>{}</h2><p class="intro">Vastaa agentillesi kohdan numerolla. Tämä luonnos ei ole allekirjoitettavissa ennen kuin kohdat on ratkaistu.</p><ol class="ask">{}</ol></section>"##,
            esc(&heading),
            items
        );
    }

    if !doc.warnings.is_empty() {
        let mut items = String::new();
        for warning in &doc.warnings {
            let _ = write!(items, r##"<li>{}</li>"##, esc(&warning_text(warning)));
        }
        let _ = write!(
            out,
            r##"<section><h2>Huomautukset</h2><ul class="warnings">{}</ul></section>"##,
            items
        );
    }

    if doc.statements_available {
        out.push_str(&statement_table(
            "tulos",
            "Tuloslaskelma",
            "Euroa",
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
            "Vastaavaa",
            &doc.comparison.current_balance_label,
            doc.comparison.previous_balance_label.as_deref(),
            &assets,
        ));
        out.push_str(&statement_table(
            "tase-vastattavaa",
            "Tase: vastattavaa",
            "Vastattavaa",
            &doc.comparison.current_balance_label,
            doc.comparison.previous_balance_label.as_deref(),
            &funding,
        ));
    }

    let _ = write!(
        out,
        r##"<section id="liitteet"><h2>Liitetiedot</h2><p class="open"><b class="st">Ei vielä saatavilla</b> {}</p></section>"##,
        esc(&doc.notes_message)
    );

    if let Some(notice) = &doc.maturity_notice {
        let mut accounts = String::new();
        let amount_text = |raw: &str| {
            raw.parse::<rust_decimal::Decimal>()
                .map(super::format_eur_unit)
                .unwrap_or_else(|_| raw.to_string())
        };
        for account in &notice.current_accounts {
            let label =
                crate::statements::pma_row_label(&account.row_id).unwrap_or(&account.row_id);
            let _ = write!(
                accounts,
                r##"<li>{} {} ({}): {}</li>"##,
                esc(&account.account),
                esc(label),
                esc(&account.row_id),
                esc(&amount_text(&account.amount))
            );
        }
        for account in &notice.long_term_accounts {
            let label =
                crate::statements::pma_row_label(&account.row_id).unwrap_or(&account.row_id);
            let _ = write!(
                accounts,
                r##"<li>{} {} ({}), pitkäaikainen: {}</li>"##,
                esc(&account.account),
                esc(label),
                esc(&account.row_id),
                esc(&amount_text(&account.amount))
            );
        }
        let list = if accounts.is_empty() {
            String::new()
        } else {
            format!(r##"<ul class="accounts">{accounts}</ul>"##)
        };
        let _ = write!(
            out,
            r##"<section id="erapaivat"><h2>Eräpäivät</h2><p class="open"><b class="st">Tarkista</b> Ohjelma on esittänyt luetellut saldot vuoden kuluessa erääntyvinä tai pitkäaikaisina tilien perusteella. Tarkista eräpäivät ennen allekirjoitusta. {list}</p></section>"##
        );
    }

    out.push_str(
        r##"<div class="keep"><section id="ehdotus"><h2>Hallituksen ehdotus voitonkäytöstä</h2><p class="open"><b class="st">Puuttuu</b> Hallituksen ehdotus voitonkäytöstä puuttuu.</p></section>
<section id="allekirjoitus"><h2>Päiväys ja allekirjoitukset</h2><p class="intro">Allekirjoittajat vastaavat siitä, että tilinpäätös antaa oikean ja riittävän kuvan yhtiöstä.</p><p class="open"><b class="st">Puuttuu</b> Paikka, päiväys ja allekirjoittajat puuttuvat. Luonnokseen ei tulosteta allekirjoituspaikkoja.</p></section></div>
</article>
</body>
</html>
"##,
    );
    out
}
