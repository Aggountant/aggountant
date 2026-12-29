//! One plain sentence for the owner under each main statement row.
//!
//! A sentence says what the row means and must be true for every company, so it
//! never says what this company bought, owed or earned: the statements do not hold
//! that. A choice between sentences depends only on the row's own two figures.

use std::cmp::Ordering;

use rust_decimal::Decimal;

/// What one row's sentence may depend on, in the signs the page shows.
pub(super) struct RowFacts<'a> {
    pub current: Decimal,
    /// `None` when there is no previous-year column.
    pub previous: Option<Decimal>,
    /// The balance-sheet date as printed.
    pub balance_date: &'a str,
}

/// The sentence of a statement row; `None` for a detail row whose decree name
/// already says it.
pub(super) fn row(row_id: &str, facts: &RowFacts<'_>) -> Option<String> {
    let sign = facts.current.cmp(&Decimal::ZERO);
    let text = match row_id {
        "IS-1" => {
            let change = match facts.previous.map(|previous| facts.current.cmp(&previous)) {
                Some(Ordering::Greater) => " Enemmän kuin edellisellä tilikaudella.",
                Some(Ordering::Less) => " Vähemmän kuin edellisellä tilikaudella.",
                Some(Ordering::Equal) => " Yhtä paljon kuin edellisellä tilikaudella.",
                None => "",
            };
            return Some(format!("Myynti ilman arvonlisäveroa.{change}"));
        }
        "IS-2" => match sign {
            Ordering::Greater => "Omien tuotteiden varaston arvo kasvoi tilikauden aikana.",
            Ordering::Less => "Omien tuotteiden varaston arvo pieneni tilikauden aikana.",
            Ordering::Equal => "Omien tuotteiden varaston arvo ei muuttunut tilikauden aikana.",
        },
        "IS-3" => "Omaan käyttöön tehdyn omaisuuden kustannukset, jotka on siirretty taseeseen.",
        "IS-4" => "Tuottoja, jotka eivät ole varsinaista myyntiä.",
        "IS-5" => "Myyntiä varten hankitut tavarat, aineet tai alihankinta.",
        "IS-5ab" => "Kun ostettujen tavaroiden varasto kasvaa, kulut pienenevät, ja päinvastoin.",
        "IS-6" => "Palkat ja palkkiot sekä niihin liittyvät työnantajan maksut.",
        "IS-7" => {
            "Pitkään käytettävän omaisuuden hinnasta tälle tilikaudelle kuuluva osa tai omaisuuden arvon alentuminen."
        }
        "IS-8" => "Muut toiminnan kulut, joilla ei ole omaa riviä.",
        "IS-9" if sign == Ordering::Less => {
            "Mitä toiminnasta jäi ennen korkoja ja veroja. Miinus tarkoittaa tappiota."
        }
        "IS-9" => "Mitä toiminnasta jäi ennen korkoja ja veroja.",
        "IS-10" => "Sijoitusten ja talletusten tuotot, joista on vähennetty korot ja muut rahoituskulut.",
        "IS-11" => "Liikevoitto tai -tappio, kun rahoitustuotot ja -kulut on otettu mukaan.",
        "IS-12" => "Verotusta varten tehtyjen lisäpoistojen ja varausten muutoksia tai konserniavustuksia.",
        "IS-13" => "Tälle tilikaudelle kirjattu tulovero.",
        "IS-14" => "Muita suoraan yhtiölle määrättyjä veroja kuin tulovero.",
        "IS-15" => match sign {
            Ordering::Greater => "Voitto kasvattaa omaa pääomaa.",
            Ordering::Less => "Tappio pienentää omaa pääomaa.",
            Ordering::Equal => "Tuotot ja kulut olivat yhtä suuret.",
        },

        "BS-A" => "Yhtiön koko omaisuus kirjanpidossa. Summan on oltava sama kuin Vastattavaa yhteensä.",
        "BS-A-A" => "Omaisuus, josta on tarkoitus olla hyötyä useana vuonna.",
        "BS-A-AI" => "Oikeudet ja muu aineeton omaisuus kirjanpidon arvossa, ei myyntihinnassa.",
        "BS-A-AII" => {
            "Maa, rakennukset, koneet tai muut esineet kirjanpidon arvossa, ei myyntihinnassa."
        }
        "BS-A-AIII" => "Osakkeita, osuuksia tai saamisia, jotka on tarkoitus pitää pitkään.",
        "BS-A-B" => "Muu omaisuus: varasto, saamiset, arvopaperit tai raha.",
        "BS-A-BI" => "Varasto tai siitä maksetut ennakot kirjanpidon arvossa, ei myyntihinnassa.",
        "BS-A-BII" => "Rahaa, jonka muut ovat yhtiölle velkaa, tai etukäteen maksettuja kuluja.",
        "BS-A-BII7" => {
            "Tilikauden tuloja, joita ei ole vielä saatu, tai etukäteen maksettuja kuluja."
        }
        "BS-A-BIII" => "Arvopapereita, joita ei ole tarkoitus pitää pitkään.",
        "BS-A-BIV" => {
            return Some(format!(
                "Yhtiön rahat tilillä tai käteisenä {}.",
                facts.balance_date
            ))
        }

        "BS-L" => "Millä varat on rahoitettu: oma pääoma, varaukset ja velat yhteensä.",
        "BS-LA" if sign == Ordering::Less => {
            "Varat, joista on vähennetty velat ja varaukset. Miinus tarkoittaa, että varat eivät riitä niihin."
        }
        "BS-LA" => "Varat, joista on vähennetty velat ja varaukset. Tämä on omistajien osuus.",
        "BS-LAI" => "Yhtiöön pysyvästi sijoitettu pääoma. Sitä ei voi jakaa osinkona.",
        "BS-LAII" => "Vanhan osakeyhtiölain aikainen rahasto. Sitä ei voi jakaa osinkona.",
        "BS-LAIII" => "Omaisuuden kirjanpitoarvoon tehty korotus. Sitä ei voi jakaa osinkona.",
        "BS-LAIV" => "Omaan pääomaan kuuluvia rahastoja, joiden käyttö riippuu rahaston lajista.",
        "BS-LAIV1" => "Yhtiöön sijoitettu pääoma, jota ei ole merkitty osakepääomaan.",
        "BS-LAV" => match sign {
            Ordering::Greater => "Aiempien tilikausien voittoja, joita ei ole jaettu.",
            Ordering::Less => {
                "Aiemmilta tilikausilta on jäänyt enemmän tappiota kuin jakamatonta voittoa."
            }
            Ordering::Equal => "Aiemmilta tilikausilta ei ole jäljellä voittoa eikä tappiota.",
        },
        "BS-LAVI" => "Sama luku kuin tuloslaskelman viimeisellä rivillä.",
        "BS-LB" => "Verotusta varten tehtyjen lisäpoistojen ja varausten kertynyt summa.",
        "BS-LC" => "Jo kuluksi kirjattuja tulevia menoja tai menetyksiä.",
        "BS-LD" => "Kaikki yhtiön velat.",
        "BS-LD-subordinated" => "Laina, joka maksetaan konkurssissa vasta muiden velkojen jälkeen.",
        "BS-LD11" => {
            "Tilikauden kuluja, joita ei ole vielä maksettu, tai etukäteen saatuja tuloja."
        }
        _ => return None,
    };
    Some(text.to_string())
}

/// Under a receivable or liability whose long-term and current parts are unknown.
pub(super) const UNRESOLVED_MATURITY: &str =
    "Vielä ei tiedetä, mikä osa erääntyy vuoden sisällä ja mikä myöhemmin.";
pub(super) const LONG_TERM: &str =
    "Erääntyy myöhemmin kuin vuoden kuluttua tilikauden päättymisestä.";
pub(super) const CURRENT: &str = "Erääntyy vuoden sisällä tilikauden päättymisestä.";
