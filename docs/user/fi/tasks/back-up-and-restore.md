# Varmuuskopioi ja palauta kirjanpito

Git ei sisällä tositetietokantaa, arkistoituja liitteitä eikä kaikkia tietoja
viranomaisille lähetetyistä ilmoituksista. Varmuuskopio on tavallinen kopio
koko yrityskodista. aggountantissa
[ei ole yleistä varmuuskopiokomentoa](../reference/status.md#yrityskoti-ja-käyttöönotto):
ainoa varmuuskopio, jonka ohjelma tekee itse, on `aggountant home migrate --apply` -komennon ennen tietokannan päivitystä ottama ja tarkistama koko kodin
kopio. Sen polku kerrotaan tulosteessa.

## Ennen kuin aloitat

- Odota, että käynnissä olevat aggountant-komennot ovat päättyneet, ennen
  kuin kopioit tai siirrät kodin. Varmista, etteivät agentti tai muut ohjelmat
  käsittele kotia ennen kuin kopio tai siirto on valmis. Muuten kopioon voi
  päätyä saman työn tiedostoja eri hetkiltä.
- Varaa kopiolle paikka muualta kuin sieltä, missä koti on, esimerkiksi
  ulkoinen levy tai salattu pilvitallennus, johon vain sinulla on pääsy.

## Ota varmuuskopio

Ota kopio ainakin jokaisen kuukauden sulun jälkeen, jokaisen ilmoituksen
lähetysyrityksen jälkeen (vaikka vastausta ei saatu), kun epäselvä tulos on
selvitetty ja [ennen jokaista päivitystä](upgrade.md).

1. **Kopioi koko kotihakemisto uuteen kansioon**, myös piilotiedostot ja
   gitiin kuulumattomat tiedostot. Git-klooni tai pelkkä tositetietokannan
   kopio ei riitä. Tarkista, että mukana ovat seuraavat, jos ne ovat kodissa:

   - `fiscal.sqlite`, `masterdata/pii.sqlite` ja
     `integration/outbox/outbox.db`. Kopioi kunkin tietokannan rinnalta myös
     mahdolliset `-wal`- ja `-shm`-tiedostot ja muut SQLite-sivutiedostot.
     `integration/outbox/` kertoo, mitä yritettiin lähettää ja mikä vastaus
     saatiin, jos sellainen tuli.
   - `artifacts/` (arkistoidut kuitit, laskut ja tiliotteet), `intake/`
     (kohdistusehdokkaat ja kululaskuluonnokset) ja `archive/` (suljetun
     tilikauden arkisto).
   - `process/` kokonaisena (ajojen tapahtumalokit ja tila, velvoitteet) ja
     muu `integration/` (esimerkiksi tieto siitä, mihin asti tapahtumia on
     haettu). Pelkkä lähetyshistoria ei korvaa ajon tietoja.
   - Tilikartta, yrityksen tiedot ja ohjeet sekä asetukset: muun muassa
     `masterdata/reference/`, `knowledge/`, `masterdata/tax-payments.json`,
     `vero-filing.json` ja `.aggountant/` Tulorekisteri-profiileineen. Jos
     koti on git-repo, ota mukaan myös `.git/` ja muutokset, joita ei vielä
     ole kirjattu gitiin.

   Voit käyttää myös `aggountant home migrate --apply` -komennon ottamaa
   varmuuskopiota: se on koko kodista, ja tietokannat on kopioitu SQLiten
   varmuuskopiointitoiminnolla, joten myös kirjoittamaton WAL-sisältö on
   mukana. Komento tarkistaa kopion ennen kuin päivittää tietokannan ja
   kertoo kopion polun. Oletuksena kopio syntyy kodin viereen; valitsimella
   `--backup-dir` voit antaa toisen hakemiston kodin ulkopuolelta.

2. **Pidä salaisuudet ja erilliset aineistolähteet kodin kopion ulkopuolella.**
   Varmuuskopioi tunnustiedostot, varmenteet ja yksityiset avaimet erikseen
   suojatusti. Kopio sisältää ilmoitusprofiilit mutta ei tunnustiedostoja.
   Veron tunnustiedoston polku on koneen omassa asetustiedostossa, joka ei ole
   kodissa. Sen paikan kertoo `aggountant config path`. Älä tuo kotiin raakasähköposteja tai palveluiden
   raakavastauksia varmuuskopiota varten. Kotiin arkistoidut tositeliitteet
   kuuluvat kopioon; varmuuskopioi kodin ulkopuolella säilytettävä tarvittava
   aineisto erikseen, esimerkiksi vastaanottokuittaukset ja
   [vanhan järjestelmän arkisto](../start/move-from-another-program.md).

3. **Säilytä kopiot** kirjanpitolain
   [säilytysajan](../start/move-from-another-program.md#mitä-kerätään):
   tilinpäätös ja kirjanpidot vähintään 10 vuotta ja tositteet vähintään
   kuusi vuotta. Kopiossa on henkilötietoja, joten pidä se vain omassa
   käytössäsi.

## Palauta varmuuskopio

1. **Keskeytä ilmoitusten lähettäminen ja siirrä nykyinen koti talteen.**
   Älä poista sitä, vaikka se olisi vaurioitunut. Siinä voi olla tuoreempia
   lähetyslokeja tai vastaanottokuittauksia.
2. **Kopioi varmuuskopio tyhjään kohteeseen.** Älä yhdistä eri-ikäisten
   kopioiden tietokantoja ja ajotiedostoja. Jos polku vaihtuu, varmista
   agentin kanssa, että komennot käyttävät palautettua kotia. Tarkista
   ennen ilmoittamisen jatkamista myös viittaukset erillisiin tunnustiedostoihin.
   Uudella koneella [Veron tunnustiedosto otetaan käyttöön uudelleen](set-up-vero-api.md).
3. **Pyydä agenttia tarkistamaan tositeketju ja kaudet.** Vertaa viimeisen
   tositteen numeroa ja kausien tilaa siihen, mitä odotit. Kirjaa puuttuvat
   tapahtumat tarvittaessa uudelleen [kuiteista](record-receipts.md) ja
   [tiliotteista](import-bank-statement.md). Jos palautettu koti on vanhempaa
   tietokantamuotoa kuin asennettu ohjelma, komennot pysähtyvät koodiin
   `STORE_MIGRATION_REQUIRED`: aja silloin `aggountant home migrate --dry-run`
   ja `aggountant home migrate --apply`, joka varmuuskopioi palautetun kodin ja
   päivittää sen. Jos haluat käyttää kopiota vanhemmalla ohjelmalla, asenna se
   versio, jolla koti on kirjoitettu.
4. **Selvitä ilmoitusten tila ennen kuin hyväksyt, jatkat tai aloitat
   yhtäkään ilmoitusta.** Pyydä agenttia listaamaan avoimet ajot. Jos
   palautetussa kodissa näkyy keskeytynyt lähetys tai lähetys, jonka tulos
   ei ole tiedossa, [selvitä juuri sen tulos viranomaiselta](../troubleshooting.md#ilmoituksen-lopputulos-on-epävarma).
   Älä aloita samaa ilmoitusta uutena.

   Jos kopion jälkeen on voitu lähettää ilmoituksia, käy niiden kaudet ja
   ilmoitukset läpi uudemman kodin, kuittausten ja viranomaisen palvelun
   (esimerkiksi OmaVero tai Tulorekisteri) avulla. Tee näin, vaikka
   palautettu ajo odottaisi yhä hyväksyntää. Älä hyväksy lähetystä vain siksi,
   että kopiossa hyväksyntä vielä puuttuu. `file-vat status` voi näyttää
   vanhassa kopiossa `not_filed` kysymättä asiaa viranomaiselta.

   Suora ALV-ilmoitus tarkistaa kauden tilan uudelleen ennen lähetystä. Jos
   ensimmäinen ilmoitus jo näkyy, ohjelma ei lähetä sitä uudelleen. Korvaavan
   ilmoituksen yhteydessä kauden tilan ja voimassa olevan ilmoituksen on
   vastattava esikatselua. Tarkistus ei takaa, ettei ilmoitusta
   voi lähettää kahdesti: käsittely vie aikaa, ja ilmoitus näkyy OmaVerossa
   yleensä noin puolen vuorokauden kuluttua. Rajapinnan tilapalvelun viivettä
   ei ole testattu. Jos alkuperäisestä kirjanpitokodista on voitu lähettää
   ilmoitus, älä hyväksy sitä palautetussa kopiossa. Tarkista ensin OmaVero
   ja ota käsittelyviive huomioon. Älä lähetä tarkistukseksi. Jos ilmoitus
   on vastaanotettu tai lopputulos on vielä epäselvä, älä lähetä uudelleen.

   Palauta uusin ehjä kopio, jossa lähetyksen tiedot ovat mukana, jos sellainen
   on. Muuten aggountant ei voi palauttaa lähetyksen tietoja vanhasta
   kopiosta. Älä jatka kyseisten ilmoitusten käsittelyä, ennen kuin epäselvät
   lähetykset on selvitetty viranomaiselta ja olet täydentänyt tiedot
   kirjanpitäjän kanssa.

<details>
<summary>Komennot, joita agentti ajaa</summary>

```sh
aggountant config show
aggountant voucher verify
aggountant period show --period 2026-03
aggountant run list --open
aggountant file-vat status --period 2026-03
aggountant home migrate --dry-run
aggountant home migrate --apply
```
</details>

## Valmis, kun

`aggountant voucher verify` vastaa esimerkiksi:

```
chain ok — 42 live vouchers, 42 entries in the chain, head #42
```

Tositeketjun tarkistus ei todista, mitä viranomaisille on lähetetty.
Jatka ilmoittamista vasta, kun olet selvittänyt aiemmat lähetykset ja
palautetun kodin tiedot vastaavat niitä.

## Jos jokin menee pieleen

- Jos [ketjun tarkistus epäonnistuu](../troubleshooting.md#ketjun-tarkistus-epäonnistuu)
  palautuksen jälkeenkin, kokeile vanhempaa kopiota. Tarkista silloin
  lähetykset sen kopion ajankohdasta alkaen.

## Katso myös

- [Yrityskoti: mitä tallentuu minne](../concepts/company-home.md)
- [Päivitä aggountant](upgrade.md)
