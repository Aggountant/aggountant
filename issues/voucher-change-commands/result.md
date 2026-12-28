# Result — voucher-change-commands (R7)

## What changed

Slice R7 exposes the editable-voucher journal to people and agents on an
explicit **trial home**, without converting or changing any normal home.

- **Trial homes (`crates/cli/src/main.rs`, `crates/ledger/src/lib.rs`):**
  `aggountant init --trial` initializes the editable-voucher journal and writes
  `trial.json` (`schema_version: 1`, `trial: "editable-vouchers"`). Plain `init`
  writes no marker and behaves exactly as before; `init --trial` on an existing
  home is refused by `ALREADY_INITIALIZED`. A journal store without the marker
  is refused with `TRIAL_HOME_REQUIRED`, and a marker with a non-journal store
  with `TRIAL_HOME_INVALID`; no conversion exists in either direction. Every
  successful command writing to a trial home carries `trial: true` in JSON and
  a trial line in text output. All CLI paths open a trial home with the journal
  gate (ledger, process engine, reports, export, VAT preview, bank import,
  captures, closing, and the year-end dry run). Authority commands (`file-vat`
  except `preview`, `file-wage`, `vero-fi verify`) and other unfinished trial
  paths (`run-payroll`, `close-year` writes except show/dry-run, `home migrate`)
  refuse by name with `TRIAL_UNSUPPORTED`. `doctor` accepts a healthy trial
  journal and reports marker/store disagreement.
- **Change commands (`crates/cli/src/voucher_change.rs`, `crates/ledger/src/lib.rs`, `crates/ledger/src/store/voucher_journal.rs`):**
  one `voucher change` command takes a small action JSON for `edit`, `split`,
  `merge`, `void`, `undo`, `rebook` and `evidence`. Writes take exact snapshots;
  stale targets refuse with `STALE_BASE_VERSION` naming the current live entry.
  Every change has `--dry-run` showing before/after, VAT and month-result
  effects, and open obligations/matched receipts, and an apply with
  `--approved-change-hash`. The approval hash binds the input and the journal
  changeset head; the writer rechecks the head inside its lock after target
  validation, and an already recorded request replays first. Missing
  obligation/receipt statements use the distinct
  `DEPENDENCY_STATEMENT_REQUIRED` code with JSON snippets; impossible changes
  remain `DEPENDENCY_PROTECTED`. Fields not used by an action (including
  statements on undo/rebook/evidence and `draft` together with `receipt`) are
  refused with `INVALID_CHANGE_REQUEST`. Drafts accept the full `VoucherDraft`
  wire shape (including `vat_expansion`) or a `receipt` proposal re-expanded
  through the Domain; dropping an existing VAT treatment is refused.
  `voucher seal` and receipt capture replay through the journal writer, and a
  repeated seal of a retired document reports its retired state and live
  document numbers instead of implying it is in the books.
- **Reads:** trial `voucher show` resolves a number, full ID or unique `v-`
  prefix and shows the slot, document, current entries, reversal navigation,
  last retired entry and history; `voucher history` lists who/when/why and the
  before/after entry states; `voucher changes [SEQ]` lists changesets or shows
  one; `voucher numbers` lists every number with its holder and retirement
  reasons.
- **Reports and exports:** the interim bridge now gives live trial vouchers
  their own immutable slot number in the monthly report sources and hledger
  export (with the voucher ID as an additional tag), so daybook, report, VAT
  preview and hledger export show each live voucher once with its number;
  retired numbers appear only in the register.
- **Bank import:** sets the journal change envelope so statement import and its
  repeat replay run on trial homes; voiding a bank-linked voucher refuses with
  `BANK_LINK_CONFLICT` explaining that the trial has no bank-exception CLI path.
- **Documentation and packaging:** new guide page
  `docs/user/{fi,en}/tasks/change-voucher-trial.md`, linked from both front
  pages, `correct-voucher.md`, `reference/commands.md` and a trial section in
  `reference/status.md`; new error-catalogue rows in both languages (including
  `CHANGE_PREPARATION_CHANGED`, `DEPENDENCY_STATEMENT_REQUIRED`,
  `DEPENDENCY_PROTECTED`, `STALE_BASE_VERSION`, `TRIAL_*`, `BANK_LINK_CONFLICT`,
  `VOUCHER_STATE_CONFLICT`); bundled Finnish `change-voucher` skill; CHANGELOG
  entry; `docs/user/practice/run-trial-practice-month.sh` practice script (also
  run by `scripts/check-user-guide.sh`).

## How verified

- `scripts/ci-local.sh` green through the memory-queued heavy wrapper: stable
  fmt, clippy `-D warnings`, cargo-deny, stable and MSRV workspace builds and
  full tests, user-guide check including site build and both practice scripts
  (`All local CI gates passed.`).
- Focused CLI tests `crates/cli/tests/it/trial_voucher_commands.rs` (6 tests):
  explicit trial init/no conversion/marker guard/authority refusal/doctor,
  dry-run/apply/stale/idempotency/state-drift and replayed-dry-run no-op,
  void/rebook/evidence/undo and retired sealing, ordinary work with
  capture-receipt obligation statement, and a deterministic random sequence on
  the built binary checking unique immutable dense numbers, live document
  counts, balanced daybook and one occurrence per live number in report and
  hledger export.
- Practice script `run-trial-practice-month.sh` passed: realistic Esimerkki Oy
  month (invoice #1 wrong account, receipt #2 wrong VAT, duplicate #3 voided,
  payroll #4 split and merged/undone, incident changes undone, final month
  result -3123.50 EUR, assets/equity 2407.50 EUR, VAT 31.50 EUR) checking all
  four outputs after every change and the sealed-month refusal.
- Reviews (stored beside the issue):
  - Focused `/llm-review` with `gpt-6-astra` (call
    `a57284ab742447438ea94de738cd9a0b`, attempt
    `5e1bc3895e0f4c12aa2fd5d53882e76d`, role finder at head `9e7e677`): two
    confirmed must-fix findings `F1` (approval not bound to previewed journal
    state) and `F2` (replayed dry run reporting fictitious impact), fixed in
    `95531ee` with regressions; `review.md`, `assessment.md`/`.json`.
  - Independent `/llm-review` with `claude-opus-5-6` (call
    `5d21753b0543481992cd589763943f2e`, attempt
    `68505890a5684db69a95128ce6483c76`, role verifier at head `95531ee`): both
    earlier fixes confirmed; five should-fix findings `V1`–`V5` (retired replay
    reporting, `doctor` on trial homes, statement-required versus impossible
    dependency refusal, ignored fields/dispositions, error-catalogue and bank
    refusal text), all fixed with regressions in the following commit;
    `review-opus.md`, `assessment-opus.md`/`.json`.
  - Model-performance receipt `2026-12-28-llm-review-voucher-change-commands`;
    `review-quality.py status` shows both call IDs `logged`.
- Every command in the practice script and the focused tests was run on the
  built binary. No failed required step remains.

## What was not done or not covered

- No R6 consumer/report format rewrite: the four outputs still use the interim
  mapped snapshot, now carrying the live voucher's own number and ID.
- No R8 v9-to-journal migration or trial-store conversion; no private-repository
  or real-company data; no authority contact.
- No CLI command yet for human bank-event dismissal/reinstatement; a trial
  refusal names that limitation instead of a non-existent command.
- `close-year` sealing and authority paths remain unavailable in trial homes by
  explicit refusal; the year-end dry run works.

## Decisions for later review

1. **Trial marker is a home-root `trial.json` and CLI gate choice.** The gate
   stays a library opening parameter, and only the CLI checks the marker before
   opening with `EditableVouchersGate::Enabled`. Alternative: store the flag in
   SQLite metadata, which would make converting a store easier and let a
   non-trial home be opened as one; the separate marker makes the explicit
   choice visible and refuses mismatches both ways.
2. **One `voucher change` command with an action field.** It covers all seven
   changes with one input shape and one dry-run/apply protocol instead of seven
   commands. Alternative: per-method subcommands duplicate the approval, hash
   and dry-run surface; the single protocol keeps the ordinary case small.
3. **Approval hash binds input and journal changeset head.** Request identity is
   derived from input only, and recorded requests replay before drift is
   rejected. Alternative: store preview records in the home (violates the
   no-write dry run) or bind only target snapshots (allows a previewed number
   or month figure to change silently).
4. **Dependency statement requirements use a new error code.** A missing
   obligation/receipt statement is `DEPENDENCY_STATEMENT_REQUIRED` and a dry-run
   `applicable:false` with JSON field snippets; an impossible change (period
   move, join of two debts, permanent protection) is `DEPENDENCY_PROTECTED`.
   Alternative: keep one code and string-match the ledger message in the CLI,
   which is brittle and gives the agent a wrong way forward.
5. **Edit drafts accept full `VoucherDraft` wire or `receipt`.** The full draft
   preserves `vat_expansion`; `receipt` re-expands a corrected proposal through
   the Domain. Alternative: accept only the compact draft input, which silently
   drops VAT-A provenance or forces hand-editing expansion internals.
6. **The interim reports/export show the slot number and keep the entry ID as a
   tag.** This is the small local fix that makes trial outputs speak by number
   while retaining exact identity; R6 can replace the projection wholesale.
7. **Re-sealing a retired document reports retired state instead of refusing or
   rebooking.** Keeping idempotent replay preserves the original-request
   contract, while the added state/live-number fields and human message prevent
   the false impression that the retired voucher is in the books; undo or
   rebook is named as the recovery.
