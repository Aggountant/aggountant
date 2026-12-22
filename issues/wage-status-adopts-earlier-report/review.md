# Focused review: original wage status correlation

The boundary is irreversible authority submission: a status lookup must not record a different report as the approved bytes or make another original filing look safe. The finder, GPT-6 Astra (`d5deab5c05904c7c92733ebaf6ddc5e6`), received the initial diff and checked the classifier fix in the live worker tree. Claude Fable 5.2 independently verified timeout classification on `2d0f8ed` (call `02bea7ac0dbc48fabb43607d82678be9`). No reviewer or local verification called the live register.

## F1 — Must fix: ambiguous wage status shown as a rejection in correction status

`crates/process/src/file_employer_report.rs`, `classify`, consumed by `file_wage_correction.rs`: in the initial patch the new evidence marker fell through to `Rejected`, but `run show` said `OutcomeUnknown`. Locally confirmed and fixed: the shared journal classifier now reads the marker as `OutcomeUnknown`. The restored-home test asserts the correction status is unknown, with no current report before manual evidence.

## F2 — Must fix: explicit delivery-reference reuse can adopt a different employee's report

`crates/process/src/file_wage.rs`, `reconcile_wage`: an awaiting-approval backup restored after a successful send can be freshly approved at the original timestamp after an employee identity correction. When the register replies `DDVS0280`, the subsequent acceptance belongs to an earlier transmission. It can still echo the same creation instant, and feedback has no content or digest to compare. Confirmed by the approval path re-resolving HETU without changing the saved timestamp. The parent accepted the verifier's narrower rule: park immediately on known reuse. The synthetic same-timestamp changed-identity case checks the crash and outbox recovery path; even an identical replay with known reuse requires comparison.

## F3 — Should fix: process timeout test used the preview time as the query time

`crates/process/tests/it/file_wage.rs`, `unknown_is_reconcile_only_across_restart_and_reapproval`: swapping the query and approved timestamps at the process call site would not have been detected there. The regression now uses a later query time; the mock passes the original delivery echo through the real feedback parser.

## F4 — Should fix: an older execution marker can belong to a refused approval

`crates/process/src/file_wage.rs`, `reconcile_wage`: a pre-fix process could write `EffectExecuting` before Broker refused the changed bytes of a partially restored home. On restart the accepted outbox result could predate that marker. Reconciliation now compares the request hash before relying on such an attempt; it parks if the bytes cannot be verified. The partial-restore test covers the stale marker and also verifies that fresh changed approvals refuse before dispatch.

## Residual and scope

An ordinary timeout with no observed reuse verdict can still hide a collision if the earlier delivery had exactly the same creation instant and different content. This remains a limitation of the parent's no-wire-change decision, recorded in `result.md`. The copy of the receipt from a genuinely synchronous successful send stays unchanged; no evidence showed an earlier receipt can be returned as success to that send. Reduced subsecond precision, if encountered, would fail safe and require manual comparison; no live evidence indicates that normalization occurs. Guide wording and the retained-outbox refusal now provide the manual path. The current solution reuses the outbox fence, existing unknown/receipt states, and `complete-manual` rather than adding a tracking mechanism.
