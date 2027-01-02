---
created: 2027-01-02
updated: 2027-01-02
type: task
status: done
priority: normal
provenance: ai-review
source_ref: taskfleet:01mbabeme87aw47b7by1nx84qf/review-finding:payslip-review-followups
originating_run: 01mbabeme87aw47b7by1nx84qf
originating_run_kind: spinoff
review_source: ai-review
review_target: 8a973c59 payslip review follow-ups
assessment_classification: CONFIRMED
assessment_outcome: FIX
review_severity: high
review_confidence: HIGH
closed: 2027-01-02
closed_by: agent
commits:
- hash: cfc33a53
  summary: 'fix(payroll): close payslip review follow-ups'
- hash: a03dae7a
  summary: 'fix(payroll): harden payslip identifier boundaries'
---

# Payslip: the four follow-ups of the review of pull request #57

Four follow-ups from the review of the payslip document (`issues/payslip-document/`), none of them about the books, plus one guide note for a correction.

## Description

1. A legitimate pay reference can be refused as an account number. `pay_reference` `PR20270108AINO01` computes without `--payslip`; with it the answer is `PAYSLIP_INPUT_INVALID`, because two capitals, two digits and 12 more capitals or digits look like an IBAN (`contains_private_identifier`). If vouchers are already sealed under that reference, it can never get a payslip. Check the IBAN check digits (mod 97) rather than the shape alone; if a reference is still refused, say why and what to do.
2. The identity code and account number refusal misses common typings. Accepted and rendered in `payslip.employee.name`: `Aino 010190-900p`, `Aino 010190900P`, `Aino 010190 - 900P`; in the contact text: `tili fi21 1234 5600 0007 85` and `FI21-1234-5600-0007-85`. The guide says such text is "refused and never shown". Catch lowercase and the usual separators (spaces, hyphens) for both the identity code and the account number, without refusing ordinary text such as dates, phone numbers and business IDs. Test both directions.
3. A payslip is replaced without a word when only the facts change. Run the example with `--payslip`, then again with another `payslip.employee.name` and `employment_start`: both write `example-2027-01-536e9319dd79.html` and the first is gone, because the file name comes from the wage alone. No payslip is replaced silently: prefer a file name that also depends on the facts shown, so the earlier file stays; the same input must still give the same file.
4. An unreadable home profile is skipped silently. With `.aggountant/tulorekisteri.json` containing `{broken`, the error says the Business ID is missing and to configure that file. An unreadable home profile is an error that names the file, not a missing Business ID.

## The review

Reviewed at `8a973c59` on the built binary with a made-up home (Esimerkki Oy). No figure on the page differs from the calculation: `payslip.rs` only formats, three net amounts were checked by hand (794,60, 834,33 for the correction in its own file, 1 297,84 weekly), and the output without `--payslip` is unchanged apart from accepting the `payslip` key. Nothing in sealing, voucher proposals or the Incomes Register changes.

For the guide: for a correction, the year's totals on the page are right only if the caller leaves the replaced payment out of `year_totals_before`.

No figure of the wage changes.

## Acceptance Criteria

- [x] A pay reference that is not a valid account number gets its payslip; the IBAN check digits are checked (mod 97) rather than the shape alone, and a refused reference says why and what to do.
- [x] Lowercase and the usual separators (spaces, hyphens) are caught for both the identity code and the account number, without refusing ordinary text such as dates, phone numbers and business IDs; both directions are tested.
- [x] No payslip is replaced silently: the file name also depends on the facts shown, the earlier file stays, and the same input gives the same file.
- [x] An unreadable home profile is an error that names the file, not a missing Business ID.
- [x] User guide (fi and en), `--help`, error catalogue, bundled `tuntipalkka` skill and `CHANGELOG.md` change with the behaviour; the guide tells that a corrected payment must be left out of `year_totals_before` for the year's totals to be right.

## Resolution

### 2027-01-02T05:01:56Z · @agent

All four review follow-ups are implemented and verified on the built binary: IBAN check digits decide a refused pay reference and explain the refusal; lowercase and grouped identity/account forms are caught without refusing ordinary dates, phone numbers or Business IDs; the file name includes a facts hash so earlier payslips stay and the same input is idempotent; unreadable home profiles refuse by file name as PAYSLIP_PROFILE_INVALID. The correction note is in both guides, help and the skill. Review, assessment, result and the green local gate are beside the issue.
