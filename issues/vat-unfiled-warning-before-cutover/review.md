# Focused review: months before the mid-year move

Finder: GPT-6.3 Astra (`gpt-6-astra`), native call `04354fd752364058a6ed1fa3f5b752b1`. Snapshot: `4cad9a18` (the issue's first implementation commit). Scope: the diff `a1a2eef8..4cad9a18`, its tests, guide, help and skill, against `issues/vat-unfiled-warning-before-cutover/item.md`. The risk was wrong figures or owner wording in a mid-year move. All six findings were checked locally, confirmed and fixed in `4594cc1d` and the clippy follow-up; no second reviewer was needed.

## F1 — Must-fix: ordinary loan repayments are mistaken for corrections

Location: `crates/process/src/close_year/document.rs`, `reversal_canceled`.

Confirmed. The first version paired any two opposite posting sets. A loan paid out and an equal repayment therefore cancelled as if one were the other's reversal. Fixed by cancelling only pairs where at least one voucher is an opening candidate (marked or selected by the answer), so ordinary opposite events remain gross movements. Regression: `equal_loan_advance_and_repayment_are_not_cancelled_as_a_reversal`.

## F2 — Must-fix: an equity subtotal becomes a fictitious capital decrease

Location: `crates/process/src/close_year/document.rs`, `previous_carried_equity`.

Confirmed. `BS-LAIV` and other subtotal rows were included beside their children, so an unchanged SVOP fund produced a fictitious pre-move decrease on the subtotal. Fixed by skipping subtotal presentation rows when building carried equity.

## F3 — Must-fix: pre-move equity movements are reduced to net change

Location: `crates/process/src/close_year/document.rs`, `crates/domain/src/year_document/equity.rs`.

Confirmed. A net difference alone cannot show gross pre-move increases and decreases. Fixed by asking for gross pre-move increases and decreases in the equity answer (`before_move`) whenever both happened, checking that their difference equals the listed movement, and rendering them in the table and sentence. Existing simple answers remain valid. The main mid-year regression uses the new form.

## F4 — Must-fix: a quiet start to an ordinary year is declared filed elsewhere

Location: `crates/process/src/close_year.rs`, `first_program_period`.

Confirmed. Any first voucher in March classified January–February as another system's. Fixed by establishing the boundary only from a confirmed opening candidate; with no opening voucher, all unfiled periods stay in the ordinary warning. The owner wording also says they belong to the earlier system rather than claiming they were filed.

## F5 — Must-fix: a quarter overlapping migration is entirely excluded from missing VAT

Location: `crates/process/src/close_year.rs`, warning classification.

Confirmed. Comparing the period's start misclassified a quarter straddling the move. Fixed by classifying a period as earlier-system only when its last day precedes the boundary.

## F6 — Should-fix: confirmed opening selection does not update the VAT boundary

Location: `crates/process/src/close_year.rs`, `crates/process/src/close_year/document.rs`.

Confirmed. An unmarked opening identified through the interview did not change the draft warning, and a discarded earlier attempt could anchor the boundary. Fixed by deriving the boundary from the same confirmed, non-cancelled opening selection used by the interview and rebuilding the draft's VAT warning after active answers are known.

## Coverage

The finder inspected code and tests statically and ran nothing. The fixes were verified by the focused process tests, the full `scripts/ci-local.sh` gate (stable and MSRV, clippy, fmt, cargo-deny and user guide) and the built-CLI walk recorded in `result.md`.
