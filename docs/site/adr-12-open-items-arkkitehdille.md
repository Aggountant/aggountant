# ADR-12 arkkitehdille: yleinen avoin erä ja selvityslinkki kirjanpitokannassa tositeketjun ulkopuolella

Tämä on yhteenveto ADR-12:n ehdotuksesta ohjelmistoarkkitehdille. Varsinainen päätös on [ADR-12](adr-12-open-items); tämä sivu ei päätä mitään uutta. ADR on ehdotus, kunnes tuotteen omistaja hyväksyy sen.

## Päätös

Avoin erä on saatava tai velka, jonka sinetöidyt viennit ovat synnyttäneet ja jota myöhemmät viennit eivät ole kokonaan selvittäneet. Erällä on synty (viennit saamis- tai velkatilillä), tunniste ja selvitykset (linkit selvittäviin vienteihin summineen). Avoin määrä johdetaan joka kerta näistä. Saldoa, maksettu-lippua tai tilaa ei tallenneta.

Malli on yleinen tuotteen omistajan linjauksen (1.12.2026) mukaan. Lajit ovat kululasku, myyntilasku, ostolasku, vero ja ennakko. Linkki on kaikille sama: tämä sinetöity vienti selvittää tämän summan tästä erästä. Laji tuo vain sen, miten erä saa tunnisteensa ja millä tilillä se on.

## Missä tieto asuu

- Tunniste, synty, selvitykset ja päivätyt faktat ovat kirjanpitokannassa tauluissa, joihin vain lisätään. Ne ovat tositteen tiivisteen ulkopuolella, kuten pankkitapahtuman identiteetti. Tositteeseen ne eivät mahdu, koska sinetöity tosite ei muutu ja selvitys syntyy vasta maksun sinetöinnissä.
- `natural_key` ei ole tunniste. Se pysyy idempotenssiavaimena, sitä ei voi korjata, ja yksi erä voi kattaa monta tositetta.
- Taulut ovat samat kaikille lajeille. `expense-claim-approve-seal` luo ne tyhjinä ainoassa migraatiossaan, eivätkä myöhemmät lajit tarvitse migraatiota. Kululaskukohtaiset taulut olisivat vaatineet toisen migraation, joka kopioi tuotannon kululaskut.
- Selvitetty summa tallennetaan linkille, koska yksi siirto voi maksaa kaksi erää. Se on kerran tehty kohdistuspäätös, ei saldo.
- Väärä rivi korjataan uudella rivillä, joka korvaa tai peruu sen ja kertoo syyn. Taulut eivät ole tiivisteketjussa, koska ne eivät muuta raportoitua lukua. Oma tarkistuskomento vertaa ne vienteihin, joita ne nimeävät.
- Tunnisteen antaminen jo sinetöidylle tositteelle tai jo sinetöidyn maksun linkittäminen kirjoittaa rivejä eikä sinetöi mitään. Näin toisessa järjestelmässä tehty lasku saa tunnisteensa myös jälkikäteen.

Sarakkeet, koodit ja komentojen nimet omistaa kukin toteutusissue.

## Invariantit

- **Ajastus on fakta, ei tila.** Se koskee mitä tahansa velkaa, ei kirjaa mitään eikä koskaan selvitä erää. Kirjaushetki tallennetaan, jotta "mitä sulussa tiedettiin" voidaan kysyä myöhemmin. Vanheneminen mitataan tuotujen tiliotteiden kattavuudesta, ei kalenterista. Ajastus on vanhentunut, kun tiliotteet kattavat päivän ja ajastettu määrä on yhä auki; aiempi osasuoritus ei kelpaa ajastetuksi maksuksi. Vanhentunut ajastus ei palauta erää maksettavien listalle.
- **Toinen selvitys hylätään siellä, missä se kirjattaisiin.** Avoin määrä lasketaan uudelleen samassa kirjoitustransaktiossa kuin linkki. Jo selvitetyn erän tai avoimen määrän ylittävä selvitys hylkää koko erän ja nimeää aiemman selvityksen.
- **Kohdistus on ehdotus.** Tuonnin esikatselu ehdottaa eriä viitteen (`camt-creditor-reference`), sitten summan, päivän ja vastapuolen nimen perusteella. Linkki syntyy vain ratkaisusta, jonka ihminen tai agentti hyväksyy ja joka nimeää erät ja summat.
- **Luku ei kirjoita.** Viikkonäkymä ja sulun varoitukset johdetaan samoista riveistä. Sulku vertaa saamis- ja velkatilien saldoa tunnistettujen erien avoimeen summaan ja nimeää viennit, joita mikään erä tai linkki ei selitä. Avoin erä ei estä sulkua.
- **Yritykset ilman eriä.** Migraatio luo tyhjiä tauluja. Tuonti ja sulut tekevät yhden indeksoidun olemassaolokyselyn ja ohittavat muun. Tunnistekentät ovat valinnaisia. Jokainen viipale todistaa tämän regressiotestillä kodilla, jossa ei ole eriä.

## Rajaukset

Laskutus, muistutukset, perintä, maksujen käynnistäminen, tallennettu saldo tai tila, erän sulkeminen ajastuksen tai ulkoisen tilan perusteella ja ulkoisen laskulistan peilaaminen. Kukin olisi toinen totuus, joka ajautuu erilleen tositteista, tai toisen järjestelmän työtä.

## Toteutusjärjestys

1. Kululasku: `expense-claim-approve-seal` (taulut), `expense-claim-status`, `expense-claim-payment-matching`, `expense-claim-payment-schedule` ja `open-item-link-correction`.
2. Myynti- ja ostolaskut sekä avoimien erien luettelo: `invoice-open-items`.
3. Viitekohdistus tuonnissa: `open-item-reference-matching`.
4. Verot: `tax-account-rollforward`, jotta ilmoitettu vero on erä samassa luettelossa.
5. Sulun saldotarkistus (`close-open-item-balance-check`) tulee kululaskuvelan tilille jo vaiheessa 1 ja muille tileille lajien mukana.

## Auki

ADR:n kahdeksan avointa kysymystä ovat tuotevalintoja (säännön sanamuoto, osamaksu, liikasuoritus, tuonnin pysähtyminen linkittämättömään vientiin, vanhentunut ajastus, ajastuksen näyttö, myyntilaskujen viikkonäkymän paikka ja kirjausajankohta). Yksikään ei muuta tauluja. Pankkiaineistosta riippuvat oletukset on merkitty ADR:ään tarkistamattomiksi.

**Lopputulos:** uusia rakenteita on yksi tauluperhe ja yksi tarkistus kirjoitustransaktiossa. Muu käyttää olemassa olevia polkuja: sinettiä, tiliotteen tuontia ja korjausta uudella rivillä.
