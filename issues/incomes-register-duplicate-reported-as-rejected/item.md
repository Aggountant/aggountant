---
created: 2026-12-22
updated: 2026-12-22
type: bug
status: fixed
priority: high
preparation: ready
closed: 2026-12-22
---

# A report the Incomes Register already holds is shown as a plain rejection

## Problem

Restore a company home from a backup taken before a wage or employer report was sent, and send the report again. The home does not remember the first send. The report reference (`ReportId`) is derived from the report's identity, so the Incomes Register refuses the new report with item error `RDV0031`: a report with this reference is already in force.

aggountant maps every refused delivery to `TULOREKISTERI_REJECTED` and drops the reason. The guide tells the user to give a rejected report in the e-service instead. Following it creates a second valid report, because the e-service entry has another reference. Changing `source_reference` and sending again has the same result.

`DDVS0280` (the delivery reference is already used) is already treated as an unknown outcome.

## Expected

A refusal that means "this reference is already registered" is told apart from other rejections. The program says that a report is already on file, that its content has not been verified, and that the next step is to compare it in the e-service. It does not suggest giving the report again and does not claim that the filed report equals the approved one.

## Acceptance Criteria

- [x] `RDV0031` is distinguished for wage and employer reports, both in the reply to a send and in a status query, without exposing personal data from the feedback.
- [x] The run does not become an accepted report without evidence, and no new send of the same report is offered. An existing recovery path lets the user record the verified filing, or the result says what is missing.
- [x] A restored-home regression test covers both report types and counts the sends.
- [x] Other rejections behave as before. Mixed or contradictory feedback stays on the cautious side.
- [x] The guide, in both languages, says how to proceed after a restore and in this case, and no longer sends the user to file a duplicate.

## Not included

Preventing the second request itself. That needs a record outside the restored home or a query across all filing channels, and is a separate decision.

## Resolution

### 2026-12-22T10:37:17Z · @issuectl

Matching RDV0031 feedback now parks wage and employer reports for e-service comparison; it neither becomes an ordinary rejection nor proves acceptance. The existing manual-evidence commands record verified references without resending. Synthetic send and status regressions, bilingual guide and full local CI passed; no live interface was called. See result.md, review.md and assessment.md. The different, pre-existing wage delivery-reference status gap is tracked separately in @wage-status-adopts-earlier-report.
