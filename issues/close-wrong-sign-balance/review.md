# Review: close findings

## Initial advisory checks

Astra reviewed the implementation diff for `close-wrong-sign-balance` and
`close-period-vat-uncomputable`. The review checked the approval snapshots,
classification of balances, and whether the close uses the VAT computation
that filing uses. It did not run tests; the assessment records local checks.

1. **Should fix, high confidence — provisional balances.** In
   `crates/process/src/close_period.rs`, the opening-balance fallback exposes
   current-year movements only. A single January payment of a December
   invoice could therefore be flagged as an opposite-side payable even though
   the actual balance is zero.
2. **Should fix, high confidence — long-term receivables.** In
   `crates/domain/src/statements.rs`, the receivables KPA row does not include
   the bundled chart's 1250 (long-term receivables); it maps to Investments.
   The same credit balance would be missed at both gates.
3. **Compatibility observation — already open gates.** A new warning changes
   the monthly content hash. A gate opened on a previous build can require
   rejection and restart even without a bookkeeping change. Unchanged content
   and the year-end artifact hashes are unaffected.

No change was identified to the VAT computation itself, filing output, or
presentation of the financial statements.

## Approval enforcement

Astra reviewed the refusal paths. Both guards run before `GateAnswered`;
rejecting an open gate is still possible. The monthly guard checks the current
findings even for old lock-only gates, and the year-end guard reads findings
from the balance specifications whose hash the gate bound. The review found no
production defect. It identified a missing durable test for successful approval
of a finding-free gate bound to the old content hash.

An approval already journalled before an upgrade can still resume after a
crash. The new rule applies to unanswered gates; it does not rescind a recorded
approval.
