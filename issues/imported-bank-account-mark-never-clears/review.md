# Review: imported-bank-account-mark-never-clears

- Rigor: routine (no migration, no filing to an authority). Treated as
  high-risk anyway: the change loosens a refusal that stops money being
  booked twice.
- Scope: commit "bank import: let an assignment rule out an account marked by
  a mistaken import" (`crates/ledger/src/bank_event.rs`,
  `crates/import/src/lib.rs`, `crates/cli/src/bank_import.rs`, input help,
  the capture-receipt skill, the bank-import guide pages and error-code
  tables in en and fi, CHANGELOG, `crates/ledger/AGENTS.md`, the new CLI
  test).
- Reviewer: one independent `claude-opus-5-5` subagent, given the diff, the
  issue, the plan and the crate rules, not the author's conclusions. It read
  the code paths and ran the `import_camt` tests.

Checked and found correct: `BankEventBooking::New` and `PreparedEntryBinding`
are built in one place each (`crates/cli/src/bank_import.rs`); preview and
seal share `prepare()`, so both hash the list; an empty list leaves the hash
and the sealed bytes as before (`#[serde(default)]`, framed only when
non-empty); the override skips only `imported_account_contras`, so
`possible_bookings` and `not_booked_by` behave as before. The new field cannot
book money twice unless the user asserts that a real imported bank account is
not one, the trade-off the plan states.

## F1 (should-fix): the test did not show that the approval binds the list

The new test previewed and then sealed without `--approved-preparation-hash`,
so dropping the field from the hash would not fail any test.

## F2 (nit): the list was accepted unchecked

The entry's own `bank_account` and duplicates were accepted silently, against
the CLI canon's strict input validation. An account that is not marked, or
not in the chart, is also accepted.

## F3 (nit): error-code tables still opened with "through 1730"

The "what to do" column sent the user through 1730 first, the wrong route
when 1730 is the refused account.

## F4 (nit): input help lacked the "only when the user confirms" guard

The skill and the guides carry it; the input help, which agents read, did not.
