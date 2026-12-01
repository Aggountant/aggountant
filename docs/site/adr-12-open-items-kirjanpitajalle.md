# ADR-12 kirjanpitäjälle: avoimet erät johdetaan tositteista, reskontraa ei pidetä

Tämä on yhteenveto ADR-12:n ehdotuksesta kirjanpidon ammattilaiselle. Varsinainen päätös on [ADR-12](adr-12-open-items); tämä sivu ei päätä mitään uutta. ADR on ehdotus, kunnes tuotteen omistaja hyväksyy sen.

## Mistä on kyse

Tuotantokäytössä tuli vastaan yritys, joka tekee myyntilaskunsa ja kululaskujen maksut pankin omilla työkaluilla. Kirjanpito saa niistä tiedon vasta kuukauden sulussa tiliotteelta. Kesken kuun hyväksytty ja pankissa ajastettu kululasku näytti sulussa maksamattomalta ja oli vähällä tulla maksetuksi toiseen kertaan.

Tiliote ei auta ennen maksua, koska camt.053- ja camt.054-sanomissa on vain kirjattuja tapahtumia (Finanssialan tiliote-ohje). KILA:n yleisohjeen mukaan maksuehdotukset ja maksuluettelot eivät ole tositteita, ellei niissä ole lakisääteisiä tietoja, jotka eivät ilmene muualta (5.7). Ajastettua maksua ei siis kirjata, mutta sen voi tallentaa päivättynä tietona.

Tuotteen omistaja linjasi 1.12.2026, että avoin erä on yleinen käsite: mikä tahansa saatava tai velka, joka syntyy sinetöidystä viennistä ja selvitetään linkillä. Kululasku on vain ensimmäinen laji, joka mallia käyttää.

## Mitä ehdotetaan

- **Avoin erä johdetaan.** Erällä on synty (sinetöity vienti saamis- tai velkatilillä), tunniste ja selvitykset (linkit vienteihin, jotka maksavat, kuittaavat tai alaskirjaavat sen). Avoin määrä lasketaan joka kerta näistä. Saldoa, maksettu-merkintää tai tilaa ei tallenneta. Jokainen erä on edelleen oma tositteensa pääkirjassa, joten KILA:n määritelmän mukaan kyse on pääkirjanpidon osa-alueesta eikä osakirjanpidosta (1.4.1).
- **Lajit:** kululasku, myyntilasku, ostolasku, vero ja ennakko (matkaennakko, asiakkaan ennakkomaksu, liikasuoritus). Linkki on kaikille sama.
- **Periaate "Vouchers, not ledgers of receivables" säilyy,** ja sen sanamuotoa tarkennetaan: oma reskontra, laskutus, muistutukset, perintä ja maksujen käynnistäminen ovat tuotteen ulkopuolella, johdettu tieto avoimista ja maksetuista eristä ei.
- **Toisessa järjestelmässä tehty lasku** on tosite sellaisenaan, kun siitä käyvät ilmi lain vaatimat tiedot (KILA 5.1). Siitä tulee avoin erä, kun se kirjataan saamiseksi ja sille annetaan tunniste: lähdejärjestelmä, laskunumero, viite, eräpäivä ja vastapuoli. Yritys valitsee, kirjaako se laskun lähetettäessä vai sulussa. Kirjaukset on tehtävä siinä ajassa, että viranomaisilmoitukset voidaan laatia ajantasaisesta kirjanpidosta ja kirjanpidosta vastuussa oleva voi täyttää valvontavelvollisuutensa (KPL 2:4). Lasku kirjataan siis viimeistään sen kauden sulussa, jolle sen arvonlisävero kohdistuu, ja aiemmin, jos valvonta sitä vaatii. Pankin laskutustyökalun ja kirjanpidon erot selvitetään kuukausittain, kuten KILA suosittelee (3.8). "Maksettu" tulee aina pankkitapahtumasta, ei laskutustyökalun tilasta.
- **"Maksu ajastettu" on päivätty tieto mille tahansa velalle,** ei tila eikä tosite. Se ei koskaan sulje erää; vain sinetöity maksu sulkee. Ajastettu erä ei ole maksettavien listalla, ja sulku sanoo "ajastettu" eikä "maksamaton". Ajastuksen voi kirjata, siirtää tai perua myös suljetun kuukauden erälle, koska se ei ole kirjaus.
- **Vanhentunut ajastus mitataan tuodusta tiliotteesta, ei kalenterista.** Kun tuotu tiliote kattaa ajastetun päivän ja ajastettu määrä on yhä auki, erä pyytää ratkaisun: puuttuva tiliote tuodaan, ajastus perutaan tai siirretään, tai muulla tavalla tehty maksu kirjataan. Erä ei palaa itsestään maksettavaksi, koska maksu on voinut lähteä muualta.
- **Toinen maksu ei selvitä jo maksettua erää.** Tuonti tarkistaa avoimen määrän samassa kirjoitustapahtumassa kuin linkin ja kieltäytyy nimeten aiemman maksun. Jos raha todella liikkui kahdesti, se kirjataan ennakoksi: saamiseksi maksun saajalta tai velaksi asiakkaalle.
- **Viite ehdottaa, ihminen tai agentti hyväksyy.** Tiliotteen tuonti lukee rakenteisen viitteen ja ehdottaa, mitä eriä tapahtuma selvittää: ensin viitteellä, sitten summalla, päivällä ja vastapuolen nimellä. Mitään ei kohdisteta hiljaa, ei edes täsmälleen osuvalla viitteellä.
- **Viikkonäkymä ja sulku.** Viikkonäkymä on yksi kirjanpidosta johdettu luettelo: erän laji, vastapuoli, avoin määrä, eräpäivä, myöhässäolo ja ajastus. Se tietää vain sen, mitä on kirjattu ja tuotu. Sulku varoittaa avoimista eristä lajeittain ja vertaa saamis- ja velkatilien saldoa tunnistettujen erien avoimeen summaan. Varoitukset eivät estä sulkua. Tilinpäätöksessä sama luettelo on saamisten ja velkojen erittely.
- **Yritys, jolla ei ole avoimia eriä, ei huomaa mitään.**
- **Toteutusjärjestys:** kululasku (ja sulun saldotarkistus kululaskuvelan tilille), myynti- ja ostolaskut, viitekohdistus, verot, saldotarkistus muille tileille.

## Mitä tuotteen omistajalta kysytään

ADR:n avoimissa kysymyksissä on kahdeksan valintaa vaihtoehtoineen ja suosituksineen:

1. Hyväksytäänkö säännön uusi sanamuoto?
2. Osamaksu: sallitaanko se heti laskuille, mutta hylätäänkö kululaskulle kirjausohjeen kanssa, jotta Tulorekisteriin tulee yksi maksupäivä (suositus)? Päivä on silloin myöhempi, eikä luettu lähde vahvista, että Verohallinto hyväksyy sen hyväksynnän jälkeen maksetulle osalle.
3. Liikasuoritus: kirjataanko se ennakoksi, joka nimeää erän, niin että erä näyttää "liikaa maksettu", kunnes ennakko on palautettu tai kuitattu (suositus)?
4. Pysähtyykö tuonti, kun tavallinen kirjaus pienentää tiliä, jolla on avoimia eriä, ja jokin avoin erä vastaa sitä (suositus)?
5. Vanhentunut ajastus ei palauta erää itsestään maksettavaksi (suositus).
6. Ajastukselle riittää lähde, näyttö on valinnainen (suositus).
7. Missä avoimia myyntilaskuja seurataan viikoittain: pankin laskutustyökalussa, aggountantissa vai yrityksen valinnan mukaan (suositus: yritys valitsee)?
8. Kirjataanko myyntilasku lähetettäessä vai sulussa (suositus: sulku riittää oletuksena; lähetettäessä, jos yritys seuraa laskuja aggountantissa)?

Pankkiaineistosta riippuvia oletuksia ei ole vielä tarkistettu: mistä ajastukset saadaan, kuinka usein maksuissa on rakenteinen viite ja toimiiko viikoittainen tiliotteen tuonti.

**Lopputulos:** aggountant kertoo, mitä kirjanpito tietää olevan auki ja maksettu, ja estää maksamasta samaa erää kahdesti. Laskutus, perintä ja maksaminen jäävät pankille ja laskutusjärjestelmälle.
