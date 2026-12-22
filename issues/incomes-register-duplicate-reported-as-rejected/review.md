# Focused review: Incomes Register duplicate-report recovery

The high-risk boundary is an irreversible second filing or a false acceptance.
GPT-6 Astra reviewed the initial diff (finder call `9091b8f272f945879e546c19732ebf9a`).
Claude Fable 5.2 independently reviewed the corrected diff (verifier call `14a96fb3b00947ea91d5972de27c6d27`). The review covered parsed feedback, send and status paths, outbox evidence, manual completion and correction provenance. Checks were synthetic; no register interfaces were exercised.

## F1 — Should fix: a manual receipt can affirm unverified wage content

`crates/process/src/file_wage_correction.rs`, `wage_report_status`: the initial patch only distrusted the local proposal when the journal contained a duplicate marker. Direct manual completion of an unknown send, including after an interruption between writing the outbox and the journal, could therefore mark different local content as current. This could hide the comparison warning and reject a needed replacement as unchanged. Confirmed and fixed: only API evidence, not manual references, sets it current. The verifier confirmed the provenance distinction, and the synthetic unknown-send manual and CLI correction tests pin it. The parser also handles an absent `ItemId` for a sole rejected item in a matched single-report delivery, as allowed by processing feedback §2.4.

## F2 — Must fix separately: a reused wage delivery reference can adopt an earlier report as the new payload

`crates/process/src/file_wage.rs`, `reconcile_wage`: the wage report and delivery references both derive from the same natural identity, not from amounts or the full request, and the status query uses that delivery reference. Under a restored home a `DDVS0280` reused-delivery response remains unknown, but a subsequent positive query for that reference can be the earlier delivery and still be journalled as if it verified the local payload. The [2026 technical-interface guide §16.2](https://www.vero.fi/globalassets/tulorekisteri/dokumentaatio-2026/tekninen-rajapinta-tietojen-toimittamisen-ja-tietojen-jakelun-soveltamisohje-2026.pdf#page=115) documents lookup by the owner's delivery reference. The adapter checks identifiers and version, not report content. This pre-existing problem is not the `RDV0031` report-reference path; a broader fix must preserve normal wage status recovery after a timeout, without guessing which delivery was accepted. Tracked separately in [the wage delivery-reference finding](../wage-status-adopts-earlier-report/item.md).

## Dropped candidates

- **Additional item errors:** mixed evidence intentionally stays unknown rather than being promoted to a positive duplicate verdict. Operator comparison remains safe; no evidence that recognizing a mixed response as a confirmed duplicate is justified.
- **Cancelled report:** the error proves a reused reference, not the current report status; the guide asks the user to check for a report in force, and never to adopt a cancelled report as the approved one. No evidence that this code is returned for the particular proposed cancelled employer scenario. The existing instruction to use the appropriate correction or cancellation procedure is not a new original filing suggestion.

The verifier found the matching `RDV0031` send/status paths and the per-attempt fence sound. Local CI passed; no new API command, migration, or retry path was introduced.
