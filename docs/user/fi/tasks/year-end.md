# Valmistele tilinpäätös

Kun tilikauden kaikki kuukaudet on suljettu, kokoat aineiston tilinpäätöksen
tekijälle ja kirjaat poistot, jaksotukset ja oikaisut tilinpäätösajolla.
Aineisto on kuukausiraportit ja sinetöidyt tositteet liitteineen. Voit
näyttää omistajalle tilinpäätöksen luonnoksen, mutta valmis allekirjoitettava
tilinpäätösasiakirja liitetietoineen, hallituksen ehdotuksineen ja
allekirjoituksineen tehdään toistaiseksi aggountantin ulkopuolella,
tilitoimiston tai kirjanpitäjän kanssa tai itse.

## Ennen kuin aloitat

- Vuoden kaikki kuukaudet on kirjattu, suljettu ja ALV ilmoitettu.
- Tilikausi on päättynyt: tilinpäätösajon voi aloittaa vasta viimeisen päivän
  jälkeen.
- Tiedät, kuka tekee tilinpäätöksen ja missä muodossa hän haluaa aineiston.

## Näin teet sen

1. **Tarkista vuoden tila.**

   > Näytä vuoden 2026 kuukausien tila ja tarkista tositeketju.

   Agentti näyttää jokaisen kuukauden tilan ja tarkistaa ketjun. Jokaisen
   kuukauden pitää olla `sealed` ja `vat_filed true`. Tilinpäätösajo vaatii
   vain, että kuukaudet on suljettu, joten ALV-ilmoitukset tarkistat itse.

2. **Pyydä tilikauden viimeisen kuukauden raportti.**

   > Tee joulukuusta kuukausiraportti HTML-muodossa.

   Raportissa on tase tilikauden viimeisen kuukauden lopussa ja tuloslaskelma
   tilikauden alusta.

3. **Kokoa luovutettava aineisto.** Pyydä agenttia kokoamaan kuukausiraportit,
   tositeluettelo ja arkistoidut liitteet kansioon, jonka voit antaa
   tilinpäätöksen tekijälle. Kerro tekijälle samalla avaavat saldot ja muu,
   mitä hänen pitää tietää, esimerkiksi hankinnat, joista tehdään poistoja.

4. **Sovi tekijän kanssa, mitä tilinpäätösajoon annetaan.** Poistot,
   jaksotukset ja oikaisut kuuluvat päättyneelle vuodelle, jonka kuukaudet on
   jo suljettu. Tilinpäätösajo (`close-year`) kirjaa ne seuraavan vuoden
   ensimmäiselle avoimelle kaudelle ja kohdistaa ne päättyneelle vuodelle,
   joten ne näkyvät oikean vuoden tuloksessa. Sovi, antaako tekijä
   poistettavat hyödykkeet, jaksotukset ja oikaisut ajoa varten.

   Ensimmäisessä aggountantilla tehtävässä tilinpäätöksessä annat jokaisen
   hyödykkeen ja sen menojäännöksen vuoden alussa edellisestä
   tilinpäätöksestä. Kun vuosi sinetöidään, aggountant tallentaa hyödykkeet
   ja niiden menojäännöksen vuoden lopussa, ja seuraavan vuoden ajo jatkaa
   niistä. Silloin annat vain uudet hankinnat ja kerrot, mitkä hyödykkeet on
   myyty tai poistettu käytöstä.

   Ajo laskee poiston hyödykeluokan enimmäisprosentilla. Jos yritys poistaa
   hyödykkeen muulla suunnitelmalla tai tilikausi ei ole 12 kuukautta
   (lyhyempi tai pidempi), anna poisto oikaisuna ja anna hyödyke luokan
   sijasta vuoden lopun menojäännöksen kanssa. Jokainen kirjanpidossa oleva
   poistokelpoinen hyödyke annetaan kummassakin tapauksessa, koska ajo vertaa
   hyödykkeitä kirjanpitoon; maa-alueet, ennakkomaksut, sijoitukset ja
   muut pysyvien vastaavien saamiset (`1060`, `1100`, `1190`, `12xx`) ovat
   rekisterin ulkopuolella, eikä niitä
   anneta `assets`-luettelossa. Jos hyödykettä ei poisteta lainkaan, sen ei tarvitse nimetä
   kulu- ja kertyneiden poistojen tiliä; muuten ne annetaan. Siirtyneelle
   luokattomalle hyödykkeelle, jolle ei kirjata poistoa, ajo antaa varoituksen
   `CLOSE_YEAR_ASSET_NOT_DEPRECIATED`. Tarkemmin sivulla
   [Mikä toimii ja mikä ei](../reference/status.md#tilinpäätös).

   Tuloslaskelmassa ja taseessa näkyy jokaisen rivin ja välisumman vieressä
   edellisen tilikauden luku. Jos edellinen vuosi on sinetöity aggountantissa,
   sen luvut tulevat kirjanpidosta automaattisesti. Jos se sinetöitiin
   vanhemmalla rivikaavalla, vertailu lasketaan tileittäin uudelle kaavalle ja
   laskelmassa lukee, että vertailu on luokiteltu uudelleen; aiemmin sinetöityjä
   laskelmia ei muuteta. Kun teet ensimmäisen tilinpäätöksesi aggountantilla,
   anna edellisen vuoden hyväksytyn tilinpäätöksen rivit syötteen
   `comparison`-kohdassa käyttäen laskelmien `row_id`-tunnuksia. Ohjelma
   tarkistaa, että rivit summautuvat, tase täsmää avaaviin saldoihin kun
   kirjanpidossa on aiempien vuosien toimintaa tai avaustosite on päivätty
   suljettavalle tilikaudelle, ja tulos omaan pääomaan, ja kieltäytyy
   nimeämällä rivin, jos jokin ei täsmää. "Siitä"-rivi ilman emoriviään tai
   emoriviään suurempana evätään. Jos aiempien vuosien toimintaa ei ole eikä
   avaustositetta ole tällä tilikaudella, rivi-, tase- ja tulos-tarkistukset
   tehdään silti ja vertailuun merkitään, ettei sitä voitu tarkistaa avaavia
   saldoja vasten. Jos
   edellinen vuosi on sinetöity aggountantissa, mutta sen lukuja ei voi esittää
   nykyisellä rivikaavalla (esimerkiksi kaava hylkää tilin), anna sen
   hyväksytyt rivit sen sijaan `entered`-muodossa; kuiva ajo nimeää tilin
   `comparison-required`-esteessä.
   Yrityksen ensimmäisellä tilikaudella kerro nimenomaisesti, että vertailua ei
   ole (`first_fiscal_year`); puuttuvaa `comparison`-tietoa ei tulkita
   ensimmäiseksi tilikaudeksi. Järjestelmän vaihtaminen kesken ensimmäisen
   tilikauden on sallittua: jos avaavissa saldoissa on aiemman vuoden tulos tai
   edellisten tilikausien voitto, kuiva ajo ja hyväksynnät varoittavat koodilla
   `CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT` ja nimeävät tilin, esimerkiksi `2250`,
   estämättä ajoa. Ensimmäisen tilikauden edellisenä päivänä päivätty avaustosite
   on dokumentoitu tapa aloittaa, ja siitä varoitetaan koodilla
   `CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY`; jos aiemmalla tilikaudella on muutakin
   kuin tämä avaus, ilmoitus ensimmäisestä tilikaudesta on väärä ja evätään.
   Jos edellinen tilikausi oli eri pituinen, sen päivämäärät
   näkyvät vertailussa. Rivi, jota toinen vuosi ei näytä, on siltä vuodelta
   nolla. Vertailu on osa hyväksyttäviä ja sinetöitäviä laskelmia, joten
   muuttunut vertailu vaatii uuden hyväksynnän.

   **Tulovero.** Toisella tilikarttaversiolla ajo laskee yhteisöveron
   kirjanpidosta muiden vuoden lopun kirjausten jälkeen ja ehdottaa
   verokirjauksen ensimmäiseen hyväksyntään. Tuloslaskelman verotilit lisätään
   takaisin, tilikartan tietoon merkityt vähennyskelvottomat kulut ja
   edustuskulujen puolikas lisätään sekä verovapaat tuotot vähennetään.
   Verokanta ja säännöt ovat vuosittain lähdetietoineen ohjelman mukana: 20 %
   verovuodelle 2026 ja 18 % verovuodesta 2027 alkaen; verovuosi on se
   kalenterivuosi, johon tilikausi päättyy, myös eripituisella tilikaudella.
   Vuotta ilman vahvistettua kantaa ei lasketa. Yleisellä tilillä (esimerkiksi
   `7790` muut liikekulut) olevaa saldoa, joka voi sisältää
   vähennyskelvottomia kuluja tai verovapaita tuottoja, ohjelma kysyy tilin
   nimellä kerran: anna osuuden summa ja perustelu syötteen
   `income_tax.differences`-kohdassa tilin numerolla. Muut kirjanpidosta
   näkymättömät erot annetaan samassa kohdassa perusteluineen:
   vähennyskelvottomat erät yleisellä tilillä, verovapaat tuotot ja verotuksen
   poistoero. Aiempien vuosien vahvistetut tappiot annetaan vuosineen ja
   summineen (`income_tax.losses`); jokaiselta tappiovuodelta ohjelma kysyy
   erikseen `ownership_change`-vastauksen siihen, muuttuiko omistus yli
   puolella, eikä itse päätä tappioiden menettämistä.
   Tappiovuodelta vero on nolla ja laskelma näyttää siirrettävän tappion. Veron
   määrä pyöristetään senttiin puolikkaat ylöspäin yhtenä nimettynä oletuksena,
   koska laki ei sano pyöristyksestä. Ennakot luetaan verotililtä `8900`;
   ehdotettu kirjaus kirjaa veron ja erotuksen toisen tilikarttaversion
   jaksotustilille `2761` (velka) tai `1751` (saaminen). Jos vero on jo kirjattu
   käsin, ohjelma ei kirjaa toista kirjausta vaan vertaa laskemaansa kirjattuun
   ja raportoi erotuksen. Ensimmäisellä tilikarttaversiolla tai valitsemalla
   `{"mode":"not_computed"}` voit antaa veron oikaisuna (`corrections`);
   laskelmat sanovat silloin, ettei ohjelma laskenut veroa. Ohjelma ei ratkaise
   konserniavustusta, koriperusteista tuloa, osakkeiden omistajayhteisön
   verovapautta eikä tee veroilmoitusta.

5. **Tarkista esikatselu ennen ajoa.**

   > Näytä vuoden 2026 esikatselu: kone 2 000,00 euroa koneisiin ja
   > kalustoon.

   Agentti näyttää hyödykkeet, menetelmän, prosentin ja poiston,
   tuloverolaskelman riveittäin tileineen tai syötteineen ja sääntöineen sekä
   tuloslaskelman ja taseen sellaisina kuin ne olisivat, kun syötteen poistot,
   jaksotukset ja oikaisut on kirjattu: tuloksen ennen veroja, verot,
   tilikauden voiton tai tappion, taseen loppusumman ja edellisen vuoden
   vertailuluvut sekä samat huomautukset, esteet ja varoitukset, jotka oikea
   ajo näyttäisi. Tarkista
   nämä luvut tekijän kanssa ennen kuin aloitat ajon; oikea ajo samoilla
   kirjoilla ja syötteellä antaa samat laskelmat. Poisto pyöristetään alaspäin
   senttiin, jotta se ei ylitä veron enimmäismäärää, ja tasapoistosuunnitelman
   viimeisenä vuonna poisto ottaa jäljelle jääneen senttijäännöksen, jotta
   hyödyke tulee kokonaan poistetuksi suunnitelman mukaan. Kuiva ajo ei kirjaa
   mitään. Negatiivinen oma pääoma ja ilmoittamattomat ALV-kaudet varoitetaan,
   mutta ne eivät estä sinetöintiä. Samoin varoitetaan, jos siirtyneelle
   luokattomalle hyödykkeelle ei ole kirjattu poistoa
   (`CLOSE_YEAR_ASSET_NOT_DEPRECIATED`) tai jos poistorekisterin piiriin
   kuulumattomilla hyödyketileillä (maa-alueet ja ennakkomaksut, sijoitukset ja
   pysyvien vastaavien saamiset) on saldoja (`CLOSE_YEAR_ASSET_OUTSIDE_REGISTER`).
   Hyödykerekisterin pitää täsmätä poistokelpoisten hyödykkeiden tilien saldoihin
   (maa-alueet, ennakkomaksut, sijoitukset ja pysyvien vastaavien saamiset eivät
   kuulu siihen); jos myyty tai romutettu hyödyke puuttuu
   `removed_assets`-luettelosta, ajo kieltäytyy ja kertoo tilin, kirjanpidon
   saldon, rekisterin arvon ja erotuksen. Jos ajo tarvitsee edellisen vuoden
   luvut eikä `comparison`-tietoa ole annettu, kuiva ajo näyttää silti muut
   esteet, varoitukset ja kuluvan vuoden luonnoslaskelmat ilman
   vertailusaraketta, kentällä `comparison_missing` merkittyinä, ja luettelee
   nimetyn esteen `comparison-required`, joka kertoo mitä antaa (myös
   `entered`-rivit sinetöidylle edelliselle vuodelle, jota nykyinen kaava ei
   voi näyttää). Oikea ajo
   evää syötteen yhä ennen mitään luomista, ja annettu mutta väärä vertailu
   evätään rivittäin myös esikatselussa; laskelmia ilman vertailua ei voi
   hyväksyä eikä sinetöidä.

6. **Näytä luonnos omistajalle ennen ajoa.**

   > Näytä tilikauden 2026 tilinpäätöksen luonnos.

   Agentti tekee luonnoksesta HTML-tiedoston ja antaa sen sinulle. Voit avata
   sen puhelimella tai tietokoneella tai tulostaa sen. Tiedosto tulee
   kansioon, jonka agentti valitsee, ja vain sinun käyttäjätunnuksesi voi
   lukea sen. Jokainen luonnos on uusi tiedosto: aiempaa ei korvata.

   Alussa on luettelo kaikesta, mitä on vielä hoidettava ennen
   allekirjoitusta. Sitten tulevat tulos ja asema muutamalla lauseella sekä
   tuloslaskelma ja tase. Niissä ryhmän osat ovat otsikon alla ja summa osien
   jälkeen, ja päärivien alla lukee, mitä rivi tarkoittaa. Luvut ovat samat
   kuin tilinpäätösajossa.

   Kaikki avoimet kaudet ovat yksi kohta, esimerkiksi ”Kaudet 1–6/2026 ja
   12/2026”. Ennen ensimmäistä tositetta tässä ohjelmassa olevat kuukaudet
   kuuluvat aiempaan järjestelmään: niiden ALV-ilmoituksia ei sanota
   puuttuviksi, ja tyhjä sellainen kuukausi vain suljetaan komennolla
   `aggountant run start close-period --period <kausi>` ja hyväksytään.
   Ohjelma ei merkitse tyhjää kuukautta suljetuksi itsestään, koska kauden tila
   on kirjanpidon tila ja ALV-ilmoituksen perusta. Jos kirjanpito siirrettiin
   kesken tilikauden toisesta järjestelmästä eikä avaavia tositteita ole
   merkitty, luonnos kysyy kerran, mitkä tositteet ovat avaavia saldoja.
   Avaavat saldot ovat avaus eivätkä tilikauden tapahtumia, ja oman pääoman ja
   johdon lainojen kysymykset kysyvät silti, mitä ennen siirtoa tapahtui,
   koska ohjelma ei tiedä sitä. Tilikauden jälkeisiä tapahtumia koskeva
   kysymys sanoo, että siihen voi vastata vasta tilikauden päätyttyä.

   Lue ensin alun luettelo. Vastaa kysymyksiin omin sanoin numeron mukaan,
   esimerkiksi ”2 Maija Malli yksin, 3 kyllä, 4 ei mikään näistä”. Harvinaiset
   asiat ovat yhdessä kysymyksessä: jos jokin niistä koskee yhtiötä, seuraava
   luonnos kysyy siitä tarkemmin. Muissa kohdissa *Puuttuu* tarkoittaa
   puuttuvaa tietoa, *Tarkista* varmistettavaa asiaa ja *Tee* tehtävää.
   Agentti kirjaa vastaukset yksi kerrallaan ja lukee takaisin, mitä niistä
   tulisi liitetietoihin. Kokoluokan, ohjelman laskemien poistojen menetelmät
   ja oman pääoman muutokset ohjelma ottaa kirjanpidosta. Uudessa luonnoksessa näet
   yhtiön tiedot, annetut liitetiedot ja hallituksen ehdotuksen. Jos korjaat
   vastauksen, aiempi jää talteen. Jos vastauksen perusteena ollut luku
   muuttuu, luonnos kysyy asian uudelleen. Puuttuvaa vertailua tai eräpäivää
   ei arvata.

   Päiväys ja allekirjoitukset viimeistellään erikseen. Luonnoksen vastaukset
   eivät siirry nykyiseen tilinpäätösajoon tai muutu hyväksynnöiksi.

   Luonnosta ei voi allekirjoittaa: siinä ei ole allekirjoituspaikkoja, ja
   jokaisella tulostetulla sivulla lukee Luonnos. Luonnoksen tekeminen ei
   muuta kirjanpitoa eikä tilinpäätösajoa. Kun jokin tieto muuttuu, pyydä uusi
   luonnos.

7. **Käynnistä ajo ja hyväksy sen vaiheet.**

   > Tee vuoden 2026 tilinpäätösajo: kone 2 000,00 euroa koneisiin ja
   > kalustoon, ei jaksotuksia eikä oikaisuja.

   Ajo pyytää hyväksynnät vuorollaan, ja ennen jokaista agentti näyttää,
   mitä olet hyväksymässä:

   1. oikaisukirjaukset: lasketut poistot, jaksotukset ja oikaisut
   2. tase-erittelyt
   3. liitetiedot: laskettujen poistojen menetelmät ja -prosentit; oikaisuna
      annetut tai perutut poistot eivät näy niissä
   4. tilinpäätöslaskelmat: tuloslaskelma ja tase

   Tilinpäätösajo käyttää pienyritysasetuksen (1753/2015, Finlex) liitteiden
   I ja V rivejä. Tarkista tuloslaskelmasta liikevoitto tai -tappio, tulos
   ennen tilinpäätössiirtoja ja veroja sekä tilikauden voitto tai tappio.
   Rahoituserät, tilinpäätössiirrot, tuloverot ja muut välittömät verot
   näkyvät erikseen. Tase erittelee oman pääoman ja laskee tilikauden
   tuloksen tulostileiltä. ALV-saaminen näkyy saamisena myös silloin, kun
   se on ALV-velkatilillä, ja pankkitilin ylitys näkyy lyhytaikaisena velkana.
   Jos saldoa ei voi sijoittaa luotettavasti, ajo pysähtyy ja nimeää tilin.
   Yleiset tilit, jotka eivät yksin kerro erän luonnetta, ovat edelleen
   evättyjä: `4100` varaston muutos, `8010` osinkotuotot ja `6100`
   arvonalentumiset. Evätessään ajo nimeää tilit, joita samaan erään tulee
   käyttää. Valitse tili erän luonteen mukaan: aineiden, tarvikkeiden ja
   tavaroiden varaston muutos on `4110`, valmiiden ja keskeneräisten tuotteiden
   varaston muutos `4200` ja valmistus omaan käyttöön `4300`; pysyvien
   vastaavien hyödykkeiden arvonalentumiset ovat `6110` ja vaihtuvien vastaavien
   poikkeukselliset arvonalentumiset `6120`, kun taas sijoitusten ja
   rahoitusarvopaperien arvonalentumiset ovat rahoituserissä (`8360` ja `8370`).
   Muut rahoitustuotot, kuten vaihtuvien vastaavien sijoitusten osingot ja
   kurssivoitot, ovat `8001`; tuotot muista pysyvien vastaavien sijoituksista
   ovat `8040`, osuuksista omistusyhteysyrityksissä `8020` ja saman konsernin
   yrityksissä `8030`; konserniyhtiöiden osuudet muista sijoituksista sekä
   konsernin sisäiset korot ovat `8041`, `8050` ja `8320`, konserniavustus
   `8840`, ja konsernisaamiset ja -velat ovat `1240`, `1722`/`1723`,
   `2521`/`2731`. Älä arvaa erää: jos erän
   luonne ei ole selvillä, selvitä se tekijän kanssa, ja korjaa väärälle
   yleistilille kirjattu saldo oikealle tilille oikaisutositteella. Jos tiliä ei
   ole, sovi erillisestä esittämisestä tekijän kanssa tai jätä kirjaus
   odottamaan tilikartan päivitystä. Myös saldo, joka on väärällä puolella eikä
   sille ole toisella puolella oikeaa riviä, evätään ja tili nimetään; korjaa
   se oikealle tilille ja puolelle oikaisutositteella ennen laskelmien
   hyväksyntää. Esikatselun ja laskelmien hyväksynnän huomautus erittelee sekä
   vuoden kuluessa erääntyvinä esitetyt saldot (`accounts`) että pitkäaikaisina
   esitetyt saldot (`long_term_accounts`). Tarkista eräpäivät: kirjaa
   lyhytaikaisen erän yli vuoden päästä erääntyvä osuus sopivalle saman
   luonteiselle pitkäaikaiselle tilille ja pitkäaikaisen erän vuoden kuluessa
   erääntyvä lyhennys lyhytaikaiselle tilille ennen hyväksyntää. Sijoitukset
   `1800` ja `1810` eivät ole saamisia. Pitkäaikaisille myyntisaamisille on oma
   tili `1701`, lainasaamisille `1711`, saaduille ennakoille `2522` ja
   ostoveloille `2523`, ja pitkäaikaisille saamisille omistusyhteys- ja
   konserniyhtiöiltä `1721`, `1723` ja `1240`. Kun tilikartassa on riville
   oma pitkäaikainen tili, tilit ilmaisevat jaon ja luonnos näyttää osat
   suoraan eikä kysy eräpäiväjakoa. Vaikka koko saldo olisi lyhytaikaisella
   tilillä, luonnoksen erääntymisluettelo ja huomautus muistuttavat
   tarkistamaan eräpäivät ja siirtämään yli vuoden päästä erääntyvän osuuden
   saman luonteiselle pitkäaikaiselle tilille ennen hyväksyntää. Muut rivit,
   joilla ei ole pitkäaikaista tiliä, kuten muut saamiset ja siirtoerät,
   näkyvät samassa luettelossa vuoden kuluessa erääntyvinä. Vain ensimmäisen
   tilikartan lainasaamisista, joilla ei ole siinä pitkäaikaista tiliä, luonnos
   kysyy, mikä osa saldosta erääntyy vuoden sisällä. Kirjaa siitä, ja muustakin
   rivistä ilman pitkäaikaista tiliä, jos osa erääntyy myöhemmin, päivätty peruste
   tilinpäätösajon syötteen `maturity`-aikatauluun (`version` 1, `period`
   `current` tai `entered`, `row_id`, `long_term` ja `source`). Silloin luonnos
   näyttää kaksi osaa omilla riveillään eikä enää kysy jakoa. Nolla `0.00`
   vahvistaa, että koko saldo erääntyy vuoden sisällä. Aikataulu ei muuta
   koskaan jakoa, jonka tilit jo ilmaisevat, eikä muuta laskelmien summaa, ja se
   sidotaan hyväksyntään ja arkistoon; muuttunut saldo, jonka vuoksi jako ei
   enää sovi, evää syötteen, ja sinetöidyn vuoden tarkistettu täydennys luetaan
   seuraavaan vertailuun. Jos vanhassa sinetöidyssä vuodessa ei ole täydennystä
   riville, jonka tilikartta ei pysty ilmaisemaan jakoa, anna sen päivätty jako
   `entered`-rivinä; jakoa, jonka edellisen vuoden tilit jo ilmaisevat, ei saa
   ohittaa. Vahvista luonnoksen erääntymisluettelo yhdellä
   `maturity`-vastauksella (`confirmed: true`), kun se vastaa sopimuksia. Uusi kaava ei muuta
   aiemmin sinetöityjä laskelmia eikä yrityksen käytössä olevaa tilikarttaa. Tarkista myös
   edellisen vuoden vertailu jokaiselta riviltä ja välisummalta. Vertailu
   kuuluu hyväksymääsi sisältöön, ja se tallentuu arkistoon laskelmien
   yhteyteen. Jos vertailu on luokiteltu uudelleen, tarkista että luvut
   vastaavat edellistä tilinpäätöstä.

   Hyväksyntä koskee täsmälleen sitä sisältöä, jonka agentti näytti.
   Ensimmäinen hyväksyntä sinetöi poisto- ja jaksotustositteet pysyvästi
   kirjanpitoon. Jokainen oikaisu sinetöidään omana tositteenaan ennen sitä,
   ja agentti pyytää hyväksyntäsi kullekin erikseen. Jos hylkäät jonkin
   vaiheen, ajo päättyy, mutta jo sinetöidyt tositteet jäävät kirjanpitoon.
   Viimeinen hyväksyntä sinetöi tilikauden, eikä sitä voi perua. Sen jälkeen
   ajo kirjoittaa hyväksytyt laskelmat, tase-erittelyt ja liitetiedot
   kirjanpitokodin tiedostoon `archive/<vuosi>/tilinpaatos.json`.

<details>
<summary>Komennot, joita agentti ajaa</summary>

```sh
aggountant period show --period 2026-12
aggountant fiscal-year show --year 2026
aggountant voucher verify
aggountant voucher list --posting-from 2026-01-01 --posting-to 2026-12-31
aggountant report statements --period 2026-12 --company "Esimerkki Oy" \
  --format html --output esimerkki-2026-12.html
aggountant close-year start --dry-run < tilinpaatos-2026.json
aggountant close-year document show --output luonnos-2026-1.html \
  < tilinpaatos-2026.json
aggountant close-year document show --run-id cy-… \
  --output luonnos-2026-2.html
aggountant close-year document update < vastaus.json
aggountant close-year start < tilinpaatos-2026.json
aggountant close-year seal-correction --run-id cy-… --correction <id>
aggountant close-year show --run-id cy-…
aggountant close-year answer --run-id cy-… --gate ApproveAdjustments --answer approve
aggountant close-year show --run-id cy-…
aggountant close-year answer --run-id cy-… --gate ApproveTaseErittelyt --answer approve
aggountant close-year show --run-id cy-…
aggountant close-year answer --run-id cy-… --gate ApproveLiitetiedot --answer approve
aggountant close-year show --run-id cy-…
aggountant close-year answer --run-id cy-… --gate ApproveStatements --answer approve
```
</details>

## Valmis, kun

- Tilinpäätöksen tekijällä on vuoden raportit, tositteet ja liitteet.
- Vuoden poistot, jaksotukset ja oikaisut on kirjattu tilinpäätösajolla ja
  tilikausi on `sealed`, tai olet sopinut tekijän kanssa toisin.

## Rajoitukset

- Ajo kohdistaa päättyneelle vuodelle vain omat kirjauksensa. Tosite, jonka
  kirjaat itse seuraavan vuoden kaudelle, näkyy seuraavan vuoden tuloksessa.
- Luonnoksen voi näyttää, mutta valmiin allekirjoitettavan
  tilinpäätösasiakirjan laatiminen liitetietoineen, hallituksen ehdotuksineen
  ja allekirjoituksineen, ilmoitus kaupparekisteriin ja yhtiön veroilmoitus
  tehdään yhä aggountantin ulkopuolella.

Tarkemmin: [Mitä on valmista ja mitä ei](../reference/status.md#tilinpäätös).

## Jos jokin menee pieleen

- Jos ajo keskeytyy, agentti voi näyttää avoimen vaiheen myöhemmin
  uudelleen.
- `OUTPUT_EXISTS` luonnosta tehdessä: samanniminen tiedosto on jo olemassa,
  eikä sitä korvata. Anna uudelle luonnokselle uusi nimi.
- Jos tilikausi ei ole vielä päättynyt, ajo evätään esteellä
  `year-not-ended`, joka nimeää ensimmäisen mahdollisen päivän.
- `CLOSE_YEAR_BLOCKED` ja este `asset-register-mismatch`: hyödykerekisteri
  ei vastaa poistokelpoisten hyödykkeiden tilien saldoja (maa-alueet,
  ennakkomaksut, sijoitukset ja pysyvien vastaavien saamiset `12xx` eivät kuulu
  rekisteriin). Viesti antaa
  tilit, kirjanpidon saldon, rekisterin arvon ja erotuksen. Tarkista, että
  jokainen kirjanpidon poistokelpoinen hyödyke on rekisterissä, jokainen
  rekisterin hyödyke kirjanpidossa ja että myynnit ja romutukset on kirjattu
  ja nimitetty `removed_assets`-luettelossa.
  Hyödyke, jonka poiston kirjaat itse oikaisuna, annetaan ilman luokkaa ja
  vuoden lopun menojäännöksen kanssa (`book_value_end`); jos se jätetään
  pois, ajo kieltäytyy tällä esteellä. Yritys, jolla on hyödykkeiden saldoja
  mutta ei rekisteriä, saa saman kieltäytymisen ohjeineen.
- `ASSET_BOOK_VALUE_END_REQUIRED` ja `ASSET_BOOK_VALUE_END_INVALID`: hyödyke
  annettiin ilman luokkaa ja ilman vuoden lopun menojäännöstä, tai
  menojäännös on negatiivinen tai suurempi kuin vuoden alussa. Anna arvo,
  joka hyödykkeellä on kirjanpidossa vuoden lopussa.
- `ASSET_DEPRECIATION_ACCOUNTS_REQUIRED`: hyödykkeeltä, jolle ajo kirjaa
  poiston, puuttuu kulu- tai kertyneiden poistojen tili. Anna molemmat tai
  jätä luokka pois ja anna vuoden lopun menojäännös sekä poisto oikaisuna.
- `STATEMENTS`: laskelmia ei voitu laskea tai vertailu ei täsmää. Viesti
  nimeää rivin tai tilin. Tarkista ensimmäisen tilinpäätöksen
  `comparison`-rivit, edellisen vuoden tili tai avaavat saldot ja korjaa
  syöte tai kirjaus ennen hyväksyntää. Kuivassa ajossa puuttuva tarvittava
  vertailu (myös sinetöidylle edelliselle vuodelle, jota nykyinen kaava ei voi
  näyttää) näkyy esteenä `comparison-required` ja luonnoslaskelmat on merkitty
  kentällä `comparison_missing`; oikea ajo evää sen yhä.
- `CLOSE_YEAR_NEGATIVE_EQUITY`, `CLOSE_YEAR_VAT_UNFILED`,
  `CLOSE_YEAR_ASSET_NOT_DEPRECIATED`,
  `CLOSE_YEAR_ASSET_OUTSIDE_REGISTER`,
  `CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT` ja
  `CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY` ovat varoituksia: ne näkyvät kuivassa
  ajossa ja hyväksynnöissä eivätkä estä sinetöintiä, jos luvut ovat oikein.
  `CLOSE_YEAR_VAT_UNFILED` erottaa ennen yhtiön ensimmäistä tositetta olevat
  kaudet aiempaan järjestelmään kuuluviksi; ne eivät ole tämän ohjelman
  ilmoittamatta jääneitä ilmoituksia. Negatiivinen oma pääoma, ilmoittamattomat
  ALV-kaudet, poistamatta jäänyt siirtynyt hyödyke, rekisterin ulkopuolisten
  hyödyketilien saldot, ensimmäisen tilikauden ilmoitus, jonka avaavissa
  saldoissa on aiempien tilikausien tulos tai voitto, ja aiemmalla tilikaudella
  päivätty avaustosite kannattaa silti
  tarkistaa ennen viimeistä hyväksyntää.
- Samalle tilikaudelle saa olla vain yksi avoin tilinpäätösajo. Uuden
  aloittaminen evätään koodilla `CLOSE_YEAR_ALREADY_OPEN`, ja viesti nimeää
  olemassa olevan ajon sekä komennot sen jatkamiseen tai hylkäämiseen.
- Hylätyn ajon jälkeen uusi ajo käyttää jo sinetöityjen poistojen,
  jaksotusten ja oikaisujen alkuperäistä kirjauspäivää, joten niitä ei
  kirjata uudelleen. Jos muutat jo sinetöidyn kirjauksen summaa tai muita
  tietoja, ajo evätään koodilla `CLOSE_YEAR_ADJUSTMENT_CHANGED`, viesti nimeää
  tositteen, ja erotus annetaan uutena jaksotuksena tai oikaisuna. Jos kyse
  oli poistosta, peru sinetöity poisto ja kirjaa oikea määrä oikaisuina sekä
  anna hyödykkeen `book_value_end`. Jos sinetöity poisto laskettiin
  virheellisestä, liian pienestä avaavasta menojäännöksestä, anna vanha
  hyödyke ennallaan `book_value_end`-arvolla 0.00 ja peru sen tosite, ja anna
  oikea hyödyke uudella `asset_id`-tunnisteella oikein luvuin.
- Jos sisältö on muuttunut vaiheen avautumisen jälkeen, agentti ei voi
  näyttää sitä etkä voi hyväksyä sitä. Hylkää vaihe ja aloita ajo alusta.
- Jos annat edelliseltä vuodelta siirtyneelle hyödykkeelle eri luvun kuin
  sinetöity vuosi, ajo kieltäytyy.
- Jos tiedoston `tilinpaatos.json` kirjoitus epäonnistuu, agentti kertoo sen
  ja kirjoittaa tiedoston uudelleen jatkamalla ajoa. Kirjanpito on joka
  tapauksessa oikein.
- `INCOME_TAX_INPUT_REQUIRED` ja este `income-tax-input-required`: yleisellä
  tilillä on saldo, jonka verollisuutta tai vähennyskelpoisuutta ei ole
  annettu, tai tappioiden kanssa ei ole kerrottu omistuksen muutoksesta. Anna
  summa ja perustelu `income_tax.differences`-kohdassa tai vastaa
  `ownership_change`-kenttään; tai anna vero oikaisuna valitsemalla
  `{"mode":"not_computed"}`.
- `INCOME_TAX_RATE_UNCONFIRMED`, `INCOME_TAX_RULE_UNCONFIRMED`,
  `INCOME_TAX_INVALID` ja `INCOME_TAX_UNAVAILABLE`: verovuoden kanta tai
  sääntö puuttuu, syöte on ristiriidassa tilikartan tai sääntöjen kanssa,
  tappio on vanhentunut, tai tilikarttaversiolla ei ole verotustilejä.
  Tarkista viesti; tarvittaessa anna vero oikaisuna `not_computed`-tilassa.
- `PERIOD_NOT_SEALED`: seuraavan tilikauden kuukausien kuukausiraportti
  torjutaan, kunnes tämä vuosi on sinetöity, koska sen tase alkaa tämän
  vuoden loppusaldoista. Kirjaaminen, kuukausien sulku ja ALV-ilmoitukset
  uudella vuodella eivät odota. Tarkemmin sivulla
  [Katso, miten kuukausi meni](monthly-report.md#jos-jokin-menee-pieleen).
- Jos aiempi, kesken jäänyt tilinpäätösajo on jo kirjannut osan
  kirjauksista, ota uuteen ajoon samat hyödykkeet, jaksotukset ja oikaisut
  samoin summin. Muuten ajo ei käynnisty tai sinetöi vuotta ja nimeää
  puuttuvat kirjaukset. Hyväksymäsi sisällön pitää kattaa jokainen
  kirjanpidossa oleva tilinpäätöskirjaus, myös sellainen, jonka aiempi ajo
  kirjasi uudelle vuodelle mutta ei vielä kohdistanut päätettävään vuoteen
  ja joka muuten jäisi uuden vuoden tulokseen. Jos tällainen kirjaus oli
  virheellinen, ota se silti mukaan ja peru se oikaisulla uudessa ajossa.
  Jos se oli poisto, anna sama hyödyke samoin luvuin, peruutus ja oikea
  poisto oikaisuina sekä hyödykkeen vuoden lopun menojäännös
  (`book_value_end`) sellaisena kuin oikaisut sen jättävät. Jos sinetöity
  poisto laskettiin virheellisestä, liian pienestä avaavasta menojäännöksestä,
  anna vanha hyödyke ennallaan `book_value_end`-arvolla 0.00 ja peru sen
  tosite, ja anna oikea hyödyke uudella `asset_id`-tunnisteella oikein luvuin.
  Kun yksi ajo on sinetöinyt vuoden, muut saman vuoden avoimet ajot voi vain
  hylätä.

## Katso myös

- [Kirjanpitäjälle](../concepts/for-bookkeepers.md)
- [Kaudet, sulku ja tilikausi](../concepts/periods.md)
- [Katso, miten kuukausi meni](monthly-report.md)
