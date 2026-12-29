# Kun jokin menee vikaan

Etsi alta se, mitä huomasit. Jos ruudulla on virhekoodi, katso myös
[Virhekoodit](reference/error-codes.md).

Useimmat virheet ovat tarkoituksellisia pysäytyksiä: aggountant kieltäytyy
tekemästä jotain, mikä tekisi kirjanpidosta väärän. Kieltäytyminen jättää
kirjanpidon ennalleen.

## Et tiedä, mistä vika johtuu

Pyydä agenttia ajamaan `aggountant doctor`. Se kertoo, mikä kirjanpitokoti
valittiin ja miksi. Se tarkistaa tietokannat ja niiden versiot, tositeketjun,
tilikartan ja ALV-roolit sekä oletuskohteeseen asennetut skillit. Jos siellä ei
ole aggountant-skillejä, tarkistus antaa varoituksen. Jos asensit skillit muualle
komennolla `skill install --target`, anna sama hakemisto komennolle
`aggountant doctor --skill-target <DIR>`. Muita hakemistoja ei etsitä.
Tarkistus kertoo myös keskeneräisistä ajoista ja ajojen lokeissa näkyvistä
epävarmoista ilmoituksista.
Jos suora viranomaisilmoittaminen on käytössä, se tarkistaa myös asetukset ja
varmenteet paikallisesti. Paperilla tai verkkopalvelussa ilmoittavan yrityksen ei
tarvitse ottaa suoraa ilmoittamista käyttöön tätä tarkistusta varten.

Aja tarkistus, kun mikään muu komento ei käytä kirjanpitokotia. Tyhjä SQLite-tietokannan
`-wal`-tiedosto tai jäljelle jäänyt `-shm`-tiedosto ei ole ongelma. Jos `-wal`
ei ole tyhjä tai tietokannalla on `-journal`-tiedosto, `doctor` tarkistaa
tietokannan yksityisestä tilapäiskopiosta kirjanpitokodin ulkopuolella. Jos
tietokantaa ei voi tarkistaa turvallisesti, tarkistus epäonnistuu. Jos koti oli
käytössä, odota toisen komennon päättymistä ja aja `doctor` uudelleen.
Älä poista alkuperäisiä lokitiedostoja.
`doctor` ei muuta kirjanpitokotia eikä asennettuja skillejä, päivitä tietokantoja
tai ota yhteyttä viranomaisiin.

Tuloste näyttää ongelmat ensin ja kertoo, mitä tehdä seuraavaksi. Agentille
`aggountant doctor --json` antaa jokaisen tarkistuksen tilan ja yhteenvedon:
paluukoodi on 1, jos jokin tarkistus epäonnistui, muuten 0. Molemmat
esitysmuodot laskevat yhteen kaikki neljä tilaa: `ok` (tarkistus onnistui),
`warn` (vaatii huomiota), `fail` (tarkistus löysi ongelman tai tietoja ei voitu
varmistaa) ja `skipped` (edellytys ei täyttynyt, joten tarkistusta ei tehty).
Jos ajon loki kertoo epävarmasta ALV-ilmoituksesta eikä kirjanpitoa voi
lukea, varoitus kehottaa silti olemaan lähettämättä ilmoitusta uudelleen.

`doctor` tarkistaa myös, että jokainen sinetöidyn tositteen viittaama
liitetiedosto on yhä tallessa. Tositteet ilman liitettä, vanhat tunnistetut
tositeluokat ja kodin ulkopuolella säilytettävät viitteet eivät näy puuttuvina;
viitteen, jota ohjelma ei pysty arvioimaan, se nimeää tosittenumeron mukaan.
Tarkistus katsoo vain, että tiedosto on paikallaan, ei sitä, täsmääkö sen
sisältö tallennettuun tiivisteeseen. Jos tiedostoja puuttuu, tarkistus kertoo
montako liitetiedostoa ja tositetta on kyseessä, ja
`aggountant doctor --json` luettelee kyseiset tosittenumerot kohdassa
`artifact_references.affected_vouchers`. Palauta puuttuvat tiedostot toisesta
ehjästä kodista tai alkuperäisestä kodista; `doctor` ei korjaa mitään.

| Tarkistusten tunnisteet | Mitä ne tarkistavat |
|---|---|
| `home.resolution`, `home.initialized` | Mikä kirjanpitokoti valittiin ja onko se alustettu |
| `skill.sync` | Vastaavatko asennetut skillit tätä ohjelmaversiota |
| `store.fiscal`, `store.pii`, `store.outbox` | Kirjanpidon, henkilötietojen ja lähtevien ilmoitusten tietokannat |
| `store.artifacts` | Saako liitehakemiston avattua |
| `ledger.voucher_chain`, `ledger.chart_vat_roles` | Tositeketju, käytössä oleva tilikartta ja ALV-roolit |
| `ledger.artifact_references` | Ovatko sinetöityjen tositteiden viittaamat liitetiedostot tallessa |
| `process.open_runs`, `process.unknown_filings` | Keskeneräiset ajot, lukukelvottomat ajolokit ja ilmoitukset, joiden lopputulos on epävarma |
| `authority.vero_fi`, `authority.tulorekisteri` | Paikalliset valmiudet lähettää ilmoituksia suoraan Verohallintoon ja Tulorekisteriin |

## Ajo keskeytyi

**Mitä todennäköisesti tapahtui.** Kone kaatui, yhteys katkesi tai agentin
istunto päättyi kesken kuukauden sulun, ilmoituksen tai tilinpäätösajon.
Ajo tallentaa jokaisen vaiheensa, joten mitään ei menetetty.

**Tarkista.** Pyydä agenttia näyttämään ajot ja niiden tila: "näytä kesken
olevat ajot".

**Tee näin.** Pyydä agenttia jatkamaan ajoa. Ajo tarkistaa ensin kirjanpidon
todellisen tilan. Jos esimerkiksi kuukausi ehti sulkeutua ennen kaatumista,
ajo huomaa sen eikä tee mitään toiseen kertaan.

| Ajo | Jatkaminen |
|---|---|
| kuukauden sulku (`cp-…`) | `aggountant run resume --run-id cp-…` |
| ALV-ilmoitus (`fv-…`), pysähtyi ennen lähetystä (`running`, `reconcile` `executing`) | `aggountant run resume --run-id fv-…` |
| ALV-ilmoitus (`fv-…`), epävarma lähetys | `aggountant file-vat reconcile --run-id fv-…` |
| ALV-ilmoitus (`fv-…`), keskeytyi lähetettäessä | `aggountant file-vat status --period VVVV-KK` ja sen nimeämä komento ([alla](#alv-ilmoitus-keskeytyi-lähetettäessä)) |
| Tulorekisteri-ilmoitus (`wr-…`), epävarma lähetys | `aggountant file-wage reconcile wr-…` |
| Tulorekisteri-ilmoituksen korjaus (`wc-…`), epävarma lähetys | `aggountant file-wage correction status wr-…` |
| työnantajan erillisilmoitus (`er-…`), epävarma lähetys | `aggountant file-wage employer-report status --month VVVV-KK` |
| tilinpäätös (`cy-…`) | `aggountant close-year resume --run-id cy-…` |

ALV-ilmoitusajo, joka pysähtyi ennen kuin mitään lähetettiin, päättyy
jatkettaessa tilaan `not_filed`, ja sen `reconcile`-vaiheessa on koodi
`VAT_INTERRUPTED_BEFORE_FILING`. Tilassa `not_filed` oleva ajo on päättynyt:
se ei antanut ilmoitusta eikä lähettänyt mitään, joten se ei vaadi toimia
eikä estä uutta ajoa samalle kaudelle. Jos ajo on voinut jo aloittaa
lähetyksen, jatkaminen kieltäytyy (`VAT_FILING_UNRESOLVED`) ja ohjaa
komentoon `file-vat status`.

**Älä** käynnistä ilmoitusta uudelleen alusta. Ohjelma ei lähetä
viranomaisilmoitusta uudelleen itsestään, eikä sitä pidä lähettää käsinkään,
ennen kuin tiedät, menikö ensimmäinen perille.

## Ajohakemistosta puuttuu loki

**Mitä todennäköisesti tapahtui.** Hakemistossa `process/runs` olevassa
ajohakemistossa on ajon tilaa mutta ei lokihakemistoa `events`. Kaatuminen
ajon tilan tallentamisen ja ensimmäisen lokitapahtuman välissä voi jättää
sellaisen, tai tyhjään hakemistoon voi päätyä ylimääräinen tiedosto. aggountant
kieltäytyy koodilla `JOURNAL_CORRUPT` ja pysäyttää ALV-komennot, kunnes
hakemisto siirretään pois, koska se voi kuulua ilmoitukselle, jonka lopputulos
on epävarma.

**Tee näin.** Säilytä hakemisto todisteena. Palauta loki varmistetusta
varmuuskopiosta, jos voit. Jos hakemistossa voi olla ilmoituksen tilaa, selvitä,
hyväksyttiinkö ilmoitus (ALV-ilmoituksista OmaVerosta), ja ratkaise sen
lopputulos ensin. Siirrä hakemisto pois hakemistosta `process/runs`,
esimerkiksi varmuuskopioon kirjanpitokodin ulkopuolelle, ja aja komento
uudelleen vain, kun minkään ilmoituksen lopputulos ei ole epävarma.
Hakemisto, jossa on vain `lease` ja pistealkuisia tiedostoja kuten `.DS_Store`,
käsitellään tyhjänä jäänteenä ja ohitetaan.

**Älä** poista hakemistoa säilyttämisen sijaan äläkä siirrä sitä pois ja
ilmoita uudelleen, kun siihen liittynyt ilmoitus on voitu jo hyväksyä.

## Kuukausi jäi suljettavaksi

**Mitä todennäköisesti tapahtui.** Kuukauden sulku odottaa yhä vastaustasi.
Toinen mahdollisuus on, että sulku hylättiin aiemmalla versiolla tai kone
kaatui kesken hylkäyksen. Ohjelma kieltäytyy kirjaamasta kuukauteen koodilla
`PERIOD_CLOSING` ja aloittamasta uutta sulkua koodilla
`PERIOD_TRANSITION_CONFLICT`.

**Tarkista.** Pyydä agenttia näyttämään kuukauden tila ja sulkuajon tila.

**Tee näin.** Jos sulkuajon tila on `awaiting_gate`,
[hyväksy tai hylkää sulku](tasks/close-month.md). Jos tila on `rejected`,
pyydä agenttia jatkamaan ajoa (`aggountant run resume --run-id cp-…`). Ajo vie
silloin hylkäyksen loppuun ja palauttaa kuukauden tilaan `open`, ja voit taas
kirjata kuukauteen ja aloittaa uuden sulun.

**Älä** yritä muuttaa tilaa käsin tiedostoista.

## Tositteet näyttävät kadonneen

**Mitä todennäköisesti tapahtui.** Komento osui väärään kotiin. Väärin
kirjoitettu `--home`-polku tai väärästä hakemistosta ajettu komento voi
osoittaa toiseen kotiin tai hakemistoon, jossa ei ole kirjanpitoa. Oikea
kirjanpito on tallessa omassa paikassaan. Jos polussa ei ole perustettua
kotia, komento pysähtyy koodiin `HOME_NOT_INITIALIZED` eikä kirjoita mitään.
Virheilmoitus kertoo, mitä polkua komento katsoi ja miten polku valittiin.

**Tarkista.** Pyydä agenttia ajamaan `aggountant config show`. Se kertoo,
mikä koti on käytössä ja mistä tieto tuli: valitsimesta,
ympäristömuuttujasta, asetustiedostosta, hakemiston tunnisteesta vai
oletuksesta eli alihakemistosta `accounting`.

**Tee näin.** Korjaa polku tai
[aseta oikea koti oletukseksi](concepts/company-home.md#miten-ohjelma-löytää-kodin).
Aiemmat versiot saattoivat jättää väärään paikkaan tyhjän kodin
(`accounting`-hakemiston, jossa on `fiscal.sqlite` ja `artifacts/`). Voit
poistaa sen, kun olet tarkistanut, ettei siinä ole tositteita.

**Älä** aja `init`-komentoa uudelleen "korjataksesi" kotia. Olemassa olevaan
kotiin se ei koske, mutta väärään paikkaan se perustaa uuden, tyhjän
kirjanpidon.

## Pankkitilin saldo ei täsmää tiliotteeseen

**Mitä todennäköisesti tapahtui.** Jokin tiliotteen tapahtuma puuttuu
kirjanpidosta, tai sama tapahtuma on kirjattu kahdesti. Tavallisimmin
kahdesti on kirjattu osto, jonka kuitti on kirjattu pankkitiliä vastaan,
vaikka maksu kirjataan myös tiliotteelta. Kuitin vastatili on ostovelka 2700
(tai 2740), ja tiliotteen rivi kuittaa velan
([Kun osto näkyy myös tiliotteella](tasks/record-receipts.md#kun-osto-näkyy-myös-tiliotteella)).

Jos pankkitilin saldo täsmää mutta ostovelkoihin jää summa, jota yritys ei
ole kenellekään velkaa, sama osto on todennäköisesti kirjattu kuitista
ostovelaksi ja tiliotteen riviltä vielä kuluksi.

**Tarkista.** Pyydä agenttia vertaamaan kuukauden pankkitilin vientejä
tiliotteen riveihin ja etsimään tapahtumat, jotka puuttuvat tai esiintyvät
kahdesti. Erotus on usein täsmälleen jonkin kuitin summa.

**Tee näin.** Pyydä agenttia kirjaamaan puuttuva tapahtuma ja kumoamaan
kahdesti kirjattu [vastakirjauksella](tasks/correct-voucher.md). Tee tämä
ennen kuukauden sulkua, niin korjaus osuu samalle kuukaudelle.

## Ilmoitus ei näy OmaVerossa

**Mitä todennäköisesti tapahtui.** Verohallinto on vastaanottanut
ilmoituksen mutta ei ole vielä käsitellyt sitä. Rajapinnan kautta lähetetty
ilmoitus on näkynyt OmaVerossa tavallisesti vasta noin puolen vuorokauden
kuluttua ([Kuittaus ei ole käsittely](concepts/filings.md#kuittaus-ei-ole-käsittely)).

**Tarkista.** Pyydä agenttia kysymään ilmoituksen tila
(`aggountant file-vat status --period 2026-03`). Komento ei lähetä mitään
eikä muuta kirjanpitoa tai ajoa. Kun kaudella on kuittaus, komento kysyy
Verohallinnolta, miten ilmoitus näkyy siellä, ja kertoo yhden tilan:

- `received`: kuittaus on, mutta Verohallinto ei vielä näytä ilmoitusta.
- `pending_authority_processing`: Verohallinto käsittelee ilmoitusta tai
  näyttää vielä aiemman ilmoituksen.
- `processed`: Verohallinto on käsitellyt ilmoituksen hyväksymilläsi luvuilla.
- `processed_values_differ`: Verohallinto on kuittauksen jälkeen käsitellyt
  ilmoituksen, jonka luvut poikkeavat hyväksymistäsi. Vastaus luettelee
  jokaisen poikkeavan kentän ja sen molemmat luvut (`differences`, myös
  viestissä). Vertaa näitä kenttiä OmaVerossa. Kenttä, jonka Verohallinto
  jättää pois, ei ole poikkeama, kun hyväksymäsi luku on nolla.

Kuittaus todistaa, että ilmoitus on tehty, vaikka ilmoitus ei vielä näkyisi
OmaVerossa. Jos tilan kysely epäonnistuu (`VAT_STATUS_UNKNOWN`), tilaa ei
saatu selville, mutta ilmoitus on silti tehty. Jos lähetyksen lopputulos on
epävarma, komento ohjaa `file-vat reconcile` -komentoon
([Ilmoituksen lopputulos on epävarma](#ilmoituksen-lopputulos-on-epävarma)).
Jos ajo keskeytyi kesken lähetyksen, komento kysyy Verohallinnolta tuon ajon
ilmoituksesta
([ALV-ilmoitus keskeytyi lähetettäessä](#alv-ilmoitus-keskeytyi-lähetettäessä)).

**Tee näin.** Odota seuraavaan arkipäivään. Jos ilmoitus ei sittenkään näy tai
eräpäivä on lähellä, soita Verohallinnon ALV-palveluun. Agentti kokoaa sinulle
puhelua varten kauden, kuittauksen tunnisteen ja aikaleiman, Y-tunnuksen ja
lähetetyt kentät.

**Älä** lähetä ilmoitusta uudelleen sen takia, että se ei vielä näy. Toinen
lähetys olisi Verohallinnossa korvaava ilmoitus, ja aggountant kieltäytyy
uudesta ilmoitusajosta jo ilmoitetulle kaudelle
(`PERIOD_TRANSITION_CONFLICT`).

## Ilmoituksen lopputulos on epävarma

**Mitä todennäköisesti tapahtui.** Yhteys katkesi tai viranomaisen palvelu
vastasi virheellä kesken lähetyksen, tai palvelu ilmoitti onnistumisesta
ilman luettavaa kuittia. Ohjelma ei tiedä, menikö ilmoitus perille, ja ajo jää
[huomiota vaativaan tilaan](concepts/filings.md#epävarma-lopputulos).

**Tarkista.** Pyydä agenttia kysymään tila viranomaiselta. Kysely ei lähetä
ilmoitusta.

**Tee näin.**

- Jos viranomaisella on täsmälleen sama ilmoitus, ajo päättyy ilman uutta
  lähetystä.
- Jos ilmoitusta ei näy tai se poikkeaa, odota ja pyydä agenttia kysymään
  myöhemmin uudelleen, tai tarkista itse OmaVerosta tai Tulorekisterin
  asiointipalvelusta.
- ALV-ilmoituksessa ajo sulkeutuu ilmoittamattomana, kun Verohallinto on
  vastannut "ei löydy" kahdesti vähintään yhden pankkipäivän välein. Komennon
  vastaus kertoo, mistä hetkestä alkaen toinen kysely lasketaan
  (`next_check_from`): samasta kellonajasta seuraavana pankkipäivänä. Aloita
  sulkeutumisen jälkeen kaudelle uusi ilmoitusajo.
- Jos päätät tehdä ilmoituksen käsin, selvitä ensin, ettei rajapintalähetys
  mennyt perille. Käsin tehdyn ALV-ilmoituksen kirjaaminen vaatii silloin
  näytön Verohallinnon tilasta.

**Älä** toista hyväksyntää tai käynnistä ilmoitusta uudelleen ennen sitä.
Hyväksynnän toisto ei lähetä uudelleen, ja aggountant kieltäytyy uudesta
saman kauden ALV-ilmoitusajosta (`VAT_FILING_UNRESOLVED`), koska se voisi
tuottaa kaksoisilmoituksen.

Jos varmuuskopiosta puuttuu alkuperäinen ajo mutta lähetysloki on tallella,
`file-vat status --period …` näyttää tilan `outcome_unknown`. Lähetysloki estää
uuden lähetyksen, mutta `file-vat reconcile` tarvitsee alkuperäisen ajon.
Palauta ajo, jos se on saatavilla. Muuten selvitä lopputulos OmaVerosta tai
Verohallinnolta. Kun oikea ilmoitus on perillä, kirjaa se komennolla
`file-vat complete-manual` (korvaavalle ilmoitukselle myös `--replacement`)
ja liitä näyttö Verohallinnon tilasta. Jos aiempi ilmoitus ei mennyt perille,
hoida ilmoitus Verohallinnon kanssa ennen kirjaamista.

Päivityksen jälkeen kauden tila voi näyttää `outcome_unknown`, vaikka ilmoitus
on kirjattu `file-vat reconcile` -komennon hyväksymänä. Aja tilakyselyn nimeämä
`file-vat reconcile --run-id …` vielä kerran: se selvittää vain lähetyslokin
eikä lähetä mitään.

Tilakysely voi myös pyytää selvittämään uudelleen vanhan ajon, joka suljettiin
ilmoittamattomana. Käytä tilakyselyn näyttämää komentoa: vanhoja vastauksia ei
sidottu lähetysyritykseen, joten ohjelma kysyy tilan uudelleen kahdesti ennen
uutta lähetystä.

Myös käsin annettu ilmoitus, joka kirjattiin ennen päivitystä ilman näyttöä
Verohallinnon tilasta suljetun ajon jälkeen, voi näyttää tilan `outcome_unknown`,
vaikka selvitettävää ajoa ei ole jäljellä. Toista `file-vat complete-manual`
kirjanpidon näyttämällä kanavalla ja näyttötunnisteella ja lisää
`--remote-status-evidence-ref` ja näyttö siitä, mitä Verohallinnolla on.
`file-vat status` tulostaa tarkan komennon. Se selvittää lähetyslokin
kirjaamatta uutta ilmoitusta tai muuttamatta kirjattua, sillä pelkkä kirjattu
ilmoitus ei todista, ettei aiempi lähetys mennyt perille. Kun kirjaus on
kesken, `file-vat complete-manual --replacement` kieltäytyy kirjaamasta mitään,
koska se lisäisi ilmoituksen jota ei ole tehty. Oikea korvaava ilmoitus
onnistuu, kun kirjaus on selvitetty.

## ALV-ilmoitus keskeytyi lähetettäessä

**Mitä todennäköisesti tapahtui.** Kone kaatui tai istunto päättyi, kun
ALV-ilmoitusta lähetettiin, eikä lopputulos ehtinyt tallentua. Ilmoitus on
voinut mennä perille tai jäädä menemättä. Ajo näyttää ilmoituksen yhä kesken
olevana, ja aggountant kieltäytyy uudesta saman kauden ilmoitusajosta
(`VAT_FILING_UNRESOLVED`).

**Tarkista.** Pyydä agenttia kysymään tila
(`aggountant file-vat status --period 2026-03`). Komento katsoo, mitä
keskeytynyt ajo jätti jälkeensä, ja kysyy Verohallinnolta. Se ei lähetä eikä
kirjaa mitään. Se kertoo yhden tilan:

- `interrupted_filed`: Verohallinto otti ilmoituksen vastaan. Kuittaus ehti
  tallentua ennen keskeytystä, tai Verohallinto näyttää hyväksymäsi
  ilmoituksen käsiteltynä.
- `interrupted_not_filed`: ilmoitus ei päässyt Verohallintoon tai
  Verohallinto hylkäsi sen suoraan, eikä Verohallinnolla ole kaudelta
  ilmoitusta.
- `filing_interrupted`: asia ei ole vielä selvä. Ilmoitus on voinut päätyä
  Verohallintoon, joka ei vielä näytä sitä, tai Verohallinto näyttää kaudelta
  jotain muuta.

**Tee näin.** Pyydä agenttia ajamaan tilan nimeämä komento
(`aggountant file-vat reconcile --run-id fv-…`). Se kirjaa vastauksen:

- Jos Verohallinto otti ilmoituksen vastaan, komento kirjaa ilmoituksen ja
  sen kuittauksen, jos sellainen on, ja ajo jatkuu maksuvaiheeseen. Mitään ei
  lähetetä.
- Jos ilmoitus ei päässyt Verohallintoon, komento sulkee ajon
  ilmoittamattomana ja tallentaa Verohallinnon vastauksen ajoon. Aloita
  kaudelle uusi ilmoitusajo. Se lähettää ilmoituksen kerran.
- Jos ilmoitus on voinut päätyä Verohallintoon mutta ei näy, toimi kuten
  [epävarman lopputuloksen](#ilmoituksen-lopputulos-on-epävarma) kanssa.
  Ilmoituksen näkyminen voi kestää päiviä, joten ajo sulkeutuu vasta toisen
  "ei löydy" -vastauksen jälkeen.

Jos ajo ei lähettänyt mitään mutta Verohallinto näyttää hyväksymäsi
ilmoituksen käsiteltynä, ilmoitus on tehty muuta kautta. Varmista se
OmaVerosta ja pyydä agenttia kirjaamaan se käsin tehdyksi
(`file-vat complete-manual`, näyttönä Verohallinnon vastaus). Sen jälkeen
`file-vat reconcile` sulkee keskeytyneen ajon ottamatta ilmoitusta omakseen.

Jos kysely epäonnistuu (`VAT_STATUS_UNKNOWN`), mikään ei muutu. Kysy
myöhemmin uudelleen.

**Älä** aloita uutta ilmoitusajoa tai ilmoita käsin, ennen kuin tila on
kertonut, mitä tapahtui. Tuntematon vastaus ei ole syy ilmoittaa uudelleen.
`file-vat retry` koskee vain maksuvaihetta, ei ilmoitusta. Sekään ei lähetä
maksua uudelleen, jos edellisen lähetyksen lopputulos on epävarma. Tarkista
silloin maksu pankista.

## Ilmoitus on jo Tulorekisterissä

**Varmuuskopion palautuksen jälkeen** tarkista Tulorekisterin asiointipalvelusta,
mitkä palkkatieto- ja erillisilmoitukset ovat jo perillä, ennen kuin hyväksyt
lähetyksiä. Palautetusta yrityskodista voivat puuttua myöhemmät lähetykset ja
niiden kuittaukset.

**Jos saat koodin `RDV0031` tai tiedon, että ilmoitus on jo rekisterissä,**
Tulorekisteriin on jo lähetetty ilmoitus samalla maksajan ilmoitusviitteellä.
Koodi ei kerro, vastaako rekisterissä oleva ilmoitus hyväksyttyä esikatselua.
Palkkatietoilmoitus on tarkistettava asiointipalvelussa myös silloin, kun
aineistoviite on jo käytössä (`DDVS0280`) tai rekisterin palauttama
aineiston muodostamisaika poikkeaa hyväksytystä tai sitä ei voi käyttää.
Älä lähetä uudelleen, tee uutta ilmoitusta asiointipalvelussa tai vaihda
ilmoituksen tunnistetta (`source_reference`).

Avaa ilmoitus asiointipalvelussa ja vertaa sen sisältöä esikatseluun. Jos
voimassa oleva ilmoitus vastaa sitä, anna agentille asiointipalvelun viitteet
kirjattaviksi `complete-manual`-komennolla: palkkatietoilmoituksesta aineisto-
ja ilmoitusviite, erillisilmoituksesta kuukausi ja ilmoitusviite sekä versio,
jos se on tiedossa. Jos et löydä ilmoitusta tai et voi varmistaa sisältöä,
jätä ajo odottamaan. Jos ilmoitusta pitää muuttaa, selvitä ensin oikea
ilmoitus ja käytä korvaavan ilmoituksen tai mitätöinnin menettelyä, älä uutta
alkuperäistä ilmoitusta.

## Tulorekisteri hylkäsi ilmoituksen

**Mitä todennäköisesti tapahtui.** Tulorekisteri on käsitellyt ilmoituksen ja
hylännyt sen. Ajo jää huomiota vaativaan tilaan. Ohjelma ei näytä
Tulorekisterin virhetekstiä, koska siinä voi olla henkilötunnus.

**Tarkista.** Katso tarkka virhe Tulorekisterin asiointipalvelusta. Tarkista
ennen uutta lähetystä, ettei ilmoitus ole jo perillä. Jos sama viite on jo
käytössä, toimi kohdan [Ilmoitus on jo Tulorekisterissä](#ilmoitus-on-jo-tulorekisterissä)
mukaan.

**Tee näin.** Kun tiedät, ettei kyse ole jo perillä olevasta ilmoituksesta,
toimi sen mukaan, mikä ilmoitus hylättiin:

- Matkakorvausilmoitus: anna ilmoitus Tulorekisterin asiointipalvelussa ja
  kerro agentille palvelun antamat aineiston ja ilmoituksen tunnisteet
  sellaisina kuin palvelu ne näyttää (väliviivoineen).
  Agentti kirjaa ne aggountantiin
  (`aggountant file-wage complete-manual wr-… --ir-delivery-id … --ir-report-id …`).
  Sama varapolku käy, kun rajapintalähetys ei muusta syystä onnistu. Komento
  kirjaa vain ilmoituksen, jota Tulorekisteri ei aggountantin tietojen mukaan
  ole vielä hyväksynyt. Hyväksytylle ilmoitukselle se kieltäytyy
  (`WAGE_REPORT_ALREADY_ACCEPTED`), ja
  [korjaus tehdään ohjelmalla](tasks/report-travel-allowances.md#korjaa-hyväksytty-ilmoitus).
- Korjaus: alkuperäinen ilmoitus on rekisterissä ennallaan. Korjaa
  hylkäyksen syy ja pyydä agenttia esikatselemaan korjaus uudelleen.
- Työnantajan erillisilmoitus: korjaa hylkäyksen syy ja pyydä agenttia
  esikatselemaan ja lähettämään ilmoitus uudelleen. Voit myös antaa
  ilmoituksen asiointipalvelussa, jolloin agentti kirjaa sen viitteen
  (`aggountant file-wage employer-report complete-manual --month … --ir-report-id …`).

**Älä** tee asiointipalvelussa uutta alkuperäistä ilmoitusta, ennen kuin olet
tarkistanut, onko epävarma rajapintalähetys jo mennyt perille. Älä myöskään
vaihda maksun tunnistetta tai maksupäivää kiertääksesi hylkäyksen, koska
silloin syntyisi huomaamatta uusi ilmoitus.

## ALV-ilmoitusajo jää odottamaan maksua

**Mitä todennäköisesti tapahtui.** Ilmoitus lähetettiin aggountantin
aiemmalla versiolla, joka jätti maksettavan ilmoituksen ajon odottamaan maksun
hyväksyntää `ApprovePayment`. aggountantilla ei ole maksuyhteyttä, joten
hyväksyntä ei mene läpi. Kuukausi on ilmoitettu (`vat_filed true`).

**Tee näin.** Maksa vero itse OmaVeron viitteellä. Agentti päättää ajon
komennolla `file-vat user-pays --run-id fv-…`; se ei lähetä mitään ja kirjaa,
että maksat veron, ei sitä, että se on maksettu.

## Ketjun tarkistus epäonnistuu

**Mitä todennäköisesti tapahtui.** Tositetietokantaa on käsitelty muulla kuin
aggountantilla, tai tiedosto on vaurioitunut. `aggountant voucher verify`
tarkistaa, ettei yhtään sinetöityä tositetta ole muutettu tai poistettu.

**Tee näin.**
[Palauta koti varmuuskopiosta](tasks/back-up-and-restore.md) ja aja tarkistus
uudelleen.

**Älä** yritä korjata tietokantaa käsin. Ketju ei palaudu siitä ehjäksi, ja
voit menettää tiedon siitä, mitä tapahtui.

## Ajo ei jatku päivityksen jälkeen

**Mitä todennäköisesti tapahtui.** Ajo aloitettiin vanhemmalla
ohjelmaversiolla, ja ajon määritys on sen jälkeen muuttunut
(`WORKFLOW_VERSION_MISMATCH`).

**Tee näin.** Anna agentille lupa
[siirtää ajo uuteen versioon](tasks/upgrade.md).

## Ohjelma ei avaa kotihakemiston tietokantaa

**Mitä todennäköisesti tapahtui.** Komento pysähtyi koodiin `STORE_ERROR`, ja
viestin mukaan tositetietokanta (`fiscal`) tai henkilötietokanta (`pii`) on
kirjoitettu uudemmalla aggountantilla (`written by a newer aggountant`).
Uudempi versio muutti tietokannan muotoa avatessaan sen, eikä vanhempi versio
osaa enää lukea sitä. Näin käy, kun ohjelma on päivityksen jälkeen vaihdettu
takaisin vanhempaan versioon tai kun kotihakemistoa käytetään koneella, jossa
on vanhempi versio. Komento ei muuttanut mitään, ja kirjanpito on tallessa.

**Tarkista.** Pyydä agenttia näyttämään `aggountant --version` ja
virheilmoitus kokonaan.

**Tee näin.** Asenna aggountantin se versio, joka kirjoitti kotihakemiston,
tai sitä uudempi ([Päivitä aggountant](tasks/upgrade.md)), ja aja komento
uudelleen.

Jos viesti sanoo, että tietokanta on vanhempi kuin muodon päivitykset
(`predates the schema-migration framework`), kotihakemisto on perustettu
hyvin varhaisella kehitysversiolla. Avaa se sillä versiolla, joka sen
perusti. Kotihakemiston saa poistaa ja perustaa uudelleen `init`-komennolla
vain, kun olet tarkistanut, ettei siinä ole oikeaa kirjanpitoa, esimerkiksi
kun se on [harjoituskuukauden](start/practice-month.md) kotihakemisto. Jos
siinä on oikean yrityksen kirjanpitoa, jätä se ennalleen ja kerro tilanteesta
projektin [issue-seurannassa](https://github.com/aggountant/aggountant/issues).

**Älä** muokkaa, poista tai perusta kotihakemistoa uudelleen saadaksesi
komennon toimimaan. Tietokannassa ovat sinetöidyt tositteet, annetut
ilmoitukset ja henkilötiedot, eikä niitä saa takaisin muualta kuin
varmuuskopiosta.

## Ilmoitus merkittiin tehdyksi, vaikka mitään ei lähetetty

**Mitä todennäköisesti tapahtui.** Ympäristömuuttuja `AGGOUNTANT_BROKER_SCRIPT`
on asetettuna. Se on tarkoitettu vain ohjelman testaukseen ja korvaa
Verohallinnon vastaukset etukäteen kirjoitetuilla. Silloin `file-vat` voi
merkitä kauden ilmoitetuksi, vaikka mitään ei lähetetty.

**Tarkista.** Pyydä agenttia tarkistamaan, onko muuttuja asetettuna. Komento
kertoo siitä myös itse: tulosteessa on kenttä `test_seam` (virheessäkin), ja
ilman `--json`-valitsinta virhevirtaan tulee varoitus, joka alkaa
`warning: AGGOUNTANT_BROKER_SCRIPT is set`.

**Tee näin.** Poista muuttuja ja
[tee ilmoitus OmaVerossa](tasks/file-vat-omavero.md). Kauden merkintä
ilmoitetuksi on pysyvä, joten kerro tilanteesta projektin
[issue-seurannassa](https://github.com/aggountant/aggountant/issues).

**Älä** tee oikeita ilmoituksia, kun muuttuja on asetettuna.

## Katso myös

- [Virhekoodit](reference/error-codes.md)
- [Mitä on valmista ja mitä ei](reference/status.md)
- [Viranomaisilmoitukset ja epävarma lopputulos](concepts/filings.md)
