# Review: ir-guid-hyphen-input

- Skill: `/llm-review`, rigor **critical**: the change decides how Incomes
  Register references given as e-service evidence are recorded and matched
  against references already held, and the held reference is what a later
  correction sends to the register.
- Scope: the slice's diff against `main` (`crates/broker/src/tulorekisteri.rs`,
  `crates/process/src/file_wage.rs`, `file_wage_correction.rs`,
  `file_employer_report.rs`, `crates/cli/src/wage.rs`, tests, guide,
  CHANGELOG).
- Finder: `gpt-6-astra`, one call (diff, issue, the three process modules and
  the broker module). Verifier: `claude-fable-5-2`, one focused
  false-negative call on the boundary "a given reference meets a held one in
  another case" after the finder's candidate was fixed. Two model calls.
- Risk class: authority evidence integrity (duplicate or mismatched e-service
  evidence; a correction's feedback never matched).

## F1 (must-fix): legacy evidence in another case escaped duplicate detection

- Location: `crates/process/src/file_wage_correction.rs`,
  `complete_wage_correction_manual`, the "already records exactly this
  evidence" check.
- Claim: duplicate detection of versionless e-service corrections relied only
  on the Run id, a hash of the receipt note. An earlier build kept the
  references in the case they were typed in; once input is lowercased, the
  same evidence given again produces another Run id. With a later correction
  B current, repeating correction A (recorded earlier in upper case) would
  record A again as the newest correction and make superseded evidence
  current.
- Evidence: local read confirmed; the version check does not stop a
  versionless replay and `correctable()` looks only at the current receipt.
  Regression test
  `a_correction_recorded_before_is_not_recorded_again_in_another_form`
  (unit test, writes A exactly as the earlier build did) fails without the
  fix and passes with it.
- Fix: before writing, the filings already held are scanned for an e-service
  correction of the same kind with the same references (case-insensitively)
  and version (`same_evidence`); the Run-id check stays as well.

## Verifier (false-negative probe)

"None found." It traced every comparison, hash and Run-id derivation of
`ir_report_id`, `ir_delivery_id` and `ir_item_id` in the three process
modules and the broker, and the three held-form substitutions, and found no
remaining byte-for-byte comparison between a given and a held reference that
changes what is recorded or sent. It also traced the path upper-case original →
e-service replacement → API replacement (held form flips to the register's
case) → the e-service replacement given again: refused by the scan.

Observation (not a finding): a reference an earlier build stored in upper case
is still sent verbatim as `IRReportId`/`IRItemId`; the diff does not change
those bytes, and the vendored XSD restricts the Guid to 32 characters only.
What the diff changes is that the register's feedback echo is matched
case-insensitively, so such a correction is no longer stuck as an unknown
outcome (`REPORT_REFERENCE`) if the register echoes another case.

## Dropped

None.

## Coverage

Read: the whole diff, every use of the reference fields in `crates/process`
and `crates/broker`, `crates/domain` validators (`wage_report.rs`,
`payroll.rs`), `file_vat.rs` evidence validation. Tested: the process,
broker and CLI suites; an end-to-end run where a home and runs were created
by the `main` build (upper-case references) and then read and extended by
this build. Outside scope: how the register itself compares GUID case (not
documented in the repository).
