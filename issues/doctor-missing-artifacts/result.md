# Result: doctor notices missing receipts

`aggountant doctor` now has a read-only `ledger.artifact_references` check.
It reads the attachment references of sealed vouchers from the same fiscal
snapshot as the chain check and checks that each referenced content-addressed
blob exists under `artifacts/`. It reports missing file and voucher counts in
the summary without attachment identifiers and fails when files are missing or
a reference cannot be judged. `doctor --json` adds `artifact_references` with
`referenced_files`, `present_files`, `missing_files`, `affected_vouchers` and
`unjudged` (voucher number and reason). Vouchers without an attachment, an
empty artifact store with no references, and older accepted voucher forms do
not alarm; an unjudged reference (an unreadable voucher body or blob path) is named instead of counted as missing. The backup/restore guides,
troubleshooting pages, `--help` and `CHANGELOG.md` name the check.

## Decisions for later review

- **Existence only, not content hashes.** Chosen: check that each referenced
  blob path is a regular file. Alternatives: also read and SHA-256 every
  referenced blob to compare it with the recorded content address. Reason:
  hashing scales with the total size of every attachment on every doctor run
  (potentially gigabytes and whole-file reads into memory), while the restored
  loss this check diagnoses is absence. A present file whose bytes were
  damaged is not detected by this check; verifying content would need a
  streaming digest pass and a separate decision about its cost.
- **Fail, not warn, for missing or unjudged references.** A sealed voucher
  whose receipt file is gone cannot be repaired by writing the voucher, and
  an uncheckable reference means the diagnosis could not verify the data; both
  match the guide's `fail` definition. Homes with no references or vouchers
  without attachments stay `ok`.
- **No guessing about unreadable vouchers.** A body the program cannot decode is
  named as unjudged; the voucher chain check fails on it as well. A first version
  also interpreted raw JSON and an "external" reference form, which no version
  has ever written, so that code and its mention in the guide were removed.
- **Counts are per distinct blob, voucher numbers per voucher.** Two vouchers
  sharing one missing statement count one missing file and both affected
  voucher numbers; `--json` lists each affected voucher once. The summary is
  counts only and the fix names restoring files from another complete backup
  or the original home; nothing is repaired or deleted.
- **Kept away from the run checks.** The new check reads the fiscal snapshot
  before `voucher_chain` consumes it on failure, so the existing rule that an
  unverified chain gives the run check no books is unchanged. The new check and
  its JSON field live in the ledger/home checks, not the run-journal checks
  touched by `feature/run-state-journal`.

## Verification

- `doctor_cli` tests cover a missing shared blob with affected voucher numbers
  and no identifier in text or JSON, read-only home snapshots, present and
  absent references, an empty store, and an unjudged non-regular blob path.
- `file_vat_status_cli` covers the corrected skipped-check counts and a failed
  voucher chain keeping the uncertain-filing warning intact.
- Full local gate `scripts/ci-local.sh` passed: stable and MSRV build/tests,
  fmt, clippy, cargo-deny, and the bilingual guide/site/practice-month check.
  Focused review by GPT-6.3 Astra with an exact-diff continuation, its
  assessment, and the model-performance receipt are recorded; both findings
  were fixed before the gate.

- Tried by hand on the practice month: a full restore passes, one lost file and all
  lost files are reported with the right voucher numbers, and copying the files
  from the original home as advised makes the check pass. On copies of existing
  homes every referenced file was found.

## What was not verified

Real backup restores from a production company home were not exercised;
fixtures are synthetic. The check deliberately does not verify blob content
against its hash, and a permission error on an ancestor directory may appear
as a missing file rather than an unjudged path on some platforms.
