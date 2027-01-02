---
name: tuntipalkka
description: >-
  Laske Suomessa TyEL-vakuutetun työntekijän tunti- tai viikkopalkka ja tarkista sen
  tositteet, kun käyttäjä pyytää rahapalkan laskemista tai kirjaamista.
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
Varmista `only_payment_in_month` koko työnantajalta, ei vain työntekijältä:
muuten laskelmasta ei saa koko kuukauden sairausvakuutusmaksua. Jos ehto ei
pidä, käytä palkanlaskentapalvelua. Älä käytä esimerkin vakuutusprosentteja.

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
palkanmaksua. Käyttäjä hoitaa maksun ja rahapalkan ilmoitukset erikseen.

Jos käyttäjä haluaa palkkalaskelman, aja `payroll compute --payslip`. Anna
syötteen `payslip`-osassa työnantajan nimi, osoite ja eläkevakuuttaja sekä
työntekijän nimi, työntekijänumero ja työsuhteen alkupäivä (ja loppupäivä, jos
työsuhde on päättynyt). Y-tunnus ja kysymysten yhteystieto luetaan kodin
profiileista, jos niitä ei anneta. Anna `year_totals_before` ja
`daily_allowance_applies`, muuten palkkalaskelma hylätään. Korjatussa
maksussa jätä korvattu maksu pois `year_totals_before`-kentästä, jotta vuoden
kertymät ovat oikein. Älä anna henkilötunnusta tai tilinumeroa: ne hylätään
myös pienin kirjaimin ja välilyönnein tai yhdysviivoin ryhmiteltyinä eikä niitä
näytetä laskelmassa. Tilinumero tunnistetaan IBANin tarkistusnumerosta, joten
pelkältä tilinumerolta näyttävä viite hyväksytään; tavallisia päivämääriä,
puhelinnumeroita ja Y-tunnuksia ei hylätä. Jos kodiprofiili on lukukelvoton,
virhe nimeää tiedoston. Lomakorvauksen palkkalaskelmaa ei tehdä, koska laskenta
hylkää sen (`HOLIDAY_PAY_UNSUPPORTED`). Tiedosto syntyy kodin
`payslips/`-kansioon nimellä `<viite>-<laskelman tunniste>-<tietojen
tunniste>.html`, vain omistajan luettavaksi, ja sen oma `.gitignore` pitää sen
poissa gitistä. Tietojen tunniste lasketaan näytettävistä tiedoista, joten
muuttuneet tiedot säilyttävät aiemman tiedoston ja kirjoittavat uuden sen
rinnalle; sama syöte antaa saman tiedoston. Ohjelma ei lähetä tiedostoa: kerro
käyttäjälle tiedoston polku ja että hän toimittaa sen työntekijälle itse.
