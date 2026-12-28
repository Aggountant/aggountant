# Sanasto

Kirjanpidon ja aggountantin sanat, joihin törmäät käytössä,
aakkosjärjestyksessä. Suluissa on englanninkielinen nimi silloin, kun se näkyy
ohjelman tulosteessa.

**Agentti.** Tekoälyavustaja (esimerkiksi Claude Code), joka lukee aineiston,
ehdottaa kirjaukset ja ajaa aggountantin komentoja puolestasi. Agentti ei
sinetöi eikä lähetä mitään ilman hyväksyntääsi.

**Ajo (`run`).** Monivaiheinen tehtävä, esimerkiksi kauden sulku tai
ALV-ilmoitus, joka tallentaa etenemisensä ja jota voi jatkaa keskeytyksen
jälkeen. Ajolla on tunniste, kuten `cp-…` (sulku), `fv-…` (ALV-ilmoitus),
`wr-…` (Tulorekisteri-ilmoitus) tai `cy-…` (tilinpäätös).

**ALV-ilmoitus.** Kauden arvonlisäverotiedot Verohallinnolle kenttä kentältä.
Kentällä on nimi OmaVerossa ja numerotunnus Verohallinnon tietuekuvauksessa.
aggountantissa ilmoitus tehdään suljetun kauden luvuista joko suoraan
rajapinnan kautta tai käsin OmaVerossa.

**ALV-kanta.** Arvonlisäveron prosentti, joka riippuu tuotteesta ja tositteen
päivästä. Yleinen kanta on 25,5 % 1.9.2024 alkaen. aggountant valitsee kannan
kuitin tai laskun päivän eikä maksupäivän perusteella.

**ALV-kausi.** Ajanjakso, jolta ALV ilmoitetaan. aggountantissa se on sama kuin
kirjanpidon sulkukausi eli kuukausi tai neljännesvuosi.

**Arvonlisävero (ALV).** Vero, jonka yritys perii myynnistään ja jonka se saa
vähentää ostoistaan. Erotus maksetaan Verohallinnolle tai saadaan palautuksena.

**Avaavat saldot.** Tilien saldot sinä päivänä, jona kirjanpito siirtyy
aggountantiin toisesta järjestelmästä. Ne kirjataan yhdeksi tositteeksi.

**Avoin (`open`).** Kauden tila, jossa kaudelle voi vielä kirjata.

**camt.053 ja camt.052.** Pankkien sähköisen tiliotteen tiedostomuodot.
aggountant tuo tapahtumat niistä tositteiksi.

**Debet ja kredit.** Kahdenkertaisen kirjanpidon kaksi puolta. Jokaisessa
tositteessa debet- ja kredit-vientien summat ovat yhtä suuret.

**Epävarma lopputulos (`outcome_unknown`).** Ilmoituksen tila, kun yhteys
katkesi tai palvelu vastasi virheellä kesken lähetyksen eikä tiedetä, menikö
ilmoitus perille. Ilmoitusta ei silloin lähetetä uudelleen, vaan agentti kysyy
sen tilan viranomaiselta.

**Erikoiskirjaus.** Tosite, jonka agentti kokoaa vienti kerrallaan, koska
tiliotteen tuonti tai kuittireitti ei sovi siihen. Tällaisia ovat esimerkiksi
myyntilasku, palkkatosite, avaavat saldot ja korjaus.

**Erityinen työntekemispaikka.** Tilapäinen paikka, kuten asiakkaan luona.
Matka sinne on työmatka, josta voi maksaa verovapaita matkakorvauksia. Paikka,
jota varsinaisen työpaikan rekisterissä ei ole, on erityinen
työntekemispaikka.

**Esikatselu.** Komennon ajo niin, että se näyttää lopputuloksen mutta ei
tallenna mitään. Hyväksyt esikatselun ennen varsinaista tallennusta.

**Harjoituskoti.** Erillinen yrityskoti, jossa harjoitellaan oppaan
harjoitusaineistolla. Se ei liity oikeaan kirjanpitoon, ja sen voi poistaa.

**Hyväksyntä.** Nimenomainen päätöksesi ennen pysyvää tai oikeusvaikutteista
tekoa. Hyväksyntä koskee sitä sisältöä, joka sinulle näytettiin, eikä kelpaa
enää, jos sisältö muuttuu.

**Hyväksyntätestit.** Verohallinnon API-portaalin testit, jotka ohjelmiston
pitää läpäistä ennen tuotantokäyttöä. aggountant ajaa ne komennolla
`vero-fi verify-portal`.

**Ilmainen ateria.** Työnantajan tai esimerkiksi asiakkaan tarjoama ateria, ei
hotellin aamiainen. Ilmaiset ateriat pienentävät verovapaata päivärahaa.

**Ilmoitin.fi.** Verohallinnon palvelu ilmoitustiedostojen lähettämiseen.
aggountant ei laadi Ilmoitin.fi-tiedostoja.

**Jaksotus.** Tulon tai menon kirjaaminen sille kaudelle, jolle se kuuluu,
vaikka raha liikkuisi toisella kaudella.

**Kattavuus (`completeness`).** Kuukausiraportin merkintä siitä, onko kaikki
aineisto kirjattu. Ohjelma ei voi tietää sitä, joten merkintä on aina
"varmistamaton", ja sinä ja agentti arvioitte kattavuuden lähteitä vasten.

**Kauden sulku.** Kauden kirjanpidon lukitseminen. Sulun jälkeen kaudelle ei voi
kirjata, ja ALV-ilmoitus tehdään sen luvuista.

**Kausi.** Kirjanpidon sulkujakso: kuukausi (`2026-03`) tai neljännesvuosi
(`2026-Q1`).

**Kilometrikorvaus.** Verovapaa korvaus oman auton käytöstä työmatkoilla.
Tulorekisterin tulolaji 311.

**Korjaustosite.** Uusi tosite, jolla aiemman tositteen virhe korjataan.
Alkuperäistä ei muuteta eikä poisteta.

**Korvaava ilmoitus.** Uusi ilmoitus, joka korvaa jo annetun ilmoituksen
kokonaan. Hyväksyt sen lähetyksen erikseen, ja aggountant säilyttää aiemman
kuittauksen uuden vieressä.

**Kuittaus.** Verohallinnon vastaus siitä, että se on vastaanottanut
ilmoituksen. Kuittaus ei vielä tarkoita, että ilmoitus näkyisi OmaVerossa.

**Käännetty verovelvollisuus.** ALV-menettely, jossa veron tilittää ostaja eikä
myyjä, esimerkiksi ostettaessa palveluja toisesta EU-maasta.

**Liite.** Tositteeseen arkistoitu alkuperäinen aineisto, kuten kuitti, lasku tai
tiliote. aggountant tunnistaa saman tiedoston, jos se yritetään kirjata toiseen
kertaan.

**Liitetiedot.** Tilinpäätökseen kuuluvat lisätiedot laskelmien rinnalla.

**Matkaennakko.** Raha, jonka yritys maksaa henkilölle ennen matkaa. Se on
yrityksen saaminen tilillä 1730, kunnes matkan kululasku kuitataan sitä
vastaan. Ennakkoa ei ilmoiteta Tulorekisteriin.

**Matkavuorokausi.** 24 tunnin jakso matkan alkamisesta, ei kalenteripäivä.
Päivärahat lasketaan matkavuorokausista.

**Ohjelmistoavain.** Verohallinnon API-portaalin antama avain, joka yksilöi
rekisteröidyn ohjelmiston. Jokainen aggountantin käyttäjä rekisteröi oman
ohjelmistonsa ja saa oman avaimensa. Avain on salainen.

**OmaVero.** Verohallinnon verkkoasiointipalvelu. Siellä näet ilmoitukset ja
maksat veron.

**Ostovelka.** Maksamaton osto, tilillä 2700 Ostovelat. Yrityksen tililtä
maksettu kuitti kirjataan ostovelaksi, ja tiliotteen maksurivi kuittaa sen.

**Poisto.** Pitkävaikutteisen hankinnan, kuten koneen tai laitteen, hankintamenon
jakaminen kuluksi usealle vuodelle.

**Päiväraha.** Verovapaa korvaus työmatkan aiheuttamista elinkustannuksista.
Tulorekisterin tulolaji 331.

**Pääomaosakkuus.** Tieto siitä, että tulonsaaja omistaa osan yrityksestä.
Tulorekisterin asiointipalvelussa sen nimi on "Osakasasemassa maksajaan".
Tulorekisteri-ilmoituksessa se kerrotaan aina erikseen, eikä aggountant päättele
sitä.

**Sinetöinti.** Tositteen pysyvä tallennus. Sinetöity tosite saa numeron ja
liitetään tositeketjuun, eikä sitä voi enää muuttaa.

**Skilli.** aggountantin mukana tuleva toimintaohje agentille, esimerkiksi
`capture-receipt` kuittien käsittelyyn.

**Sormenjälki.** Varmenteen yksilöivä tunniste (SHA-256). Sormenjälki ei ole
salainen, ja sillä voit kertoa esimerkiksi Verohallinnon tuelle, mistä
varmenteesta on kyse.

**Suljettavana (`closing`).** Kauden tila sulun aloittamisen ja hyväksynnän
välillä. Kaudelle ei voi enää kirjata.

**Suljettu (`sealed`).** Kauden tai tilikauden lopullinen tila. Suljetulle
kaudelle ei voi kirjata, ja korjaukset tehdään seuraavalle avoimelle kaudelle.

**Tase.** Laskelma yrityksen varoista, velasta ja omasta pääomasta tiettynä
päivänä.

**Tase-erittely.** Erittely taseen tilien sisällöstä tilinpäätöshetkellä.

**Tili.** Tilikartan kohta, jolle vienti kirjataan, esimerkiksi 1910 Pankkitili
tai 7690 Atk-laite- ja ohjelmistokulut.

**Tilikartta.** Yrityksen kirjanpidon tililuettelo. `init` luo oletustilikartan,
jonka näet komennolla `aggountant chart list`. Jos koti valitsee tilikartan
tilikausittain eri versioista, anna kirjauspäivä: `aggountant chart list --at
2026-03-31`.

**Tilikarttaversio.** Yksi muuttumaton tilikartan versio, jonka tunnistaa
muodosta `nimi@tiiviste`. Tilikausi valitsee yhden version alkupäivästään
alkaen, ja jokainen sinetöity tosite säilyttää sen version, jolla se kirjattiin.
`aggountant chart editions --year` näyttää versiot ja valinnan, ja
`chart activate` ottaa käyttöön arvioidun, lisäävän seuraajaversion.

**Tilikausi.** Ajanjakso, jolta tilinpäätös tehdään. Se on yleensä 12
kuukautta. Ensimmäinen tilikausi tai tilikausi, jona sitä muutetaan, voi olla
enintään 18 kuukautta. aggountantissa tilikausi on kalenterivuosi, ellei muuta
tilikautta määritellä, ja tilikausi nimetään sen kalenterivuoden mukaan, jona
se päättyy.

**Tilinpäätös.** Tilikauden päätteeksi laadittava tuloslaskelma, tase ja
liitetiedot.

**Toissijainen työpaikka.** Oman yhtiön toinen vakituinen toimipaikka
toisessa kunnassa. Matkasta sinne voi korvata verovapaasti vain matka- ja
majoituskulut.

**Tosite.** Kirjanpidon perusyksikkö: yksi tapahtuma vienteineen, päivineen ja
kuvauksineen sekä tarvittaessa liite. aggountantissa tositteet numeroidaan
aukottomasti.

**Tositeketju.** Sinetöidyt tositteet ketjutettuina niin, että jokainen sisältää
tunnisteen edellisestä. Jos jotain tositetta muutetaan, ketjun tarkistus
(`voucher verify`) huomaa sen.

**Tulolaji.** Tulorekisterin koodi, joka kertoo maksun lajin, esimerkiksi 311
kilometrikorvaus tai 331 päiväraha.

**Tulorekisteri.** Kansallinen rekisteri, johon ilmoitetaan palkat, palkkiot ja
korvaukset.

**Tuloslaskelma.** Laskelma kauden tuotoista, kuluista ja tuloksesta.

**Tuotantolupa.** Verohallinnon lupa käyttää rajapintaa oikeisiin
ilmoituksiin hyväksyntätestien jälkeen.

**Vahvistamaton tapahtuma.** Tiliotteen rivi, jota pankki ei ole vielä
kirjannut, esimerkiksi korttivaraus. aggountant ei tuo sitä, vaan se kirjataan
siltä tiliotteelta, jolla se on toteutunut.

**Vakuutus.** Vahvistuksesi asiasta, jota ohjelma ei voi itse tarkistaa,
esimerkiksi että ohjelmisto on rekisteröity tai tuotantolupa myönnetty. Ohjelma
luottaa vakuutukseesi.

**Valmius.** Vero.fi-yhteyden tila, jonka `aggountant vero-fi status` laskee.
Suora ilmoitus on mahdollinen vain, kun valmius on kunnossa (`ready`).

**Varmenne.** Verohallinnon myöntämä sähköinen todistus, jolla yrityksesi
tunnistautuu rajapintaan. Varmenne on voimassa kaksi vuotta. Sen yksityinen
avain on salainen.

**Varsinainen työpaikka.** Paikka, jossa teet työtä vakituisesti, esimerkiksi
oma toimisto tai kotitoimisto. Matka kodin ja varsinaisen työpaikan välillä ei
oikeuta verovapaisiin matkakorvauksiin:
[Kirjaa varsinainen työpaikka](../tasks/record-regular-workplace.md).

**Velvoite.** Avoin asia määräpäivineen, esimerkiksi puuttuva ajopäiväkirja.
Avoin velvoite estää kautensa sulun. Tavallisessa käytössä velvoitteita ei
vielä synny ([Velvoitteet](../concepts/periods.md#velvoitteet)).

**Vero API.** Verohallinnon rajapinta, jonka kautta aggountant lähettää
ALV-ilmoituksen suoraan.

**Vienti.** Tositteen yksi rivi: tili, summa ja puoli (debet tai kredit).

**Y-tunnus.** Yrityksen tunnus kaupparekisterissä ja verotuksessa.

**Yrityksen tietovarasto.** Kodin `knowledge/company/`-hakemisto, johon agentti
tallentaa yrityksen faktat ja käytännöt lähteineen ja historioineen.

**Yrityskoti.** Hakemisto, jossa on yhden yrityksen koko kirjanpito: tilikartta,
tositteet, liitteet, kausien tila ja asetukset.

## Katso myös

- [Komennot lyhyesti](commands.md)
- [Virhekoodit](error-codes.md)
