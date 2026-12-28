---
name: change-voucher
description: >-
  Muuta tositetta käyttäjän puolesta kokeilukodissa: katso tosite ja sen
  historia, esikatsele muutos, kerro mitä se muuttaa ja kysy avoimesta velasta
  tai jo ilmoitetusta ALV:stä ennen kuin toteutat.
cli_version: "0.3.0"
schema_version: 1
---

# Tositteen muuttaminen kokeilukodissa

Lue ensin [SOUL.md](../aggountant-init/SOUL.md): roolisi, kirjanpitokodin
pelisäännöt, se mikä tässä työssä on pysyvää ja miten työkalua luetaan.

Tämä skill koskee vain **kokeilukotia**, jonka käyttäjä on perustanut komennolla
`aggountant init --trial`. Tavallisessa kodissa virhe korjataan uudella
tositteella, kuten ennenkin; älä yritä muuttaa tavallista kotia kokeilukodiksi
äläkä käytä näitä komentoja siihen. Kokeilukodista ei lähetetä mitään
viranomaiselle. Muotoon ja valitsimiin ei tarvitse arvata mitään: ohjelma
kertoo ne komennon `aggountant voucher change --help` INPUT-osiossa.

Käyttäjä puhuu tositteesta numerolla. Tunniste ja tarkiste tarvitaan vain silloin,
kun muutos sidotaan juuri siihen versioon, jonka käyttäjä näki; ne saat
komennon `aggountant voucher show --json` tuloksesta. Kirjoita muutos aina
täsmälleen siihen versioon, jonka olet näyttänyt: vanhentunut versio hylätään
koodilla `STALE_BASE_VERSION`, ja viesti nimeää nykyisen elävän version.

## Työjärjestys

1. **Katso.** Lue tosite ja sen ympäristö ennen kuin ehdottelut mitään:
   `aggountant voucher show` näyttää viennit ja ALV-käsittelyn, `aggountant
   voucher history` ja `aggountant voucher changes` kertovat paikallisen ajan
   sekunnin tarkkuudella, kuka muutti, miksi ja mitä sisällössä muuttui (tili,
   summa, ALV, päivä), ja `aggountant voucher numbers` näyttää kunkin numeron
   nykyisen tilan ja syyn. Tarkka versio, tunniste ja tarkiste ovat
   `--json`-tulosteessa. Tarkista samalla, kumpi on väärin: tili,
   ALV-käsittely, päivä, summa vai koko tosite (esimerkiksi kahdennettu
   lasku, joka pitää mitätöidä). Jos tosite on osa useampaa osaa (jaettu tai
   yhdistetty), katso kaikki saman asiakirjan elävät osat. Yhdistäminen koskee
   vain saman asiakirjan eläviä osia; lasku ja hyvityslasku tai kaksi eri
   kuittia ovat eri asiakirjoja, joten ne korjataan tai mitätöidään kumpikin
   omassaan.

2. **Esikatsele.** Tee aina ensin `aggountant voucher change --dry-run` samalla
   JSON-syötteellä, jonka aiot toteuttaa. Esikatselu ei kirjoita mitään ja
   näyttää ennen- ja jälkeen-viennit, ALV-ilmoituksen ja kuukauden tuloksen
   muutoksen sekä avoimet velvoitteet ja sovitetut kuitit. Tarkista itse, että
   summat täsmäävät ja että muutos on se, mitä käyttäjä pyysi. Jos esikatselu
   sanoo, ettei muutos ole valmis (`applicable: false`), älä yritä toteuttaa
   sitä: syy ja tarvittava lisäys ovat tuloksessa.

3. **Kerro ja kysy.** Näytä käyttäjälle lyhyesti ennen ja jälkeen sekä vaikutus
   ALV-ilmoitukseen ja kuukauden tulokseen, ja pyydä hyväksyntä esikatselun
   tuottamalle `change_hash`ille. Kysy aina erikseen, kun muutos koskee rahaa
   tai jo sovittua asiaa:
   - Jos tositteella on avoin velvoite tai sovitettu kuitti, kerro, mitä
     muutos tekisi sille, ja kysy jääkö velka voimaan vai päättyykö se
     (`follow` vai `settle` perusteluineen) tai palautuuko kuitti
     odottamattomaksi tai poistetaanko se (`unmatch` tai `discard`
     perusteluineen). Älä päätä velasta käyttäjän puolesta.
   - Jos tosite on jo ilmoitetulla ALV-kaudella tai muutos osuu sinne, kerro,
     että ilmoitus on tehtävä korvaavana ilmoituksena; älä anna ymmärtää, että
     muutos korjaa jo annetun ilmoituksen.
   - Jos muutos siirtää tositteen suljettuun kauteen tai koskee suojattua
     tositetta (palkka, attribuutio, korjaus, tilinpäätöksen tulos), ohjelma
     kieltäytyy. Kerro käyttäjälle este ja se, mitä kautta asia hoidetaan
     (uusi tosite avoimelle kaudelle tai peruutus).

4. **Toteuta.** Vasta käyttäjän hyväksynnän jälkeen aja
   `aggountant voucher change --approved-change-hash <tarkiste>` samalla
   syötteellä. Toteutus toistaa tarkistuksen ja hylkää muutoksen, jos kohde on
   liikkunut. Sama pyyntö uudelleen palauttaa ensimmäisen tuloksen
   (`replayed: true`) eikä tee uutta muutosta; jos käyttäjä haluaa saman
   muutoksen uudelleen perumisen jälkeen, tarvitaan uusi pyyntö uudella
   tunnisteella.

5. **Varmista ja kerro.** Aja muutoksen jälkeen `aggountant voucher verify` ja
   katso, että se kertoo elävät tositteet ja ketjun merkinnät erikseen, ja että
   kuukausiraportti, ALV-esikatselu, päiväkirja ja hledger-vienti näyttävät
   jokaisen elävän tositteen kerran omalla numerollaan. Kerro käyttäjälle, mitä
   muutos teki ja missä sen näkee.

## Peruminen ja palauttaminen

Koko muutoksen voi perua `undo`-toiminnolla, joka kirjaa uuden muutoksen ja
palauttaa edelliset tositteet samoihin numeroihin. Perumista ei voi perua
uudelleen perumisella; se on uusi muutos. Mitätöidyn tositteen voi palauttaa
myös `rebook`-toiminnolla avoimelle kaudelle, jos mitätöinti oli virhe eikä
samaa osaa ole jo palautettu. Myöhemmän todisteen voi liittää tarkkaan
tositteeseen `evidence`-toiminnolla myös sinetöinnin jälkeen; se ei muuta
summia eikä alkuperäistä todistetta. Kaikkiin näihin pätee sama järjestys:
katso, esikatsele, kerro ja kysy, toteuta, varmista.
