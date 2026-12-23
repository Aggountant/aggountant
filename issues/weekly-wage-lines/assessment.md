# Assessment: weekly wage lines

Reviewed snapshot `2ebb868`; fixes are in `45b0c63`. [Review and evidence](review.md).

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
| --- | --- | --- | --- | --- | --- | --- | --- |
| F1 | [Five completed workweeks refused](review.md#f1--should-fix-an-employee-can-complete-five-workweeks-in-a-month) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX, applied: the original binary refused five; the parent confirmed the pay basis is a completed workweek, not seven calendar days. Share one slot budget across all lines. |
| F2 | [Weekly voucher description says hourly wage](review.md#f2--later-review-the-voucher-description-still-says-hourly-wage) | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | DISCUSS separately: the label is not an amount error. Do not change voucher construction or sealed-request identity in this slice. |
| F3 | [Two-month rounding difference](review.md#f3--informational-rounding-a-week-split-across-two-months) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX, guide only: tell the caller to reconcile the two rounded shares; keep the specified calculation. |

**Counts:** FIX 2, FIX WITH CARE 0, SPIN-OFF 0, DISCUSS 1, DROP 0. No new issue
was filed. The maximum slot budget replaces the two count rules, not adds a
third. The same rounded time-rate lines still feed one calculation and one
voucher path. Strict input dispatch is limited to pay lines; there is no new
schema for hourly inputs or separate weekly store/workflow.

## F2: myöhempi päätös tositteen selitteestä

- **Milloin tämä näkyy käyttäjälle:** Kun kirjanpitäjä tarkistaa tai sinetöi
  komennon ehdottaman tositteen palkasta, joka on sovittu kokonaan tai osittain
  viikolta eikä tunnilta.
- **Miten se näkyy:** Ehdotuksen selite sanoo edelleen `Tuntipalkka` tai
  `Tuntipalkan jaksotus`. Palkkariveillä laskentaperuste näkyy oikein; summa
  ja tiliviennit vastaavat laskelmaa.
- **Miksi sillä on väliä:** Selite voi johtaa harhaan, kun tositetta luetaan
  yksinään. Pelkkä selitteen muutos voi myös vaikuttaa siihen, tunnistaako
  komento myöhemmin saman sinetöidyn jaksotuksen, vaikka kirjaukset täsmäävät.
- **Mistä päätös on kyse:** Päätetään erikseen, tarvitaanko viikkopalkan
  tositteelle yleinen palkkaselite. Jos selitettä muutetaan, tarkistetaan
  ensin, että uusintalaskenta löytää samalla tunnisteella jo sinetöidyn
  jaksotuksen, sekä säilytetään tuntipalkan aiemmat selitteet. Tämä toteutus ei
  muuta tositteen rakentamista eikä tee selitteestä laskentaperustetta.

**Ratkaistu haaran viimeistelyssä:** selitteet ovat nyt `Palkka` ja `Palkan jaksotus`.
Mikään julkaistu versio ei ole ehdottanut aiempaa selitettä, joten sinetöityä
jaksotusta ei voi jäädä tunnistamatta.
