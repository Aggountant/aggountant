# Result: read-only `aggountant doctor`

`doctor` reports the selected company home and how it won resolution, SQLite
store readability and schema versions, the voucher chain, active chart and VAT
roles, the selected skill installation, unfinished runs and uncertain filings,
and the local readiness of enabled Vero.fi and Incomes Register channels. The
human report puts problems first. JSON carries a stable ID, status, message and
fix suggestion for each check; an earlier failure can leave a dependent check
`skipped`. A failed check exits 1. No check calls an authority or the normal
write-capable store openers, and there is no `--fix`.

## Decisions for later review

- **Fail** on an unresolved or uninitialized home, a failed store or schema
  check, an invalid chain or active chart, unreadable Run journals or an
  unclassifiable filing, and a broken profile or enabled filing channel.
  **Warn** for skill drift, absent personal-data/artifact stores that may
  legitimately be empty, pending Runs, locally uncertain filing outcomes and
  readiness warnings for an enabled channel. A filing warning says not to
  resend. Warnings are operational work to inspect, not proof of corruption.
  No outbox yet and no enabled direct filing channel are normal. A freshly
  initialized home passes the home checks; missing skills produce a warning.
- All three stores use an immutable, read-only open when there is no rollback
  journal and the WAL is absent or empty. The SHM file is an index, not store
  data. For a nonempty WAL or a rollback journal, SQLite reads or recovers a
  private copy outside the home; the actual inspectors still get read-only
  connections. The copy has the database and its relevant side file, not SHM.
  File identity and timestamps are checked for changes during inspection; this
  is not a live backup, and the home must be idle. If a copy cannot be made
  safely or interpreted, doctor warns and skips checks that depend on the store
  rather than calling it healthy or broken. Schema and integrity failures still
  fail. Multi-database rollback journals are not replayed because their
  super-journal can name paths outside the copy. A damaged WAL header is not
  silently ignored. SQLite still decides which frames are recoverable; a
  successful check is not proof against lost writes or arbitrary disk damage.
  The private directory is removed on normal exit; a process killed mid-check
  can leave the private directory behind.
- The selected home is the only filesystem location shown (with the user home
  prefix shortened to `~`). Diagnostics do not copy private filenames from
  other stores, identifiers, raw errors, credential paths, or certificate and
  profile data. Filing warnings point to the existing commands for details.
  By default the skill check uses the installer's default target. Previously an
  empty or absent default target returned `ok` with a no-drift message; it now
  returns `warn` and says other locations were not checked. `--skill-target`
  selects one explicit directory, with no discovery or remembered targets. A
  partial install is valid; installed skills and their requirements are compared
  to the bundle.
- The command reuses home resolution, the ledger verifier and masterdata
  reader, Run journal folding and filing outcome classification, the installer
  bundle, and the authority readiness evaluators. A VAT filing recorded in the
  verified books can settle a journal that still shows doubt. The shared
  SQLite diagnostic opener sits in the CLI rather than adding a crate or a
  new writable store mode. The ordered function list is the extension point;
  there is no plugin framework.

## Why outbox side files remain

The outbox and the two ledger stores enable SQLite WAL mode. SQLite normally
checkpoints and removes WAL/SHM when the last writable connection closes
without other users holding locks. A read-only last client or a process that
exits without closing can leave both files; a reader with no newer writes can
leave a zero-byte WAL, and committed, uncheckpointed writes can leave a nonempty
one. See SQLite's [WAL lifecycle](https://sqlite.org/walformat.html#file_lifecycles),
[idle-copy rules](https://sqlite.org/howtocorrupt.html#backup_or_restore_while_a_transaction_is_active)
and [journal format](https://sqlite.org/fileformat.html).

A synthetic `file-vat approve-filing` created and wrote the real outbox. Its
standalone clean close removed WAL and SHM, as confirmed by a syscall trace.
Reopening that outbox through the normal delivery-ledger path while an SQLite
read-only connection outlasted it reproduced the idle zero-byte WAL and SHM.
A committed fiscal write under the same overlap left a nonempty WAL after both
connections closed. No tested standalone aggountant command left a nonempty
WAL after a clean, uncontended exit; the exact original sequence is unknown.

## Verification

The synthetic CLI tests compare the content and modification times of the
company home and skill tree before and after the command. They cover a real
outbox with idle WAL/SHM, a committed WAL-only change to the chain, a damaged
WAL header, hot rollback, refusal when temporary storage is inside the home,
absent default and installed explicit skill targets, old fiscal and PII
versions, an uninitialized home, broken chain and chart data, warning-only
output, and redaction. The VAT status test follows an uncertain filing through
a later documented manual filing and checks that doctor no longer flags it as
unknown.

`scripts/ci-local.sh` passed on Linux: formatting, Clippy, cargo-deny, stable
and Rust 1.89.0 builds and tests, the bilingual guide and site checks, and the
practice month. A Linux syscall trace of the 19 calls in the synthetic doctor
suite found no write-capable opens, shared writable mappings, or filesystem
mutations in the home or skill directory, and no network calls. The four calls
that needed private copies wrote only inside their temporary directories.
macOS and real authority systems were not exercised locally. See the
[store-reading follow-up review and assessment](review-sqlite-snapshot.md).
