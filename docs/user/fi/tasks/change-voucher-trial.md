# Muuta tositetta kokeilukodissa

Tämä sivu koskee vain **kokeilukotia**. Kokeilukodissa tositetta voi muuttaa,
jakaa, yhdistää, mitätöidä ja palauttaa sekä liittää siihen myöhemmin
todisteita. Kokeilukoti on tarkoitettu uuden tositemallin kokeilemiseen, ei
oikeaan kirjanpitoon: tavallisessa kodissa virhe korjataan edelleen uudella
tositteella ([Korjaa virheellinen tosite](correct-voucher.md)).

Kokeilukodissa jokainen muutos säilyttää vanhat tositteet ja numerot. Muutos
kirjataan uutena muutoksena, ja sen voi perua kokonaisena uudella muutoksella.
Kokeilukodista ei voi lähettää mitään viranomaiselle, eikä tavallista kotia voi
muuttaa kokeilukodiksi eikä kokeilukotia tavalliseksi kodiksi.

## Ennen kuin aloitat

- Käytössäsi on kokeilukoti, jonka olet perustanut komennolla
  `aggountant init --trial`. Tavallinen `init` ei tee kokeilukotia.
- Tiedät, mikä tosite on väärin. Jos et tiedä numeroa, agentti löytää sen
  päivän, summan tai liitteen perusteella.
- Kokeilukodissa tavallinen kuukausityö toimii: kirjaaminen, kuitit,
  tiliotteen tuonti, velvoitteet, palkkalaskelma, kuukauden sulku,
  ALV-esikatselu, kuukausiraportti ja tilinpäätöksen kuiva-ajo. Se, mitä ei
  vielä voi tehdä, kieltäytyy nimellä.

## Näin teet sen

1. **Pyydä agenttia.**

   > Tositteen 3 tili on väärin, sen pitäisi olla 7690. Korjaa se
   > kokeilukodissa.

2. **Agentti katsoo tositteen ja sen historian.** `aggountant voucher show`
   näyttää nykyiset viennit ja ALV-käsittelyn, `aggountant voucher history` ja
   `aggountant voucher changes` näyttävät paikallisen ajan sekunnin tarkkuudella,
   kuka muutti, miksi ja mitä sisällössä muuttui: tili, summa, ALV ja päivä.
   Numero kertoo tositteen ja tila sanotaan sanoin (`live`, `retired`);
   tarkka versio, tunniste ja tarkiste ovat `--json`-tulosteessa ja niitä
   tarvitaan vain, kun muutos sidotaan juuri siihen versioon, jonka näit.

3. **Agentti tekee esikatselun.** `aggountant voucher change --dry-run` näyttää
   ennen ja jälkeen, vaikutuksen ALV-ilmoitukseen ja kuukauden tulokseen sekä
   sen, onko tositteella avoin velvoite tai sovitettu kuitti. Esikatselu ei
   kirjoita mitään. Jos muutos koskee velkaa, agentti kysyy, jääkö velvoite
   voimaan vai päättyykö se, ja perustelee valinnan. Jos kirjaus osuu jo
   ilmoitettuun ALV-kauteen, agentti kertoo, että ilmoitus on tehtävä
   korvaavana ilmoituksena.

4. **Tarkista ja hyväksy.** Katso, että ennen- ja jälkeen-viennit ovat oikeat,
   että summa on oikealla tilillä ja että ALV-ilmoituksen ja kuukauden tuloksen
   muutos on se, mitä odotit. Hyväksy esikatselun `change_hash`illa. Jos
   kirjanpito on muuttunut esikatselun jälkeen, toteutus kieltäytyy ja kertoo
   nykyisen version.

5. **Agentti toteuttaa muutoksen.** Toteutus toistaa saman tarkistuksen ja
   kirjaa muutoksen uutena muutoksena. Sama pyyntö uudelleen palauttaa ensimmäisen
   tuloksen eikä tee uutta muutosta. Väärän muutoksen voi perua kokonaisena
   uudella muutoksella; sekään ei poista vanhaa, vaan kirjaa uuden askeleen.
   Numerot säilyvät: muokattu tosite pitää numeronsa, ja mitätöity tai yhdistetty
   numero jää numero-rekisteriin selityksineen. Rekisteri näyttää kullekin
   käytöstä poistetulle numerolle vain nykyisen tilan ja syyn; peruttu
   poistuminen ei jää siihen näkyviin. `aggountant voucher verify` kertoo erikseen
   elävien tositteiden määrän ja ketjun kaikkien merkintöjen määrän.

<details>
<summary>Komennot, joita agentti ajaa</summary>

```sh
aggountant --home ./kokeilu init --trial
aggountant --home ./kokeilu voucher show 3
aggountant --home ./kokeilu voucher history 3
aggountant --home ./kokeilu voucher numbers
aggountant --home ./kokeilu voucher verify
aggountant --home ./kokeilu voucher change --dry-run < muutos.json
aggountant --home ./kokeilu voucher change --approved-change-hash <tarkiste> < muutos.json
aggountant --home ./kokeilu voucher changes
aggountant --home ./kokeilu voucher changes 4
aggountant --home ./kokeilu file-vat preview --period 2026-03
aggountant --home ./kokeilu report statements --period 2026-03 --company "Esimerkki Oy"
aggountant --home ./kokeilu export journal --period 2026-03
```

Muutoksen muoto on `aggountant voucher change --help` -ohjeessa. Tavallinen
muutos on pieni JSON: toiminto, syy, tarkka versio ja uusi sisältö; harvinaisempi
jakaminen, yhdistäminen, palautus tai todisteen liittäminen on pidempi.
</details>

## Valmis, kun

- Muutos näkyy kuukausiraportissa, ALV-esikatselussa, päiväkirjassa ja hledger-viennissä
  oikein, ja jokainen elävä tosite näkyy niissä kerran omalla numerollaan.
- `aggountant voucher verify` onnistuu ja kertoo elävät tositteet ja ketjun
  merkinnät erikseen, ja `aggountant voucher history` näyttää, kuka muutti,
  milloin, miksi ja mitä sisällössä muuttui.
- Numero-rekisteri kertoo, miksi jokainen käytöstä poistettu numero on
  nykyisessä tilassaan poistettu.

## Rajoitukset

- Tositteen muuttaminen on toistaiseksi vain kokeilukodissa; tavallisessa
  kodissa korjaus tehdään uudella tositteella. Kokeilukodista ei lähetetä
  ilmoituksia eikä sinne tehdä v9-kodin muunnosta. Katso
  [Mitä on valmista ja mitä ei](../reference/status.md).
- Yhdistäminen koskee vain saman asiakirjan eläviä osia (esimerkiksi jaettuja
  osia). Lasku ja hyvityslasku tai kaksi eri kuittia ovat eri asiakirjoja, joten
  niitä ei yhdistetä; kukin korjataan tai mitätöidään omassa asiakirjassaan.

## Katso myös

- [Korjaa virheellinen tosite](correct-voucher.md)
- [Sinetöinti ja hyväksyntä](../concepts/sealing-and-approval.md)
- [Mitä on valmista ja mitä ei](../reference/status.md)
