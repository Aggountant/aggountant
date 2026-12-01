# Result: ir-guid-hyphen-input

The three e-service evidence commands take the Incomes Register references as
the e-service shows them:

```
aggountant file-wage complete-manual wr-… --ir-delivery-id 11111111-2222-3333-4444-555555555555 --ir-report-id 850166cc-02fa-4a03-8da5-ee36b990b07a
aggountant file-wage correction complete-manual wr-… --action replace --ir-report-id 850166CC-02FA-4A03-8DA5-EE36B990B07A --report-version 2
aggountant file-wage employer-report complete-manual --month 2026-08 --ir-report-id 850166cc02fa4a038da5ee36b990b07a
```

## What was built

- `crates/broker/src/tulorekisteri.rs`: `parse_ir_reference`, the one input
  parser: 32 hex characters or the hyphenated `8-4-4-4-12` form, either case,
  returned as 32 lowercase hex; anything else (wrong length, misplaced
  hyphens, braces, spaces, non-hex) is `None`. `IR_REFERENCE_FORMS` names
  both forms for refusal messages. `same_ir_reference` compares references
  ASCII case-insensitively. `ir_reference` stays the check for recorded and
  received references, unchanged. The status-feedback match of the register's
  `IRItemId` against the held reference now uses `same_ir_reference`.
- `crates/process`: every complete-manual entry point normalises at its start
  (`complete_wage_manual` with the parser,
  `complete_wage_correction_manual` and `complete_employer_report_manual`
  with `EmployerReportReceipt::given_in_e_service`). Refusals keep their
  codes (`INVALID_ANSWER`, `WAGE_CORRECTION_INVALID_EVIDENCE`,
  `EMPLOYER_REPORT_INVALID_EVIDENCE`) and now show both accepted forms.
  Every comparison of a given reference with a held one uses
  `same_ir_reference`; when they match, the held form is recorded, so a
  correction or replacement names the report exactly as it is already held.
  A versionless e-service correction given again is recognised among the
  held filings whatever case it was recorded in (review F1).
- `crates/cli/src/wage.rs`: `--ir-delivery-id` / `--ir-report-id` help says
  which forms are accepted and how they are stored; examples use the
  hyphenated form.
- Guide (fi + en): the e-service steps say to copy the reference as shown,
  hyphens included; examples show the hyphenated form; the two
  `*_INVALID_EVIDENCE` rows describe both forms.

## Stored data

No migration and no change to any stored record, hash or Run id derivation.
References recorded earlier keep the case they were typed in; they read
unchanged and compare equal to the same reference given in any form. New
input is stored as 32 lowercase hex characters.

## Verification

- Tests: broker parser table (accepted and malformed forms); process tests for
  each entry point with hyphenated, upper-case and 32-character forms and
  malformed values refused; unit tests that write evidence exactly as the
  earlier build did (upper case) and check that the hyphenated form matches
  it, is recorded in the held form, and that a repeat is refused even after a
  later correction; CLI tests use the hyphenated form end to end.
- End-to-end against the `main` build: a home with a travel report completed
  manually and an employer's report month recorded by `main` with upper-case
  references; this build's `run show`, `correction status` and
  `employer-report status` output was byte-identical to `main`'s and the home
  was untouched by the reads; a hyphenated lower-case correction matched the
  upper-case report and was recorded with the held form; its repeat was
  refused; the already filed month was still recognised.
- Review: `/llm-review` critical + assessment, beside this file.

## Other identifier inputs reviewed

The 32-hex checks in `crates/`:

- `tulorekisteri::ir_reference` — feedback from the register (`IRDeliveryId`,
  `IRItemId`) and parsing of recorded notes. Not user input; unchanged.
- `domain::wage_report::WageCorrection::validate` and
  `domain::payroll::EmployerSeparateReport::validate` — the reference of a
  correction or replacement, always taken from the held receipt, never typed.
  Unchanged.
- `process::file_wage` Run id check (`wr-` + hex) — aggountant's own id.
- `broker::vero_filing::validate_fingerprint`, `model::Hash` — certificate
  fingerprints and SHA-256 hashes, not e-service identifiers.
- `file-vat complete-manual --evidence-ref` / `--remote-status-evidence-ref`
  (Vero) — a free-form receipt reference (1..256 printable characters), not a
  GUID check; hyphens are already accepted. Unchanged.
- `employer-report import-transcript` — transcript 630 has no report
  reference.
