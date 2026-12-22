# Varmuuskopioi ja palauta kirjanpito

Git ei sisällä tositetietokantaa, arkistoituja liitteitä eikä kaikkia tietoja
viranomaisille lähetetyistä ilmoituksista. Varmuuskopio on tavallinen kopio
koko yrityskodista. aggountantissa
[ei ole varmuuskopiokomentoa](../reference/status.md#yrityskoti-ja-käyttöönotto).

## Ennen kuin aloitat

- Varmista, ettei mikään aggountant-komento tai muu ohjelma kirjoita kotiin
  kopioinnin aikana. Odota, että käynnissä olevat komennot ovat päättyneet,
  ja pyydä agenttia olemaan aloittamatta uusia ennen kuin kopio on valmis.
  Muuten kopioon voi päätyä saman työn tiedostoja eri hetkiltä.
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

2. **Pidä salaisuudet ja erilliset aineistolähteet kodin kopion ulkopuolella.**
   Varmuuskopioi tunnustiedostot, varmenteet ja yksityiset avaimet erikseen
   suojatusti. Kopio sisältää ilmoitusprofiilit mutta ei niiden viittaamia
   tunnustiedostoja. Älä tuo kotiin raakasähköposteja tai palveluiden
   raakavastauksia varmuuskopiota varten. Kotiin arkistoidut tositeliitteet
   kuuluvat kopioon; varmuuskopioi kodin ulkopuolella säilytettävä tarvittava
   aineisto erikseen, esimerkiksi [vanhan järjestelmän arkisto](../start/move-from-another-program.md).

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
3. **Pyydä agenttia tarkistamaan tositeketju ja kaudet.** Vertaa viimeisen
   tositteen numeroa ja kausien tilaa siihen, mitä odotit. Kirjaa puuttuvat
   tapahtumat tarvittaessa uudelleen [kuiteista](record-receipts.md) ja
   [tiliotteista](import-bank-statement.md).
4. **Selvitä ilmoitusten tila ennen lähettämistä.** Jos palautetussa kodissa on
   kesken jäänyt lähetys, selvitä juuri sen tulos (katso ohjeet
   [ALV-ilmoitukselle](file-vat-direct.md#jos-jokin-menee-pieleen) ja
   [Tulorekisteri-ilmoitukselle](report-travel-allowances.md#näin-teet-ilmoituksen)).
   Älä aloita samaa ilmoitusta uutena. Jos kopion jälkeen on voitu lähettää ilmoituksia, käy niiden kaudet
   ja ilmoitukset läpi uudemman kodin, kuittausten ja viranomaisen palvelun
   (esimerkiksi OmaVero tai Tulorekisteri) avulla. Vanhan kopion
   `not_filed` voi tarkoittaa vain, ettei lähetystä ole siinä kirjattu.
   Älä lähetä tarkistukseksi, äläkä päättele ilmoituksen puuttuvan vain siksi,
   ettei se vielä näy palvelussa. Jos ilmoitus on vastaanotettu tai tulos
   jää epäselväksi, älä lähetä sitä uudelleen. Palauta uusin ehjä kopio, jossa
   lähetyksen tiedot ovat mukana, jos sellainen on. Muuten selvitä avoin
   tilanne viranomaisen kanssa ja sovi kirjanpitäjän kanssa, miten puuttuvat
   tiedot täydennetään ennen kuin jatkat ilmoittamista.

<details>
<summary>Komennot, joita agentti ajaa</summary>

```sh
aggountant config show
aggountant voucher verify
aggountant period show --period 2026-03
```
</details>

## Valmis, kun

`aggountant voucher verify` vastaa esimerkiksi:

```
chain ok — 42 vouchers, head #42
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
