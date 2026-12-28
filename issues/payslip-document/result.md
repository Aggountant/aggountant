# Payslip document for a computed wage

`payroll compute --payslip` writes the employee's payslip as one
self-contained Finnish HTML file in the Maksu layout, from the same calculated
result that proposes the vouchers. The renderer is pure in
`crates/domain/src/payslip.rs`; the CLI merges the employer facts and writes
the file under the company home. No figure is calculated again: every amount,
percentage, base, date and year total comes from the calculation result or is
formatted from its returned strings.

## What was built

- `payroll compute --payslip` renders the Maksu layout: net pay and payment
  date first, each deduction explained in words, the crossed-ceiling notice,
  the payment year's running totals, and the employer, employee, period, card,
  pension insurer and employment-date facts. Hourly, Sunday-supplement, weekly
  and partial-week lines have their own Finnish names and formulas.
- The input gains an optional `payslip` object with employer name, optional
  Business ID, address, optional contact, pension insurer, and employee name,
  number, employment start and optional end. Business ID and contact fall back
  to the home's existing `.aggountant/tulorekisteri.json` and `vero-filing.json`
  profiles; conflicting Business IDs refuse unless the input resolves them, and
  the contact then comes from the matching profile.
- Missing facts are refused by name (`PAYSLIP_FACT_MISSING`), conflicts by
  `PAYSLIP_FACT_CONFLICT`, malformed text or an identity/account number by
  `PAYSLIP_INPUT_INVALID`, and an unsupported calculation shape by
  `PAYSLIP_CALCULATION_UNSUPPORTED`. Holiday compensation is refused with the
  existing `HOLIDAY_PAY_UNSUPPORTED` and is never approximated.
- A personal identity code or bank account number is refused in any payslip
  text (including grouped IBANs) and in `employee_label`/`pay_reference` when a
  payslip is requested; errors name the field without echoing the value.
- The payslip is written to `<home>/payslips/<pay_reference>-<calculation_id>.html`.
  The directory is owner-only (0700), the file owner-only (0600), and the
  directory has its own `.gitignore` ignoring `*`; new homes also list
  `/payslips/` in the root `.gitignore`. The calculation id (the first 12 hex digits of the SHA-256 of the
  calculation figures and dates, excluding book-state voucher proposals,
  blockers, warnings and chart names) appears in the file name, the `<meta>`
  tag and the footer, so a corrected wage gets its own payslip under the same
  reference. The same calculation rerun is the same file.
- `--help`, both error-code tables, both languages of the task guide, the
  company-home guide, the command reference, status, the `tuntipalkka` skill
  and `CHANGELOG.md` describe the behavior. The guide says where the file is
  and that the user gives it to the employee; the program sends nothing.

## How it was verified

- Focused binary regressions cover the Maksu markup and wording, the private
  permissions and git ignore, idempotent reruns, a corrected wage under the
  same reference creating a second payslip while keeping the old one, missing
  fact and conflict refusals by field name, holiday refusal, no-card payslips,
  employer fallback and profile conflict resolution, and identity/account
  values (including a grouped IBAN and a mis-typed date) never appearing in
  output or stderr.
- The prototype's examples 1, 2, 3 and 5, a weekly month (three whole weeks and
  a partial week) and a heavy month (six pay lines, crossed ceiling) were
  rendered with the built binary. All six were inspected in Chrome at 390 and
  1440 px in light and dark media, with no horizontal overflow, console errors
  or network requests, and printed through Chrome to A4 with exactly one page
  each. Images are in `attachments/` (`example-1`, `example-2`, `example-3`,
  `example-5`, `weekly`, `heavy`, each at `-390`, `-1440` and `-a4`).
- One focused review by GPT-6.3 Astra (`449d8b40169147b7beefdc9eec66f5b1`,
  receipt `2026-12-28-llm-review-payslip-document`) is in `review.md`; its
  three confirmed findings are assessed in `assessment.md` and fixed in
  `398fd8c`. The final gate `scripts/ci-local.sh` passed formatting, clippy,
  cargo-deny, builds and tests on stable and MSRV 1.89.0, and the user-guide
  check including the site build and practice month.

## Decisions for later review

- **Payslip is an option of `payroll compute`, not a second command over a
  stored result.** The alternative was storing the calculation and rendering a
  digest separately. Rendering the same in-memory result makes it impossible
  for the page to show a different calculation than the one whose vouchers are
  proposed, needs no new store or migration, and lets the JSON output return
  the same `path` and `calculation_id`. The tradeoff is that the payslip facts
  travel in the same stdin object as the wage input.
- **Employer identity comes from existing home profiles where they already
  hold it.** Business ID and contact are read from the existing Tulorekisteri
  and Vero profiles; a conflict is refused and an explicit Business ID selects
  only the matching profile's contact. Name, address, pension insurer and
  employee details are caller facts because the home has no structured fields
  for them (company knowledge is prose). A dedicated structured employer
  profile and configuration command were left out as unasked new home format;
  the alternative is to add one later and let these fields fall back to it too.
- **The file lives in a fixed private home directory rather than an arbitrary
  `--output` path.** That keeps a personal document out of git and
  world-readable locations even when the user would otherwise pick a path in
  the repository, and the guide can name a stable place. The nested
  `.gitignore` also protects existing homes whose root ignore predates
  payslips. Directing a custom export destination was not added.
- **The calculation id is a content hash of the wage result, not of the
  voucher proposals or the payslip text.** Hashing the proposals would change
  the id merely because the accrual was sealed after the calculation, creating
  a second payslip for the same wage; hashing the payslip details would make a
  contact correction look like a new wage. Corrected wage figures or dates
  change the id and produce a new file, while correcting only payslip facts
  for the same calculation replaces that calculation's file.
- **A payslip requires `year_totals_before` and `daily_allowance_applies`,
  although `payroll compute` alone still allows them missing.** The alternative
  was to print “totals unavailable” or omit what the withholding includes; the
  page promises the year's totals and the health-insurance statement, and the
  acceptance rule requires a missing required fact to be refused by name. A
  no-card calculation renders without tax-card percentages or a ceiling.
- **The prototype's last-wage notice is not copied.** It claims holiday
  compensation is included, which this command cannot compute; an employment
  end date is shown in the facts without that notice. If holiday compensation
  is later computed, the notice and statement of its basis belong with that
  work.
- **Identity and account-number protection is a shape check on payslip
  fields.** A HETU-shaped or IBAN-shaped value is refused even when the normal
  input schema already has no `hetu`/`iban` fields, because a value could land
  in a name, address, contact or label. It is a privacy guard, not identity
  verification.
- **No payment, filing or sending was added.** The command only reads the home
  and writes the local HTML file; it never contacts an authority or payer and
  touches no real company home.

No required tool or review failed. The first gate attempt stopped on clippy
`useless_format` in new test assertions; that was fixed and the complete gate
was rerun from the start and passed.

The calculation id was shortened from 64 to 12 hex digits after the images were taken; they still show the long one.
