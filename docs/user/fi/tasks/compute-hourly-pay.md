# Laske tuntipalkka

`payroll compute` laskee yhden Suomessa TyEL-vakuutetun työntekijän
rahapalkan. Komento ei tallenna laskelmaa eikä sinetöi tositteita, maksa
palkkaa tai lähetä ilmoituksia Tulorekisteriin.

## Ennen kuin aloitat

- Varmista tunnit, tuntihinta, mahdollinen sunnuntai- tai pyhätyökorotus ja
  sopimuksen mukainen palkkapäivä. Komento ei ratkaise, mikä korotus kuuluu maksaa.
- Hanki maksuvuoden verokortti ja saman maksajan siihen jo laskema kertymä.
  Jos korttia ei ole, varmista, ettei edellisen vuoden prosenttia pidä käyttää,
  ennen kuin valitset kortittomuuden (60 %).
- Tarkista vakuuttajalta vakuutuskohtainen TyEL-kokonaisprosentti, älä käytä
  keskiarvoa. Varmista tapaturmavakuutuksen kattavuus ja prosentti, arvioi
  työnantajan työttömyysvakuutusmaksun alainen vuotuinen palkkasumma ja tarkista,
  saavuttavatko työntekijän vuositulot päivärahamaksun tulorajan.
  Päivärahamaksua ei vähennetä nettopalkasta uudelleen.

## Laske, tarkista ja hoida maksut ja ilmoitukset

```sh
aggountant payroll compute --help
aggountant --json chart list
aggountant --json payroll compute < hourly-pay.json
```

Käytä ohjeen JSON-esimerkkiä syötteen mallina, älä vakuutus- tai tiliohjeena.
Varmista ennen `only_payment_in_month`-valintaa, että tämä on työnantajan ainoa
palkanmaksu kuussa. Valitse kulu- ja velkatilit käytössä olevasta tilikartasta
ja tarkista tuloksen tilinumerot ja -nimet. Käytä työntekijästä
peitenimeä ja erästä yksilöllistä tunnistetta, joka ei sisällä henkilötietoja.
Älä lisää henkilötunnusta tai tilinumeroa. Säilytä syöte ja tuloste suojatussa
palkka-aineistossa, ei gitissä eikä jaetuissa lokeissa.

Tuloksessa näkyvät palkkarivit, vähennykset, nettopalkka, ennakonpidätyksen
osat ja jäljellä oleva verokortin tuloraja. Anna työntekijän saman työnantajan
aiemmat **maksuvuoden** kertymät, niin saat laskelmalle päivitetyt kertymät.
Anna nollat vain, jos ne on varmistettu. Ilman syötettä vuosikertymää ei näytetä.
Verokortin kertymä on eri asia: anna muutosverokortille siihen lasketut tulot,
ei koko vuoden tuloja.

1. Tarkista laskelma, maksa nettopalkka palkkapäivään mennessä ja anna työntekijälle
   palkkalaskelma. Jos toteutunut maksupäivä muuttuu, laske uudelleen.
2. Tarkista jokainen JSON-tuloksen `calculation.voucher_proposals`-kohta.
   Syötä vain `{draft, natural_key}` komennolle `voucher validate` ja
   hyväksymisen jälkeen komennolle `voucher seal`. Tilikauden vaihtuessa
   maksutosite nimeää tarvitsemansa jaksotuksen kentässä
   `requires_accrual_natural_key`. Jos saat molemmat ehdotukset, sinetöi ensin
   jaksotus. Jos se hylätään, älä sinetöi maksutositetta. Jos vastaava jaksotus
   on jo sinetöity, ohjelma ehdottaa vain maksutositetta.

   Jos tuloksessa on `calculation.voucher_blocker`, saat palkkasummat mutta et
   tositteita. Jos jaksotuskausi on suljettu eikä jaksotusta ole kirjattu,
   maksu ei voi purkaa sitä. Kirjanpitäjä ratkaisee, miten kulu kirjataan.
   Jos sinetöity jaksotus poikkeaa laskelmasta, selvitä ero kirjanpitäjän
   kanssa ennen maksun kirjaamista. Älä muuta tai kahdenna sinetöityä tositetta.
   Sama koskee tilannetta, jossa maksupäivä siirtyy jaksotuksen tilikaudelle.
   Jos jaksotusta on korjattu tai se on purettu erillisellä tositteella,
   tarkista myös nämä kirjaukset ennen maksutositteen hyväksymistä.
   Jos maksukausi on suljettu, selvitä, miten maksu kirjataan. Nämä ovat
   kirjauksen esteitä, eivät syitä lykätä palkanmaksua. Jos tapaturmavakuutuksen
   prosenttia ei tiedetä, laskelma ei myöskään näytä työnantajan kokonaiskulua.

   Jaksotus ei sisällä lomavelkaa; selvitä se erikseen. Täsmäytä pankkimaksu
   nettopalkkavelkaan. Älä kirjaa palkkakulua uudelleen.
3. Anna palkkatietoilmoitus Tulorekisteriin viiden kalenteripäivän kuluessa
   maksusta ja työnantajan erillisilmoitus seuraavan kuukauden viidenteen
   päivään mennessä. Laskelma näyttää määräpäivät ja tulolajit, myös
   erillisilmoituksen sairausvakuutusmaksun. Lisää työntekijän henkilötiedot ja
   eläkevakuutus asiointipalvelussa. Varmista tapaturmavakuutuksen tiedot ja
   ammattiluokka tai soveltuva vakuuttamisen poikkeustieto, sillä puuttuva
   maksuprosentti ei osoita poikkeusta. Jos työnantaja on työnantajarekisterissä
   eikä ansaintakuussa ollut maksuja, tarkista myös sen kuukauden erillisilmoitus.
4. Tarkista summa ja viite OmaVerosta ja maksa ennakonpidätys ja työnantajan
   sairausvakuutusmaksu kuukausiverokaudella seuraavan kuun 12. päivään mennessä.
   Maksa TyEL-, työttömyys- ja tapaturmavakuutukset laskujen eräpäivinä.
   Vertaa laskuja arvioituihin velkoihin ja kirjaa erot. Komento siirtää
   vapaapäivälle osuvat lakisääteiset määräpäivät, mutta ei laske vakuutuslaskujen
   eräpäiviä.

## Tuetut tilanteet

Maksupäivä vuonna 2026 tai 2027, yksi ansaintakuukausi, rahapalkka vähintään
100 €, ikä 19–62 vuotta ansainnasta maksuun, tavallinen suomalainen TyEL-vakuutus
ja ennakonpidätys sekä työnantajalla vain yksi palkanmaksu kyseisenä kuukautena. Arvioidun vuotuisen
palkkasumman pitää ylittää työttömyysvakuutuksen maksuvelvollisuuden alaraja,
mutta pysyä alemmassa maksuluokassa. Hoida muut tilanteet palkanlaskentapalvelussa
(esimerkiksi edellisen vuoden veroprosentti, puuttuva verokortin kertymä, YEL,
osaomistus, luontoisedut, ulosotto, lomakorvaus ja ryhmähenkivakuutus).
Vanha `run-payroll` ei laske uusia palkkoja.
