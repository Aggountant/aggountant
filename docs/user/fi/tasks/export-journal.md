# Vie kirjanpito hledgeriin

Voit viedä sinetöidyt tositteet tekstitiedostoksi, jota yleiskäyttöiset
kirjanpitotyökalut lukevat (hledger-päiväkirja, niin sanottu plain text
accounting). Niillä saat saldot, tilien tapahtumat ja omat kyselysi ilman
aggountantia. Vienti ei muuta kirjanpitoa.

## Ennen kuin aloitat

- Tositteet, jotka haluat mukaan, on sinetöity. Luonnokset, esikatselut ja
  hylätyt tositteet eivät tule mukaan koskaan.
- Jos jakso kuuluu uuteen tilikauteen, edellinen tilikausi on sinetöity
  tilinpäätösajolla, samoin kuin kuukausiraportissa
  ([`PERIOD_NOT_SEALED`](#jos-jokin-menee-pieleen)).
- Jos haluat tarkistaa tiedoston, [hledger](https://hledger.org) on
  asennettu. aggountant ei tarvitse sitä.

## Näin teet sen

1. **Pyydä agenttia.**

   > Vie maaliskuun kirjanpito hledger-tiedostoksi.

2. **Agentti vie** kuukauden, neljänneksen tai koko tilikauden sinetöidyt
   tositteet tiedostoon ja kertoo, montako tositetta siinä on ja mihin
   tiedosto tallentui.

3. **Tarkista tiedosto.**
   - Koko tiedoston saldot ovat samat kuin saman kuukauden
     kuukausiraportissa: tasetilit vastaavat kuukauden lopun tasetta ja
     tulostilit tilikauden alusta kertynyttä tulosta.
   - Jos jakso alkaa myöhemmin kuin tilikausi, tiedoston ensimmäinen
     tapahtuma on "Avaavat saldot". Siinä ovat tilien saldot jakson alkua
     edeltävänä päivänä: tilikauden avaavat saldot ja tilikauden aiemmat
     tositteet yhteensä. Pelkän jakson tapahtumat saat hledgerissä rajauksella
     `not:tag:opening`.
   - Jokaisen tapahtuman koodi on tositenumero, ja sen tunnisteissa ovat
     tositteen ketjuhash (`hash:`) ja tositepäivä. ALV-koodi on vientirivin
     tunnisteena (`vat:`). Tositenumerolla löydät sinetöidyn tositteen
     aggountantista.

<details>
<summary>Komennot, joita agentti ajaa</summary>

```sh
aggountant export journal --period 2026-03 --output esimerkki-2026-03.journal
aggountant export journal --fiscal-year 2026 --output esimerkki-2026.journal
aggountant voucher show 5
```

`--period` hyväksyy kuukauden (`2026-03`) tai neljänneksen (`2026-Q1`), ja
`--fiscal-year` koko tilikauden sen päättymisvuoden mukaan. Ilman
`--output`-valitsinta ohjelma tulostaa päiväkirjan. Olemassa olevan tiedoston
päälle ohjelma ei kirjoita.

hledgerillä tiedoston voi tarkistaa ja siitä voi kysyä esimerkiksi näin:

```sh
hledger -f esimerkki-2026-03.journal check --strict
hledger -f esimerkki-2026-03.journal balance
hledger -f esimerkki-2026-03.journal incomestatement not:tag:opening
hledger -f esimerkki-2026-03.journal register tag:vat=sales-domestic-standard
```
</details>

## Valmis, kun

- Ohjelma vastaa `wrote hledger journal for 2026-03-01..2026-03-31 to …`, ja
  `hledger balance` näyttää samat tilien saldot kuin maaliskuun
  kuukausiraportti.

## Rajoitukset

- Vienti tekee vain hledger-muotoa, ja yksi vienti kattaa enintään yhden
  tilikauden. Muut rajat ovat sivulla
  [Mitä on valmista ja mitä ei](../reference/status.md#vienti-muihin-ohjelmiin).

## Jos jokin menee pieleen

- `EXPORT_RANGE_SPANS_FISCAL_YEARS`: neljännes osuu kahdelle tilikaudelle.
  Vie sen kuukaudet erikseen.
- `OUTPUT_EXISTS`: samanniminen tiedosto on jo olemassa. Anna uusi nimi.
- `PERIOD_NOT_SEALED`: edellistä tilikautta ei ole vielä sinetöity, kuten
  sivulla [Katso, miten kuukausi meni](monthly-report.md#jos-jokin-menee-pieleen)
  kerrotaan.

## Katso myös

- [Katso, miten kuukausi meni](monthly-report.md)
- [Kirjanpitäjälle](../concepts/for-bookkeepers.md)
- [Mitä on valmista ja mitä ei](../reference/status.md)
