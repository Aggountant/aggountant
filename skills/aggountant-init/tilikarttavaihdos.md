# Tilikarttaversion vaihtaminen

Kun uusi tilikarttaversio lisää tilejä ja säilyttää vanhat tilit samoina, sen voi
ottaa käyttöön avoimelle tilikaudelle myös sen jälkeen, kun kaikki kuukaudet on
suljettu, kunhan tilikautta ei ole sinetöity. Valinta ei kirjaa tositetta eikä
muuta sinetöityjen tositteiden tilikarttaa: ne säilyttävät version, jolla ne
sinetöitiin. Tarkista ensin `aggountant chart editions --year <vuosi>`: se kertoo
asennetut ja saatavilla olevat versiot, valitun version, valintarajat ja sen,
voiko version ottaa käyttöön tai perua. Puuttuvan version tilannekuvan ja
roolidatan hakee `aggountant home upgrade --dry-run` ja `--apply`.

Aja aina ensin kuivana ja näytä käyttäjälle valinta ennen ja jälkeen, tilikauden
päivät, tili-ero, vaikutettujen tositteiden ja kausien tilat sekä esteet. Vasta
käyttäjän hyväksynnän jälkeen aja sama komento valitsimilla
`--apply --expect <plan_hash>`. Kuiva ajo ei kirjoita mitään, ja `--apply`
laskee kaiken uudelleen ja hylkää vanhentuneen hyväksynnän.

```sh
aggountant chart editions --year 2026
aggountant chart activate --from-year 2026 \
  --version fi-general-2026@<64 merkin tiiviste> --dry-run
aggountant chart activate --from-year 2026 \
  --version fi-general-2026@<64 merkin tiiviste> --apply --expect <plan_hash>
aggountant chart rollback --from-year 2026 \
  --version fi-general-2026@<64 merkin tiiviste> --dry-run
```

Valittavissa on vain arvioitu, täysin lisäävä seuraajaversio ja vain yhtenä
rajan siirtona eteenpäin tai viimeisen valinnan laajentamisena aiemmalle
tilikaudelle. Älä muokkaa `masterdata/reference/chart_version`-tiedostoa käsin
äläkä yritä vaihtaa valintaa kopioimalla tai palauttamalla tiedostoja
versionhallinnasta silloin, kun edellistä versiota on jo käytetty: sinetöidyt
tositteet ja niiden tarkisteet sidotaan versioon. Jos käyttöönotto tai peruutus
kieltäytyy, viesti nimeää esteen ja seuraavan askeleen. Peruutus
(`chart rollback`) onnistuu vain viimeiselle valintarajalle ennen ensimmäistä
pysyvää käyttöä: yksikin uuteen versioon sidottu tosite, muuttunut kauden tila,
ilmoitus tai sinetöity tilikausi estää sen. Peruutus ei poista asennettuja
tilannekuvia eikä roolitiedostoja.

Kesken oleva kuukauden sulku, tilinpäätösajo tai selvittämätön ilmoitus estää
vaihdon. Aja tai hylkää se omilla komennoillaan; älä hylkää porttia väkisin äläkä
avaa sinetöityä kautta. Uusi valinta ei anna kirjata suljetulle kaudelle eikä
siirrä aiempia lukuja uudelle tilille. Uuden tilin käyttöönotto vaatii tavallisen
tositteen, ja tilinpäätös lasketaan valitulla versiolla.
