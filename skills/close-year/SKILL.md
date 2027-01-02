---
name: close-year
description: >-
  Päätä tilikausi tilinpäätösajolla: kirjaa päättyneen vuoden poistot, jaksotukset
  ja oikaisut, käy käyttäjän kanssa läpi tase-erittelyt, liitetiedot ja laskelmat
  ja sinetöi tilikausi. Käytä, kun vuoden kuukaudet on suljettu ja tilinpäätöstä
  tehdään. Kuukauden sulku ja ALV-ilmoitus eivät kuulu tähän.
cli_version: "0.3.0"
schema_version: 1
---

# Tilikauden päättäminen

Lue ensin [SOUL.md](../aggountant-init/SOUL.md): rooli, kirjanpitokodin pelisäännöt,
mikä tässä työssä on pysyvää ja miten työkalua luetaan.

Tilinpäätösajo (`aggountant close-year`) tekee kaksi asiaa: se vie tilinpäätöksen
kirjaukset päättyneelle vuodelle, jonka kuukaudet on jo suljettu, ja sinetöi
tilikauden. Luonnoksen tilinpäätöksestä voi näyttää komennolla
`close-year document show`. Valmis allekirjoitettava tilinpäätösasiakirja
sanallisine liitetietoineen, hallituksen ehdotuksineen ja allekirjoituksineen,
kaupparekisteri-ilmoitus ja veroilmoitus tehdään toistaiseksi ohjelman
ulkopuolella. Hyvä lopputulos on sinetöity vuosi, jonka tuloslaskelma ja tase ovat
samat kuin siinä tilinpäätöksessä, jonka käyttäjä allekirjoittaa.

## Tilinpäätösluonnos

Kun tilikauden kuukaudet on suljettu ja tilinpäätösajon syöte on tiedossa, voit
näyttää omistajalle luonnoksen:

```sh
aggountant --json close-year document show --output <kansio>/luonnos-2026-1.html < tilinpaatos-2026.json
aggountant --json close-year document show --run-id cy-… --output <kansio>/luonnos-2026-2.html
```

Valitse kansio, josta voit antaa tiedoston omistajalle, ja jokaiselle luonnokselle uusi
nimi: olemassa olevaa tiedostoa ei korvata (`OUTPUT_EXISTS`). Älä käytä väliaikaiskansiota,
koska se voi näkyä vain sinulle ja tyhjenee. Tiedostossa on yhtiön luvut, joten älä laita
sitä yrityskodin versionhallintaan äläkä jaettuun kansioon. Ilman `--output`-valitsinta
luonnos tulostuu.

Anna tiedosto omistajalle ja käy sen numeroidut kohdat läpi hänen kanssaan. Omistajan
sanat ovat kentissä `points` ja `document.warnings[].text`. Samat asiat koodeineen,
tunnisteineen ja tilinumeroineen ovat sinua varten kentissä `blockers` ja
`warnings[].message`: kun kohta sanoo, että agentti kertoo tai selvittää, katso syy
niistä. `stable_keys` pysyy samana luonnoksesta toiseen, numero ei.

Luonnoksen `interview`-kohdat ovat kysymyksiä omistajalle. Hän lukee ne luonnoksesta
ja vastaa usein kaikkiin yhdellä viestillä, esimerkiksi "1 Esimerkki Oy …, 3 kyllä,
4 ei mikään". Muotoile vastaukset itse kenttien arvoiksi ja kysy tarkennusta vain,
kun vastaus ei riitä arvoon. Käytä omistajan sanoja ja päivättyä lähdettä; esimerkki,
hiljaisuus ja tilin nollasaldo eivät ole vastaus.
Suullinen vahvistus voi olla lähde: säilytä siitä tarvittava ote `evidence`-kentässä.
Älä lisää vastauksen tietoja lokeihin, julkisiin tiedostoihin, komentoriville tai gitiin.

Tallenna yksi vastaus kerrallaan komennolla `aggountant --json close-year document
update < vastaus.json`. Katso syöte `--help`-tekstistä. Tulkitse kaikki omistajan
lähettämän viestin numerot sen luonnoksen `points`-kohtien tunnisteiksi (`key`),
jonka hän näki. Älä tulkitse niitä uudelleen, kun numerointi muuttuu. Käytä joka
päivityksessä viimeksi näytetyn luonnoksen `year`, `revision` ja `binding` sekä
samaa `close`-syötettä tai `run_id`-tunnusta. Jos kysymyksen peruste muuttui,
varmista vastaus omistajalta uudestaan ennen päivitystä.
`answer.value` on alla kuvattu olio. Vahvistamattomalle kohdalle ei tehdä päivitystä.
Kun ei ole liitetietoa, käytä soveltuvaa selkeää kielteistä arvoa; liitetiedon
puuttuminen ei tarkoita kielteistä vastausta. Käytä `--dry-run` ennen kirjausta,
jos omistaja haluaa tarkistaa sanamuodon ennen tallennusta. Lue `notes[].text`
takaisin omistajalle, ja tee uusi luonnos. Korjaukselle annetaan `reason`, ja
`DOCUMENT_STALE` tarkoittaa, että on näytettävä uusi luonnos ennen päivitystä.

Kenttien nimet ja sallitut arvot ovat `close-year document update --help` -tekstissä.
Näissä kohdissa vastauksen tulkinta on sinun työtäsi:

- `special_cases`: `apply` luettelee vain ne tapaukset, jotka omistaja nimesi. Tunnisteet
  ovat kohdan `interview.items`-luettelossa. "Ei mitään näistä" on tyhjä luettelo.
  Nimetty tapaus avaa seuraavaan luonnokseen oman kysymyksensä, tai ohjelma kertoo,
  ettei se tue tapausta.
- `staff`: "Kyllä" kysymykseen, ettei työntekijöitä ollut, on `"0"` molemmille vuosille.
- `people`: nimeä kaikki, jotka ovat olleet tehtävässä tilikauden alun jälkeen. Anna
  `since` ja `until` vain vaihtuneille. Kysy yhtiöjärjestyksen vaatimuksesta vain, jos
  tilintarkastajaa ei ole.
- `commitments`: `collateral_given` on tosi, jos yhtiö on antanut vakuuden tai takauksen;
  erittely kysytään sitten omana kohtanaan. Kun kaikki on "ei", `payments` on tyhjä.
- `equity_movements`: selitä jokainen luettelon muutos. `opening_balance` tarkoittaa saldoa,
  jolla kirjanpito siirrettiin tähän ohjelmaan. Selvitä kirjanpidosta, mitä omistaja ei muista.
  Jos muutos on tapahtunut ennen kirjanpidon siirtoa, syy on kerrottava tavallisena
  muutoksena (esimerkiksi osinko tai sijoitus): ohjelma ei tiedä siirtoa edeltäneestä kaudesta
  muuta kuin nettomuutoksen. Jos samassa erässä oli sekä lisäyksiä että vähennyksiä, anna ne
  kohdassa `before_move`; niiden eron pitää täsmätä luettelossa näkyvään muutokseen.
- `opening_balances`: luettele sen tilikauden tositenumerot, jotka ovat avaavia saldoja
  toisesta järjestelmästä, myös uudelleen kirjattu avaus; tyhjä lista tarkoittaa, ettei
  avaavia saldoja ole. Kysymys tulee vain, jos kirjanpito ei itse kerro avausta
  (`opening_balance: true` tositteessa). Älä päättele avausta tositteen selitteestä.
- `maturity`: vahvista yhdellä vastauksella, että luonnoksen erääntymisluettelo on oikein; jos se ei ole, korjaa tilit tai anna puuttuva eräpäiväjako `maturity`-syötteessä ennen vahvistusta.
- `after_period`: vasta kun tilikausi on päättynyt; luonnos sanoo sen ennen vuoden loppua.
- `proposal`: varmista maksukyky ja jaon rajoitukset, ennen kuin merkitset osingon.
- `capital_loss`: ohjelma ei ilmoita mitään kaupparekisteriin. Hallitus tekee ilmoituksen itse.

Liitetiedon teksti (`text`) painetaan tilinpäätökseen sellaisenaan. Kirjoita omistajan
vastauksesta täysi virke, ja mainitse määrä ja aika, kun ne tiedetään.

Luonnos näyttää kaikki avoimet kaudet yhtenä kohtana (esimerkiksi `Kaudet 1–6/2026 ja
12/2026`). Ennen ensimmäistä tositetta olevat tyhjät kaudet kuuluvat aiempaan järjestelmään,
ja ne vain suljetaan komennolla `aggountant run start close-period --period <kausi>` ja
hyväksytään: ohjelma ei merkitse niitä suljetuiksi ilman sulkua, koska kauden tila on
kirjanpidon tila ja ALV-ilmoitusten perusta. Samat kaudet erottuvat ALV-varoituksessa
aiempaan järjestelmään kuuluvina, eikä niitä sanota ilmoittamatta jääneiksi.

Säilytä haastattelutiedosto osana yrityskodin
varmuuskopiota. Keskeneräisiä eräpäiväjakoja ei täytetä haastattelussa; ne annetaan ajon `maturity`-syötteessä.
Luonnos ei ole hyväksyntä eikä muuta kirjanpitoa tai ajoa. Päiväys ja
allekirjoitukset viimeistellään erikseen.

## Milloin vuosi sinetöidään

Sinetöityyn vuoteen ei pääse enää mitään: myöhemmin löytyvä kirjaus jää seuraavan
vuoden kirjanpitoon, ja kirjanpito ja allekirjoitettu tilinpäätös eroavat pysyvästi.
Luvut tulevat tilinpäätöksen tekijältä, joka on tilitoimisto, kirjanpitäjä tai
käyttäjä itse. Sovi hänen kanssaan hyödykkeet, jaksotukset ja oikaisut ennen ajon
käynnistämistä, ja vie ajo loppuun vasta, kun tekijän luvut ovat lopulliset. Kun
käyttäjä laatii tilinpäätöksen itse, ajon laskelmat ovat sen luvut, ja asiakirja
viimeistellään niistä ennen viimeistä hyväksyntää.

Odottamisella on hinta, joka kannattaa kertoa käyttäjälle: uuden vuoden
kuukausiraportit kieltäytyvät (`PERIOD_NOT_SEALED`), kunnes edellinen vuosi on
sinetöity, koska avoimen vuoden loppusaldot voivat vielä muuttua. Uuden vuoden
kirjaaminen, kuukausien sulku ja ALV-ilmoitukset jatkuvat sillä välin tavallisesti.
Raporttien takia vuotta ei kannata sinetöidä keskeneräisenä.

## Mitä ajolle annetaan

Vain ajon omat kirjaukset kohdistuvat päättyneelle vuodelle. Ajo kirjaa ne
seuraavan vuoden ensimmäiselle avoimelle kaudelle ja merkitsee ne päättyneen vuoden
kirjauksiksi, joten ne näkyvät oikean vuoden tuloksessa ja seuraava vuosi alkaa
saldoista, joissa ne ovat mukana. Tavallisena tositteena uudelle vuodelle kirjattu
poisto tai jaksotus jäisi uuden vuoden tulokseen. Siksi kaikki, mikä kuuluu
päättyneelle vuodelle, annetaan käynnistyksen syötteessä; kesken ajon sitä ei voi
täydentää.

Aja syöte ensin kuivana (`close-year start --dry-run`). Se ei luo ajoa eikä kirjaa
mitään, joten sen voi ajaa jo ennen kuin kuukaudet on suljettu ja niin monta kertaa
kuin tekijän kanssa sopiminen vaatii: se näyttää hyödykkeet, poistot, tuloslaskelman
ja taseen sellaisina kuin ne olisivat syötteen poistojen, jaksotusten ja oikaisujen
jälkeen (tulos ennen veroja, verot, tilikauden tulos ja taseen loppusumma) sekä sen,
mikä käynnistystä vielä estää. Jos tarvittava edellisen vuoden vertailu puuttuu
syötteestä, kuiva ajo näyttää silti muut esteet, varoitukset ja kuluvan vuoden
luonnoslaskelmat ilman vertailusaraketta, merkittyinä kentällä `comparison_missing`,
ja luettelee esteen `comparison-required` ja mitä siihen pitää antaa. Oikea
`close-year start` evää sellaisen syötteen yhä ennen ajon luomista, ja väärä annettu
vertailu evätään rivittäin myös kuivassa ajossa; laskelmia ilman vertailua ei voi
hyväksyä eikä sinetöidä. Näytä esikatselu tekijälle ja tarkista luvut ennen kuin
aloitat ajon; oikea ajo samoilla kirjoilla ja syötteellä antaa samat laskelmat. Kuiva
ajo näyttää myös huomautukset ja varoitukset: negatiivinen oma pääoma ja
ilmoittamattomat ALV-kaudet eivät estä sinetöintiä, mutta ne on syytä tarkistaa. Tilikausi täytyy olla päättynyt ennen kuin ajon voi aloittaa, ja samalle
vuodelle saa olla vain yksi avoin ajo: jos sellainen on, käynnistys evätään ja
viesti nimeää ajon ja sen jatkamisen tai hylkäämisen. Käynnistyskään ei vielä
kirjaa mitään, ja ajon, joka ei ole sinetöinyt mitään, voi hylätä jälkiä jättämättä.

**Edellisen vuoden vertailu.** Tuloslaskelma ja tase näyttävät jokaisen rivin ja
välisumman vieressä edellisen tilikauden luvun. Jos edellinen vuosi on sinetöity
aggountantissa, luvut tulevat kirjanpidosta eikä syötteeseen anneta
`comparison`-tietoa. Jos edellinen vuosi sinetöitiin vanhemmalla rivikaavalla,
vertailu lasketaan tileittäin nykyiselle kaavalle ja laskelmassa lukee, että se
on luokiteltu uudelleen; älä muokkaa aiemmin sinetöityjä laskelmia. Kun teet
ensimmäisen tilinpäätöksesi aggountantilla ja edellinen vuosi on ollut toisessa
ohjelmassa, anna edellisen vuoden hyväksytyn tilinpäätöksen rivit syötteen
`comparison`-kohdassa (`kind: "entered"`) nykyisin `row_id`-tunnuksin. Ohjelma
tarkistaa, että rivit summautuvat, tase täsmää avaaviin saldoihin kun
kirjanpidossa on aiempien vuosien toimintaa tai avaustosite on päivätty
suljettavalle tilikaudelle, ja tulos omaan pääomaan, ja kieltäytyy nimeämällä
rivin. "Siitä"-rivi ilman emoriviään tai emoriviään suurempana evätään. Jos
aiempia vuosia ei ole eikä avaustositetta ole tällä tilikaudella, rivi-, tase-
ja tulos-tarkistukset tehdään silti ja vertailuun merkitään, ettei sitä voitu
tarkistaa avaavia saldoja vasten. Jos edellinen vuosi on sinetöity
aggountantissa mutta sen lukuja ei voi esittää nykyisellä rivikaavalla, anna
sen hyväksytyt rivit `entered`-muodossa; kuiva ajo nimeää esteen
`comparison-required`, ja oikea ajo evää ilman niitä. Yrityksen ensimmäisellä tilikaudella
kerro nimenomaisesti `{"kind": "first_fiscal_year"}`; puuttuvaa
`comparison`-tietoa ei tulkita ensimmäiseksi tilikaudeksi. Kesken ensimmäisen
tilikauden tapahtuva järjestelmän vaihto on sallittua: jos avaavissa saldoissa
on aiemman vuoden tulos tai edellisten tilikausien voitto, kuiva ajo ja
hyväksynnät varoittavat koodilla `CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT` ja
nimeävät tilin (esimerkiksi `2250`) estämättä ajoa. Ensimmäisen tilikauden
edellisenä päivänä päivätty avaustosite varoittaa koodilla
`CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY`; jos aiemmalla tilikaudella on muutakin
kuin tämä avaus, ensimmäisen tilikauden ilmoitus evätään. Jos edellinen vuosi
oli eri pituinen, vertailussa näkyvät sen päivämäärät. Rivi, jota toinen vuosi
ei näytä, on siltä vuodelta nolla. Vertailu kuuluu hyväksyttäviin ja
sinetöitäviin laskelmiin: sen muutos vaatii uuden hyväksynnän.

**Tulovero.** Toisella tilikarttaversiolla ajo laskee yhteisöveron kirjanpidosta
muiden vuoden lopun kirjausten jälkeen ja ehdottaa verokirjauksen ensimmäiseen
hyväksyntään (`income_tax`-kenttä). Verokanta ja säännöt ovat vuosittain
lähdetietoineen: 20 % verovuodelle 2026 ja 18 % verovuodesta 2027 alkaen;
verovuosi on tilikauden päättymisen kalenterivuosi. Vuotta ilman vahvistettua
kantaa ei lasketa (`INCOME_TAX_RATE_UNCONFIRMED`). Karttatietoon merkityt
vähennyskelvottomat kulut ja edustuskulujen puolikas lisätään ja verovapaat
tuotot vähennetään. Yleisen tilin saldoa, joka voi sisältää tällaisia eriä,
ohjelma kysyy tilin nimellä kerran: anna summa ja perustelu
`income_tax.differences`-kohdassa tilin numerolla. Anna samassa kohdassa myös
kirjanpidon ulkopuoliset verovapaat tuotot, yleisen tilin vähennyskelvottomat
erät ja verotuksen poistoero perusteluineen. Aiempien vuosien vahvistetut
tappiot annetaan vuosineen ja summineen (`income_tax.losses`); jokaiselta
tappiovuodelta vaaditaan `ownership_change`-vastaus (`none`, `forfeited` tai
`permission_granted`), eikä ohjelma päätä tappioiden menettämistä. Tappiovuodelta
vero on nolla ja siirrettävä tappio näytetään. Pyöristys senttiin puolikkaat
ylöspäin on nimetty oletus, koska lakia ei ole. Ennakot luetaan tililtä `8900`
ja ehdotettu kirjaus käyttää tilejä `2761` (velka) tai `1751` (saaminen); käsin
kirjattua verotusta ohjelma ei kirjaa toiseen kertaan vaan vertaa ja raportoi
erotuksen. Ensimmäisellä tilikarttaversiolla tai valitsemalla
`{"mode":"not_computed"}` voit antaa veron oikaisuna (`corrections`); laskelmat
sanovat silloin, ettei ohjelma laskenut veroa. Ohjelma ei ratkaise
konserniavustusta, koriperusteista tuloa, osakkeiden omistajayhteisön
verovapautta eikä tee veroilmoitusta.

**Poistot.** Ohjelma laskee poiston itse hyödykeluokan enimmäisprosentilla ja
pyöristää sen alaspäin senttiin, eikä määrää voi antaa. Tasapoiston viimeinen
suunnitelmavuosi ottaa senttijäännöksen, jotta hyödyke tulee kokonaan
poistetuksi. Sinetöity vuosi tallentaa
hyödykkeet ja niiden menojäännöksen vuoden lopussa, ja seuraavan vuoden ajo jatkaa
niistä itse. Syötteeseen kuuluvat siksi vain uudet hankinnat ja pois lähteneet
hyödykkeet (`removed_assets`). Rekisterin pitää täsmätä poistokelpoisten hyödykkeiden tilien
saldoihin (maa-alueet, ennakkomaksut, sijoitukset ja pysyvien vastaavien
saamiset `12xx` eivät kuulu siihen, eikä niitä anneta `assets`-luettelossa); jos ajo kieltäytyy esteellä `asset-register-mismatch`, viesti antaa
tilit, kirjanpidon saldon, rekisterin arvon ja erotuksen. Tarkista silloin, että
myynnit ja romutukset on kirjattu ja nimetty `removed_assets`-luettelossa ja että
kaikki kirjanpidon hyödykkeet ovat rekisterissä. Rekisterin ulkopuolisilla
hyödyketileillä (maa-alueet ja ennakkomaksut, sijoitukset ja pysyvien vastaavien
saamiset) olevista saldoista tulee varoitus `CLOSE_YEAR_ASSET_OUTSIDE_REGISTER`. Käsin annettu menojäännös voi olla
väärä lähinnä yhdessä kohdassa: ensimmäisessä tilinpäätöksessä, jonka koti tekee,
koska silloin rekisteriä ei vielä ole ja jokainen hyödyke annetaan menojäännöksineen
käsin. Ota luvut edellisestä allekirjoitetusta tilinpäätöksestä ja näytä ne
käyttäjälle kuivan ajon tuloksesta ennen käynnistystä, sillä sinetöinnin jälkeen ne
ovat seuraavien vuosien poistojen pohja.

Jos yritys poistaa hyödykkeen itse (vähemmän kuin enimmäismäärän, muulla
suunnitelmalla tai ei lainkaan), anna poisto oikaisuna ja hyödyke kohdassa `assets`
ilman kenttää `asset_class` ja kentän `book_value_end` kanssa: se on hyödykkeen
menojäännös vuoden lopussa oikaisun jälkeen. Hyödyke, jota ei poisteta lainkaan,
voi jättää `expense_account`- ja `accumulated_account`-kentät pois; muuten ne
tarvitaan, ja niiden puuttuessa ajo kieltäytyy koodilla
`ASSET_DEPRECIATION_ACCOUNTS_REQUIRED`. Rekisteri pitää hyödykkeen siinä
arvossa eikä laske sille mitään myöhemminkään; seuraavana vuonna se annetaan samoin
tiedoin ja uuden `book_value_end`-arvon kanssa, ja laskettuun poistoon palataan
merkitsemällä se pois lähteneeksi ja antamalla se uudelleen luokan kanssa.
Siirtyneelle luokattomalle hyödykkeelle, jolle ei kirjata poistoa, ajo antaa
varoituksen `CLOSE_YEAR_ASSET_NOT_DEPRECIATED`. Sama
koskee tilikautta, joka ei ole 12 kuukautta (lyhyempi tai pidempi); edelliseltä
vuodelta luokan kanssa siirtynyt hyödyke merkitään silloin lisäksi pois
lähteneeksi ja annetaan uudelleen ilman luokkaa ja `book_value_end`-arvon kanssa.
Pois jätetty hyödyke tai arvo, jota kirjanpito ei näytä, pysäyttää ajon esteellä
`asset-register-mismatch`. Myyntiä tai romutusta ajo ei kirjaa: kirjaa se tavallisena tositteena
sille kuukaudelle, jona se tapahtui, ja merkitse hyödyke pois lähteneeksi.

**Jaksotukset.** Ajo ei pura jaksotusta seuraavana vuonna. Jaksotettu lasku tai
maksu kirjataan uudella vuodella jaksotustiliä vasten, ei uudelleen kuluksi.
Tilinpäätös tehdään kuukausia vuodenvaihteen jälkeen, joten lasku on usein jo
ehditty kirjata uuden vuoden kuluksi: tarkista se ennen käynnistystä ja korjaa
uuden vuoden kirjaus, muuten sama meno on kuluna kahtena vuonna. Kirjaa vielä
purkua odottavat jaksotukset kodin `TODO.md`-tiedostoon, kun ne on sinetöity.

**Matkaennakot.** Vain jos yhtiö on kirjannut matkaennakoita (tositteen selite
viittaa ennakkoon tai yhtiön tiedot kertovat niistä): selitä ennakot tilin
`1730` saldosta tase-erittelyä varten henkilöittäin. Muuten tilillä ei ole
ennakoita, eikä niistä puhuta eikä kysytä. Jos osakkaan
matkaennakko jäi avoimeksi kalenterivuoden lopussa, kerro se käyttäjälle: tehty
matka tilitetään kululaskulla heti, ja käyttämätön ennakko palautetaan.
Kirjaukset ovat `capture-receipt`-skillin matkaennakko-ohjeessa.

**Oikaisut.** Oikaisu on tekijän antama vienti, jota ohjelma ei laske: uudelleenluokittelu,
kuukausilta löytynyt virhe tai itse laskettu poisto. Jokainen oikaisu sinetöidään
erikseen komennolla `close-year seal-correction` ennen ensimmäistä hyväksyntää. Se on
sinetöinti, joten näytä oikaisu käyttäjälle ja pyydä hyväksyntä ennen komentoa.

## Mitä käyttäjä päättää missäkin vaiheessa

Ajo pysähtyy neljästi. Jokaisen `close-year`-komennon `message` nimeää avoimen
vaiheen ja kertoo, mitä sen hyväksyntä sinetöi, ja `next_command` on seuraava
komento. `close-year show` näyttää avoimen vaiheen sisällön juuri sellaisena kuin
hyväksyntä sen sitoo; näytä se käyttäjälle, älä omaa yhteenvetoasi muistista.

1. **Oikaisukirjaukset** (`ApproveAdjustments`). Ovatko nämä vuoden poistot ja
   jaksotukset, oikeilla tileillä ja summilla, ja onko jokainen oikaisu mukana.
2. **Tase-erittelyt** (`ApproveTaseErittelyt`). Vastaako jokaisen tasetilin
   loppusaldo todellisuutta: pankkitili tiliotetta tilikauden viimeisenä päivänä,
   saamiset ja velat oikeita avoimia eriä, ALV-velka ilmoitettua. Ajo ei tarkista,
   että vuoden ALV-ilmoitukset on annettu: katso se itse (`file-vat status`), ja
   puuttuva ilmoitus annetaan ennen kuin vuosi sinetöidään. Tässä kuukausien aikana huomaamatta
   jääneet virheet tulevat näkyviin, ja käyttäjä tietää saldoista sen, mitä
   aineistosta ei näe.
3. **Liitetiedot** (`ApproveLiitetiedot`). Sisältönä ovat vain ohjelman laskemien
   poistojen menetelmät ja prosentit; oikaisuna annettu tai peruttu poisto ei
   näy niissä, ja
   sanalliset liitetiedot tehdään muualla. Käyttäjä vahvistaa, että näytetty ei ole
   ristiriidassa tilinpäätösasiakirjan kanssa.
4. **Laskelmat** (`ApproveStatements`). Vertaa tuloslaskelmaa ja tasetta tekijän
   tilinpäätökseen ennen kuin pyydät hyväksyntää. Erilainen rivijako tai pyöristys
   ei haittaa, kunhan ero on selitetty; selittämätön ero selvitetään ensin.
   Uudet laskelmat käyttävät PMA:n (1753/2015, Finlex) liitteitä I ja V.
   `presentation.parent` kertoo alarivin ryhmän ja `presentation.subtotal`
   tunnistaa summan: älä laske ryhmäriviä uudelleen mukaan sen alarivien
   kanssa. Tarkista erityisesti liikevoitto, tulos ennen tilinpäätössiirtoja
   ja veroja, tilikauden tulos sekä taseen eritelty oma pääoma. `long_term` ja
   `short_term` ovat osuuksia rivistä, eivät lisättäviä eriä. Lyhennetyn
   mikroesityksen rivit tunnistaa kentästä `presentation.micro`; hyväksyntä
   koskee silti ohjelman antamaa koko laskelmaa. Poikkeavan suuntainen saldo
   (esim. ALV-saaminen velkatilillä tai pankkitilin ylitys) voi olla taseen
   toisella puolella. `STATEMENTS_MATURITY_ASSUMED_CURRENT` nimeää esikatselussa
   ja laskelmissa vuoden kuluessa erääntyvinä esitetyt saldot (`accounts`) ja
   pitkäaikaisina esitetyt saldot (`long_term_accounts`). Sijoitukset `1800` ja
   `1810` eivät ole saamisia. Tarkista eräpäivät ennen hyväksyntää; kirjaa
   lyhytaikaisen erän myöhemmin erääntyvä osa saman luonteiselle
   pitkäaikaiselle tilille ja pitkäaikaisen erän vuoden kuluessa erääntyvä
   lyhennys lyhytaikaiselle tilille. Pitkäaikaisille myyntisaamisille on oma
   tili `1701`, lainasaamisille `1711`, saaduille ennakoille `2522` ja
   ostoveloille `2523`, ja pitkäaikaisille saamisille omistusyhteys- ja
   konserniyhtiöiltä `1721`, `1723` ja `1240`. Kun tilikartassa on riville oma
   pitkäaikainen tili, tilit ilmaisevat jaon eikä luonnos kysy jakoa; jos koko
   saldo on lyhytaikaisella tilillä, luonnoksen erääntymisluettelo ja huomautus
   kertovat tarkistamaan eräpäivät ja siirtämään pitkäaikaisen osuuden omalle
   tililleen. Kun tili ei pysty ilmaisemaan jakoa, esimerkiksi ensimmäisessä
   tilikartassa tai rivillä, jolta pitkäaikainen tili puuttuu, anna päivätty peruste
   `maturity`-syötteessä (versio 1, `period` `current` tai `entered`, `row_id`,
   `long_term` ja `source`); nolla `0.00` vahvistaa koko saldon lyhytaikaiseksi.
   Älä anna aikataulua jaolle, jonka tilit jo ilmaisevat. Jos vanhassa
   sinetöidyssä vuodessa ei ole täydennystä riville, jonka tilikartta ei pysty
   ilmaisemaan jakoa, anna sen `entered`-rivi; edellisen vuoden tilien jo
   ilmaisemaa jakoa ei saa ohittaa. Anna
   tekijän vahvistaa luonnoksen erääntymisluettelo `maturity`-vastauksella
   (`confirmed: true`). Jos ajo antaa
   `STATEMENTS`-virheen eikä tilille löydy perusteltua riviä, selvitä kirjauksen
   luonne tekijän kanssa. Yleiset tilit `4100` (varaston muutos), `8010`
   (osinkotuotot) ja `6100` (arvonalentumiset) evätään edelleen, ja evätessään
   ajo nimeää tilin, jota erään tulee käyttää: varaston muutos aineista ja
   tavaroista `4110`, valmiista ja keskeneräisistä tuotteista `4200`, valmistus
   omaan käyttöön `4300`, pysyvien vastaavien hyödykkeiden arvonalentumiset
   `6110`, vaihtuvien vastaavien poikkeukselliset arvonalentumiset `6120`,
   sijoitusten ja rahoitusarvopaperien arvonalentumiset `8360`/`8370`, muut
   rahoitustuotot kuten vaihtuvien vastaavien sijoitusten osingot `8001`, ja
   tuotot muista pysyvien vastaavien sijoituksista `8040` (omistusyhteysyritykset
   `8020`, saman konsernin yritykset `8030`, konsernin osuudet muista
   sijoituksista `8041`); konsernin sisäiset korot ovat `8050`/`8320`,
   konserniavustus `8840`, ja konsernisaamiset ja -velat `1240`,
   `1722`/`1723`, `2521`/`2731`. Korjaa kirjaus oikealle luonnetta osoittavalle
   tilille oikaisutositteella, tai sovi erillisestä esittämisestä tekijän kanssa. Myös
   saldo, joka on väärällä puolella eikä sille ole toisella puolella oikeaa
   riviä, evätään; korjaa se oikealle tilille ja puolelle oikaisutositteella.
   Älä korjaa lukua muuttamalla laskelmaa tai edellisen vuoden sinetöityä aineistoa.
   Tarkista myös edellisen vuoden vertailu jokaiselta riviltä ja välisummalta;
   ensimmäisen tilinpäätöksen vertailurivit tulevat tekijän hyväksymistä
   tilinpäätöksestä, ja `STATEMENTS`-virhe nimeää rivin, jos ne eivät täsmää
   avaaviin saldoihin, summiin tai omaan pääomaan.

## Hylkäys ei peru sinetöityä

Vaiheen hylkääminen päättää ajon, mutta sen jo sinetöimät tositteet jäävät
kirjanpitoon. Kun vaiheessa löytyy virhe, hylkää vaihe ja käynnistä uusi ajo.
Sinetöimättömän kohdan korjaat suoraan syötteeseen. Jo sinetöity kohta annetaan
uudelle ajolle samalla tunnisteella, samoilla tileillä ja samalla summalla, koska
ohjelma tunnistaa tositteen tunnisteesta ja käyttää sen alkuperäistä kirjauspäivää,
vaikka seuraavan vuoden ensimmäinen kausi olisi jo suljettu; jos se oli väärin, se
perutaan uudella vastaoikaisulla eikä jätetä pois. Väärän poiston kohdalla anna sama
hyödyke samoin luvuin, vastaoikaisu ja oikea poisto oikaisuina sekä hyödykkeelle
`book_value_end`, eli menojäännös, johon oikaisut sen jättävät. Jos sinetöity
poisto laskettiin virheellisestä, liian pienestä avaavasta menojäännöksestä,
anna vanha hyödyke ennallaan `book_value_end`-arvolla 0.00 ja peru sen tosite,
ja anna oikea hyödyke uudella `asset_id`-tunnisteella oikein luvuin. Jo
sinetöidyn kirjauksen summan tai tietojen muuttaminen evätään koodilla
`CLOSE_YEAR_ADJUSTMENT_CHANGED`: anna erotus uutena jaksotuksena tai
oikaisuna, ja poiston kohdalla peru se, kirjaa oikea määrä oikaisuina ja anna
hyödykkeen `book_value_end`. Säilytä siksi käynnistyksen
syöte. Ohjelma nimeää kirjaukset, joita uusi ajo ei kata, ja kieltäytyy näyttämästä
ja hyväksymästä vaihetta, jos kirjanpito on muuttunut sen avautumisen jälkeen.

Keskeytynyt ajo on eri asia: sitä ei hylätä eikä aloiteta alusta, vaan jatketaan
komennolla `close-year resume`. Jatkaminen ei ole lukemista, sillä se vie loppuun
sen, minkä käyttäjä ehti hyväksyä, myös tilikauden sinetöinnin.

Tästä seuraa työjärjestys: käy tase-erittelyjen kysymykset käyttäjän ja tekijän
kanssa läpi jo ennen käynnistystä viimeisen kuukauden raportista, jotta virheet
ehtivät ensimmäisen ajon oikaisuiksi.

## Sinetöinnin jälkeen

Ajo kirjoittaa hyväksytyt laskelmat, tase-erittelyt ja liitetiedot kotiin
hakemistoon `archive/<vuosi>/`. Jos kirjoitus epäonnistui, `message` kertoo sen ja
`next_command` on `close-year resume`, joka kirjoittaa arkiston uudelleen;
kirjanpito ja sinetöity vuosi ovat joka tapauksessa oikein. Anna tiedostot
tekijälle, jos hän tarvitsee ne, ja commitoi koti. Jos tekijä sinetöinnin jälkeen vielä muuttaa lukujaan, kerro
käyttäjälle, että muutos voidaan kirjata vain seuraavalle vuodelle.
