# Vaihda tilikarttaversio tilikaudelle

Kun uusi tilikarttaversio lisää tilejä ja säilyttää vanhat tilit ennallaan, voit
ottaa sen käyttöön avoimelle tilikaudelle. Käyttöönotto ei kirjaa tositetta eikä
muuta jo sinetöityjä tositteita: uudet kirjaukset ja tilinpäätös käyttävät uutta
versiota siitä tilikaudesta alkaen, jonka valitset.

## Ennen kuin aloitat

- Yrityskoti on päivitetty komennolla `aggountant home upgrade --apply`, jotta
  uuden version tilikartta ja roolitiedot ovat kodissa.
- Mikään kauden sulku, tilinpäätösajo tai keskeneräinen ilmoitus ei ole kesken.
  Valittava tilikausi ja sitä myöhemmät tilikaudet eivät ole sinetöityjä.

## Näin teet sen

1. **Pyydä agenttia näyttämään tilikarttaversiot ja valinta.**

   > Näytä, mitkä tilikarttaversiot ovat käytössä ja mitkä voi ottaa käyttöön
   > tilikaudelle 2026.

2. **Agentti näyttää valinnan ja valmiuden.** Komento `chart editions` kertoo
   asennetut ja saatavilla olevat versiot, valitun version, valintarajat,
   tilikauden päivät ja sen, voiko version ottaa käyttöön tai poistaa
   käytöstä. Jos esteitä on, agentti kertoo, mikä ajo tai mikä sinetöity
   tilikausi ne aiheuttaa.

3. **Agentti valmistelee esikatselun.** Komento `chart activate --dry-run` tai
   `chart rollback --dry-run` tekee kaikki tarkistukset kirjoittamatta mitään.
   Se näyttää valinnan ennen ja jälkeen, tilikauden päivät, tili-eron,
   todistuksen siitä että uusi versio sisältää vanhan samoin merkityksin,
   vaikutettujen tositteiden ja kausien tilat sekä muutoksen tunnisteen
   (`plan_hash`).

4. **Tarkista ja hyväksy.** Katso, että valittu tilikausi ja versio ovat oikeat
   ja että tili-ero on juuri se lisäys, jonka hyväksyt. Kerro agentille, että
   hyväksyt esikatselun. Vasta sitten agentti ajaa saman komennon valitsimilla
   `--apply --expect <plan_hash>`.

5. **Agentti kirjoittaa valinnan.** Jos kirjanpito tai ajon tila muuttui
   esikatselun jälkeen, ajo kieltäytyy ja agentti tekee uuden esikatselun.
   Valinta kirjoitetaan yhtenä tiedostona; keskeytynyt yritys jättää joko vanhan
   tai uuden valinnan ja uusi yritys jatkaa siitä.

<details>
<summary>Komennot, joita agentti ajaa</summary>

```sh
aggountant home upgrade --dry-run
aggountant home upgrade --apply
aggountant chart editions --year 2026
aggountant chart activate --from-year 2026 \
  --version fi-general-2026@<64 merkin tiiviste> --dry-run
aggountant chart activate --from-year 2026 \
  --version fi-general-2026@<64 merkin tiiviste> --apply --expect <plan_hash>
```

`chart editions --year` näyttää version koko tunnisteen; kopioi se sellaisenaan
komentoon. `home upgrade --dry-run` kertoo, puuttuuko kodista uuden version
tilannekuva tai roolitiedosto. `chart activate --dry-run` ei kirjoita mitään.
`chart rollback --dry-run` ja sen `--apply --expect` toimivat samalla tavalla,
kun haluat perua viimeisimmän valintarajan ennen kuin uutta versiota on käytetty.
</details>

## Valmis, kun

- `chart editions --year 2026` näyttää, että valittu versio on se, jonka otit
  käyttöön, ja valintaraja on oikealla tilikaudella.
- `voucher verify` vastaa `chain ok`.
- Uudet tositteet ja tilinpäätös käyttävät uutta versiota; ennen valintaa
  sinetöidyt tositteet säilyttävät alkuperäisen versionsa.

## Rajoitukset

- Käyttöön voi ottaa vain arvioidun, täysin lisäävän version, joka säilyttää
  kaikki vanhat tilit samoina ja jolla on sama perhe ja hyväksytty rooliosa.
  Tilien poistaminen, nimeäminen uudelleen tai tyypin muuttaminen vaatii oman
  selvityksensä ja täsmäytyksensä. Katso
  [Mitä on valmista ja mitä ei](../reference/status.md#yrityskoti-ja-käyttöönotto).
- Peruutus (`chart rollback`) on mahdollinen vain viimeisimmälle valintarajalle
  ja vain ennen ensimmäistä pysyvää käyttöä: yksikin uuteen versioon sidottu
  tosite, muuttunut kauden tila tai sinetöity tilikausi estää sen. Peruutus ei
  poista asennettuja tilannekuvia eikä roolitiedostoja.
- Valinta ei muuta jo sinetöityä tositetta eikä salli kirjaamista suljetulle
  kaudelle. Uuden tilin käyttöönotto ei siirrä aiempia lukuja uudelle tilille.

## Katso myös

- [Päivitä aggountant](upgrade.md)
- [Valmistele tilinpäätös](year-end.md)
- [Yrityskoti: mitä tallentuu minne](../concepts/company-home.md)
