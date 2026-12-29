# Assessment: legacy manual VAT filing settlement

| # | Finding | Confirmation | Likelihood | Readability | Architecture | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Recovery commands did not quote shell-special evidence references | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX |
| F2 | Repeating an older replacement settlement could record a fictitious filing | CONFIRMED | OCCASIONAL | NEUTRAL | NONE | HIGH | FIX |

**F1:** `validate_evidence_ref` allows parentheses and apostrophes, and the command helper interpolated them unquoted into the printed command. Shell quoting is limited to arguments that need it, so ordinary references stay readable. A unit test covers both special and plain references.

**F2:** The settlement branch matched only pending slots; after a lost answer and repeat, `replace_vat_filing` checked idempotency only against the latest filing and could append an older manual replacement. An exact repeat now replays without a write, while the existing refusal for a plain second first-filing completion remains. The process test records two replacements, settles the older slot twice and verifies the history.

**Simplicity:** The change reuses the existing manual completion command and outbox settlement, adding only an optional evidence reference on the durable resolution and parsing for the existing revision table. It adds no new command, error code, or recovery engine; recovery guidance is built in one helper and shared by status, dispatch refusal and the completion guard.
