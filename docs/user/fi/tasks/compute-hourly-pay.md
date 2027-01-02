# Laske tunti- tai viikkopalkka

`payroll compute` laskee yhden Suomessa TyEL-vakuutetun työntekijän
rahapalkan. Komento ei tallenna laskelmaa eikä sinetöi tositteita, maksa
palkkaa tai lähetä ilmoituksia Tulorekisteriin.

## Ennen kuin aloitat

- Varmista sovittu palkka ja sopimuksen mukainen palkkapäivä. Varmista
  tuntipalkasta myös tunnit, tuntihinta ja mahdollinen sunnuntai- tai
  pyhätyökorotus. Komento ei ratkaise, mikä korotus kuuluu maksaa.
- Hanki maksuvuoden verokortti ja saman maksajan siihen jo laskema kertymä.
  Jos korttia ei ole, varmista, ettei edellisen vuoden prosenttia pidä käyttää,
  ennen kuin valitset kortittomuuden (60 %).
- Tarkista vakuuttajalta vakuutuskohtainen TyEL-kokonaisprosentti, älä käytä
  keskiarvoa. Varmista tapaturmavakuutuksen kattavuus ja prosentti, arvioi
  työnantajan työttömyysvakuutusmaksun alainen vuotuinen palkkasumma ja tarkista,
  saavuttavatko työntekijän vuositulot päivärahamaksun tulorajan.
  Päivärahamaksua ei vähennetä nettopalkasta uudelleen.

## Kun palkka on sovittu viikolta

Käytä viikkoriviä, kun palkka on sovittu viikolta, vaikka se maksettaisiin
kerran kuussa. Älä muunna viikkopalkkaa tuntipalkaksi. Anna täysien viikkojen
määrä kentässä `weeks` ilman etunollia ja viikkopalkka kentässä `weekly_eur`.
Vajaalle viikolle palkka lasketaan kaavalla viikkopalkka × tehdyt tunnit ÷
viikon sovitut tunnit: anna tehdyt tunnit kentässä `hours` ja jakaja kentässä
`agreed_hours`. Jakaja on tavallisesti juuri sen viikon sovitut tunnit; jos
työsopimus tai sen soveltaminen määrää osaviikolle toisen jakajan, anna se
jakaja kenttään `agreed_hours`. Ohjelma ei päätä sovittuja tunteja.

Anna `hours`-kenttään kaikki tunnit, joista viikkopalkka maksetaan. Myös
palkallinen poissaolo, kuten keskellä viikkoa oleva juhlapäivä, palkallinen
sairausloma ja vuosiloma, merkitään tunteihin, koska viikkopalkka maksetaan
siltäkin ajalta. Jos annat vain todella tehdyt tunnit, palkka alimaksaa ilman
varoitusta. Esimerkiksi Esimerkki Oy voi korvata komennon ohjeen esimerkin
`lines`-kentän tällä:

```json
[{"weeks":"3","weekly_eur":"500.00","partial_weeks":[{"hours":"10","agreed_hours":"37.5"}]}]
```

Aseta `earnings_start` ja `earnings_end` kattamaan työ, josta palkka maksetaan.
Ilmoita vain yhden ansaintakuukauden viikot. Viikko on täysi, jos kaikki sen
sovitut tunnit, myös palkallinen poissaolo, kohdistuvat kuukauteen, vaikka
vapaapäivä osuisi toiseen kuukauteen. Jos viikon sovitut tunnit, myös
palkallinen poissaolo, kohdistuvat kahteen kuukauteen, viikko merkitään
vajaaksi viikoksi kumpaankin kuukauteen sen kuukauden tunneilla
(poissaolotunnit sen kuukauden mukaan, johon poissaolopäivät osuvat); se ei ole
täysi viikko kummassakaan kuussa. Jos täysiä viikkoja ei ole, anna
`"weeks":"0"`. Jos vajaita viikkoja ei ole, jätä `partial_weeks` pois. Jos
maksat saman viikon kahdessa kuussa, vertaa osien summaa sovittuun
viikkopalkkaan ennen maksua. Eri kuukausina pyöristettyjen osien summa voi
erota viikkopalkasta sentillä. Viikkoja voi olla enintään niin
monta kuin ansaintajakso koskettaa maanantaista sunnuntaihin laskettuja
kalenteriviikkoja: joulukuussa 2026 viisi. Yhden päivän jaksolla ei voi olla
täyttä viikkoa. Tuloksessa näkyvät 1 500,00 € kolmelta täydeltä viikolta ja 133,33 €
vajaalta viikolta sovittuine hintoineen ja tunteineen, tulolajilla 201. Voit
laskea samassa erässä myös tuntipalkkaa omilla riveillään. Viikkorivi ei laske
sunnuntai- tai pyhätyökorotuksia eikä ylityötä. Jos niitä pitää maksaa,
laske ne palkanlaskennassa sovitulla perusteella.

## Laske, tarkista ja hoida maksut ja ilmoitukset

```sh
aggountant payroll compute --help
aggountant --json chart list
aggountant --json payroll compute < hourly-pay.json
```

Käytä ohjeen JSON-esimerkkiä syötteen mallina, älä vakuutus- tai tiliohjeena.
Varmista ennen `only_payment_in_month`-valintaa, että tämä on työnantajan ainoa
palkanmaksu kuussa. Valitse kulu- ja velkatilit käytössä olevasta tilikartasta
ja tarkista tuloksen tilinumerot ja -nimet. Käytä työntekijästä
peitenimeä ja erästä yksilöllistä tunnistetta, joka ei sisällä henkilötietoja.
Älä lisää henkilötunnusta tai tilinumeroa. Säilytä syöte ja tuloste suojatussa
palkka-aineistossa, ei gitissä eikä jaetuissa lokeissa.

Päätä nyt, antaako aggountant palkkatietoilmoituksen. Jos antaa, lisää
syötteeseen `report_employee_id` ennen laskemista: kohdassa 2 sinetöitävään
maksutositteeseen tulee silloin tarkiste, joka sitoo ilmoituksen siihen.
Ilman sitä sinetöityä maksua aggountant ei voi jälkikäteen ilmoittaa, vaan sen
ilmoitus annetaan asiointipalvelussa. Tunnisteen pitää jo nimetä yrityskodin
työntekijärekisterissä oleva työntekijä: `payroll compute` hylkää tuntemattoman
tunnisteen koodilla `EMPLOYEE_NOT_FOUND` ennen kuin mitään voi sinetöidä.
Lisää ensin työntekijä rekisteriin tai jätä tunniste pois ja ilmoita palkka
asiointipalvelussa. Jos syötteen `payslip.employee.name` poikkeaa rekisteriin
tallennetusta nimestä (kirjainkoko sekä alussa, lopussa ja useampaan kertaan
olleet välilyönnit jätetään huomiotta), laskenta varoittaa ja nimeää kentän
`payslip.employee.name` sekä näyttää tallennetun nimen. Tarkista varoitus ennen
sinetöintiä: muuttunut tai lyhennetty nimi voi olla oikea, mutta sinetöidyn
maksutositteen tunnistetta ei voi korjata jälkikäteen. Katso
[Anna palkkatietoilmoitus](#anna-palkkatietoilmoitus).

Tuloksessa näkyvät palkkarivit, vähennykset, nettopalkka, ennakonpidätyksen
osat ja jäljellä oleva verokortin tuloraja. Anna työntekijän saman työnantajan
aiemmat **maksuvuoden** kertymät, niin saat laskelmalle päivitetyt kertymät.
Anna nollat vain, jos ne on varmistettu. Ilman syötettä vuosikertymää ei näytetä.
Verokortin kertymä on eri asia: anna muutosverokortille siihen lasketut tulot,
ei koko vuoden tuloja.

1. Tarkista laskelma, maksa nettopalkka palkkapäivään mennessä ja anna työntekijälle
   palkkalaskelma. Jos haluat ohjelman laatiman palkkalaskelman, lisää komentoon
   `--payslip` ja anna työnantajan ja työntekijän tiedot
   [Palkkalaskelma työntekijälle](#palkkalaskelma-työntekijälle) -osion mukaan.
   Jos toteutunut maksupäivä muuttuu, laske uudelleen.
2. Tarkista jokainen JSON-tuloksen `calculation.voucher_proposals`-kohta.
   Syötä vain `{draft, natural_key}` komennolle `voucher validate` ja
   hyväksymisen jälkeen komennolle `voucher seal`. Tilikauden vaihtuessa
   maksutosite nimeää tarvitsemansa jaksotuksen kentässä
   `requires_accrual_natural_key`. Jos saat molemmat ehdotukset, sinetöi ensin
   jaksotus. Jos se hylätään, älä sinetöi maksutositetta. Jos vastaava jaksotus
   on jo sinetöity, ohjelma ehdottaa vain maksutositetta.

   Jos tuloksessa on `calculation.voucher_blocker`, saat palkkasummat mutta et
   tositteita. Jos jaksotuskausi on suljettu eikä jaksotusta ole kirjattu,
   maksu ei voi purkaa sitä. Kirjanpitäjä ratkaisee, miten kulu kirjataan.
   Jos sinetöity jaksotus poikkeaa laskelmasta, selvitä ero kirjanpitäjän
   kanssa ennen maksun kirjaamista. Älä muuta tai kahdenna sinetöityä tositetta.
   Sama koskee tilannetta, jossa maksupäivä siirtyy jaksotuksen tilikaudelle.
   Jos jaksotusta on korjattu tai se on purettu erillisellä tositteella,
   tarkista myös nämä kirjaukset ennen maksutositteen hyväksymistä.
   Jos maksukausi on suljettu, selvitä, miten maksu kirjataan. Nämä ovat
   kirjauksen esteitä, eivät syitä lykätä palkanmaksua. Jos tapaturmavakuutuksen
   prosenttia ei tiedetä, laskelma ei myöskään näytä työnantajan kokonaiskulua.

   Jaksotus ei sisällä lomavelkaa; selvitä se erikseen. Täsmäytä pankkimaksu
   nettopalkkavelkaan. Älä kirjaa palkkakulua uudelleen.
3. Anna palkkatietoilmoitus Tulorekisteriin viiden kalenteripäivän kuluessa
   maksusta ja työnantajan erillisilmoitus seuraavan kuukauden viidenteen
   päivään mennessä. Vapaapäivälle osuva määräpäivä siirtyy seuraavaan
   arkipäivään. [Anna palkkatietoilmoitus alla](#anna-palkkatietoilmoitus) ja
   [tee kuukauden erillisilmoitus](file-employer-report.md). Jos työnantaja on
   työnantajarekisterissä eikä ansaintakuussa ollut maksuja, tarkista myös sen
   kuukauden erillisilmoitus.
4. Tarkista summa ja viite OmaVerosta ja maksa ennakonpidätys ja työnantajan
   sairausvakuutusmaksu kuukausiverokaudella seuraavan kuun 12. päivään mennessä.
   Maksa TyEL-, työttömyys- ja tapaturmavakuutukset laskujen eräpäivinä.
   Vertaa laskuja arvioituihin velkoihin ja kirjaa erot. Komento siirtää
   vapaapäivälle osuvat lakisääteiset määräpäivät, mutta ei laske vakuutuslaskujen
   eräpäiviä.

## Palkkalaskelma työntekijälle

`payroll compute --payslip` kirjoittaa työntekijän palkkalaskelman samasta
laskelmasta, josta tositteet ehdotetaan. Palkkalaskelma on yksi itsenäinen
HTML-tiedosto Maksu-muodossa: nettopalkka ja sen päivä ensin, jokainen vähennys
selitettynä sanoin ja vuoden kertymä mukana. Ohjelma ei lähetä tiedostoa; annat
sen työntekijälle itse.

Lisää syötteen `payslip`-osaan työnantajan nimi, osoite ja eläkevakuuttaja sekä
työntekijän nimi, työntekijänumero ja työsuhteen alkupäivä (ja loppupäivä, jos
työsuhde on päättynyt). Y-tunnus ja kysymysten yhteystieto luetaan kodin
profiileista (`.aggountant/tulorekisteri.json` ja `vero-filing.json`), jos niitä
ei anneta; älä anna niitä uudelleen, jos koti jo tietää ne. Anna
`year_totals_before` ja `daily_allowance_applies`, sillä palkkalaskelma näyttää
vuoden kertymän ja kertoo, sisältyykö ennakonpidätykseen päivärahamaksu.
Puuttuva tieto hylätään sen kentän nimellä. Älä anna henkilötunnusta äläkä
tilinumeroa: niitä ei hyväksytä eikä palkkalaskelmassa näytetä. Lomakorvaus on
edelleen tuetun laskennan ulkopuolella, joten sen palkkalaskelma hylätään
(`HOLIDAY_PAY_UNSUPPORTED`) eikä sitä arvioida.

Tiedosto kirjoitetaan yrityskodin kansioon `payslips/` nimellä
`<maksun viite>-<laskelman tunniste>.html`. Kansio on vain omistajan luettavissa
(0700) ja sen oma `.gitignore` pitää tiedostot poissa gitistä; tiedosto on vain
omistajan luettavissa (0600). Tunniste lasketaan laskelman sisällöstä ja lukee
sekä tiedostonimestä että laskelman jalustasta, joten korjattu palkka saa oman
palkkalaskelmansa samalla viitteellä eikä kirjoita vanhan päälle. Avaa tiedosto
selaimessa ja tulosta tai lähetä se työntekijälle itse; ohjelma ei lähetä mitään.

## Anna palkkatietoilmoitus

Jos aiot ilmoittaa aggountantilla, lisää laskelman syötteeseen ennen tositteiden
sinetöintiä `report_employee_id`: työntekijärekisterin tunniste, ei nimi tai
henkilötunnus. Tunnisteen pitää nimetä rekisteröity työntekijä; katso varoitus
ja hylkäys yltä. Maksutositteen kuvauksen loppuun tulee silloin `[cash-v1:…]`,
tarkiste tunnisteesta, maksupäivästä, palkkakaudesta ja ilmoituksen riveistä.
Siinä ei ole nimeä, henkilötunnusta eikä verokortin tietoja, mutta se, jolla on
kirjanpito ja joka tietää tai arvaa työntekijän tunnisteen, voi todeta maksun
kuuluvan tälle työntekijälle. Jos maksu on jo sinetöity ilman tunnistetta, älä
sinetöi sitä uudelleen: anna ilmoitus asiointipalvelussa. Käytä ilmoitukseen
samaa laskentasyötettä. Agentti tarkistaa, että
maksu täsmää sinetöityyn tositteeseen. Se ei kirjoita summia uudelleen.

Vahvista toteutunut maksupäivä ja että tuettu palkka on ainoa tähän ilmoitukseen
kuuluva suoritus työntekijälle kyseisenä päivänä. Anna Tulorekisterin
viisinumeroinen TK10-ammattiluokka, TyEL-laitoksen tunnus, järjestelynumero ja
ilmoituksen yhteyshenkilön tiedot. Tarvitset [Tulorekisteri-yhteyden](report-travel-allowances.md#ota-ilmoittaminen-käyttöön-kerran).
Jos tarvitaan muita vakuuttamistietoja (esimerkiksi useasta
tapaturmavakuutuksesta), käytä asiointipalvelua.

Tarkista maksupäivä, palkkakausi, vakuutustiedot ja tulolajit esikatselusta.
Rahapalkan esikatselu näyttää työntekijän tallennetun nimen työntekijätunnisteen
vieressä: tarkista, että kyse on oikeasta henkilöstä. Nimi luetaan
työntekijärekisteristä, kun esikatselu tai korjauksen esikatselu näytetään; sitä
ei kirjoiteta kirjanpitoon, ajotilaan eikä ilmoitukseen. Myös korvaavan ja
mitätöivän ilmoituksen esikatselu näyttää nimen samalla tavalla. Hyväksy vasta
sitten lähetys. Jos vastaus katoaa, agentti tarkistaa tilan; ilmoitusta ei
lähetetä uudelleen. Asiointipalvelu on vaihtoehto, mutta älä anna samaa
ilmoitusta molempia reittejä pitkin. Jos käytät asiointipalvelua, ota
laskelmasta summat ja tulolajit ja lisää tunniste- ja vakuutustiedot siellä.

<details>
<summary>Komennot, joita agentti käyttää</summary>

```sh
aggountant --json file-wage preview --cash --timestamp <aikaleima> < cash.json
aggountant --json file-wage start --cash --timestamp <sama-aikaleima> < cash.json
aggountant --json file-wage approve <ajo> --record-hash-file <hash-tiedosto>
```

Syötteen kentät ovat `file-wage preview --help` -ohjeessa. Tarkista
ammattiluokka ja eläketiedot esikatselusta ennen `start`-komentoa: avattua
ilmoitusta ei voi muuttaa, sen voi vain lähettää ja korjata sen jälkeen. Suojaa laskentasyöte
ja hyväksyntätiedosto, äläkä tallenna niitä gitiin tai lokiin. Ohjelma lukee
henkilötunnuksen työntekijärekisteristä. Jos jo annetun ilmoituksen summa on
väärä, korjaa ensin kirjanpito: sinetöi vastakirjaus kuvauksella `Reverse wage
payment voucher #N`, jossa `N` on vanhan maksutositteen numero, ja sitten uusi
maksutosite, joka on laskettu uudella `pay_reference`-tunnisteella.
Vastakirjauksessa ovat vanhan tositteen tilit ja summat puolet vaihdettuina
eikä mitään muuta; tällä kuvauksella sinetöity tosite, joka poikkeaa tästä,
pysäyttää ilmoituksen ja kuukauden erillisilmoituksen
(`CASH_WAGE_VOUCHER_MISMATCH`, `MONTH_INCOMPLETE`). Jos vanha erä tarvitsi jaksotuksen, sovita myös se kirjanpitäjän
kanssa (jaksotuksen vastakirjauksen kuvaus `Reverse wage accrual voucher #N`).
Jos tositteita ei voi korjata näin, pyydä kirjanpitäjän apua ja käytä
asiointipalvelua. Syötä maksun vastakirjauksen numero `reversal_voucher`-kenttään.
Käytä sitten `file-wage correction` -komennon korvausta (`--action replace
--cash`). Jos maksupäivä, palkkakausi, tulonsaaja tai TyEL-tiedot muuttuvat,
mitätöi ilmoitus ja odota vahvistusta ennen uuden antamista. Uuden syötteen
`after_cancellation` viittaa mitätöidyn ilmoituksen ajoon. Tarkista myös
kuukauden erillisilmoitus korjauksen jälkeen.
</details>

## Tuetut tilanteet

Maksupäivä vuonna 2026 tai 2027, yksi ansaintakuukausi, rahapalkka vähintään
100 €, ikä 19–62 vuotta ansainnasta maksuun, tavallinen suomalainen TyEL-vakuutus
ja ennakonpidätys. Jos työnantaja maksaa kuussa useita palkkoja, anna
`report_employee_id` ja jätä `only_payment_in_month` epätodeksi. Tällöin
laskelman työnantajan sairausvakuutusmaksu ja verojen maksu ovat eräkohtaisia
arvioita. Täsmäytä pyöristysero kirjanpitoon kuukauden erillisilmoituksesta.
Arvioidun vuotuisen palkkasumman pitää ylittää työttömyysvakuutuksen maksuvelvollisuuden alaraja,
mutta pysyä alemmassa maksuluokassa. Hoida muut tilanteet palkanlaskentapalvelussa
(esimerkiksi edellisen vuoden veroprosentti, puuttuva verokortin kertymä, YEL,
osaomistus, luontoisedut, ulosotto, lomakorvaus ja ryhmähenkivakuutus).
Vanha `run-payroll` ei laske uusia palkkoja.
