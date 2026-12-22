---
created: 2026-12-15
updated: 2026-12-22
type: bug
status: fixed
priority: normal
provenance: chat
source_ref: taskfleet:01m9wpdch11y6wadp7s8hhwmkn/user-guide-sealing-not-law
originating_run: 01m9wpdch11y6wadp7s8hhwmkn
originating_run_kind: spinoff
closed: 2026-12-22
---

# User guide treats sealing at posting as a requirement of the Finnish Accounting Act

## Description

In both languages, `concepts/sealing-and-approval.md`, `tasks/correct-voucher.md`, and `start/practice-month.md` attribute immediate sealing, correction by separate voucher, or the internal period lock to the Finnish Accounting Act. For example, if Esimerkki Oy posts a purchase to the wrong account in an open period before the records have been used for reporting, the guide leads the agent to say that the law forbids a direct correction. The actual restriction in this example is aggountant's seal-on-posting rule.

## Sources and expected wording

- [Finnish Accounting Act (1336/1997), chapter 2, section 7(2)](https://www.finlex.fi/fi/lainsaadanto/1997/1336) prohibits changing or deleting the contents of the accounting records after the financial statements are prepared, or after a report under chapter 2, section 6 (such as a VAT return) has been filed or an interim financial statement or similar document based on the records has been published or made available to an outside party. Closing a period in the software is not itself one of those events.
- The [Finnish Accounting Board's guidance on accounting methods and records, 20 April 2021](https://kirjanpitolautakunta.fi/-/kirjanpitolautakunnan-yleisohje-kirjanpidon-menetelmista-ja-aineistoista-20.4.2021), section 3.1, explains that entries may be corrected directly within the applicable deadlines without a correction entry or separate correcting voucher, provided the statutory prohibition has not already taken effect.
- `docs/site/adr-5-seal-timing.md` distinguishes the product's design from the legal requirement. aggountant seals at posting so the hash chain preserves a single, verifiable record of the original voucher and any subsequent correcting vouchers.

Correct the Finnish and English guides and the style example. Have the shared agent role explain the restrictions as product rules. Keep the existing posting, correction and period-closing workflows unchanged; do not promise editable posted entries.

## Resolution

### 2026-12-22T06:22:29Z · @issuectl

The Finnish and English guides and shared agent guidance now distinguish aggountant’s sealing and closing rules from the Accounting Act’s prohibition after reporting or preparation of the financial statements. Sealed vouchers still cannot be edited; corrections use a new voucher. See assessment.md and result.md.
