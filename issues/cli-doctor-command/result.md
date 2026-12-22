# Result: read-only `aggountant doctor`

`doctor` reports the selected company home and how it won resolution, SQLite
store readability and schema versions, the voucher chain, active chart and VAT
roles, the selected skill installation, unfinished runs and uncertain filings,
and the local readiness of enabled Vero.fi and Incomes Register channels. The
human report puts problems first. JSON carries a stable ID, status, message and
fix suggestion for each check. Text and JSON both count `ok`, `warn`, `fail`
and `skipped`; a skipped dependency is not a pass. A failed check exits 1. No check calls an authority or the normal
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
  is not a live backup, and the home must be idle. If a store cannot be safely
  checked, it fails and dependent checks skip. That severity describes the
  diagnosis, not necessarily corruption. Retry with the home idle; if the
  temporary directory is the problem, make it writable and keep it outside
  the home. Multi-database rollback journals are not replayed because their
  super-journal can name paths outside the copy. A damaged WAL header is not
  silently ignored. SQLite still decides which frames are recoverable; a
  successful check is not proof against lost writes or arbitrary disk damage.
  The private directory is removed on normal exit. A synthetic SIGINT during
  copying left a private snapshot behind; tracked in
  [the interrupt-cleanup issue](../immoderately-lacking-hall/item.md).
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
  bundle, and the authority readiness evaluators. VAT diagnosis and dispatch
  share the journal classification and the filing-count threshold. A later
  entry in verified books can settle an uncertain journal. If the books are
  unavailable, an unknown rejection or interrupted send remains a warning
  with “Do not resend”; a success note alone cannot verify the fiscal entry.
- `run list`, VAT status, the dispatch guard and doctor use the same Run
  discovery rule: an empty or lease-only directory is not a Run. A corrupt
  journal, or Run state without a journal, stays visible in `run list`;
  unreadable inventory fails closed rather than hiding possible filings. Lease-before-journal creation itself
  remains in [its own issue](../run-lease-before-journal-check/item.md) because
  the lease is also used to create Runs, and many workflow verbs share it.
- Keep the shared SQLite snapshot opener in the CLI and the read-only
  inspection entry points in Ledger and Outbox for this PR. No new crate or
  writable store mode. Revisit placement and the `rusqlite` types in those
  entry points if a second caller needs this reader. The ordered check list
  is the only extension point; there is no plugin framework.
- The artifact check verifies directory access, not completeness. The
  [missing-artifacts issue](../markedly-earsplitting-foot/item.md) records a
  reproduced gap after a synthetic attachment was removed.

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
unknown. Before the manual filing, it also tests that corrupt and missing
fiscal files cannot suppress the journal warning. Other regressions check
unverifiable PII and outbox stores, a real refused reconcile that leaves no
Run to list, and a dangling entry or non-UTF-8 name that stops `run list`,
`file-vat status` and dispatch before a filing attempt reaches the outbox.
A partial restore that keeps VAT Run state but loses its journal is reported
as corrupt and also refuses a fresh filing.

### Built binary: damaged WAL and unwritable `TMPDIR`

Used an idle synthetic Esimerkki Oy home with a committed WAL-only change to
its chain head, and ran both the text and JSON commands. In each case the home
was unchanged (paths, file sizes, permissions, modification timestamps and
SHA-256 hashes). A repeat under a syscall tracer recorded no network calls.
The temporary directory in the last row was outside the home
and confirmed unwritable by the non-root test user (mode 0555).

| Case | Exit | `store.fiscal` | `ledger.voucher_chain` | Summary: ok / warn / fail / skipped |
|---|---:|---|---|---|
| Valid WAL, committed chain-head change (control) | 1 | `ok` | `fail` | 11 / 1 / 1 / 0 |
| WAL header checksum byte flipped | 1 | `fail` | `skipped` | 10 / 1 / 1 / 1 |
| WAL truncated to 10 bytes | 1 | `fail` | `skipped` | 10 / 1 / 1 / 1 |
| Valid WAL, unwritable `TMPDIR` | 1 | `fail` | `skipped` | 10 / 1 / 1 / 1 |

Both header failures advise keeping the WAL with the database and rerunning
with the home idle. The unwritable directory failure advises a writable
system temporary directory outside the home and rerunning doctor.

### Gates and scope

For the PR follow-up, `scripts/ci-local.sh` passed on Linux: formatting,
Clippy, cargo-deny, stable and Rust 1.89.0 builds and tests, the bilingual guide
and site checks, and the practice month. `bash scripts/check-user-guide.sh`
also passed separately.

The earlier store-reading review traced 19 doctor calls and found no
write-capable opens, writable shared mappings, filesystem mutations in the
home or skill directory, or network calls. The four calls that needed private
copies wrote only inside their temporary directories. See the
[store-reading review](review-sqlite-snapshot.md). Live concurrent writers,
macOS, real authority systems and credentials, and end-to-end unknown
Incomes Register outcomes were not exercised by this follow-up.
