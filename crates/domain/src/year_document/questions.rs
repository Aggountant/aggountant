//! The owner's words for each interview question: one concrete question as the
//! heading, what this company's books say, why it is asked and a short example.

use std::collections::BTreeMap;

use rust_decimal::Decimal;

use super::interview::{Answer, Answers, InterviewContext, Over, Question, SpecialCase};
use super::{
    date_fi, format_eur_unit, range_fi, DocumentPoint, DocumentPointStatus, InterviewCard,
    InterviewItem,
};
use crate::{DepreciationLine, DepreciationMethod, DomainError};

/// Nominative and elative of the bundled depreciation classes.
fn class_words(class: &str) -> (String, String) {
    match class {
        "koneet-ja-kalusto" => ("koneet ja kalusto".into(), "koneista ja kalustosta".into()),
        "rakennukset" => ("rakennukset".into(), "rakennuksista".into()),
        "aineettomat-oikeudet" => (
            "aineettomat oikeudet".into(),
            "aineettomista oikeuksista".into(),
        ),
        other => {
            let name = other.replace('-', " ");
            (name.clone(), format!("ryhmästä {name}"))
        }
    }
}

/// `25 %:n menojäännöspoisto`.
fn method(line: &DepreciationLine) -> String {
    let rate = line
        .rate_percent
        .parse::<Decimal>()
        .map_or(line.rate_percent.clone(), |r| r.normalize().to_string())
        .replace('.', ",");
    let name = match line.method {
        DepreciationMethod::ReducingBalance => "menojäännöspoisto",
        DepreciationMethod::StraightLine => "tasapoisto",
    };
    format!("{rate}\u{a0}%:n {name}")
}

/// Each class once, with the total the close computed for it.
fn classes(lines: &[DepreciationLine]) -> Vec<(&DepreciationLine, Decimal)> {
    let mut out: BTreeMap<(&str, &str, &str), (&DepreciationLine, Decimal)> = BTreeMap::new();
    for line in lines {
        out.entry((
            line.asset_class.as_str(),
            line.method.as_str(),
            line.rate_percent.as_str(),
        ))
        .or_insert((line, Decimal::ZERO))
        .1 += line.amount.amount();
    }
    out.into_values().collect()
}

pub(super) fn depreciation_methods(lines: &[DepreciationLine]) -> String {
    let items: Vec<String> = classes(lines)
        .into_iter()
        .map(|(line, _)| format!("{} {}", class_words(&line.asset_class).0, method(line)))
        .collect();
    super::join_fi(&items)
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// One question as the owner reads it.
struct Card {
    ask: String,
    /// What the answer should also mention, when the heading alone is not enough.
    detail: &'static str,
    known: Vec<String>,
    why: &'static str,
    law: Option<&'static str>,
    example: &'static str,
    status: DocumentPointStatus,
    items: Vec<InterviewItem>,
}

impl Card {
    fn new(
        ask: impl Into<String>,
        why: &'static str,
        law: &'static str,
        example: &'static str,
    ) -> Self {
        Self {
            ask: ask.into(),
            detail: "",
            known: Vec::new(),
            why,
            law: Some(law),
            example,
            status: DocumentPointStatus::Vastaa,
            items: Vec::new(),
        }
    }

    fn detail(mut self, detail: &'static str) -> Self {
        self.detail = detail;
        self
    }

    fn known(mut self, known: impl Into<String>) -> Self {
        self.known.push(known.into());
        self
    }

    fn check(mut self) -> Self {
        self.status = DocumentPointStatus::Tarkista;
        self
    }
}

fn case_text(case: SpecialCase) -> &'static str {
    match case {
        SpecialCase::Exceptional => "suuri tulo tai kulu, joka ei toistu",
        SpecialCase::Management => {
            "yhtiö lainasi rahaa hallituksen jäsenelle, varajäsenelle tai toimitusjohtajalle, takasi hänen lainansa tai lupasi hänelle eläkkeen"
        }
        SpecialCase::InterestedParties => {
            "kauppa tai laina omistajan, johdon, tytäryhtiön tai muun omistusyhteysyrityksen kanssa, jos ehdot eivät olleet tavalliset"
        }
        SpecialCase::OwnShares => "yhtiö osti, myi tai omisti omia osakkeitaan",
        SpecialCase::Group => {
            "yhtiö kuuluu konserniin tai omistaa vähintään viidesosan toisesta yrityksestä"
        }
        SpecialCase::Derivatives => {
            "johdannaissopimus, esimerkiksi koronvaihto, tai sijoitus, joka on kirjattu markkinahintaan"
        }
        SpecialCase::UnusualMethod => {
            "jotain laskettiin tavallisesta poiketen, esimerkiksi keskeneräisestä työstä kirjattiin tuloa"
        }
        SpecialCase::DueAfterYear => {
            "lasku tai laina, joka maksetaan vasta yli vuoden kuluttua tilikauden päättymisestä"
        }
        SpecialCase::Continuity => "toiminta aiotaan lopettaa tai sen jatkuminen on epävarmaa",
        SpecialCase::OtherInformation => {
            "muu asia, jota ilman luvut antaisivat yhtiöstä väärän kuvan"
        }
        SpecialCase::OtherFramework => {
            "tilinpäätös tehdään IFRS-säännöillä tai siihen kuuluu toimintakertomus"
        }
    }
}

impl InterviewContext<'_> {
    /// "vuonna 2026", or the dates when the fiscal year is not a calendar year.
    fn during(&self) -> String {
        if self.start.month() == 1
            && self.start.day() == 1
            && self.end.month() == 12
            && self.end.day() == 31
            && self.start.year() == self.end.year()
        {
            format!("vuonna {}", self.end.year())
        } else {
            format!("tilikaudella {}", range_fi(self.start, self.end))
        }
    }

    pub fn point(
        &self,
        q: Question,
        active: &Answers,
        last: Option<&Answer>,
    ) -> Result<DocumentPoint, DomainError> {
        let card = self.card(q, active)?;
        let reopened = match last {
            None => String::new(),
            Some(Answer::AfterPeriod(a)) => {
                format!("Vastasit tähän viimeksi {}.", date_fi(a.through))
            }
            Some(_) => {
                "Aiemman vastauksen peruste muuttui, joten vahvista vastaus uudelleen.".into()
            }
        };
        let detail = [reopened.as_str(), card.detail]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        Ok(DocumentPoint {
            number: 0,
            key: q.key().into(),
            title: card.ask,
            status: card.status,
            detail,
            interview: Some(InterviewCard {
                known: (!card.known.is_empty()).then(|| card.known.join(" ")),
                why: card.why.into(),
                law: card.law.map(Into::into),
                example: card.example.into(),
                items: card.items,
            }),
        })
    }

    fn card(&self, q: Question, active: &Answers) -> Result<Card, DomainError> {
        let eur = format_eur_unit;
        let during = self.during();
        let opening_open = self.opening_open(active)?;
        Ok(match q {
            Question::OpeningBalances => {
                let mut card = Card::new(
                    "Toiko jokin näistä tositteista alkusaldot toisesta ohjelmasta?",
                    "Alkusaldot eivät ole tämän vuoden tapahtumia, joten niitä ei kerrota tilinpäätöksessä muutoksina.",
                    "",
                    "Kyllä, tosite 1.",
                )
                .detail("Kerro myös alkusaldot, jotka on peruttu ja kirjattu uudelleen. Jos kirjanpito aloitettiin tässä ohjelmassa, vastaa ei.");
                card.law = None;
                card.items = self
                    .opening_candidates
                    .iter()
                    .map(|c| InterviewItem {
                        key: c.number.to_string(),
                        text: format!(
                            "tosite {}, {}: ”{}”",
                            c.number,
                            date_fi(c.date),
                            c.description
                        ),
                    })
                    .collect();
                card
            }
            Question::Company => {
                let mut card = Card::new(
                    "Mikä on yhtiön virallinen nimi, Y-tunnus ja kotipaikka?",
                    "Tilinpäätöksessä on oltava samat tiedot kuin kaupparekisterissä.",
                    "",
                    "Esimerkki Oy, 1234567-1, Helsinki.",
                );
                card.law = None;
                card
            }
            Question::People => {
                let card = Card::new(
                    "Ketkä ovat hallituksessa, ja onko yhtiöllä toimitusjohtajaa tai tilintarkastajaa?",
                    "Hallitus ja toimitusjohtaja allekirjoittavat tilinpäätöksen.",
                    "KPL 3:7, tilintarkastuslaki 2:2",
                    "Maija Malli, varajäsen Matti Meikäläinen. Ei muita.",
                )
                .detail("Mainitse myös varajäsenet ja tilikauden alun jälkeen vaihtuneet.");
                match self.audit_required(active)? {
                    Over::Yes => {
                        let mut card = card.known("Yhtiön on valittava tilintarkastaja.");
                        card.example = "Maija Malli, varajäsen Matti Meikäläinen. Ei toimitusjohtajaa. Tilintarkastaja on Esimerkin Tilintarkastus Oy.";
                        card
                    }
                    Over::No => card.known("Lukujen perusteella tilintarkastajaa ei tarvitse valita, ellei yhtiöjärjestys vaadi sitä."),
                    Over::NeedsStaff | Over::PeriodLength => card,
                }
            }
            Question::Staff => {
                let now = self.income("IS-6a")?;
                let before = self.previous_income("IS-6a")?;
                let why = "Määrä ilmoitetaan aina, myös kun se on nolla.";
                let law = "PMA 3:11";
                let previous = self
                    .previous()
                    .filter(|_| during.starts_with("vuonna"))
                    .map(|p| p.fiscal_year);
                if self.statements.is_some() && now.is_zero() && before.is_zero() {
                    let (when, known) = match previous {
                        Some(year) => (
                            format!("vuosina {year} ja {}", self.end.year()),
                            "Palkkoja ei ole kirjattu kumpanakaan vuonna.",
                        ),
                        None if self.first() => {
                            (during, "Palkkoja ei ole kirjattu tilikaudella.")
                        }
                        None => (
                            "tällä eikä edellisellä tilikaudella".into(),
                            "Palkkoja ei ole kirjattu.",
                        ),
                    };
                    Card::new(
                        format!("Pitääkö paikkansa, ettei yhtiöllä ollut työntekijöitä {when}?"),
                        why,
                        law,
                        "Kyllä, vain minä hallituksessa.",
                    )
                    .known(known)
                    .check()
                } else if self.first() {
                    Card::new(
                        format!("Montako työntekijää yhtiöllä oli keskimäärin {during}?"),
                        why,
                        law,
                        "2,5.",
                    )
                    .known(format!("Palkkoja on kirjattu {}.", eur(now)))
                } else {
                    let when = previous.map_or_else(
                        || "tällä ja edellisellä tilikaudella".into(),
                        |year| format!("vuonna {} ja vuonna {year}", self.end.year()),
                    );
                    let card = Card::new(
                        format!("Montako työntekijää yhtiöllä oli keskimäärin {when}?"),
                        why,
                        law,
                        "Nyt 9, edellisenä vuonna 10.",
                    );
                    if self.statements.is_some() {
                        card.known(format!(
                            "Palkkoja on kirjattu {}, edellisellä tilikaudella {}.",
                            eur(now),
                            eur(before)
                        ))
                    } else {
                        card
                    }
                }
            }
            Question::SpecialCases => {
                let mut card = Card::new(
                    format!("Koskeeko jokin näistä yhtiötä {during}?"),
                    "Nämä ovat harvinaisia, mutta niistä on kerrottava tilinpäätöksessä.",
                    "PMA 1:3, luku 3 ja 4:4",
                    "Ei mikään näistä.",
                );
                card.items = self
                    .special_cases()?
                    .into_iter()
                    .map(|case| InterviewItem {
                        key: case.key().into(),
                        text: case_text(case).into(),
                    })
                    .collect();
                if let Some(e) = self
                    .largest_expense
                    .filter(|_| !opening_open)
                {
                    card = card.known(format!(
                        "Suurin yksittäinen muu kulu on {} ({}, {}).",
                        eur(e.amount),
                        date_fi(e.date),
                        e.description
                    ));
                }
                if self.statements.is_some()
                    && self.depreciation.is_empty()
                    && self.own_depreciation()?.is_zero()
                    && self.current_balance("BS-A-BI")?.is_zero()
                {
                    card = card.known("Varastoa ei ole eikä poistoja tehty.");
                }
                if self.everything_is_current() {
                    if let Some(check) = self
                        .doc
                        .points
                        .iter()
                        .find(|point| point.key == "maturity-check")
                    {
                        card = card.known(check.detail.clone());
                    }
                }
                card
            }
            Question::Exceptional => Card::new(
                "Mikä tulo tai kulu oli poikkeuksellinen, ja kuinka suuri?",
                "Kertaluonteinen erä kerrotaan, jotta vuosien vertailu ei johda harhaan.",
                "PMA 3:2",
                "Asiakkaan konkurssi, luottotappio 5 000 €.",
            ),
            Question::Accounting => {
                let own = self.own_depreciation()?;
                let stock = self.current_balance("BS-A-BI")?;
                let unusual = self.named(SpecialCase::UnusualMethod, active);
                let depreciated = !self.depreciation.is_empty();
                let mut card = if !own.is_zero() {
                    Card::new(
                        "Miten itse kirjatut poistot laskettiin?",
                        "Lukija näkee, kuinka monessa vuodessa hankinnat kirjataan kuluiksi.",
                        "PMA 3:1",
                        "Rakennus tasan 25 vuodessa, koneet 8 vuodessa.",
                    )
                    .known(format!(
                        "Poistoja, joita ohjelma ei laskenut, on kirjattu {}.",
                        eur(own)
                    ))
                } else if unusual {
                    Card::new(
                        "Mikä laskettiin tavallisesta poiketen, ja miten?",
                        "Poikkeava laskentatapa kerrotaan, jotta luvut ymmärretään oikein.",
                        "PMA 3:1",
                        "Vuoden kestävästä urakasta kirjattiin tuloa valmiusasteen mukaan.",
                    )
                } else {
                    let what = match (depreciated, stock.is_zero()) {
                        (true, true) => "poistot",
                        (true, false) => "poistot tai varasto",
                        _ => "varasto",
                    };
                    Card::new(
                        format!("Laskettiinko {what} jotenkin toisin kuin alla?"),
                        "Poikkeava laskentatapa kerrotaan, jotta luvut ymmärretään oikein.",
                        "PMA 3:1",
                        "Ei.",
                    )
                    .check()
                };
                for (line, amount) in classes(self.depreciation) {
                    card = card.known(format!(
                        "{} tehtiin {}, yhteensä {}.",
                        capitalize(&class_words(&line.asset_class).1),
                        method(line),
                        eur(amount)
                    ));
                }
                if !stock.is_zero() {
                    card = card.known(format!(
                        "Varasto on {}. Oletus on, että se on laskettu hankintahinnoista ja ensin ostettu on käytetty ensin.",
                        eur(stock)
                    ));
                }
                card
            }
            Question::Management => {
                let why = "Johdon saamat lainat ja vakuudet kerrotaan aina, pienetkin.";
                let law = "PMA 3:9";
                if self.has_loan_receivables()? {
                    Card::new(
                        "Kuka on lainannut yhtiöltä rahaa, ja millä ehdoilla?",
                        why,
                        law,
                        "Hallituksen jäsen Matti, korko 4 %, maksaa vuosina 2027 ja 2028.",
                    )
                    .detail(if self.loan_activity.is_some_and(|a| a.before_move) {
                        "Kerro myös, jos yhtiö on taannut johdon lainan tai luvannut johdolle eläkkeen. Kirjanpito aloitettiin kesken tilikauden: ilmoita alkusaldo edellisestä tilinpäätöksestä ja erittele myös ennen kirjanpidon siirtoa tehdyt lisäykset ja takaisinmaksut, koska ohjelma ei tiedä niitä."
                    } else {
                        "Kerro myös, jos yhtiö on taannut johdon lainan tai luvannut johdolle eläkkeen."
                    })
                    .known(if self.movements_open(active)? {
                        format!(
                            "Lainasaamisia on {}.",
                            eur(self.current_balance("BS-A-BII4")?)
                        )
                    } else {
                        self.loan_facts()?
                    })
                } else {
                    Card::new(
                        "Mitä yhtiö lainasi, takasi tai lupasi johdolle, ja millä ehdoilla?",
                        why,
                        law,
                        "Yhtiö takasi Maija Mallin 10 000 euron lainan.",
                    )
                    .known("Kirjanpidossa ei ole lainasaamisia.")
                }
            }
            Question::InterestedParties => {
                let why = "Johdon, omistajan ja lähiyritysten kanssa tehdyt olennaiset sopimukset kerrotaan, jos niiden ehdot poikkeavat tavallisista.";
                let loan = self.current_balance("BS-LD-subordinated")?;
                if loan.is_zero() {
                    Card::new(
                        "Kenen kanssa sovittiin tavallisesta poikkeavin ehdoin, ja mistä?",
                        why,
                        "PMA 3:10",
                        "Omistaja Maija lainasi yhtiölle 5 000 € ilman korkoa.",
                    )
                    .detail("Kerro kuka, mitä, kuinka paljon ja mikä ehdoissa oli poikkeavaa. Mukaan kuuluvat omistaja, johto, konsernin yritykset ja yritys, josta yhtiö omistaa osan.")
                } else {
                    let card = Card::new(
                        "Kuka antoi pääomalainan, ja millä ehdoilla?",
                        why,
                        "PMA 3:10",
                        "Omistaja Maija antoi, koroton, ei vakuutta.",
                    )
                    .known(format!("Pääomalainaa on {}.", eur(loan)));
                    if self.named(SpecialCase::InterestedParties, active) {
                        card.detail("Kerro samalla muista omistajan, johdon tai lähiyritysten kanssa sovituista poikkeavista ehdoista.")
                    } else {
                        card
                    }
                }
            }
            Question::OwnShares => Card::new(
                "Montako omaa osaketta yhtiö osti, myi ja omistaa, ja mihin hintaan?",
                "Omien osakkeiden määrät, hinnat ja hankinnan syy kerrotaan.",
                "PMA 3:12",
                "Osti 10 osaketta 500 eurolla lopettaneelta osakkaalta, omistaa 10.",
            )
            .detail("Kerro myös, miksi osakkeet hankittiin, kuinka suuri osa ne ovat kaikista osakkeista ja mikä niiden nimellisarvo on. Jos nimellisarvoa ei ole, agentti laskee osakkeiden osuuden osakepääomasta."),
            Question::Group => Card::new(
                "Mihin konserniin yhtiö kuuluu, tai mistä yrityksestä se omistaa osan?",
                "Emoyritys kerrotaan, ja omistus voi vaatia tilintarkastajan.",
                "PMA 3:8, tilintarkastuslaki 2:2",
                "Emoyritys on Esimerkkikonserni Oy, Helsinki.",
            )
            .detail("Kerro myös, tekeekö yhtiö konsernitilinpäätöksen ja onko sen päätyö omistaa osakkeita."),
            Question::Revaluation => Card::new(
                "Minkä omaisuuden arvoa on korotettu kirjanpidossa, ja mikä arvo oli ennen sitä?",
                "Arvonkorotus ja sen vaikutus veroihin kerrotaan.",
                "PMA 3:4",
                "Tontin arvoa korotettiin 10 000 eurosta 30 000 euroon, ei verovaikutusta.",
            )
            .known(format!(
                "Arvonkorotusrahastossa on {}, edellisen tilikauden lopussa {}.",
                eur(self.current_balance("BS-LAIII")?),
                eur(self.previous_balance("BS-LAIII")?)
            )),
            Question::Commitments => {
                let bank = !self.current_balance("BS-LD3")?.is_zero();
                Card::new(
                    if bank {
                        "Onko yhtiöllä takauksia tai sopimuksia, joista on vielä maksettavaa?"
                    } else {
                        "Onko yhtiöllä vakuuksia, takauksia tai sopimuksia, joista on vielä maksettavaa?"
                    },
                    "Nämä eivät näy taseessa, mutta ne sitovat yhtiön rahoja.",
                    "PMA 3:7",
                    "Puhelimen leasing, jäljellä 480 €.",
                )
                .detail("Esimerkiksi leasing, määräaikainen vuokra, myytyjen laskujen takaisinosto tai eläke, jota ei ole vakuutettu.")
            }
            Question::Collateral => {
                let bank = self.current_balance("BS-LD3")?;
                let why = "Vakuudet eritellään lajeittain, enintään velan suuruisina.";
                if bank.is_zero() {
                    Card::new(
                        "Mitä yhtiö on antanut vakuudeksi, ja kuinka suuresta velasta?",
                        why,
                        "PMA 3:7",
                        "Pankkitilin 5 000 € vuokravakuudeksi.",
                    )
                } else {
                    Card::new(
                        "Mitkä vakuudet pankilla on lainoista?",
                        why,
                        "PMA 3:7",
                        "Kiinteistökiinnitys 100 000 €.",
                    )
                    .known(format!("Lainoja rahoituslaitoksilta on {}.", eur(bank)))
                }
            }
            Question::Loans => {
                let long = self.liabilities().map_or(Decimal::ZERO, |(long, _)| long);
                let five = self
                    .end
                    .inner()
                    .checked_add(jiff::Span::new().years(5))
                    .map(|d| format!("{}.{}.{}", d.day(), d.month(), d.year()))
                    .map_err(|_| {
                        DomainError::Statements("the five-year limit is out of range".into())
                    })?;
                Card::new(
                    format!("Paljonko veloista maksetaan vasta {five} jälkeen?"),
                    "Yli viiden vuoden kuluttua maksettavat velat kerrotaan erikseen.",
                    "PMA 3:6",
                    "Pankkilainaa 12 000 € vuodessa, viimeinen erä vuonna 2035.",
                )
                .detail("Maksuaikataulu riittää vastaukseksi.")
                .known(format!("Yli vuoden kuluttua maksettavia velkoja on {}.", eur(long)))
            }
            Question::Maturity => {
                let detail = self
                    .doc
                    .points
                    .iter()
                    .find(|p| p.key == "maturity-check")
                    .map(|p| p.detail.clone())
                    .unwrap_or_default();
                let mut card = Card::new(
                    "Erääntyvätkö saamiset ja velat näin?",
                    "Ohjelma on päätellyt erääntymiset tileistä ja annetuista eräpäivistä. Vertaa niitä sopimuksiin.",
                    "",
                    "Kyllä, näin on.",
                )
                .known(detail)
                .check();
                if card.law == Some("") {
                    card.law = None;
                }
                card
            }
            Question::EquityMovements => {
                let movements = self.equity.map_or(&[][..], |e| &e.current.movements);
                let ask = match movements {
                    [only] => format!(
                        "Mikä oli {} kirjattu {}, joka {} omaa pääomaa?",
                        date_fi(only.date),
                        eur(only.amount.abs()),
                        if only.amount.is_sign_negative() {
                            "pienensi"
                        } else {
                            "kasvatti"
                        }
                    ),
                    _ => "Mistä nämä oman pääoman muutokset johtuivat?".into(),
                };
                let before_move = movements.iter().any(|m| m.before_move);
                let mut card = Card::new(
                    ask,
                    "Oman pääoman muutokset eritellään tilinpäätöksessä.",
                    "PMA 1:1",
                    "Osinko edellisen vuoden voitosta.",
                );
                if before_move {
                    card.detail = "Kirjanpito aloitettiin kesken tilikauden. Ohjelma tietää muutoksen nettomäärän mutta ei sitä, mitä ennen kirjanpidon siirtoa tapahtui; kerro syy myös niille muutoksille. Jos samassa erässä oli ennen siirtoa sekä lisäyksiä että vähennyksiä, kerro molempien määrät.";
                    card.ask = "Mitä omalle pääomalle tapahtui ennen kirjanpidon siirtoa ja sen jälkeen?".into();
                }
                let lines = self.equity_movement_lines();
                card.items = lines
                    .into_iter()
                    .map(|(key, text)| InterviewItem { key, text })
                    .collect();
                card
            }
            Question::GoingConcern => {
                if self.negative_equity()? {
                    let mut facts = format!(
                        "Oma pääoma on {}. Rahaa oli {}",
                        eur(self.current_balance("BS-LA")?),
                        eur(self.current_balance("BS-A-BIV")?)
                    );
                    if let Some((_, short)) = self.liabilities() {
                        facts.push_str(&format!(
                            " ja vuoden sisällä maksettavia velkoja {}",
                            eur(short)
                        ));
                    }
                    Card::new(
                        "Miksi hallitus uskoo, että yhtiö pystyy jatkamaan?",
                        "Luvut on laskettu olettaen, että toiminta jatkuu, joten lukijan on tiedettävä, mihin oletus perustuu.",
                        "KPL 3:3, PMA 1:3",
                        "Uusi tilaus helmikuussa ja pankin lyhennysvapaa.",
                    )
                    .known(format!("{facts}."))
                } else {
                    Card::new(
                        "Mikä tekee toiminnan jatkumisesta epävarmaa, ja miksi se silti jatkuu?",
                        "Luvut on laskettu olettaen, että toiminta jatkuu.",
                        "KPL 3:3, PMA 1:3",
                        "Suurin asiakas lähti, mutta kaksi uutta sopimusta kattaa kulut.",
                    )
                }
            }
            Question::AfterPeriod => {
                let ended = self.today > self.end;
                let mut card = Card::new(
                    "Onko tilikauden jälkeen tapahtunut jotain, mikä muuttaa kuvaa yhtiöstä?",
                    "Olennaisista tapahtumista kerrotaan myös, kuinka paljon ne vaikuttavat.",
                    "PMA 3:3",
                    "Ei mitään olennaista.",
                )
                .detail("Esimerkiksi suuri tilaus tai tappio, uusi laina tai oman pääoman painuminen miinukselle.");
                if !ended {
                    card = card.known(format!(
                        "Tähän kysymykseen voi vastata vasta, kun tilikausi on päättynyt {}.",
                        date_fi(self.end)
                    ));
                }
                card
            }
            Question::OtherInformation => Card::new(
                "Mitä muuta lukijan on tiedettävä, jotta luvut antavat oikean kuvan?",
                "Pienyritys kertoo myös muut asiat, joita oikea kuva edellyttää.",
                "PMA 1:3 ja 3:13",
                "Yhtiö siirtyi vuoden aikana valmistuksesta maahantuontiin.",
            ),
            Question::CapitalLoss => {
                let equity = self.current_balance("BS-LA")?;
                let loan = self.current_balance("BS-LD-subordinated")?;
                let known = if loan.is_zero() {
                    format!("Oma pääoma on {}.", eur(equity))
                } else {
                    format!(
                        "Oma pääoma on {}, ja pääomalaina mukaan luettuna {}.",
                        eur(equity),
                        eur(equity + loan)
                    )
                };
                let mut card = Card::new(
                    "Onko hallitus ilmoittanut osakepääoman menettämisestä kaupparekisteriin?",
                    "Hallitus tekee ilmoituksen viipymättä, kun se huomaa oman pääoman olevan negatiivinen.",
                    "OYL 20:23",
                    "Ilmoitus tehtiin 15.3.",
                )
                .known(known);
                card.status = DocumentPointStatus::Tee;
                card
            }
            Question::Proposal => {
                let result = self.current_balance("BS-LAVI")?;
                let free = self.free_equity()?;
                if free > Decimal::ZERO && !self.unsupported_equity()? {
                    Card::new(
                        "Paljonko osinkoa hallitus ehdottaa?",
                        "Osinkoa saa jakaa vain, jos yhtiö pystyy sen jälkeenkin maksamaan velkansa.",
                        "PMA 1:1, OYL 13:2 ja 13:5",
                        "30 000 €, yhtiö pystyy silti maksamaan velkansa.",
                    )
                    .known(format!(
                        "Jaettavaa on enintään {}, ellei yhtiöjärjestys tai sopimus rajoita sitä. Rahaa oli tilikauden lopussa {}.",
                        eur(free),
                        eur(self.current_balance("BS-A-BIV")?)
                    ))
                } else {
                    let what = if result < Decimal::ZERO {
                        "tappio siirretään edellisten tilikausien tulokseen"
                    } else {
                        "voitto jätetään yhtiöön"
                    };
                    let card = Card::new(
                        format!("Sopiiko ehdotukseksi, että {what} eikä osinkoa jaeta?"),
                        "Hallituksen ehdotus kuuluu tilinpäätökseen myös silloin, kun osinkoa ei jaeta.",
                        "PMA 1:1, OYL 13:5",
                        "Sopii.",
                    )
                    .check();
                    if free > Decimal::ZERO {
                        card
                    } else {
                        card.known("Jaettavaa ei ole, joten osinkoa ei voi ehdottaa.")
                    }
                }
            }
        })
    }

    fn loan_facts(&self) -> Result<String, DomainError> {
        let now = format_eur_unit(self.current_balance("BS-A-BII4")?);
        // Without the previous year's figures nothing is said about them.
        let mut text = if self.doc.comparison.kind == super::DocumentComparisonKind::Missing {
            format!("Lainasaamisia on {now}.")
        } else {
            format!(
                "Lainasaamisia on {now}, edellisen tilikauden lopussa {}.",
                format_eur_unit(self.previous_balance("BS-A-BII4")?)
            )
        };
        if let Some(a) = self.loan_activity {
            let debit = super::parse_amount(&a.debit, "loan debits")?;
            let credit = super::parse_amount(&a.credit, "loan credits")?;
            if !debit.is_zero() || !credit.is_zero() {
                text.push_str(&format!(
                    " Kirjanpidon mukaan lainaa annettiin {} ja maksettiin takaisin {}.",
                    format_eur_unit(debit),
                    format_eur_unit(credit)
                ));
            }
            let pre_move = super::parse_amount(&a.pre_move, "loan pre-move")?;
            if a.before_move {
                if pre_move.is_zero() {
                    text.push_str(" Kirjanpito aloitettiin kesken tilikauden; ohjelma ei tiedä, muuttuiko lainasaaminen ennen sitä.");
                } else {
                    let verb = if pre_move.is_sign_negative() {
                        "pieneni"
                    } else {
                        "kasvoi"
                    };
                    text.push_str(&format!(
                        " Kirjanpito aloitettiin kesken tilikauden; lainasaaminen {verb} ennen sitä {}, eikä ohjelma tiedä, mitä silloin tapahtui.",
                        format_eur_unit(pre_move.abs())
                    ));
                }
            }
        }
        Ok(text)
    }
}
