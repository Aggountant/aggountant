# Mitä on valmista ja mitä ei

aggountant on versiossa 0.2, ja sillä pidetään jo muutaman sellaisen
suomalaisen yrityksen kirjanpitoa, jolla ei ole tilitoimistoa. Ominaisuuksia
lisätään sitä mukaa kuin nämä yritykset kohtaavat uusia tilanteita, joten
tavallinen kuukausityö on hyvässä kunnossa ja harvinaisemmat tapaukset
täydentyvät vähitellen. Komennot ja tiedostomuodot voivat vielä muuttua
versioiden välillä.

Alla on aiheittain jokainen rajoitus: mikä ei toimi, miksi ja mitä teet sen
sijaan. Suluissa on rajoitusta seuraavan issuen tunniste. Issuet ovat projektin
[GitHub-repositoriossa](https://github.com/aggountant/aggountant) hakemistossa
`issues/`.

## Yleiskuva

Oikeaan kirjanpitoon ovat valmiita:

- tositteiden tallentaminen ja liitteiden arkistointi
- pankkitiliotteen tuonti (camt.053 ja camt.052)
- tavallisten ostokuittien kirjaaminen ALV-käsittelyineen
- kuukauden sulku
- kuukausiraportit
- ALV-ilmoitus suoraan Verohallinnolle tai käsin OmaVerossa
- verovapaiden matkakorvausten ilmoitus Tulorekisteriin
- työnantajan erillisilmoitus Tulorekisteriin kuukausilta, joilta ei maksettu
  palkkaa
- tilinpäätöksen kirjaukset ja tilikauden sinetöinti tilinpäätösajolla.

Ohjelmassa ovat myös palkka-ajo, aggountantin oma automaattinen kuittihaku ja
poikkeuksellisten kuittien konsultointi, mutta niitä ei vielä voi käyttää
oikeaan kirjanpitoon. Niistä kerrotaan alla.

## Asennus

aggountant toimii macOS:llä ja Linuxilla. Valmis asennuspaketti on Apple
Silicon -Macille ja Linuxille (arm64 ja x86_64); Intel-Macilla aggountant
käännetään lähdekoodista Rust-työkaluilla. Windowsia ei ole testattu. Ohjeet ovat sivulla
[Asenna aggountant ja skillit](../start/install.md).

## Pankin tiliote

- Jokaiselle vahvistetulle tapahtumalle tarvitaan kirjaus. Jos yksikin
  puuttuu (`MISSING_ASSIGNMENT`) tai viittaa tiliin, jota tilikartassa ei ole
  (`ACCOUNT_NOT_FOUND`), koko tiliote hylätään eikä mitään sinetöidä. Myös jo
  kirjatun kuitin maksurivi tarvitsee kirjauksen: se kirjataan
  [kuitin ostovelkaa vastaan](../tasks/record-receipts.md#kun-osto-näkyy-myös-tiliotteella).
- Vain Holvin tiliote on koeteltu. Muiden pankkien camt-tiedostot voivat
  toimia. Tiliotteen lukeminen näyttää, vievätkö sen tapahtumat alkusaldon
  loppusaldoon; tarkista lisäksi ensimmäisen tuonnin jälkeen, että pankkitilin
  saldo vastaa tiliotetta.
- Myynnin ALV:tä ei pureta tiliotteelta. Myynti, johon sisältyy ALV, kirjataan
  erikoiskirjauksena ja asiakkaan maksu tiliotteelta myyntisaamisia vastaan
  (`vat-sales-expansion`).
- Esikatselu sitoo hyväksyntäsi vain, kun agentti antaa esikatselun
  tunnisteen sinetöinnille. Silloin sinetöinti hylkää kaiken, mikä muuttui
  esikatselun jälkeen (`IMPORT_PREPARATION_CHANGED`). Ilman tunnistetta
  sinetöintiä ei verrata mihinkään esikatseluun.
- Ohjelma ei yhdistä kuittia ja sen maksuriviä. Ne kohtaavat ostovelkatilillä
  2700 (tai 2740), mutta ohjelma ei tarkista, että jokainen kuitti tulee
  maksetuksi tai ettei samaa ostoa ole kirjattu myös tiliotteen riviltä
  kuluksi. Tarkista kuun lopussa, että ostovelkojen saldo on vain
  maksamattomien laskujen summa.
- Siirto omien tilien välillä kirjataan siirtotilin kautta, jos kummankin
  tilin tiliotteita tuodaan. Tilikartassa ei ole omaa siirtotiliä, joten
  siirtotilinä on 1730 Muut lyhytaikaiset saamiset
  (`chart-dedicated-transfer-account`). Ohjelma tunnistaa tilin tuoduksi vasta
  sen ensimmäisen tiliotteen jälkeen. Yksi tosite ei voi seistä kahden
  tiliotteen tapahtuman takana, joten suoraan toiselle pankkitilille
  kirjattu siirto korjataan korjaustositteella
  (`bank-event-several-per-voucher`,
  [Tuo pankin tiliote](../tasks/import-bank-statement.md#kun-siirrät-rahaa-omien-tilien-välillä)).

## Kuitit ja kirjaukset

- Poikkeuksellisten kuittien konsultointi ei ole käytössä. Ohjelmassa on
  reitti (`capture-receipt start`), jossa ulos lähtisivät vain hyväksymäsi
  tiedot, mutta sen takana ei ole yhteyttä konsultointipalveluun. Agentti
  kysyy sinulta tai kirjanpitäjältäsi.
- aggountantin oma kuittihaku ei ole käytössä, koska `hunt-receipts`-komentoon
  ei ole kytketty oikeaa sähköposti- tai verkkokauppatiliyhteyttä. Agentti voi
  etsiä kuitteja omilla työkaluillaan sieltä, minne olet antanut sille pääsyn.
  Muuten haku on käsityötä.
- Kuittireitti ei käsittele osittaista vähennysoikeutta eikä maahantuontia.
  Agentti kertoo, jos osto on sellainen, ja silloin kysyt kirjanpitäjältäsi.
- Omaa korjauskomentoa ei ole. Korjaus kirjataan tavallisena
  erikoiskirjauksena: [Korjaa virheellinen tosite](../tasks/correct-voucher.md).
- Kululaskun voi koota luonnokseksi matkoista ja kuiteista
  ([Kokoa kululasku](../tasks/collect-expense-claim.md)), ja aggountant laskee
  matkojen verovapaat korvaukset, mutta kululaskua ei vielä voi hyväksyä eikä
  kirjata. Agentti kirjaa kululaskun kuitit kuittireitillä ja
  kilometrikorvaukset ja päivärahat erikoiskirjauksena. Hyväksyntä ja
  kirjaus odottavat toteutusta (`expense-claim-approve-seal`). Matkaennakko
  ja sen kuittaus kirjataan käsin:
  [Kirjaa matkaennakko ja sen tilitys](../tasks/record-travel-advance.md).
  Laskenta luokittelee matkat
  [varsinaisen työpaikan rekisteristä](../tasks/record-regular-workplace.md).
- Yksittäisen tositteen viennit näkyvät vain agentille, koska `voucher show`
  näyttää ilman `--json`-valitsinta vain numeron ja tunnisteen. Pyydä
  agenttia näyttämään tositteen viennit.

## Tilikausi ja kaudet

- Kalenterivuodesta poikkeava tilikausi suljetaan kuukausittain.
  Neljännesvuosisulku on käytettävissä vain kalenterivuoden tilikaudelle.
- Samana vuonna ei voi sulkea sekä kuukausia että neljännesvuosia. Kuukausi
  on suositeltu ja koeteltu vaihtoehto.
- Kaksi tilikautta ei voi päättyä samana kalenterivuonna. Tilikauden muutos
  tehdään yhdellä enintään 18 kuukauden siirtymätilikaudella.
- Tilikauden määrittelyä ei voi muuttaa. Sen perään voi määritellä uuden,
  mutta ei niin, että jo kirjattuja tositteita siirtyisi toiselle
  tilikaudelle.
- Poistoja ei lasketa tilikaudelle, joka ei ole 12 kuukautta. Laske sen
  tilikauden poistot itse ja anna ne tilinpäätösajolle oikaisuna, jolloin ne
  kohdistuvat oikealle vuodelle, ja anna jokainen hyödyke ilman luokkaa ja
  vuoden lopun menojäännöksen kanssa, kuten kohdassa
  [Tilinpäätös](#tilinpäätös) kerrotaan. Edelliseltä vuodelta luokan kanssa
  siirtynyt hyödyke merkitään lisäksi poistuneeksi. Seuraavana 12 kuukauden
  tilikautena merkitse hyödyke poistuneeksi ja anna se uudelleen luokan
  kanssa, jolloin sen poisto lasketaan.

## ALV-ilmoitus

- aggountant ei maksa veroa. Kun suorassa ilmoituksessa on maksettavaa, ajo
  päättyy, kun ilmoitus on annettu, ja näyttää määrän, tilin ja eräpäivän;
  maksa vero itse OmaVeron viitteellä.
- Verohallinnon tilinumero annetaan joka kerta: agentti antaa ilmoitusajolle
  OmaVerossa näkyvän tilinumeron. Maksun viitettä ohjelma ei tiedä
  (`tax-payment-references`).
- Korvaava ilmoitus ei maksa. Jo annettu ilmoitus
  [korjataan aggountantilla](../tasks/file-vat-direct.md#korjaa-jo-annettu-ilmoitus),
  mutta lisää maksettavaa tai palautuvaa erotusta ohjelma ei laske: se näkyy
  OmaVeron verotilillä. Korvaavaa ilmoitusta ei ole vielä lähetetty
  Verohallinnon tuotantoon.
- Yhteenvetoilmoitusta aggountant ei tee. ALV-ilmoitus saa tavaroiden ja
  palvelujen EU-myynnin (kentät 311 ja 312) sekä viennin ja muun
  0-verokannan myynnin (309) arvot kirjanpidosta, mutta yhteenvetoilmoitus
  annetaan OmaVerossa (`vat-ec-sales-list`).
- EU-myyntiä tai muuta 0-verokannan myyntiä ei voi kirjata samaan
  tositteeseen oston kanssa (`VAT_STRUCTURE`). Kirjaa myynti ja osto kahtena
  tositteena, niin myynnin arvo menee kenttään 309, 311 tai 312.
- Kautta, jonka ALV on korjausten vuoksi negatiivinen, ei voi ilmoittaa
  aggountantilla. Sellainen on esimerkiksi kuukausi, jonka ainoa myynti on
  hyvityslasku. Virhe nimeää harhaanjohtavasti valuutan (`VAT_CURRENCY`). Tee
  ilmoitus OmaVerossa (`vat-negative-period-filing`).
- Sulun jälkeen löytynyttä ALV-vientiä, jolta puuttuu ALV-merkintä, ei voi
  korjata ilmoitukseen aggountantissa, koska ilmoitus lasketaan
  ALV-merkityistä vienneistä. Tositteen tarkistus varoittaa
  merkitsemättömästä ALV-viennistä, ja ALV-ilmoituksen esikatselu näyttää sen
  (`VAT_ACCOUNTS_UNRECONCILED`) jo avoimelle kuukaudelle, jolloin korjaava
  tosite vielä korjaa sen. Suljettua kuukautta ei voi avata korjattavaksi,
  joten tee silloin
  [ilmoitus OmaVerossa korjatuin luvuin](../tasks/file-vat-omavero.md#jos-jokin-menee-pieleen).
- Suora ilmoittaminen toimii myös neljännesvuosikausille, mutta oikeassa
  käytössä sitä on koeteltu kuukausikausilla.
- Ilmoitin.fi-tiedostoa aggountant ei laadi.

## Palkat

[Laske tunti- tai viikkopalkka](../tasks/compute-hourly-pay.md) näyttää yhden tuetun
rahapalkan laskelman ja ehdottaa tositteita. Se voi myös kirjoittaa työntekijän
palkkalaskelman paikalliseen tiedostoon yrityskotiin; ohjelma ei lähetä sitä
mihinkään. Aggountant ei maksa eikä ilmoita rahapalkkoja. Vanha `run-payroll` ei laske uusia palkkoja eikä jatka
hyväksyttyä ajoa. Hyväksyntää odottavan ajon voi hylätä ilman ilmoitusyhteyttä.
Jos ajo on jo hyväksytty, tarkista se komennolla `run show` ja selvitä
aiemmat kirjaus-, maksu- ja ilmoitusyritykset ennen ajon korvaamista.
Laske muut palkat
palkanlaskentapalvelussa ja [kirjaa tosite käsin](../tasks/record-other-entries.md).

## Tulorekisteri ja työntekijät

- Tulorekisteriin aggountant ilmoittaa vain verovapaat matkakorvaukset:
  kilometrikorvaukset (311) ja päivärahat (331) yhdelle tulonsaajalle
  kerrallaan. Myös hyväksytyn ilmoituksen
  [korvaava ilmoitus ja mitätöinti](../tasks/report-travel-allowances.md#korjaa-hyväksytty-ilmoitus)
  tehdään aggountantilla.
- [Työnantajan erillisilmoituksen](../tasks/file-employer-report.md)
  aggountant antaa vain kuukausilta, joilta ei maksettu palkkaa: "Ei
  palkanmaksua" -ilmoituksen ja kuukausille, joilta maksettiin vain
  verovapaita matkakorvauksia, sairausvakuutusmaksun 0 €. Ilmoituskomento hylkää
  palkkakuukauden
  (`EMPLOYER_REPORT_WAGES_UNSUPPORTED`). Anna sen kuukauden ilmoitus
  asiointipalvelussa ja anna viite agentille. Myös eläkevakuutustietojen
  korjaus ja ilmoituksen mitätöinti tehdään asiointipalvelussa.
- [Erillisilmoituksen määräpäivä on seuraavan kuukauden 5. päivä](https://www.vero.fi/yritykset-ja-yhteisot/verot-ja-maksut/yritys_tyonantajana/nain-ilmoitat-palkat-ja-tyonantajasuoritukset/),
  tai seuraava arkipäivä, jos 5. päivä on lauantai, sunnuntai tai muu pyhäpäivä.
  `payroll compute` näyttää siirretyn määräpäivän; `file-wage employer-report`
  näyttää ilmoitusajossa aina 5. päivän.
- Työntekijärekisteriä ei ole salattu, vaan tiedot tallentuvat
  selväkielisinä. Sama koskee varsinaisen työpaikan rekisteriä, jossa voi olla
  kotiosoite. Suojana on vain se, että tiedosto pidetään erillään
  gitistä. Pidä kotihakemisto ja sen varmuuskopiot vain omassa käytössäsi.
- [Tulonsaajan syöttölomake](../tasks/report-travel-allowances.md) tarvitsee
  päätteen, jossa vaihtoruutu on käytössä ja tilaa on vähintään 40 saraketta
  ja 20 riviä. Se ei suojaa näkyviin otettuja arvoja näytönjaolta tai istunnon
  tallennukselta.

## Tilinpäätös

Kun vuoden kaikki kuukaudet on suljettu, tilinpäätösajo (`close-year`)
laskee poistot ja jaksotukset. Koska vuoden kuukaudet on jo suljettu, ajo
kirjaa ne ja sille annetut oikaisut seuraavan tilikauden ensimmäiselle
avoimelle kaudelle ja kohdistaa ne suljettavalle tilikaudelle. Ne näkyvät
siis suljettavan vuoden tuloslaskelmassa ja taseessa, ja seuraava vuosi alkaa
saldoista, joissa ne ovat mukana. Sen jälkeen ajo käy läpi neljä hyväksyntää
(oikaisukirjaukset, tase-erittelyt, liitetiedot ja laskelmat) ja sinetöi
tilikauden. Sinetöintiä ei voi perua. Vaiheet ovat sivulla
[Valmistele tilinpäätös](../tasks/year-end.md).

- Poisto lasketaan hyödykeluokan enimmäisprosentilla ja pyöristetään
  alaspäin senttiin; tasapoiston viimeinen suunnitelmavuosi ottaa
  senttijäännöksen. Sinetöity vuosi tallentaa hyödykkeet ja niiden
  menojäännöksen, ja seuraava tilinpäätösajo poistaa ne siitä eteenpäin.
  Hyödykerekisterin pitää täsmätä poistokelpoisten hyödykkeiden tilien
  saldoihin (maa-alueet, ennakkomaksut, sijoitukset ja pysyvien vastaavien
  saamiset `12xx` eivät kuulu siihen) tai ajo kieltäytyy. Rekisterin
  ulkopuolisilla hyödyketileillä olevista saldoista ja poistamattomasta
  siirtyneestä luokattomasta hyödykkeestä ajo varoittaa.
- Hyödyke, jonka poiston kirjaat itse (yritys poistaa jonakin vuonna
  vähemmän tai muulla suunnitelmalla, tai hyödykettä ei poisteta), annetaan
  silti ajolle, jos se on poistokelpoinen: ilman luokkaa ja vuoden lopun
  menojäännöksen kanssa (`book_value_end`), ja sen poisto oikaisuna. Maa-
  alueita, ennakkomaksuja, sijoituksia eikä pysyvien vastaavien saamisia
  (`1060`, `1100`, `1190`, `12xx`) anneta `assets`-luettelossa. Rekisteri pitää hyödykkeen
  tässä arvossa, eikä sille lasketa mitään sinä vuonna eikä myöhemmin. Anna
  se joka vuosi uudelleen uuden vuoden lopun menojäännöksen kanssa; jos
  haluat, että sen poisto lasketaan taas, merkitse se poistuneeksi ja anna
  se uudelleen luokan kanssa. Hyödyke, jota ei poisteta lainkaan, voi jättää
  kulu- ja kertyneiden poistojen tilit pois.
- Hyödykkeen myyntiä tai romutusta ajo ei kirjaa. Kirjaa se itse ja merkitse
  hyödyke poistuneeksi.
- Kuiva ajo näyttää tuloslaskelman ja taseen sellaisina kuin ne olisivat, kun
  syötteen poistot, jaksotukset ja oikaisut on kirjattu, mukaan lukien tulos
  ennen veroja, verot, tilikauden tulos ja taseen loppusumma. Se ei kirjaa
  mitään, ja oikea ajo antaa samat laskelmat.
- Toisella tilikarttaversiolla ajo laskee yhteisöveron kirjanpidosta muiden
  vuoden lopun kirjausten jälkeen ja ehdottaa verokirjauksen hyväksyttäväksi
  ensimmäisessä vaiheessa. Verokanta ja säännöt ovat mukana vuosittain
  lähdetietoineen, ja vuotta ilman vahvistettua kantaa ei lasketa; verovuosi on
  tilikauden päättymisen kalenterivuosi. Karttatietoon merkityt
  vähennyskelvottomat ja puoliksi vähennyskelpoiset kulut sekä verovapaat
  tuotot huomioidaan, ja yleisen tilin saldon kohdalla ohjelma kysyy osuuden
  tilin nimellä. Pyöristys senttiin puolikkaat ylöspäin on nimetty oletus, koska
  lakia ei ole. Ennakot luetaan tililtä `8900`, ja ehdotettu kirjaus käyttää
  toisen tilikarttaversion tilejä `2761` ja `1751`. Käsin kirjattua verotusta
  ohjelma ei kirjaa toiseen kertaan vaan vertaa ja raportoi erotuksen.
  Ensimmäisellä tilikarttaversiolla tai valitsemalla `not_computed` veron voi
  antaa oikaisuna, ja laskelmat sanovat silloin, ettei ohjelma laskenut sitä.
  Ohjelma ei ratkaise konserniavustusta, koriperusteista tuloa, osakkeiden
  omistajayhteisön verovapautta eikä tee veroilmoitusta.
- Tilinpäätöslaskelmat näyttävät jokaisen rivin ja välisumman vieressä
  edellisen tilikauden luvun. Aiemmin sinetöidyn vuoden luvut lasketaan
  kirjanpidosta nykyiselle kaavalle (ja ilmoitetaan uudelleenluokitelluiksi,
  jos vuosi sinetöitiin vanhemmalla kaavalla); ensimmäisen tilinpäätöksen
  edellisen vuoden rivit annetaan syötteessä ja tarkistetaan avaaviin
  saldoihin, tai ensimmäinen tilikausi ilmoitetaan nimenomaisesti. Vertailu
  kuuluu hyväksyttyihin ja arkistoituihin laskelmiin. Kuiva ajo, jolta
  tarvittava vertailu puuttuu, näyttää silti muut esteet, varoitukset ja
  kuluvan vuoden luonnoslaskelmat ilman vertailusaraketta, merkittynä kentällä
  `comparison_missing` ja esteellä `comparison-required`; oikea ajo evää sen
  yhä, eikä laskelmia ilman vertailua voi hyväksyä. Ensimmäisen tilikauden
  ilmoitus, jonka avaavissa saldoissa on aiemman vuoden tulos tai edellisten
  tilikausien voitto, varoittaa koodilla `CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT`
  ja nimeää tilin estämättä ajoa; ensimmäisen tilikauden edellisenä päivänä
  päivätty avaustosite varoittaa koodilla `CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY`,
  ja jos aiemmalla tilikaudella on muutakin kuin tämä avaus, ilmoitus evätään.
  `entered`-vertailua verrataan avaaviin saldoihin myös silloin, kun avaustosite
  on päivätty suljettavalle tilikaudelle, ja "siitä"-rivi ilman emoriviään tai
  emoriviään suurempana evätään. Kun aiempia vuosia ei ole eikä avaustositetta
  ole tällä tilikaudella, `entered`-vertailu tarkistaa silti omat rivinsä,
  taseensa ja tuloksensa ja merkitsee, ettei avaavien saldojen tarkistus ollut
  käytettävissä; sinetöity edellinen vuosi, jota nykyisellä kaavalla ei voi
  näyttää, annetaan `entered`-riveinä, ja kuiva ajo nimeää tämän avun esteessä
  `comparison-required`.
- Negatiivinen oma pääoma ja ilmoittamattomat ALV-kaudet ovat varoituksia
  kuivassa ajossa ja hyväksynnöissä; ne eivät estä sulkua. Samalle
  tilikaudelle saa olla vain yksi avoin tilinpäätösajo, ja hylätyn ajon
  jälkeen uusi ajo käyttää jo sinetöityjen kirjausten alkuperäistä
  kirjauspäivää.
- Oikaisut annetaan ajon alussa. Ajo kirjaa ne ennen kuin oikaisukirjaukset
  hyväksytään, ja vain ajon omat kirjaukset kohdistetaan suljettavalle
  vuodelle. Tosite, jonka kirjaat itse seuraavan vuoden kaudelle, näkyy
  seuraavan vuoden tuloksessa.
- Tilinpäätöksestä saa luonnoksen (`close-year document show`) ennen ajoa tai
  sen aikana. Siinä ovat laskelmat edellisen vuoden lukuineen ja selityksineen
  sekä luettelo kaikesta, mitä puuttuu ennen allekirjoitusta.
  `close-year document update` tallentaa haastatteluvastauksen luonnokseen:
  se ei muuta hyväksyntöjä eikä tee allekirjoitettavaa tilinpäätöstä.
  Haastattelu tukee pieniä ja mikroyrityksiä, jotka ovat yksityisiä
  suomalaisia osakeyhtiöitä ja joiden tilikausi alkoi aikaisintaan 1.1.2025.
  Ohjelma päättelee kokoluokan luvuista. Jos tilikausi ei ole 12 kuukautta ja
  kokoluokka riippuu siitä, miten liikevaihtoa verrataan vuosirajaan, ohjelma
  ei valitse luokkaa puolestasi.
  Konsernitilinpäätöstä, pakollista toimintakertomusta, käypään arvoon
  arvostamista, johdannaisia ja pakollisia digitaalisen tilinpäätöksen
  liitetietoja ei tueta. Epäselvä jako lyhyt- ja pitkäaikaisiin eriin näkyy
  luonnoksessa, mutta sitä ei täydennetä haastattelussa. Ohjelma vertaa
  vastauksen lukuja kirjanpitoon silloin, kun ne ovat siellä. Muuten liitetieto
  on sinun sanamuotosi ja lähteesi varassa. Virallinen tilinpäätös,
  kaupparekisteri-ilmoitus ja veroilmoitus tehdään aggountantin ulkopuolella.

## Yrityskoti ja käyttöönotto

- Varmuuskopiokomentoa ei ole. Varmuuskopio on tavallinen hakemiston kopio
  (`export journal` on luettava näkymä muille ohjelmille, ei varmuuskopio).
  Vanha kopio ei palauta siitä puuttuvia ilmoituksia, ja `file-vat status`
  voi näyttää `not_filed` kysymättä asiaa viranomaiselta.
  Selvitä kopion jälkeiset lähetykset tuoreemmista tiedoista ja viranomaisen
  palvelusta ennen kuin lähetät palautetusta kodista:
  [Varmuuskopioi ja palauta kirjanpito](../tasks/back-up-and-restore.md#palauta-varmuuskopio).
- Monivuotisen historian tuonti ei ole valmis. Käyttöönotto alkaa avaavista
  saldoista, ja vanhan järjestelmän historia säilytetään arkistona:
  [Siirrä kirjanpito toisesta ohjelmasta](../start/move-from-another-program.md)
  (`historical-import`).
- [Kodin päivitys](../tasks/upgrade.md) ei korjaa eikä korvaa tiedostoa,
  jonka se jätti ennalleen. Jos ohjelman mukana ei tule ALV-rooleja tai
  maksutilien rooleja kodin tilikartalle, päivitys ei myöskään voi lisätä
  niitä (`unavailable`). Älä kopioi tiedostoja käsin, vaan pyydä apua
  projektin [issue-seurannasta](https://github.com/aggountant/aggountant/issues).
- Yrityksen omaa tilikarttaa ei voi tuoda. Kirjanpito käyttää
  oletustilikarttaa, ja vanhan järjestelmän tilit muunnetaan sille avaavassa
  tositteessa (`sie4-chart-import`).
- Testiympäristön muuttuja voi merkitä ilmoituksen tehdyksi.
  `AGGOUNTANT_BROKER_SCRIPT` on tarkoitettu vain ohjelman testaukseen. Jos se
  on asetettuna, `file-vat` voi merkitä kauden ilmoitetuksi, vaikka mitään ei
  lähetetty. Tällaisessa tulosteessa on kenttä `test_seam`. Varmista, ettei
  muuttuja ole asetettuna, kun teet oikeaa ilmoitusta.

## Vienti muihin ohjelmiin

[Vie kirjanpito hledgeriin](../tasks/export-journal.md) kertoo, miten vienti
tehdään. Sen rajat:

- Vienti tekee vain hledger-päiväkirjaa. Beancount-muotoa ei ole.
- Yksi vienti kattaa kuukauden, neljänneksen tai tilikauden, mutta ei
  enempää kuin yhden tilikauden. Älä liitä erillisiä vientitiedostoja
  sellaisinaan yhteen, edes saman tilikauden kuukausilta tai neljänneksiltä:
  myöhemmän tiedoston avaaviin saldoihin sisältyy jo aiempien tapahtumien
  vaikutus. Jos tarvitset yhden tiedoston usealta kuukaudelta, vie koko
  neljännes tai tilikausi kerralla.
- Tiedosto noudattaa raporttien näkymää. Tilinpäätösajon edelliselle
  tilikaudelle kohdistama oikaisu näkyy sen tilikauden viimeisenä päivänä, ja
  sen oma kirjauspäivä on tunnisteessa `sealed_posting_date`.
- Tilien nimet tulevat käytössä olevasta tilikartasta. hledger erottaa
  alatilit kaksoispisteellä, joten nimen kaksoispiste on tiedostossa pisteenä
  (`3300 Myynti, vienti EU.n ulkopuolelle`). Selitteen rivinvaihdot ja
  sarkaimet ovat välilyöntejä ja puolipisteet pilkkuja, koska hledger
  aloittaisi niistä kommentin. Alkuperäinen teksti on sinetöidyssä
  tositteessa.
- Sinetöidyt tositteet tulevat mukaan, vaikka kautta ei olisi vielä suljettu,
  kuten kuukausiraportissakin. Kauden tila ei näy tiedostossa.
- Vain euromääräiset tositteet. Muun valuutan vienti hylätään, kuten
  raporteissa.

## Katso myös

- [Onko aggountant sinulle?](../start/is-it-for-you.md)
- [Kun jokin menee vikaan](../troubleshooting.md)
