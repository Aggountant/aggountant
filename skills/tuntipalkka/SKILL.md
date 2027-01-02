---
name: tuntipalkka
description: >-
  Laske Suomessa TyEL-vakuutetun työntekijän tunti- tai viikkopalkka ja tarkista sen
  tositteet ja Tulorekisteri-ilmoitukset, kun käyttäjä pyytää rahapalkan
  laskemista, kirjaamista tai ilmoittamista.
  Ei matka- tai kulukorvauksiin eikä yrityksille, jotka eivät maksa palkkaa.
cli_version: "0.3.0"
schema_version: 1
---

# Tunti- ja viikkopalkka

Lue ensin [SOUL.md](../aggountant-init/SOUL.md). Avaa `aggountant payroll compute --help`
ennen laskemista. Komento ei kirjaa, maksa tai ilmoita palkkaa.

Käytä viikkoriviä, jos palkka on sovittu viikolta. Katso mallirivi komennon
`--help`-ohjeesta. Vajaan viikon palkka on viikkopalkka × tehdyt tunnit ÷
viikon sovitut tunnit (`agreed_hours`). Jos työsopimus määrää osaviikolle toisen
jakajan, anna se `agreed_hours`-kenttään. Varmista kunkin viikon jakaja
käyttäjältä tai sopimuksesta; ohjelma ei päätä sitä. Anna `hours`-kenttään
kaikki tunnit, joista viikkopalkka maksetaan, myös palkallinen poissaolo
(keskellä viikkoa oleva juhlapäivä, palkallinen sairausloma, vuosiloma); pelkät
todella tehdyt tunnit alimaksavat ilman varoitusta. Viikko on täysi, jos kaikki
sen sovitut tunnit, myös palkallinen poissaolo, kohdistuvat samaan
ansaintakuukauteen, vaikka vapaapäivä osuisi toiseen kuukauteen. Jos viikon
sovitut tunnit, myös palkallinen poissaolo, kohdistuvat kahteen kuukauteen,
merkitse viikko vajaaksi viikoksi kumpaankin kuukauteen sen kuukauden tunneilla
(poissaolotunnit poissaolopäivien kuukauden mukaan), ei täydeksi viikoksi
kumpaankaan. Älä johda viikkopalkasta tuntihintaa: pyöristys voi
muuttaa maksettavaa summaa. Selvitä viikkopalkan mahdolliset sunnuntai- ja
pyhätyökorotukset sekä ylityö erikseen sovitulla perusteella.

Varmista maksuvuoden verokortti ja saman maksajan siihen jo laskema kertymä.
Muutosverokortin kertymä ei ole sama kuin palkkalaskelman maksuvuoden kertymä.
Älä oleta nollaa. Hae TyEL-kokonaisprosentti maksuvuoden vakuutussopimuksesta
(tai kysy vakuuttajalta); keskimääräinen prosentti ei kuvaa tätä vakuutusta.
Varmista `only_payment_in_month` koko työnantajalta, ei vain työntekijältä.
Jos maksuja on useita, käytä `report_employee_id`-tunnistetta ja jätä
`only_payment_in_month` epätodeksi. Eräkohtainen sairausvakuutusmaksu on silloin
arvio. Älä käytä esimerkin vakuutusprosentteja.

Valitse tilit yrityksen tilikartan ja kirjauskäytännön mukaan, ei esimerkin
numeroilla. Tarkista tuloksen tilinimet kirjanpitäjän kanssa: komennon tarkistus
ei tiedä, mihin velat on tapana kirjata tässä yrityksessä.

Jos saat sekä tilikauden jaksotuksen että maksutositteen, pyydä hyväksyntä ja
sinetöi jaksotus ensin. Älä sinetöi maksutositetta, jos jaksotus hylätään:
maksutosite purkaisi kirjaamattoman velan. Jos jaksotuskausi on suljettu eikä
jaksotusta ole, kirjanpitäjä ratkaisee, miten kulu kirjataan. Jos sinetöity
jaksotus poikkeaa laskelmasta, sitä on korjattu tai purettu erillisellä
tositteella, tai maksukausi on suljettu, selvitä kirjaus kirjanpitäjän kanssa.
Tarkista myös jaksotus, jos maksupäivä muuttuu. Älä muuta sinetöityä tositetta. Kirjauksen este ei siirrä
palkanmaksua. Käyttäjä hoitaa maksun erikseen.

Kun ilmoitat ohjelmalla, lisää laskelman syötteeseen ennen sinetöintiä
`report_employee_id`, työntekijärekisterin tunniste ilman nimeä tai
henkilötunnusta. Tunnisteen pitää olla kodin työntekijärekisterissä: jos
`payroll compute` hylkää sen koodilla `EMPLOYEE_NOT_FOUND`, lisää työntekijä
rekisteriin tai jätä tunniste pois ja ilmoita palkka asiointipalvelussa. Jos
laskelman `payslip.employee.name` poikkeaa rekisterin nimestä (kirjainkoko ja
alussa, lopussa tai useampaan kertaan olleet välilyönnit jätetään huomiotta),
`payroll compute` varoittaa ja näyttää tallennetun nimen; tarkista varoitus
ennen sinetöintiä, koska muuttunut tai lyhennetty nimi voi olla oikea. Käytä
samaa laskentasyötettä `file-wage preview --cash` -komennolle. Sen `--help`
kertoo syötteen muut kentät. Esikatselu ja korjauksen esikatselu näyttävät
tallennetun nimen `employee_id`:n vieressä (`employee_name`); nimi luetaan
työntekijärekisteristä näytettäessä eikä se kirjaudu kirjanpitoon, ajolokiin,
`wage.json`-tiedostoon eikä hyväksyntätarkisteeseen. Varmista toteutunut
maksu, viisinumeroinen TK10, TyEL-laitoksen tunnus ja järjestelynumero ja että
rajaus yhteen tuettuun palkkaan kyseisenä päivänä pitää. Älä pyydä
henkilötunnusta syötteeseen: ohjelma lukee sen työntekijärekisteristä. Älä
jaa laskentasyötettä tai hyväksyntätarkistetta lokeihin, argumentteihin tai
gitiin. Käytä hyväksyntään `--record-hash-file`.

Esikatsele, avaa ajo `file-wage start --cash` samalla syötteellä ja aikaleimalla,
pyydä käyttäjän hyväksyntä ja lähetä kerran. Selvitä epäselvä vastaus
`file-wage reconcile` -komennolla; älä lähetä uudelleen. Korjaus käyttää
`file-wage correction` -reittiä ja tarvittaessa erillisiä korjaustositteita.
Asiointipalvelu on vaihtoehto. Älä koskaan ilmoita samaa palkkaa molempia
reittejä pitkin.

Työnantajarekisteriin kuuluvalle työnantajalle esikatsele päättyneen kuukauden
`file-wage employer-report --payments wages` (`preview` ja `submit`, katso
`--help`). Täsmäytä ensin kaikki palkanmaksut pankkiin ja palkka-aineistoon
sekä hyväksyttyihin ilmoituksiin. Anna niiden ajotunnisteet, älä summia.
Ohjelma laskee maksun kerran kuukauden yhteispohjasta; täsmäytä mahdollinen
senttiero kirjanpitoon. Jos kaikkia eriä ei voi todentaa, anna koko
kuukauden ilmoitus asiointipalvelussa.

Jos käyttäjä haluaa palkkalaskelman, aja `payroll compute --payslip`. Anna
syötteen `payslip`-osassa työnantajan nimi, osoite ja eläkevakuuttaja sekä
työntekijän nimi, työntekijänumero ja työsuhteen alkupäivä (ja loppupäivä, jos
työsuhde on päättynyt). Y-tunnus ja kysymysten yhteystieto luetaan kodin
profiileista, jos niitä ei anneta. Anna `year_totals_before` ja
`daily_allowance_applies`, muuten palkkalaskelma hylätään. Älä anna
henkilötunnusta tai tilinumeroa; ne hylätään eivätkä ne näy laskelmassa.
Lomakorvauksen palkkalaskelmaa ei tehdä, koska laskenta hylkää sen
(`HOLIDAY_PAY_UNSUPPORTED`). Tiedosto syntyy kodin `payslips/`-kansioon vain
omistajan luettavaksi ja sen oma `.gitignore` pitää sen poissa gitistä. Ohjelma
ei lähetä tiedostoa: kerro käyttäjälle tiedoston polku ja että hän toimittaa sen
työntekijälle itse. Korjatusta palkasta syntyy oma tiedosto uudella laskelman
tunnisteella samalla viitteellä.
