# Result — voucher-reversal-conversion (R4a)

## What changed

The gated editable-voucher journal (schema v11) now stores every accepted entry and converts every change into one changeset that reverses its inputs and posts fresh entries. The model/wire layer has tagged reversals (schema v3), strict decoding/verification, typed `d-` document IDs and slot IDs; the domain layer derives signed effects for ordinary entries and exact negations for reversals across all VAT shapes and refuses direction checks on reversed legs.

The ledger writer exposes create, edit, split, merge, void, undo, rebook, evidence attachment and bank dismissal/reinstatement through one serialized writer. A logical slot owns one immutable number assigned at posting as the next number of the series (`MAX(number) + 1`, no holes filled, never reused). Edits keep the slot and number; split's named continuing part and merge's survivor keep theirs while other new parts get next numbers; voids, absorbed parts and dismissals retain their numbers in history; undo restores the same slot and number with a fresh entry ID; reversals own no slot/number. The number register returns assignment/posting/retirement/rebook events with actor, time, reason and replacement entry IDs.

Number tenure, release/reclaim, reserved/locked states, `lock_number`, `lock_numbers_for_artifact`, `lock_number_for_artifact`, citation locks and late locks are removed. Period close no longer assigns or locks numbers: approval binds ordered live `(slot, entry snapshot, number)` members and period predecessor, and the transition records and binds that exact ordered membership (`close_members`). The independent verifiers replay reversals, links, bank facts/transfers, undo/rebook, period transitions and number assignments/retirements; they prove sequential no-skip assignment to one slot forever, no shared live numbers, explained retirements and exact close membership, and reject the R4a tamper cases. Signed-effect reads verify the journal in the same transaction. Gate-off homes keep schema v9 bytes and behavior unchanged.

## Verification

- `scripts/ci-local.sh` green (fmt, clippy, cargo-deny, user guide check, workspace build/tests on stable and MSRV, macOS checks as configured).
- Focused ledger suite: 226 tests passing including new number-rule, close-binding, register, tamper, undirected randomized source-document and bank sequences; process `close_period` suite 31 tests passing.
- Focused review (`gpt-6-astra`, call `062e75675af04e20853a90e1656f6887`) F1-F10 fixed in `9187831`; independent review round 1 (`claude-opus-5-6`, call `379f762005a64a32ad9c6187f9222a8d`) V1-V10 fixed in `1899647`; immutable-number rule change (`6335e97`, `28aa5eb`); independent review round 2 after that change (`claude-opus-5-6`, call `4297538b5f5f4943aa83a9539e0a7f45`) V1-V4 fixed in `e44b4e6`. Review reports and assessments are stored beside the issue (`review.md`, `review-opus.md`, `assessment.md`, `assessment-opus.md`).

## What remained out of scope

- R5 process migrations (capture, receipts, intake, claims, payroll, close-year) and R6 consumer/report formats are left for their slices; R7 user commands and R8 v9 migration are not added.
- The editable-voucher gate stays closed for real homes; gate-off homes are untouched and there is no v10 trial-store converter.
- No real company data is used; tests use synthetic Esimerkki Oy data.

## Decisions for later review

- Numbers are part of the slot, not the entry: a voided/absorbed slot keeps its number in `voucher_slot` and no projection or counter is stored separately; the register derives explanations from append-only ops.
- Close approval binds exact ordered live members and snapshots with `close_members`; unrelated journal changes in other periods do not invalidate an approval (snapshot head is informational), while any membership/field/number change does.
- Undo ignores the target's original numbering changesets but restores each prior slot with its existing immutable number; undoing a creation retires the slot without releasing its number.
- Rebook creates a fresh slot/number and records `rebook.claimed` with the retired entry and output entry; the number register includes that explanation.
- Gated calculations still use the live slot number as a legacy bridge ordinal until R6 replaces synthetic numbered projections with typed reads.
