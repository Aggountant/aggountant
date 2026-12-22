---
created: 2026-12-22
updated: 2026-12-22
type: bug
status: fixed
priority: high
provenance: ai-review
source_ref: taskfleet:01maem7eqzaz4pxj4j1s42nbn6/review-finding:sha1:271eeda0a45d18dd67535d92f11550b07c2be012
review_source: ai-review
originating_run: 01maem7eqzaz4pxj4j1s42nbn6
originating_run_kind: spinoff
labels:
- ai-review-model:claude-fable-5-2
assessment_classification: CONFIRMED
assessment_outcome: SPIN_OFF
review_severity: must-fix
review_target: 62c3f15
lane: wage-reporting
lane_seq: 20
collision: [crates/broker/src/tulorekisteri.rs]
preparation: ready
closed: 2026-12-22
---

# A reused wage delivery reference can adopt an earlier report as the new payload

## Description

## Problem

An old earnings payment report can be mistaken for a newly approved payload after a company-home restore. The two payloads can have different amounts or pay periods while keeping the same business, source reference, employee and pay date. `WageReport::delivery_id` and `report_id` in `crates/domain/src/wage_report.rs` derive both references from that natural identity, not from the report contents.

## Reproduction shape and evidence

In a synthetic register, accept Esimerkki Oy's first report for EUR 120. Restore a home without the send or the receipt, and preview EUR 96 for the same payment identity. Have the register answer `DDVS0280` to the new send because its delivery reference has been used. Then have the status query return the accepted original delivery. The original delivery passes the status checks in `crates/broker/src/tulorekisteri.rs`: its delivery reference, report reference, actor and version all match. `reconcile_wage` in `crates/process/src/file_wage.rs` records the resulting API receipt as acceptance of the EUR 96 proposal. A later correction to EUR 96 can be rejected as unchanged while the report in force still says EUR 120. The code path is confirmable locally; no live interface was queried.

The [authority's 2026 error-code list](https://www.vero.fi/globalassets/tulorekisteri/dokumentaatio-2026/koodistot-virhekoodit-2026.xlsx) distinguishes a reused delivery ID (`DDVS0280`) from a reused report reference (`RDV0031`). The [2026 technical-interface guide §16.2](https://www.vero.fi/globalassets/tulorekisteri/dokumentaatio-2026/tekninen-rajapinta-tietojen-toimittamisen-ja-tietojen-jakelun-soveltamisohje-2026.pdf#page=115) documents lookup by the owner's delivery reference. The lookup does not return the contents of the old report to compare against the new approval.

## Expected

When the matching status record may be from an earlier delivery, do not claim that the current proposal was accepted or make it the verified input to a correction. Keep the no-resend fence and tell the operator how to compare and record what is on file. Preserve valid status recovery for an ordinary timeout; also consider a crash or timeout before `DDVS0280` is recorded. Do not equate this evidence problem with the separate `RDV0031` handling.

## Acceptance Criteria

- [x] A restored run cannot adopt the earlier wage delivery when the send reports reuse or the status echo does not match the approved creation time.
- [x] The same no-resend and e-service comparison path works after a crash before journalling. An ordinary timeout can still recover on a matching echo.
- [x] Manual references do not make unverified content the current wage proposal. The employer delivery identity and existing accepted reads remain unchanged.
- [x] Synthetic regressions, bilingual guide and full local CI cover the changed behavior.

## Resolution

### 2026-12-22T11:04:11Z · @issuectl

Known delivery-reference reuse now parks before an earlier status can be adopted. Other uncertain wage status results require the approved delivery creation instant, with e-service comparison and complete-manual when unverified. Full local CI passed; no live interface was called. The residual same-timestamp case after an unobserved reuse response is documented in result.md.
