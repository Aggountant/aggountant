# Result: read-only `aggountant doctor`

`doctor` reports the selected company home and how it won resolution, SQLite
store readability and schema versions, the voucher chain, active chart and VAT
roles, the default skill installation, unfinished Runs and uncertain filings,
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
  initialized home passes without warnings or failures.
- An offline reader opens SQLite in immutable, read-only mode only when no
  journal, WAL or shared-memory side file is present. If a side file remains,
  the database check fails and its dependent checks do not claim success. This
  avoids both modifying a WAL and quietly reading a stale main database. The
  operator should wait until the other command has finished; stale crash files
  are a recovery situation, not things for doctor to delete.
- The selected home is the only filesystem location shown (with the user home
  prefix shortened to `~`). Diagnostics do not copy private filenames from
  other stores, identifiers, raw errors, credential paths, or certificate and
  profile data. Filing warnings point to the existing commands for details.
  Skill drift is checked only at the installer's default target: custom target
  paths are not recorded by the installer.
- The command reuses home resolution, the ledger verifier and masterdata
  reader, Run journal folding and filing outcome classification, the installer
  bundle, and the authority readiness evaluators. A VAT filing recorded in the
  verified books can settle a journal that still shows doubt. The shared
  SQLite diagnostic opener sits in the CLI rather than adding a crate or a
  new writable store mode. The ordered function list is the extension point;
  there is no plugin framework.

## Verification

The synthetic CLI tests compare the content and modification times of the
company home and skill tree before and after the command. They also cover an
existing outbox, surviving WAL and shared-memory side files, old fiscal and
PII versions, an uninitialized home, broken voucher-chain and chart data,
warning-only output, and disclosure redaction. The VAT status test follows an
uncertain filing through a later documented manual filing and checks that
doctor no longer flags the outcome as unknown.

`scripts/ci-local.sh` passed on Linux: formatting, Clippy, cargo-deny, stable
and Rust 1.89.0 builds and tests, the bilingual guide and site checks, and the
practice month. A Linux syscall trace of a healthy synthetic home showed no
write-capable file opens, filesystem mutations, or network calls by doctor.
macOS and real authority systems were not exercised locally. The focused review
and assessment are recorded beside this result.
