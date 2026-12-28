# Cash wage reporting — blocked

## Submission-safety base

Cherry-picked the 19 commits from the submission-safety branch in order. The
full workspace test suite passed afterward (1,517 tests, no failures).

The legacy payroll CLI still refuses `start` before creating a run; persisted
legacy runs still refuse approval, payment redrive and resume before exchange
because no legacy rate edition can be confirmed. Kept the CLI refusal in
`crates/cli/tests/it/run_payroll_cli.rs` and the persisted-run tests in
`crates/process/src/run_payroll/tests.rs`. The incoming CLI partial-payment
scenario and integration tests for retrying a timed-out or rejected legacy
payment have no reachable dispatch path on this branch and were not revived.
The broker outbox tests still cover refusal to resend after timeout; the
reachable VAT, travel-wage, wage-correction and employer-report changes and
tests came over with the series.

## Blocking prerequisite

The employee identity lookup does not read from an encrypted store on either
this base or the separate employee-entry branch. `SqlitePiiStore` constructs
`IdentityCipher`, which copies the serialized employee bytes unchanged on
write and read. The separate database and its Git exclusion do not provide
at-rest encryption. The employee-entry branch protects input at the terminal,
not the bytes written to SQLite.

The prerequisite is tracked in `@encrypt-employee-pii-at-rest`. This slice
changes neither the store nor the employee commands. No cash wage filing
implementation is included, none of its acceptance boxes are checked, and no
company home or authority endpoint was used. The base suite is not evidence
for the cash feature. The final feature gate, XSD validation and external
review/assessment were not run.

## Decisions for later review

- Stop until the employee identity lookup can require real encryption. Using
  the plaintext store would violate the filing requirement; importing the
  employee-entry branch would not address it. Do not substitute HETU on stdin
  or in arguments. Development used only repository tests and synthetic data.
- Keep the tested submission-safety history separate from the unreviewed
  feature sketch. The latter is not in this branch and should not be shipped.
