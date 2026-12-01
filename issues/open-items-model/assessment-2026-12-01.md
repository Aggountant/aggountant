# Assessment of the second ADR-12 review (`review-2026-12-01.md`)

`/assess-findings` over the three findings and one uncertainty of the review of the rewritten ADR-12. All are DESIGN findings on `docs/site/adr-12-open-items.md`.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | A stale schedule was not detected on a partly settled item | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (applied) |
| F2 | KPL 2:4 cited without its second condition | CONFIRMED | RARE | IMPROVES | NONE | HIGH | FIX (applied; rule 1b does not drop it, the fix strictly improves accuracy) |
| F3 | The guard against an unlinked claim payment was built last | CONFIRMED | OCCASIONAL | NEUTRAL | MINOR | MED | FIX (applied) |
| U1 | Whether a part payment of an approved claim may be reported with the later date | UNABLE_TO_VERIFY | OCCASIONAL | NEUTRAL | MINOR | MED | DISCUSS (Rule 2: a product choice, carried as ADR-12 open question 2) |

FIX: 3   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 1   DROP: 0

Sources: each row is the heading of the same name in the review (finder `gpt-6-astra`, verifier `claude-fable-5-2`).

## Evidence

- **F1.** ADR section 5 and the schedule issue both said 'no settlement exists'; the schedule amount is optional and unused in the state; purchase invoices get the same states and can be partly settled or credited. Applied in the ADR, both companions and `expense-claim-payment-schedule`.
- **F2.** Finlex consolidated KPL 2:4.3 points 1 and 2 are joined by 'ja'; the research the ADR was written from states both. The fix strictly improves accuracy, so rule 1b does not drop it. Applied in the ADR and the bookkeeper companion.
- **F3.** `close-open-item-balance-check` needs only `expense-claim-payment-matching` for the claims account; open question 4 covers only import postings and only under answer (a); the ADR itself calls the unlinked posting the likelier double payment. Applied in section 10, the companions and the issue. This departs from the brief's order, where the balance check came last, for the claims account only.
- **U1.** Verifier refuted it as a defect: it is an open question with the partial link as option (b), and ADR-11 sections 6 and 11 date an offset on the day the difference is paid. Not refuted: ADR-11's advance precedes the payable. Verifying needs the Tax Administration's guidance or advice on part payments of approved cost reimbursements. Question 2(a) now states the consequence.

## U1 (DISCUSS)

- **Milloin tämä näkyy käyttäjälle:** kun hyväksytystä kululaskusta maksetaan vain osa (esimerkiksi väärin näppäilty summa) ja loput vasta seuraavassa kuussa.
- **Miten se näkyy:** suosituksen (2a) mukaan tuonti ei linkitä osamaksua kululaskuun, vaan ohjaa kirjaamaan sen ennakoksi, joka nimeää laskun. Kululasku näyttää avoimen määränsä ennakolla vähennettynä, ja Tulorekisteriin ilmoitetaan yksi maksupäivä: se, jona loppuosa maksetaan.
- **Miksi sillä on väliä:** ensin maksettu osa ilmoitetaan myöhemmällä päivällä. ADR-11 tekee näin matkaennakolle, mutta siinä raha maksetaan ennen kuin velkaa on. Mikään luettu lähde ei vahvista, että Verohallinto hyväksyy saman hyväksynnän jälkeen maksetulle osalle. Väärä maksupäivä voi tarkoittaa myöhässä annettua ilmoitusta.
- **Mistä päätös on kyse:** valitaanko (a) yksi maksupäivä ja ennakkokirjaus vai (b) osittainen linkki heti kaikille lajeille, jolloin kululaskulle syntyy kaksi maksupäivää eikä lähde kerro, miten rivit jaetaan ilmoitusten kesken. Kysymys on ADR-12:n avoin kysymys 2, ja sen teksti kertoo nyt epävarmuuden. Asian voi varmistaa Verohallinnon ohjeesta tai neuvonnasta ennen kuin `expense-claim-payment-matching` rakennetaan.

## Follow-up issues

None staged. The three fixes are applied in this change, and U1 is already carried as ADR-12's open question 2, which the product owner answers when accepting the ADR.

## Simplicity

The fixes add no structure. F1 replaces one condition with a more exact one, F2 completes a citation, and F3 moves an already filed slice's first part earlier instead of adding a second guard.
