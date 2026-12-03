# Review: camt-transfer-between-imported-accounts

- Skill: `/llm-review`, rigor **routine** (no migration, no authority
  filing). The surface is still treated as high-risk because it decides
  whether a bank import refuses or seals vouchers: a wrong refusal blocks a
  company's import, and a wrong acceptance books money twice.
- Scope: commit `3d5a861` against `380255d` (`crates/ledger/src/bank_event.rs`,
  tests, `crates/cli/src/input_help.rs`, the capture-receipt skill, the
  bank-import guide pages, CHANGELOG, `schema-plan.md`), then the fixes below.
- Finder: `gpt-6-astra`, one call (the diff plus `bank_event.rs`,
  `crates/import/src/lib.rs`, `crates/cli/src/bank_import.rs`, the issue and
  the plan). The finder found no code defects, so the verifier,
  `claude-fable-5-2`, got one focused false-negative question about that
  boundary: can the bank account be misidentified, or can a direct transfer
  still seal? The verifier reproduced its findings with the built binary in
  disposable homes. Two model calls.

## F1 (should-fix): a direct transfer to an imported account kept on a liability account still sealed

- Location: `crates/ledger/src/bank_event.rs`, `candidate_vouchers`, the
  account-kind filter on the bank leg.
- Claim (verifier): a bank leg was believed only on an asset account. A
  camt-fed credit or overdraft account kept on a liability account (for
  example 2600) never became an imported bank account. If its statement's
  incoming leg was booked through 1730 first, a direct contra to 2600 from
  the 1910 statement then sealed, and 2600 was debited twice. This is not a
  regression: the same input sealed before the change.
- Evidence: reproduced by the verifier; locally by
  `an_imported_credit_account_kept_on_a_liability_account_is_an_imported_bank_account`,
  which fails without the fix.
- Fix: a bank leg is believed on an asset or liability account.

## F2 (should-fix): one entry with a wrong `bank_account` marks that account as imported for good

- Location: `crates/import/src/lib.rs`, `check_bookings`.
- Claim (verifier): each assignment names its own `bank_account`, and nothing
  ties it to the statement's single IBAN. If one entry was booked on 1920 by
  mistake, 1920 counted as an imported bank account from then on, and a
  company with one imported account could later see
  `CONTRA_IS_IMPORTED_BANK_ACCOUNT` with a false message.
- Evidence: local read of `prepare` and `check_bookings`. Reproduced
  (per-entry slip) by
  `a_statement_whose_entries_name_different_bank_accounts_is_refused`.
- Fix: every assignment and binding of one statement must name the same
  `bank_account` (`INVALID_ASSIGNMENT`). A whole statement mapped to the
  wrong account is still possible. The IBAN-to-account relation is not
  recorded anywhere, so the voucher number in the message is the user's
  lead.

## F3 (should-fix): the guide and skill said 1730 nets to zero

- Location: `docs/user/{fi,en}/tasks/import-bank-statement.md`,
  `skills/capture-receipt/SKILL.md`.
- Claim (finder): 1730 is also the account for other short-term
  receivables, so its balance need not be zero after a correct transfer. The
  text told the agent to look for a missing statement whenever it was not.
- Fix: it is the transfer's own rows on 1730 that cancel out.

## F4 (should-fix): the schema plan said the candidate search skips other accounts' import vouchers

- Location: `schema-plan.md`, "The problem" and "What it enables".
- Claim (finder): this slice makes them candidates; what the schema change
  adds is the binding, not the detection.
- Fix: both passages reworded.

## Checked and sound (verifier)

- Every voucher the import can seal has its bank leg read back as
  `assignment.bank_account`. With a VAT treatment (no-vat, domestic, reverse
  charge, both partial variants) the expansion's `contra_account` is the bank
  account. Without one, the bank leg is first and every contra posting is on
  the other side. `VoucherDraft::new` does not reorder postings, and the
  legacy path seals the same drafts.
- A company with one imported account and a consistent `bank_account` gets no
  new stop, because both checks skip the entry's own account.
- Vouchers bound through `existing_vouchers` keep their own natural key and
  never mark an account.
- `booked` gating: a re-export of an earlier direct transfer is a duplicate
  observation, and neither new check runs on it.

## Residual

- Until the other account's first statement is imported, a direct contra
  seals (by design). The only safety net is then the amount, side and 7-day
  match on the other statement. A transfer between accounts in different
  currencies would not match. Only EUR statements have been tried.
- `voucher seal` does not reserve the `bank-import:` natural-key prefix. A
  hand voucher under that prefix could mark an account. No such producer is
  known.

## Dropped

None. Both finder candidates and both verifier candidates were confirmed.

## Coverage

Read: the whole diff, `bank_event.rs`, `crates/import/src/lib.rs`,
`crates/cli/src/bank_import.rs`, `crates/domain/src/vat/expand.rs` (expansion
contra account). Tested: the ledger and import suites, `import_camt.rs` (the
new transfer, liability and mixed-account tests), the full
`scripts/ci-local.sh`.
