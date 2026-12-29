//! The year-end interview catalogue. The filesystem and revision clock belong
//! to process; this module decides what the current evidence can establish.

use std::collections::BTreeMap;

use aggountant_model::{BusinessId, Date};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{
    format_eur_unit, parse_amount, DocumentComparisonKind, DocumentPoint, DocumentPointStatus,
    StatementRow, Statements, YearDocument,
};
use crate::DomainError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Question {
    Scope,
    Company,
    Staff,
    Policies,
    PeriodEvents,
    AfterPeriod,
    Commitments,
    Loans,
    EquityAndProposal,
    CapitalLoss,
}

impl Question {
    pub const ORDER: [Self; 10] = [
        Self::Scope,
        Self::Staff,
        Self::Company,
        Self::Policies,
        Self::PeriodEvents,
        Self::AfterPeriod,
        Self::Commitments,
        Self::Loans,
        Self::EquityAndProposal,
        Self::CapitalLoss,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Scope => "scope",
            Self::Company => "company",
            Self::Staff => "staff",
            Self::Policies => "policies",
            Self::PeriodEvents => "period_events",
            Self::AfterPeriod => "after_period",
            Self::Commitments => "commitments",
            Self::Loans => "loans",
            Self::EquityAndProposal => "equity_and_proposal",
            Self::CapitalLoss => "capital_loss",
        }
    }

    fn card(
        self,
    ) -> (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    ) {
        match self {
            Self::Scope => ("Yhtiö ja tilinpäätöksen säännöt", "Onko kyse yksityisestä osakeyhtiöstä, joka tekee tilinpäätöksen Suomen pien- tai mikroyrityssäännöillä? Tarvitaanko konsernitilinpäätös tai toimintakertomus?", "Yhtiömuotoa ja valittuja sääntöjä ei päätellä tileistä.", "Säännöt määräävät, mitä tilinpäätöksessä pitää kertoa. KPL 1:4 a–b ja PMA 1:1.", "Yksityinen Oy, käytämme mikrosääntöjä. Ei konsernitilinpäätöstä eikä toimintakertomusta."),
            Self::Company => ("Yhtiön tiedot ja vastuuhenkilöt", "Mikä on yhtiön virallinen nimi, Y-tunnus ja kotipaikka? Ketkä olivat hallituksessa, toimivat varajäseninä tai toimitusjohtajana tilikaudella, ja ketkä ovat tehtävissä nyt? Onko tilintarkastaja valittu tai valittava?", "Kirjanpito ei kerro, ketkä yhtiössä on valittu tehtäviin.", "Tehtävät ja niiden ajankohdat vaikuttavat liitetietoihin ja siihen, kuka voi allekirjoittaa. PMA 3:9–10, KPL 3:7 ja tilintarkastuslaki 2:2–4.", "Esimerkki Oy, 1234567-1, Helsinki. Sama hallitus koko vuoden; ei toimitusjohtajaa. Yhtiöjärjestys ei vaadi tilintarkastusta eikä tarkastajaa ole valittu."),
            Self::Staff => ("Henkilöstön määrä", "Montako työntekijää yhtiön palveluksessa oli keskimäärin tilikaudella ja edellisellä tilikaudella? Jos työntekijöitä ei ollut, sano se.", "Palkkasumma ei kerro työntekijöiden määrää.", "Lukumäärä ilmoitetaan myös silloin, kun se on nolla. Samaa lukua käytetään kokoluokan ja tilintarkastusvelvollisuuden arvioinnissa. PMA 3:11, KPL 1:4 a–b ja tilintarkastuslaki 2:2.", "Tänä vuonna keskimäärin yksi, edellisenä vuonna ei ollut työntekijöitä."),
            Self::Policies => ("Laatimisperiaatteet", "Miten arvostitte varaston ja muut varat sekä jaoitte tulot ja menot tilikausille? Kerro poikkeavat valinnat: varasto, poistot, kehittäminen, pitkät työt, sijoitukset ja valuutat. Onko tehty arvonkorotuksia, käytetty käypiä arvoja tai tehty johdannaissopimuksia?", "Kirjanpidosta nähdään kirjatut summat, ei kaikkia niiden perustana olevia valintoja.", "Lukujen perusteet ja eräät poikkeavat arvostukset pitää selostaa. PMA 3:1 ja 3:4–5, 4:4.", "Varastossa noudatimme FIFOa. Ei arvonkorotuksia, käyviä arvoja eikä johdannaisia."),
            Self::PeriodEvents => ("Poikkeukselliset erät ja muut tilikauden tiedot", "Oliko olennaisia kertaluonteisia tuloja tai kuluja, poikkeavia liiketoimia omistajien tai johdon kanssa, omia osakkeita tai emoyhtiötä, joka yhdistelee yhtiön konsernitilinpäätökseensä? Vastaa joka kohtaan, myös jos mitään näistä ei ollut.", "Tilien saldot eivät yksin kerro tapahtuman syytä, osapuolta tai ehtoja.", "Näin lukija tunnistaa, mikä vaikuttaa vuosien vertailuun ja mitä on sovittu lähellä yhtiötä olevien kanssa. PMA 3:2, 3:8, 3:10 ja 3:12.", "Yhden asiakkaan konkurssi aiheutti 5 000 euron luottotappion. Ei muita mainittuja asioita."),
            Self::AfterPeriod => ("Tilikauden jälkeen ja toiminnan jatkuminen", "Onko tilikauden jälkeen tapahtunut jotain, mikä muuttaa kuvaa yhtiöstä? Kuinka suuri vaikutus sillä on? Voiko yhtiö jatkaa toimintaansa, ja mihin arvio perustuu?", "Tilikauden jälkeiset tapahtumat eivät näy näissä luvuissa.", "Merkittävät tapahtumat ja epävarmuudet kerrotaan, jotta lukija tietää, mihin luvut perustuvat. PMA 3:3 ja 3:13, KPL 3:3.", "Yhtiö menetti helmikuussa asiakkaan. Liikevaihdon arvioidaan siksi pienenevän 20 000 euroa; muut sopimukset kattavat toiminnan kulut."),
            Self::Commitments => ("Vakuudet, sitoumukset ja johdolle annetut lainat", "Mitä yhtiö on pantannut tai luvannut maksaa myöhemmin, esimerkiksi leasingista? Onko muita taseen ulkopuolisia järjestelyjä tai vakuuttamattomia eläkevastuita? Saiko johto tai varajäsen yhtiöltä lainaa, vakuuden, takauksen tai eläkesitoumuksen, vaikka se olisi päättynyt jo ennen vuodenvaihdetta?", "Kaikki sitoumukset eivät näy taseessa. Tilin saldo ei yksin kerro lainan saajaa.", "Lukijalle kerrotaan varoihin ja maksuvelvoitteisiin vaikuttavista sitoumuksista sekä johdolle annetuista eduista. PMA 3:7 ja 3:9.", "Leasingmaksuja jäljellä 480 euroa. Ei muita vastuita eikä johdolle annettuja lainoja tai vakuuksia."),
            Self::Loans => ("Velkojen eräpäivät", "Mitä lainoja tai muita velkoja maksetaan yli vuoden kuluttua? Kerro maksuaikataulut niin, että niistä näkee erikseen yli viiden vuoden kuluttua maksettavat erät.", "Pitkäaikainen saldo on kirjattu tileille, mutta tarkat eräpäivät tulevat sopimuksista.", "Liitetiedossa ilmoitetaan vain se osa veloista, joka erääntyy yli viiden vuoden kuluttua. PMA 3:6.", "Vuoden lopussa 40 000 euroa pitkäaikaista lainaa, josta 5 000 euroa erääntyy kuuden vuoden päästä."),
            Self::EquityAndProposal => ("Oma pääoma ja hallituksen ehdotus", "Mikä muutti omaa pääomaa tuloksen lisäksi, esimerkiksi osingot, uudet sijoitukset tai aiempien virheiden korjaukset? Onko jaolle rajoituksia? Miten hallitus ehdottaa tilikauden tulosta käsiteltäväksi?", "Kirjanpidosta saadaan oman pääoman erät ja tilikauden tulos. Hallituksen päätelmää maksukyvystä ei saada tileiltä.", "Muutokset pitää eritellä. Yhtiö ei saa jakaa varoja, jos jako tekisi siitä maksukyvyttömän. PMA 1:1.5 ja OYL 13:2,5.", "Ei muita muutoksia eikä rajoituksia. Hallitus ehdottaa 100 osakkeelle 30 euroa osakkeelta, ja yhtiö pystyy maksamaan velkansa myös jaon jälkeen."),
            Self::CapitalLoss => ("Oman pääoman menettäminen", "Havaitsiko hallitus oman pääoman menevän miinukselle tilikaudella tai sen jälkeen? Mitä lain sallimia eriä laskelmaan lisättiin, ja milloin mahdollinen rekisteri-ilmoitus tehtiin?", "Taseen oma pääoma ja osakeyhtiölain mukainen laskelma ovat eri asioita.", "Jos laskelma jää negatiiviseksi, hallitus tekee viipymättä ilmoituksen kaupparekisteriin. OYL 20:23.", "Taseen omaan pääomaan lisättiin sopimuksen mukainen pääomalaina. Laskelma jäi miinukselle ja hallitus teki ilmoituksen 15.3."),
        }
    }

    pub fn point(self, evidence: String, changed: bool) -> DocumentPoint {
        let (title, question, known, why, example) = self.card();
        DocumentPoint {
            number: 0,
            key: self.key().into(),
            title: title.into(),
            status: DocumentPointStatus::Vastaa,
            detail: if changed {
                format!("Aiemman vastauksen peruste muuttui. {question}")
            } else {
                question.into()
            },
            interview: Some(super::InterviewCard {
                known: if evidence.is_empty() {
                    known.into()
                } else {
                    evidence
                },
                why: why.into(),
                example: example.into(),
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rules {
    Micro,
    Small,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub private_oy: bool,
    pub finnish_pma: bool,
    pub consolidated_statements: bool,
    pub mandatory_management_report: bool,
    pub rules: Rules,
    pub first_year_eligibility_confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Staff {
    pub current: String,
    pub previous: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Appointment {
    pub name: String,
    pub role: Role,
    pub since: Date,
    pub until: Option<Date>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Chair,
    Member,
    ActingDeputy,
    ManagingDirector,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Auditor {
    None,
    Firm { name: String },
    Individual { name: String, deputy: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Company {
    pub name: String,
    pub business_id: String,
    pub domicile: String,
    pub appointments: Vec<Appointment>,
    pub checked_through: Date,
    pub no_managing_director: bool,
    pub no_acting_deputy: bool,
    pub auditors: Auditor,
    pub articles_require_audit: bool,
    pub significant_influence_holding_company: bool,
    pub other_audit_duty: bool,
    pub startup_exception: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Disclosure {
    None,
    Disclose { text: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policies {
    pub choices: Disclosure,
    pub revaluation: Disclosure,
    pub fair_value_basis: bool,
    pub derivatives: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeriodEvents {
    pub exceptional: Disclosure,
    pub interested_parties: Disclosure,
    pub own_shares: Disclosure,
    #[serde(deserialize_with = "Option::<Parent>::deserialize")]
    pub parent: Option<Parent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parent {
    pub name: String,
    pub domicile: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AfterPeriod {
    pub through: Date,
    pub events: Disclosure,
    pub going_concern: bool,
    pub uncertainty: Disclosure,
    pub small_supplement: Disclosure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commitments {
    pub collateral: Vec<Collateral>,
    pub leasing: String,
    pub other_commitments: Disclosure,
    pub off_balance_arrangements: Disclosure,
    pub uninsured_pensions: Disclosure,
    pub management_loans: Vec<ManagementLoan>,
    pub other_opening_loan_receivables: String,
    pub other_loan_increases: String,
    pub other_loan_repayments: String,
    pub other_closing_loan_receivables: String,
    pub management_other: Disclosure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collateral {
    pub kind: SecurityKind,
    pub value: String,
    pub obligation: String,
    pub basis: String,
    pub for_party: SecuredParty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecuredParty {
    Own,
    Group,
    Associate,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityKind {
    Pledge,
    PropertyMortgage,
    BusinessMortgage,
    VehicleMortgage,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManagementLoan {
    pub body: ManagementBody,
    pub opening: String,
    pub increases: String,
    pub repayments: String,
    pub closing: String,
    pub terms: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManagementBody {
    Board,
    ManagingDirector,
    Equivalent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Loans {
    pub repayments: Vec<Repayment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repayment {
    pub due: Date,
    pub amount: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EquityAndProposal {
    pub movements: Disclosure,
    pub earlier_capital_loss: bool,
    pub restrictions: String,
    pub distribution: Distribution,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Distribution {
    Retain,
    Dividend {
        amount: String,
        shares: u64,
        per_share: String,
        solvent_after: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapitalLoss {
    pub earlier_observation: bool,
    pub qualifying_capital_loans: String,
    pub prudent_excess_value: String,
    pub explanation: String,
    pub notice_date: Option<Date>,
    pub public_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "key",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Answer {
    Scope(Scope),
    Company(Company),
    Staff(Staff),
    Policies(Policies),
    PeriodEvents(PeriodEvents),
    AfterPeriod(AfterPeriod),
    Commitments(Commitments),
    Loans(Loans),
    EquityAndProposal(EquityAndProposal),
    CapitalLoss(CapitalLoss),
}

impl Answer {
    pub fn key(&self) -> Question {
        match self {
            Self::Scope(_) => Question::Scope,
            Self::Company(_) => Question::Company,
            Self::Staff(_) => Question::Staff,
            Self::Policies(_) => Question::Policies,
            Self::PeriodEvents(_) => Question::PeriodEvents,
            Self::AfterPeriod(_) => Question::AfterPeriod,
            Self::Commitments(_) => Question::Commitments,
            Self::Loans(_) => Question::Loans,
            Self::EquityAndProposal(_) => Question::EquityAndProposal,
            Self::CapitalLoss(_) => Question::CapitalLoss,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub title: String,
    pub text: String,
    pub question: Question,
}

#[derive(Debug, Clone, Serialize)]
pub struct InterviewIssue {
    pub key: Question,
    pub unsupported: bool,
    pub message: &'static str,
}

impl InterviewIssue {
    fn invalid(key: Question, message: &'static str) -> Self {
        Self {
            key,
            unsupported: false,
            message,
        }
    }
    fn unsupported(key: Question, message: &'static str) -> Self {
        Self {
            key,
            unsupported: true,
            message,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SizeFigures {
    assets: Decimal,
    turnover: Decimal,
}

impl SizeFigures {
    fn facts(self) -> (String, String) {
        (self.assets.to_string(), self.turnover.to_string())
    }
}

pub struct InterviewContext<'a> {
    pub doc: &'a YearDocument,
    pub statements: Option<&'a Statements>,
    pub start: Date,
    pub end: Date,
    pub today: Date,
    /// Whether all projected equity movements (apart from the result transfer)
    /// are known and the source must be reconciled or described.
    pub equity_activity: Option<&'a str>,
    pub loan_activity: Option<&'a LoanActivity>,
}

/// Separate gross changes so a loan repaid during the period cannot disappear
/// from the interview when both its opening and closing balances are zero.
#[derive(Debug, Serialize)]
pub struct LoanActivity {
    pub debit: String,
    pub credit: String,
    pub fingerprint: String,
}

pub fn is_loan_receivable_account(account: &str) -> bool {
    crate::statements::pma_account_in_row(account, "BS-A-BII4")
}

fn find<'a>(rows: &'a [StatementRow], key: &str) -> Option<&'a StatementRow> {
    rows.iter().find(|row| row.row_id == key)
}

fn row_amount(rows: &[StatementRow], key: &str) -> Result<Decimal, DomainError> {
    find(rows, key)
        .map(|row| parse_amount(&row.amount, key))
        .transpose()
        .map(Option::unwrap_or_default)
}

fn decimal(value: &str, scale: usize) -> Option<Decimal> {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let (whole, fraction) = unsigned
        .split_once('.')
        .map_or((unsigned, None), |(a, b)| (a, Some(b)));
    if whole.is_empty()
        || !whole.bytes().all(|c| c.is_ascii_digit())
        || fraction.is_some_and(|s| {
            s.is_empty() || s.len() > scale || !s.bytes().all(|c| c.is_ascii_digit())
        })
    {
        return None;
    }
    Decimal::from_str_exact(value).ok()
}

fn valid_text(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && !s.chars().any(|c| c.is_control() && c != '\n')
}

fn disclosure_valid(disclosure: &Disclosure) -> bool {
    match disclosure {
        Disclosure::None => true,
        Disclosure::Disclose { text } => valid_text(text),
    }
}

fn over(figures: &SizeFigures, staff: Decimal, limits: (i64, i64, i64)) -> bool {
    u8::from(figures.assets > Decimal::from(limits.0))
        + u8::from(figures.turnover > Decimal::from(limits.1))
        + u8::from(staff > Decimal::from(limits.2))
        > 1
}

fn date(year: i32, month: u8, day: u8) -> Date {
    Date::parse(&format!("{year:04}-{month:02}-{day:02}")).expect("fixed calendar date")
}

impl InterviewContext<'_> {
    fn previous(&self) -> Option<&crate::statements::ComparisonFigures> {
        match self.statements?.comparison.as_ref()? {
            crate::StatementComparison::FirstFiscalYear { .. } => None,
            crate::StatementComparison::Entered(f)
            | crate::StatementComparison::Sealed(f)
            | crate::StatementComparison::Reclassified(f) => Some(f),
        }
    }

    fn first(&self) -> bool {
        self.doc.comparison.kind == DocumentComparisonKind::FirstFiscalYear
    }

    fn figures(&self) -> Result<Option<(SizeFigures, Option<SizeFigures>)>, DomainError> {
        let Some(s) = self.statements else {
            return Ok(None);
        };
        let closing = SizeFigures {
            assets: parse_amount(&s.assets_total, "BS-A")?,
            turnover: row_amount(&s.income, "IS-1")?,
        };
        let prior = self
            .previous()
            .map(|p| -> Result<_, DomainError> {
                Ok(SizeFigures {
                    assets: parse_amount(&p.assets_total, "BS-A")?,
                    turnover: row_amount(&p.income, "IS-1")?,
                })
            })
            .transpose()?;
        Ok(Some((closing, prior)))
    }

    fn prior_end(&self) -> Option<Date> {
        let p = self.previous()?;
        Some(
            p.period
                .map_or_else(|| date(p.fiscal_year, 12, 31), |p| p.end),
        )
    }

    fn current_balance(&self, key: &str) -> Result<Decimal, DomainError> {
        self.statements
            .map(|s| row_amount(&s.balance, key))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    fn previous_balance(&self, key: &str) -> Result<Decimal, DomainError> {
        self.previous()
            .map(|p| row_amount(&p.balance, key))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    fn balance_facts(&self, keys: &[&str]) -> Value {
        let matching = |rows: &[StatementRow]| -> Vec<StatementRow> {
            rows.iter()
                .filter(|row| keys.iter().any(|key| row.row_id.starts_with(key)))
                .cloned()
                .collect()
        };
        json!({"current": self.statements.map(|s| matching(&s.balance)), "previous": self.previous().map(|p| matching(&p.balance))})
    }

    /// Only facts pertinent to the question are captured. A changed total does
    /// not invalidate appointments or headcount, but must invalidate a proposal.
    pub fn dependencies(
        &self,
        q: Question,
        active: &BTreeMap<Question, Answer>,
    ) -> Result<Value, DomainError> {
        let facts = match q {
            Question::Scope => Value::Null,
            Question::Company => json!((
                self.figures()?
                    .map(|(current, prior)| (current.facts(), prior.map(SizeFigures::facts))),
                active.get(&Question::Staff)
            )),
            Question::Staff => json!((self.first(), self.prior_end())),
            Question::Policies => json!((
                self.balance_facts(&["BS-A-A", "BS-A-BI", "BS-LAIII", "BS-LAIV4"]),
                self.statements
                    .and_then(|s| find(&s.income, "IS-7").or_else(|| find(&s.income, "IS-7a"))),
                active.get(&Question::Scope)
            )),
            Question::PeriodEvents => json!((
                self.statements.map(|s| &s.income),
                self.balance_facts(&["BS-A-AIII", "BS-A-BII", "BS-LA", "BS-LD"]),
                active.get(&Question::Company)
            )),
            Question::AfterPeriod => {
                json!((
                    self.balance_facts(&["BS-LA"]),
                    self.today,
                    active.get(&Question::Scope)
                ))
            }
            Question::Commitments => json!((
                self.balance_facts(&["BS-A-BII4", "BS-LD"]),
                self.loan_activity,
                active.get(&Question::Company)
            )),
            Question::Loans => self.balance_facts(&["BS-LD"]),
            Question::EquityAndProposal => json!((
                self.balance_facts(&["BS-A-AI", "BS-A-BIV", "BS-L"]),
                self.equity_activity
            )),
            Question::CapitalLoss => json!((
                self.balance_facts(&["BS-LA", "BS-LB", "BS-LD-subordinated"]),
                matches!(active.get(&Question::EquityAndProposal), Some(Answer::EquityAndProposal(a)) if a.earlier_capital_loss)
            )),
        };
        Ok(json!((self.start, self.end, facts)))
    }

    pub fn applies(
        &self,
        q: Question,
        active: &BTreeMap<Question, Answer>,
    ) -> Result<bool, DomainError> {
        Ok(match q {
            Question::Loans => {
                self.current_balance("BS-LD")? != Decimal::ZERO
                    && find(
                        self.statements.map_or(&[][..], |s| s.balance.as_slice()),
                        "BS-LD",
                    )
                    .and_then(|row| row.presentation.as_ref())
                    .is_some_and(|p| p.long_term.is_some())
            }
            Question::CapitalLoss => {
                self.current_balance("BS-LA")? < Decimal::ZERO
                    || self.previous_balance("BS-LA")? < Decimal::ZERO
                    || matches!(active.get(&Question::EquityAndProposal), Some(Answer::EquityAndProposal(a)) if a.earlier_capital_loss)
            }
            _ => true,
        })
    }

    pub fn evidence_summary(&self, q: Question) -> Result<String, DomainError> {
        let format = |amount| format_eur_unit(amount);
        Ok(match q {
            Question::Staff => self.statements.map(|s| row_amount(&s.income, "IS-6a")).transpose()?
                .filter(|sum| !sum.is_zero()).map(|sum| format!("Kirjatut palkat ja palkkiot: {}. Summa ei kerro työntekijöiden määrää.", format(sum))).unwrap_or_default(),
            Question::EquityAndProposal | Question::CapitalLoss if self.statements.is_some() =>
                format!("Oma pääoma tilikauden lopussa oli {}.", format(self.current_balance("BS-LA")?)),
            Question::Loans if self.statements.is_some() =>
                format!("Vieras pääoma tilikauden lopussa oli {}. Vertaa pitkäaikaisia eriä lainasopimuksiin.", format(self.current_balance("BS-LD")?)),
            Question::Commitments if !self.current_balance("BS-A-BII4")?.is_zero() =>
                format!("Taseessa on lainasaamisia {}. Tarkista, ketkä saivat lainat.", format(self.current_balance("BS-A-BII4")?)),
            _ => String::new(),
        })
    }

    pub fn rules(
        &self,
        active: &BTreeMap<Question, Answer>,
    ) -> Result<Option<Rules>, InterviewIssue> {
        let Some(Answer::Scope(scope)) = active.get(&Question::Scope) else {
            return Ok(None);
        };
        let Some(Answer::Staff(staff)) = active.get(&Question::Staff) else {
            return Ok(None);
        };
        let Some((current, prior)) = self.figures().map_err(|_| {
            InterviewIssue::invalid(Question::Scope, "Kokoluokan luvut eivät ole käytettävissä.")
        })?
        else {
            return Ok(None);
        };
        if (prior.is_none() && !self.first())
            || (self.first() && !scope.first_year_eligibility_confirmed)
        {
            return Ok(None);
        }
        if self
            .prior_end()
            .is_some_and(|end| end.inner().tomorrow().ok() != Some(self.start.inner()))
            || current.turnover.is_sign_negative()
            || current.assets.is_sign_negative()
            || prior
                .as_ref()
                .is_some_and(|p| p.turnover.is_sign_negative() || p.assets.is_sign_negative())
        {
            return Err(InterviewIssue::unsupported(
                Question::Scope,
                "Kokoluokka ei selviä annetuista tilikausista ja luvuista.",
            ));
        }
        let current_staff = decimal(&staff.current, 6).ok_or_else(|| {
            InterviewIssue::invalid(Question::Staff, "Anna työntekijöiden määrä.")
        })?;
        let previous_staff = staff.previous.as_deref().and_then(|v| decimal(v, 6));
        if prior.is_some() && previous_staff.is_none() {
            return Ok(None);
        }
        let exceeds = |limits| {
            over(&current, current_staff, limits)
                || prior
                    .as_ref()
                    .zip(previous_staff)
                    .is_some_and(|(p, n)| over(p, n, limits))
        };
        if exceeds((7_500_000, 15_000_000, 50)) {
            return Err(InterviewIssue::unsupported(
                Question::Scope,
                "Yhtiö ylittää pienyrityksen rajat.",
            ));
        }
        if scope.rules == Rules::Micro && exceeds((450_000, 900_000, 10)) {
            return Err(InterviewIssue::invalid(Question::Scope, "Mikroyrityksen rajat ylittyvät. Tarkista työntekijämäärät ja valitse pienyrityksen säännöt, jos ne soveltuvat."));
        }
        Ok(Some(scope.rules))
    }

    fn audit_required(
        &self,
        c: &Company,
        active: &BTreeMap<Question, Answer>,
    ) -> Result<Option<bool>, DomainError> {
        if c.articles_require_audit || c.significant_influence_holding_company || c.other_audit_duty
        {
            return Ok(Some(true));
        }
        let Some(Answer::Staff(staff)) = active.get(&Question::Staff) else {
            return Ok(None);
        };
        let Some((current, prior)) = self.figures()? else {
            return Ok(None);
        };
        let limits = (100_000, 200_000, 3);
        let Some(count) = decimal(&staff.current, 6) else {
            return Ok(None);
        };
        let previous = prior
            .as_ref()
            .zip(staff.previous.as_deref().and_then(|p| decimal(p, 6)));
        if let Some((p, count_prior)) = previous {
            return Ok(Some(
                over(&current, count, limits) || over(p, count_prior, limits),
            ));
        }
        if self.first() {
            // A startup assertion must not silence two strict excesses
            // already evident in the completed period.
            return Ok(Some(over(&current, count, limits) || !c.startup_exception));
        }
        Ok(None)
    }

    /// Validate one active answer and produce only the public wording. Error
    /// messages identify the field or rule but never repeat private values.
    pub fn notes(
        &self,
        answer: &Answer,
        active: &BTreeMap<Question, Answer>,
    ) -> Result<Vec<Note>, InterviewIssue> {
        let q = answer.key();
        let invalid = |message| InterviewIssue::invalid(q, message);
        let unsupported = |message| InterviewIssue::unsupported(q, message);
        let figures = |_| invalid("Kirjanpidon tietoa ei voitu tarkistaa. Tee luonnos uudelleen.");
        let money = |v: &str| {
            decimal(v, 2).filter(|n| !n.is_sign_negative() && *n < Decimal::from(1_000_000_000_000_i64)).ok_or_else(|| invalid("Anna euromäärä pisteellä erotettuna desimaalilukuna, enintään kaksi desimaalia. Määrä ei saa olla negatiivinen."))
        };
        let mut notes = Vec::new();
        let mut note = |id: &str, title: &str, text: String| {
            notes.push(Note {
                id: id.into(),
                title: title.into(),
                text,
                question: q,
            })
        };
        match answer {
            Answer::Scope(s) => {
                if !s.private_oy {
                    return Err(unsupported(
                        "Tämä haastattelu tukee vain yksityistä osakeyhtiötä.",
                    ));
                }
                if !s.finnish_pma {
                    return Err(unsupported(
                        "IFRS ja muut kuin PMA:n mukaiset tilinpäätökset eivät ole tuettuja.",
                    ));
                }
                if s.consolidated_statements {
                    return Err(unsupported("Konsernitilinpäätöstä ei tueta."));
                }
                if s.mandatory_management_report {
                    return Err(unsupported("Pakollista toimintakertomusta ei tueta."));
                }
                if self.start < date(2025, 1, 1) {
                    return Err(unsupported(
                        "Ennen 1.1.2025 alkaneen tilikauden kokorajoja ei tueta.",
                    ));
                }
                if self.first() && !s.first_year_eligibility_confirmed {
                    return Err(invalid(
                        "Vahvista sääntöjen soveltuvuus ensimmäiselle tilikaudelle.",
                    ));
                }
                if let Some(rules) = self.rules(active)? {
                    let rules = match rules {
                        Rules::Micro => "mikroyrityssäännösten",
                        Rules::Small => "pienyrityssäännösten",
                    };
                    note("framework", "Laatimisperusta", format!("Tilinpäätös on laadittu pien- ja mikroyrityksen tilinpäätöksessä esitettävistä tiedoista annetun valtioneuvoston asetuksen (1753/2015) {rules} mukaisesti."));
                }
            }
            Answer::Staff(staff) => {
                let current = decimal(&staff.current, 6).filter(|v| !v.is_sign_negative()).ok_or_else(|| invalid("Anna tilikauden keskimääräinen työntekijämäärä desimaalina tai nollana."))?;
                if self.first() == staff.previous.is_some()
                    || staff
                        .previous
                        .as_deref()
                        .is_some_and(|v| decimal(v, 6).is_none_or(|n| n.is_sign_negative()))
                {
                    return Err(invalid("Anna myös edellisen tilikauden keskimääräinen työntekijämäärä, paitsi jos kyseessä on ensimmäinen tilikausi."));
                }
                note(
                    "staff",
                    "Henkilöstö",
                    format!(
                        "Henkilöstön keskimääräinen lukumäärä tilikauden aikana: {}.",
                        current.normalize().to_string().replace('.', ",")
                    ),
                );
            }
            Answer::Company(c) => {
                if !valid_text(&c.name)
                    || !valid_text(&c.domicile)
                    || BusinessId::parse(&c.business_id).is_err()
                {
                    return Err(invalid(
                        "Anna virallinen nimi, kotipaikka ja Y-tunnus muodossa 1234567-1.",
                    ));
                }
                let chair_or_member =
                    |a: &&Appointment| matches!(a.role, Role::Chair | Role::Member);
                if c.checked_through > self.today
                    || c.checked_through < self.end
                    || c.appointments.iter().any(|a| {
                        !valid_text(&a.name)
                            || a.since > c.checked_through
                            || a.until
                                .is_some_and(|end| end < a.since || end > c.checked_through)
                    })
                    || !c
                        .appointments
                        .iter()
                        .filter(chair_or_member)
                        .any(|a| a.until.is_none())
                    || !c.appointments.iter().filter(chair_or_member).any(|a| {
                        a.since <= self.end && a.until.is_none_or(|until| until >= self.start)
                    })
                {
                    return Err(invalid("Tarkista hallituksen tilikauden aikaiset ja nykyiset jäsenet sekä tehtävien alkamis- ja päättymispäivät."));
                }
                if c.no_managing_director
                    == c.appointments
                        .iter()
                        .any(|a| a.role == Role::ManagingDirector)
                    || c.no_acting_deputy
                        == c.appointments.iter().any(|a| a.role == Role::ActingDeputy)
                {
                    return Err(invalid("Ilmoitus toimitusjohtajan tai toimivan varajäsenen puuttumisesta on ristiriidassa vastuuhenkilöluettelon kanssa."));
                }
                match &c.auditors {
                    Auditor::Firm { name } if !valid_text(name) => {
                        return Err(invalid("Anna tilintarkastusyhteisön nimi."))
                    }
                    Auditor::Individual { name, deputy }
                        if !valid_text(name) || !valid_text(deputy) || name == deputy =>
                    {
                        return Err(invalid(
                            "Anna eri henkilöt tilintarkastajaksi ja varatilintarkastajaksi.",
                        ))
                    }
                    _ => {}
                }
                if c.startup_exception && !self.first() {
                    return Err(invalid(
                        "Aloittavan yrityksen poikkeus ei vastaa tilikauden tietoja.",
                    ));
                }
                let required = self.audit_required(c, active).map_err(figures)?;
                if required == Some(true) && matches!(c.auditors, Auditor::None) {
                    return Err(invalid(
                        "Tilintarkastaja on valittava. Palaa, kun valinta on tehty.",
                    ));
                }
                if self.start >= date(2028, 7, 1)
                    || (self.start >= date(2027, 7, 1) && required == Some(true))
                {
                    return Err(unsupported(
                        "Digitaalisen tilinpäätöksen liitetietoja (KPL 3:8 c) ei tueta.",
                    ));
                }
            }
            Answer::Policies(p) => {
                if p.fair_value_basis
                    || !self.current_balance("BS-LAIV4").map_err(figures)?.is_zero()
                    || !self
                        .previous_balance("BS-LAIV4")
                        .map_err(figures)?
                        .is_zero()
                {
                    return Err(unsupported(
                        "Käyvän arvon arvostamista (KPL 5:2 a–b) ei tueta.",
                    ));
                }
                if p.derivatives {
                    return Err(unsupported("Johdannaissopimusten liitetietoja ei tueta."));
                }
                if matches!(p.revaluation, Disclosure::None)
                    && (!self.current_balance("BS-LAIII").map_err(figures)?.is_zero()
                        || !self
                            .previous_balance("BS-LAIII")
                            .map_err(figures)?
                            .is_zero())
                {
                    return Err(invalid(
                        "Arvonkorotusrahasto näkyy taseessa. Selvitä arvonkorotukset.",
                    ));
                }
                add_disclosure(
                    &mut note,
                    &p.choices,
                    "accounting-policies",
                    "Arvostus- ja jaksotusperiaatteet",
                    &invalid,
                )?;
                add_disclosure(
                    &mut note,
                    &p.revaluation,
                    "revaluations",
                    "Arvonkorotukset",
                    &invalid,
                )?;
            }
            Answer::PeriodEvents(e) => {
                add_disclosure(
                    &mut note,
                    &e.exceptional,
                    "exceptional-items",
                    "Poikkeukselliset erät",
                    &invalid,
                )?;
                add_disclosure(
                    &mut note,
                    &e.interested_parties,
                    "interested-parties",
                    "Liiketoimet intressitahojen kanssa",
                    &invalid,
                )?;
                add_disclosure(
                    &mut note,
                    &e.own_shares,
                    "own-shares",
                    "Omat osakkeet",
                    &invalid,
                )?;
                if let Some(parent) = &e.parent {
                    if !valid_text(&parent.name) || !valid_text(&parent.domicile) {
                        return Err(invalid("Anna lähimmän konsernitilinpäätöksen laativan emoyrityksen nimi ja kotipaikka."));
                    }
                    note("parent", "Emoyritys", format!("Yhtiö sisältyy lähimpänä emoyrityksenä toimivan yrityksen {} konsernitilinpäätökseen. Emoyrityksen kotipaikka on {}.", parent.name, parent.domicile));
                }
            }
            Answer::AfterPeriod(p) => {
                if p.through < self.end || p.through != self.today {
                    return Err(invalid(
                        "Tarkista tilikauden jälkeen tapahtuneet asiat tähän päivään asti. Vahvista tämän päivän päivämäärä.",
                    ));
                }
                if !p.going_concern {
                    return Err(unsupported(
                        "Toiminnan jatkuvuudesta poikkeavaa laatimisperustaa ei tueta.",
                    ));
                }
                if self.current_balance("BS-LA").map_err(figures)? < Decimal::ZERO
                    && matches!(p.uncertainty, Disclosure::None)
                {
                    return Err(invalid("Oma pääoma on negatiivinen. Selosta, mihin arvio toiminnan jatkumisesta perustuu."));
                }
                add_disclosure(
                    &mut note,
                    &p.events,
                    "subsequent-events",
                    "Tilikauden päättymisen jälkeiset tapahtumat",
                    &invalid,
                )?;
                add_disclosure(
                    &mut note,
                    &p.uncertainty,
                    "going-concern",
                    "Toiminnan jatkuvuus",
                    &invalid,
                )?;
                if matches!(
                    active.get(&Question::Scope),
                    Some(Answer::Scope(Scope {
                        rules: Rules::Micro,
                        ..
                    }))
                ) && !matches!(p.small_supplement, Disclosure::None)
                {
                    return Err(invalid(
                        "Mikroyrityksen sääntöihin ei kuulu pienyrityksen yleinen lisätieto.",
                    ));
                }
                add_disclosure(
                    &mut note,
                    &p.small_supplement,
                    "small-supplement",
                    "Oikean ja riittävän kuvan kannalta tarpeelliset tiedot",
                    &invalid,
                )?;
            }
            Answer::Commitments(c) => {
                let mut collateral = BTreeMap::<(SecurityKind, SecuredParty), Decimal>::new();
                for security in &c.collateral {
                    if !valid_text(&security.basis) {
                        return Err(invalid("Kerro vakuuden arvostusperuste."));
                    }
                    let amount = money(&security.value)?.min(money(&security.obligation)?);
                    if amount.is_zero() {
                        return Err(invalid(
                            "Vakuuden ja sen kattaman velvoitteen on oltava positiivisia.",
                        ));
                    }
                    *collateral
                        .entry((security.kind, security.for_party))
                        .or_default() += amount;
                }
                if !collateral.is_empty() {
                    let mut items = Vec::new();
                    for ((kind, party), amount) in &collateral {
                        let kind = match kind {
                            SecurityKind::Pledge => "Pantit",
                            SecurityKind::PropertyMortgage => "Kiinteistökiinnitykset",
                            SecurityKind::BusinessMortgage => "Yrityskiinnitykset",
                            SecurityKind::VehicleMortgage => "Ajoneuvokiinnitykset",
                            SecurityKind::Other => "Muut vakuudet",
                        };
                        let party = match party {
                            SecuredParty::Own => "omasta puolesta",
                            SecuredParty::Group => "konserniyritysten puolesta",
                            SecuredParty::Associate => "omistusyhteysyritysten puolesta",
                            SecuredParty::Other => "muiden puolesta",
                        };
                        items.push(format!("{kind} {party}: {}.", format_eur_unit(*amount)));
                    }
                    let total: Decimal = collateral.values().copied().sum();
                    items.push(format!(
                        "Annetut vakuudet yhteensä {}.",
                        format_eur_unit(total)
                    ));
                    note("collateral", "Annetut vakuudet", items.join(" "));
                }
                let lease = money(&c.leasing)?;
                if !lease.is_zero() {
                    note(
                        "leases",
                        "Taseen ulkopuoliset sitoumukset",
                        format!(
                            "Leasingsopimuksista on maksamatta yhteensä {}.",
                            format_eur_unit(lease)
                        ),
                    );
                }
                add_disclosure(
                    &mut note,
                    &c.other_commitments,
                    "other-commitments",
                    "Muut taloudelliset sitoumukset",
                    &invalid,
                )?;
                add_disclosure(
                    &mut note,
                    &c.off_balance_arrangements,
                    "off-balance-arrangements",
                    "Taseen ulkopuoliset järjestelyt",
                    &invalid,
                )?;
                add_disclosure(
                    &mut note,
                    &c.uninsured_pensions,
                    "uninsured-pensions",
                    "Vakuuttamattomat eläkevastuut",
                    &invalid,
                )?;
                let mut current = money(&c.other_closing_loan_receivables)?;
                let mut opening = money(&c.other_opening_loan_receivables)?;
                let mut increases = money(&c.other_loan_increases)?;
                let mut repayments = money(&c.other_loan_repayments)?;
                if opening + increases - repayments != current {
                    return Err(invalid(
                        "Muiden lainasaamisten alkusaldo ja muutokset eivät täsmää loppusaldoon.",
                    ));
                }
                let mut items = Vec::new();
                for loan in &c.management_loans {
                    let (open, add, paid, end) = (
                        money(&loan.opening)?,
                        money(&loan.increases)?,
                        money(&loan.repayments)?,
                        money(&loan.closing)?,
                    );
                    if open + add - paid != end
                        || open + add == Decimal::ZERO
                        || !valid_text(&loan.terms)
                    {
                        return Err(invalid("Johdon lainan alkusaldo, lisäykset ja lyhennykset eivät täsmää loppusaldoon tai lainaehto puuttuu."));
                    }
                    current += end;
                    opening += open;
                    increases += add;
                    repayments += paid;
                    let role = match loan.body {
                        ManagementBody::Board => "hallituksen jäsenille ja varajäsenille",
                        ManagementBody::ManagingDirector => "toimitusjohtajalle",
                        ManagementBody::Equivalent => "vastaavaan toimielimeen kuuluville",
                    };
                    items.push(format!("Lainat {role}: tilikauden alussa {}, lisäykset {}, lyhennykset {}, tilikauden lopussa {}. {}", format_eur_unit(open), format_eur_unit(add), format_eur_unit(paid), format_eur_unit(end), loan.terms));
                }
                if self.statements.is_none()
                    || current != self.current_balance("BS-A-BII4").map_err(figures)?
                    || ((self.previous().is_some() || self.first())
                        && opening != self.previous_balance("BS-A-BII4").map_err(figures)?)
                {
                    return Err(invalid("Erittele johdon ja muiden lainasaamiset niin, että ne täsmäävät taseeseen."));
                }
                let activity = self.loan_activity.ok_or_else(|| {
                    invalid("Lainasaamisten tilikauden kirjauksia ei voitu tarkistaa.")
                })?;
                if parse_amount(&activity.debit, "loan debits").map_err(figures)? != increases
                    || parse_amount(&activity.credit, "loan credits").map_err(figures)?
                        != repayments
                {
                    return Err(invalid("Johdon ja muiden lainasaamisten lisäykset ja vähennykset eivät täsmää tilikauden kirjauksiin. Selvitä myös ennen vuoden loppua takaisin maksetut lainat."));
                }
                if !items.is_empty() {
                    note(
                        "management-loans",
                        "Johdolle annetut lainat",
                        items.join(" "),
                    );
                }
                add_disclosure(
                    &mut note,
                    &c.management_other,
                    "management-other",
                    "Johdon vakuudet ja eläkesitoumukset",
                    &invalid,
                )?;
            }
            Answer::Loans(l) => {
                let Some(row) = self.statements.and_then(|s| find(&s.balance, "BS-LD")) else {
                    return Err(invalid("Velkojen vertailulukua ei ole käytettävissä."));
                };
                let long = row
                    .presentation
                    .as_ref()
                    .and_then(|p| p.long_term.as_deref())
                    .and_then(|n| decimal(n, 2))
                    .ok_or_else(|| invalid("Pitkäaikaisten velkojen määrä puuttuu."))?;
                let one = self
                    .end
                    .inner()
                    .checked_add(jiff::Span::new().years(1))
                    .map_err(|_| invalid("Velkojen eräpäiväraja ei ole käytettävissä."))?;
                let five = self
                    .end
                    .inner()
                    .checked_add(jiff::Span::new().years(5))
                    .map_err(|_| invalid("Velkojen eräpäiväraja ei ole käytettävissä."))?;
                let mut sum = Decimal::ZERO;
                let mut beyond = Decimal::ZERO;
                for payment in &l.repayments {
                    let amount = money(&payment.amount)?;
                    if payment.due.inner() <= one || amount.is_zero() {
                        return Err(invalid("Ilmoita pitkäaikaisissa veloissa vain positiiviset erät, jotka erääntyvät yli vuoden kuluttua."));
                    }
                    sum += amount;
                    if payment.due.inner() > five {
                        beyond += amount;
                    }
                }
                if sum != long {
                    return Err(invalid(
                        "Maksuaikataulun summa ei täsmää taseen pitkäaikaisiin velkoihin.",
                    ));
                }
                if !beyond.is_zero() {
                    note(
                        "debt-after-five-years",
                        "Yli viiden vuoden kuluttua erääntyvät velat",
                        format!(
                            "Pitkäaikaisista veloista erääntyy yli viiden vuoden kuluttua {}.",
                            format_eur_unit(beyond)
                        ),
                    );
                }
            }
            Answer::EquityAndProposal(e) => {
                let Some(s) = self.statements else {
                    return Err(invalid(
                        "Laske tilikauden luvut ennen hallituksen ehdotuksen kirjaamista.",
                    ));
                };
                if self.previous().is_none() && !self.first() {
                    return Err(invalid(
                        "Oman pääoman erittely tarvitsee myös tilikauden alkutiedot.",
                    ));
                }
                let movement = self
                    .equity_activity
                    .ok_or_else(|| invalid("Oman pääoman tapahtumia ei voitu tarkistaa."))?;
                if !movement.is_empty() && matches!(e.movements, Disclosure::None) {
                    return Err(invalid("Kirjanpidossa on oman pääoman kirjauksia. Erittele ne oman pääoman muutoksissa."));
                }
                let restrictions = money(&e.restrictions)?;
                let result = parse_amount(&s.result, "IS-15").map_err(figures)?;
                let free = self.current_balance("BS-LAIV1").map_err(figures)?
                    + self.current_balance("BS-LAV").map_err(figures)?
                    + result;
                if !self.current_balance("BS-LAIV5").map_err(figures)?.is_zero()
                    || !self.current_balance("BS-A-AI1").map_err(figures)?.is_zero()
                {
                    return Err(unsupported("Muiden oman pääoman rahastojen tai aktivoitujen kehittämismenojen jakokelpoisuuden käsittelyä ei tueta."));
                }
                let available = (free - restrictions).max(Decimal::ZERO);
                let mut parts = Vec::new();
                for r in &s.balance {
                    if r.row_id.starts_with("BS-LA")
                        && r.row_id != "BS-LA"
                        && !r.presentation.as_ref().is_some_and(|p| p.subtotal)
                    {
                        let current = parse_amount(&r.amount, &r.row_id).map_err(figures)?;
                        let prior = self.previous_balance(&r.row_id).map_err(figures)?;
                        if !current.is_zero() || !prior.is_zero() {
                            parts.push(format!(
                                "{}: edellisen tilikauden lopussa {}, tilikauden lopussa {}.",
                                r.label,
                                format_eur_unit(prior),
                                format_eur_unit(current)
                            ));
                        }
                    }
                }
                parts.push(format!(
                    "Oma pääoma tilikauden lopussa yhteensä {}.",
                    format_eur_unit(self.current_balance("BS-LA").map_err(figures)?)
                ));
                note("equity", "Oman pääoman muutokset", parts.join(" "));
                add_disclosure(
                    &mut note,
                    &e.movements,
                    "equity-movements",
                    "Tilikauden oman pääoman erittely",
                    &invalid,
                )?;
                let text = match &e.distribution {
                    Distribution::Retain => {
                        if result < Decimal::ZERO {
                            format!("Hallitus ehdottaa, että tilikauden tappio {} siirretään edellisten tilikausien voiton (tappion) tilille ja että osinkoa ei jaeta.", format_eur_unit(result.abs()))
                        } else {
                            "Hallitus ehdottaa, että tilikauden tulos jätetään omaan pääomaan eikä osinkoa jaeta.".into()
                        }
                    }
                    Distribution::Dividend {
                        amount,
                        shares,
                        per_share,
                        solvent_after,
                    } => {
                        let (amount, per_share) = (money(amount)?, money(per_share)?);
                        if amount.is_zero()
                            || amount > available
                            || per_share.checked_mul(Decimal::from(*shares)) != Some(amount)
                            || !solvent_after
                        {
                            return Err(invalid("Tarkista jaettavissa oleva määrä, osakekohtainen osinko ja yhtiön maksukyky jaon jälkeen."));
                        }
                        format!("Hallitus ehdottaa, että osinkoa jaetaan {} osakkeelta eli yhteensä {} ja että jäljelle jäävä vapaa oma pääoma {} jätetään yhtiöön.", format_eur_unit(per_share), format_eur_unit(amount), format_eur_unit(free - amount))
                    }
                };
                note("proposal", "Hallituksen ehdotus voitonkäytöstä", format!("Tilikauden päättyessä vapaa oma pääoma oli {} ja jakokelpoinen vapaa oma pääoma {}. {text}", format_eur_unit(free), format_eur_unit(available)));
            }
            Answer::CapitalLoss(loss) => {
                let equity = self.current_balance("BS-LA").map_err(figures)?;
                let loan = money(&loss.qualifying_capital_loans)?;
                let excess = money(&loss.prudent_excess_value)?;
                if loan
                    > self
                        .current_balance("BS-LD-subordinated")
                        .map_err(figures)?
                    || !valid_text(&loss.explanation)
                    || loss.notice_date.is_some_and(|date| date > self.today)
                {
                    return Err(invalid("Tarkista pääomalainan määrä, lisäysten perusteet ja ilmoituksen päivämäärä."));
                }
                let additions = [
                    ("Pääomalainat", loan),
                    (
                        "Poistoero",
                        self.current_balance("BS-LB1").map_err(figures)?,
                    ),
                    (
                        "Vapaaehtoiset varaukset",
                        self.current_balance("BS-LB2").map_err(figures)?,
                    ),
                    (
                        "Kirjanpitoarvon ylittävä todennäköinen luovutushinta",
                        excess,
                    ),
                ];
                if additions
                    .iter()
                    .any(|(_, amount)| amount.is_sign_negative())
                {
                    return Err(unsupported("Negatiivista lisäystä osakeyhtiölain mukaiseen oman pääoman laskelmaan ei tueta."));
                }
                let adjusted =
                    equity + additions.iter().map(|(_, amount)| *amount).sum::<Decimal>();
                if (adjusted < Decimal::ZERO || loss.earlier_observation)
                    && loss.notice_date.is_none()
                {
                    return Err(invalid("Tee viipymättä ilmoitus kaupparekisteriin, jos oman pääoman laskelma jää negatiiviseksi. Kirjaa ilmoituksen päivä ja tosite."));
                }
                if let Some(reason) = &loss.public_reason {
                    if !valid_text(reason) {
                        return Err(invalid(
                            "Kerro, miksi laskelma tarvitaan tilinpäätöksen lukijalle.",
                        ));
                    }
                    let notice = loss.notice_date.map(|d| format!(" Hallitus teki osakepääoman menettämisestä ilmoituksen kaupparekisteriin {}.", super::date_fi(d))).unwrap_or_default();
                    let bridge: String = additions
                        .iter()
                        .filter(|(_, amount)| !amount.is_zero())
                        .map(|(label, amount)| format!(" {label}: {}.", format_eur_unit(*amount)))
                        .collect();
                    note("capital-loss", "Oma pääoma osakeyhtiölain 20 luvun 23 §:n mukaan", format!("Taseen oma pääoma oli {}.{bridge} Laskelman mukainen oma pääoma oli {}.{notice}", format_eur_unit(equity), format_eur_unit(adjusted)));
                }
            }
        }
        Ok(notes)
    }
}

fn add_disclosure(
    note: &mut impl FnMut(&str, &str, String),
    disclosure: &Disclosure,
    id: &str,
    title: &str,
    invalid: &impl Fn(&'static str) -> InterviewIssue,
) -> Result<(), InterviewIssue> {
    if !disclosure_valid(disclosure) {
        return Err(invalid(
            "Täydennä liitetiedon teksti tai ilmoita nimenomaisesti, ettei kohta koske yhtiötä.",
        ));
    }
    if let Disclosure::Disclose { text } = disclosure {
        note(id, title, text.clone());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_and_audit_count_strict_excesses_per_period() {
        let count = |assets: i64, turnover: i64, staff: i64, limits| {
            over(
                &SizeFigures {
                    assets: assets.into(),
                    turnover: turnover.into(),
                },
                staff.into(),
                limits,
            )
        };
        let micro = (450_000, 900_000, 10);
        assert!(!count(450_000, 900_000, 10, micro));
        let closing = count(450_001, 900_000, 10, micro);
        let prior = count(450_000, 900_001, 10, micro);
        assert!(
            !closing && !prior,
            "one strict excess in each year is allowed even if the criteria differ"
        );
        assert!(count(450_001, 900_001, 10, micro));
        assert!(count(450_001, 900_000, 11, micro));
        let small = (7_500_000, 15_000_000, 50);
        assert!(!count(7_500_000, 15_000_000, 50, small));
        assert!(count(7_500_001, 15_000_001, 50, small));
        let audit = (100_000, 200_000, 3);
        assert!(!count(100_000, 200_000, 3, audit));
        assert!(count(100_001, 200_000, 4, audit));
    }
}
