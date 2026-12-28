# Päivitä aggountant

Kun päivität, asennat uuden version ohjelmasta ja skillit uudelleen, ja
agentti päivittää yrityskodin tietokannan ja perustiedot. Komennot ja
tiedostomuodot voivat vielä muuttua versioiden välillä, joten päivitä silloin,
kun mikään ajo ei ole kesken.

## Ennen kuin aloitat

- Kuukauden sulku tai ilmoitus ei ole kesken. Pyydä agenttia tarkistamaan
  ajojen tila.
- Sinulla on [varmuuskopio kodista](back-up-and-restore.md) siltä varalta,
  että päivitys keskeytyy tai haluat palata vanhempaan versioon. Uusi versio
  ei enää muuta tositetietokantaa (`fiscal.sqlite`) itsestään: se pysäyttää
  muut komennot koodiin `STORE_MIGRATION_REQUIRED`, ja agentti ajaa
  tietokannan päivityksen erikseen komennolla `aggountant home migrate --apply`. Se ottaa ensin koko kodista varmuuskopion ja tarkistaa sen.
  Vanhempi versio ei kuitenkaan avaa uudempaa tietokantaa, joten
  varmuuskopio on ainoa tie takaisin vanhempaan versioon. Projektin
  [muutosloki](https://github.com/aggountant/aggountant/blob/main/CHANGELOG.md)
  kertoo versio kerrallaan, muuttuuko tietokannan muoto ja mitkä komennot
  muuttuivat.

## Näin teet sen

1. **Pyydä agenttia päivittämään.**

   > Päivitä aggountant uusimpaan versioon ja asenna skillit uudelleen.

2. **Agentti asentaa uuden version** samalla tavalla kuin
   [ensimmäisellä kerralla](../start/install.md). Asennusohjelma hakee
   GitHubista uusimman julkaisun ja asentaa sen hakemistoon `~/.cargo/bin`.
   Se on sama hakemisto, johon lähdekoodista käännetty versio asentuu, joten
   asennusohjelma korvaa myös aiemmin lähdekoodista asennetun version. Jos
   koneellesi ei ole valmista pakettia, agentti kääntää uuden version
   lähdekoodista.

3. **Agentti asentaa skillit uudelleen.** Skillit on kirjoitettu saman
   version komentoja varten, joten ne asennetaan jokaisen päivityksen
   yhteydessä. Vanhat skillit ohjaisivat agenttia käyttämään komentoja, joita
   ei ehkä enää ole.

4. **Käynnistä agentti uudelleen**, jotta se lukee uudet skillit.

5. **Agentti päivittää tositetietokannan, jos uusi versio tarvitsee sitä.**
   Kuivaharjoitus kertoo, tarvitseeko koti päivitystä ja mitkä muodonmuutokset
   se tekisi. Se luettelee myös keskeneräiset ajot ja lähetykset, joiden
   lopputulos on vielä epäselvä: ne on syytä selvittää ennen kuin kirjanpitoa
   muutetaan. Varsinainen päivitys ottaa ensin koko kodista varmuuskopion
   (tositetietokanta SQLiten varmuuskopiointitoiminnolla, mukaan lukien
   kirjoittamaton WAL-sisältö, sekä ajotiedot, lähetysloki, arkistoidut
   liitteet, perustiedot ja muut kodin tiedostot), avaa ja tarkistaa
   varmuuskopion ja kertoo sen polun. Vasta sitten se päivittää tietokannan
   yhdessä transaktiossa ja tarkistaa vierasavaimet ja tositeketjun ennen
   uuden version kirjaamista. Uusi ja jo ajan tasalla oleva koti ei tarvitse
   tätä askelta. Varmuuskopioon ei kosketa, jos päivitys epäonnistuu; silloin
   komennon voi ajaa uudelleen.

   Varmuuskopio syntyy kodin viereen hakemistoon, jonka nimi on muotoa
   `<koti>-backup-v<vanha>-to-v<uusi>`. Voit antaa toisen, kodin ulkopuolisen
   hakemiston valitsimella `--backup-dir`. Jos haluat varmuuskopion omalle
   ulkoiselle levylle, anna sen polku tällä valitsimella.

6. **Agentti päivittää kodin perustiedot.** Uusi versio voi tarvita
   perustietoja, joita vanha versio ei kotia perustaessaan kirjoittanut:
   tilikartan kiinteitä kopioita, tilien ALV-rooleja ja maksutilien roolit eli
   tiedon siitä, minkä pankki- ja verotilien kautta ALV maksetaan ja
   palautetaan. Ilman maksutilien rooleja koti aukeaa, mutta ALV-ilmoituksen
   esikatselu pyytää tarkistamaan jokaisen ALV:n maksun.

   Agentti ajaa ensin kuivaharjoituksen, joka vain luettelee puuttuvat
   tiedostot, ja sen jälkeen varsinaisen päivityksen. Päivitys lisää
   puuttuvat tiedostot. Jos ALV-roolien tiedostoa ei ole muokattu ja uusi
   versio tuo siihen käännetyn verovelvollisuuden tilipareja, päivitys
   täydentää sen. Vanhat roolit säilyvät, joten aiemmin sinetöidyt tositteet
   tarkistuvat kuten ennenkin. Käytössä olevaa tilikarttaa päivitys ei
   vaihda. Muun tiedoston, jonka sisältö on kodissa eri kuin ohjelman mukana
   tulevassa, se jättää ennalleen ja kertoo siitä. Näin käy esimerkiksi, kun
   yritys on tuonut oman tilikarttansa.

7. **Vie muutokset versionhallintaan.** Lisätyt ja päivitetyt tiedostot
   näkyvät `git status` -tulosteessa, ja versionhallintaan vietyinä ne
   kertovat myöhemmin, mitä päivitys muutti.

<details>
<summary>Komennot, joita agentti ajaa</summary>

```sh
aggountant run list --open
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/aggountant/aggountant/releases/latest/download/aggountant-installer.sh | sh
cargo install --git https://github.com/aggountant/aggountant aggountant --locked
aggountant --version
aggountant skill install
aggountant home migrate --dry-run
aggountant home migrate --apply
aggountant home upgrade --dry-run
aggountant home upgrade --apply
aggountant run migrate --run-id cp-… --confirm
```

`curl`-komento asentaa valmiin paketin. `cargo install` kääntää ohjelman
lähdekoodista, ja sitä tarvitaan vain, kun valmista pakettia ei ole.

`home migrate --dry-run` kertoo, tarvitseeko tositetietokanta päivitystä ja
mitä se tekisi, ja luettelee keskeneräiset ajot ja epäselvät lähetykset. Se ei
kirjoita mitään.

`home migrate --apply` ottaa ja tarkistaa koko kodin varmuuskopion, päivittää
tositetietokannan ja kertoo varmuuskopion polun. Jos koti on jo ajan tasalla,
komento ei tee mitään. Jos varmuuskopion otto tai tarkistus epäonnistuu, kotia
ei muuteta (`BACKUP_FAILED` tai `BACKUP_UNVERIFIED`). Jos itse päivitys
epäonnistuu, muutos peruuntuu ja vanha tietokanta jää käyttöön
(`STORE_MIGRATION_FAILED`); varmuuskopio on tallessa ja komennon voi ajaa
uudelleen.

`home upgrade --dry-run` luettelee, mitä päivitys lisäisi, eikä kirjoita
mitään.

`home upgrade --apply` lisää puuttuvat tiedostot hakemistoon
`masterdata/reference/`. Maksutilien roolit ovat tiedostossa
`settlement-account-roles.json`. Olemassa olevista tiedostoista päivitys
muuttaa vain ALV-roolit (`vat-account-roles.json`), ja vain silloin, kun
tiedosto on tavu tavulta sellainen kuin aiempi aggountantin versio sen
kirjoitti ja uusi versio lisää siihen käännetyn verovelvollisuuden tilipareja,
esimerkiksi EU-tavaraostoille (`eu-goods`). Tulosteessa tällä tiedostolla on `"action": "update"`. Ennalleen jätetyt
tiedostot ovat kohdassa `skipped`. Toinen ajo ei tee mitään.

`run list --open` luettelee ajot, jotka eivät ole päättyneet, eli ovat
käynnissä, odottavat hyväksyntää tai aikaa tai tarvitsevat huomiota.
Jokaisesta näkyy työnkulku, kausi, tila ja avoin hyväksyntä. Tyhjä lista
tarkoittaa, että mikään ajo ei ole kesken.

`run migrate` tarvitaan vain, jos ajo jäi kesken ennen päivitystä.
</details>

## Valmis, kun

- `aggountant --version` näyttää uuden version.
- `aggountant home migrate --dry-run` kertoo, ettei päivitystä tarvita
  (`up_to_date`).
- `aggountant home upgrade --dry-run` ei enää lisäisi mitään, ja
  `masterdata_opens` on `true`.
- `aggountant voucher verify` vastaa `chain ok`.

## Rajoitukset

- Päivitys ei korjaa eikä korvaa tiedostoa, jonka se jätti ennalleen, eikä
  se voi lisätä ALV-rooleja tai maksutilien rooleja, joita ohjelman mukana ei
  tule kodin tilikartalle. Tarkemmin:
  [Yrityskoti ja käyttöönotto](../reference/status.md#yrityskoti-ja-käyttöönotto).

## Jos jokin menee pieleen

- Jos jokin ajo oli kuitenkin kesken ja sen jatkaminen antaa koodin
  `WORKFLOW_VERSION_MISMATCH`, ajon määritys on muuttunut versioiden välillä.
  Agentti voi siirtää ajon uuteen versioon. Siirto muuttaa ajon versiota
  pysyvästi, joten agentti pyytää siihen luvan.
- Jos komento pysähtyy koodiin `STORE_MIGRATION_REQUIRED`, koti on vanhempaa
  tietokantamuotoa kuin ohjelma. Mitään ei ole muutettu: agentti ajaa
  `aggountant home migrate --dry-run` ja sitten `aggountant home migrate --apply`.
- Jos `home migrate --apply` pysähtyy koodiin `BACKUP_FAILED`,
  `BACKUP_UNVERIFIED` tai `STORE_MIGRATION_FAILED`, kotia ei ole päivitetty tai
  päivitys peruuntui. Lue viesti; varmuuskopion polku on tulosteessa ja
  varmuuskopio on tallessa. Aja `aggountant home migrate --apply` uudelleen,
  tai palauta koti varmuuskopiosta
  ([Varmuuskopioi ja palauta kirjanpito](back-up-and-restore.md)).

## Katso myös

- [Asenna aggountant ja skillit](../start/install.md)
- [Kun jokin menee vikaan](../troubleshooting.md)
