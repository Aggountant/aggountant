# Result: company-home backup coverage

The Finnish and English guides now give the same backup and restore procedure:
copy the whole company home while nothing is writing to it, including hidden
and ignored files, and restore into an empty destination. The checklist names
the fiscal, personal-data and outbox databases with their SQLite sidecars; the
attachments, intake, year-end archive, run journals and state, obligations and
integration cursors; and the tax and filing profiles. Credential files,
certificates and private keys have a separate protected backup. Raw mail and
service responses are not part of the home; archived evidence is, and required
source material kept elsewhere needs its own backup.

## Evidence

- `crates/ledger/src/lib.rs` sets the default exclusions for fiscal and
  personal-data SQLite files and artifacts; `crates/broker/src/outbox.rs` and
  `crates/process/src/expense_claim.rs` add local exclusions for the private
  delivery database and claim drafts. Run state and profiles can be tracked
  but are only up to date in a directory copy, not necessarily in a clone.
- The CLI regression in `crates/cli/tests/it/file_vat_status_cli.rs` uses the
  existing scripted Vero adapter. It copies the idle source home, restores that
  backup to a separate path and reads the one unknown attempt from the restored
  outbox. Starting the same period is refused with `VAT_FILING_UNRESOLVED`;
  reconciliation reads a `Missing` answer without submitting and leaves the
  same attempt unresolved.
- The same regression checks a copy taken after opening the approval gate but
  before the attempt. The restored run still awaits approval and VAT status is
  `not_filed` with `authority_checked: false`. This is not proof of no filing.
  `crates/process/src/file_vat.rs` checks authority period status when starting
  a new run (where `Unfiled` or `Missing` allows a preview), not when approving
  a stale gate. The guide requires checking newer records and the authority
  before approving, resuming or starting any affected filing.

## Checks

- `cargo test --locked -p aggountant --test it file_vat_status_cli::`: six
  tests passed, including the backup/restore regression.
- `bash scripts/check-user-guide.sh`: passed, including the practice month.
- `bash scripts/ci-local.sh`: passed fmt, clippy, cargo-deny, stable and
  Rust 1.89.0 builds and tests, and the guide check.
- No live authority calls or restore from a live, writable SQLite database
  were tested. The instructions require an idle home and the CLI test uses a
  synthetic company and a scripted authority.

## Decisions for later review

- One stopped directory copy keeps the ledger, journals and delivery history
  together. Do not mix individual databases or run files across snapshots.
  No backup command, restore marker or automatic reconstruction was added.
- A pre-filing copy cannot reconstruct a later send. Prefer a newer intact
  copy; if none exists, resolve uncertainty with the authority and bring the
  records up to date with the bookkeeper before resuming filing. The guide
  does not infer a delivery outcome from a successful voucher-chain check or
  from a filing not yet being visible remotely.
- Reused the VAT status test and scripted adapter instead of adding a second
  test harness. The backup page owns the user's checklist; the home concept
  table explains the layout and what belongs in git.
