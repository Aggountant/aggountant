# Cash wage reporting

## Submission-safety base

Cherry-picked the 19 commits from the submission-safety branch in order. The
predecessor's saved workspace test log contains 1,517 passing tests and no
failures. The conductor accepted that base. The series was replayed unchanged
onto the source branch's HETU range-pattern fix.

The legacy payroll CLI still refuses `start` before creating a run; persisted
legacy runs still refuse approval, payment redrive and resume before exchange
because no legacy rate edition can be confirmed. The CLI refusal remains in
`crates/cli/tests/it/run_payroll_cli.rs` and the persisted-run tests in
`crates/process/src/run_payroll/tests.rs`. The incoming partial-payment CLI
scenario and integration tests for retrying a timed-out or rejected legacy
payment have no reachable dispatch path and were not revived. The broker still
tests its timeout fence; the reachable VAT, travel-wage, wage-correction and
employer-report changes and tests came over with the series.

## What changed

- `file-wage preview/start --cash` recomputes a single supported TyEL wage from
  the same input as `payroll compute`. The exact payment proposal (and any
  required accrual) must already be sealed. The payment voucher binds the
  otherwise unobservable original income-type split, dates and opaque employee
  ID through a commitment in its description. It contains no identity code,
  employee name or tax-card data. Approval checks the sealed payment again and
  binds the XML that is sent. The existing wage Run still owns dispatch,
  reconciliation, replacement and cancellation.
- `file-wage employer-report --payments wages` takes a list of the current,
  API-accepted cash reports for the completed month and explicit confirmation
  that the payroll and bank records cover all payments. The program checks
  local report history and the sealed payroll vouchers. It calculates the
  employer health contribution once from the summed gross base and shows the
  vouchers, withholding and combined tax total. An incomplete month is an
  explicit refusal, not a smaller or zero report.
- The English and Finnish guides, help, error catalogue, skills and changelog
  describe the same paths. Use the e-service instead for an unsupported case;
  never give the same report through both channels.

## Verification

- The synthetic 8 January 2027 payment gives 201 = 500.00, 221 = 500.00,
  402 = 125.00, 413 = 73.00 and 414 = 7.40, due 13 January. January's separate
  report gives 102 = 18.70, due 5 February, and withholding plus contribution
  of 143.70. Two 100.25 payments give 3.75, not 3.74; leaving one payment out
  or withholding the completeness confirmation refuses the month.
- Local tests cover the missing insurance fields, missing or different voucher,
  changed approval hash, replacement, cancellation and new delivery identity,
  lost reply, duplicate reference, definitive rejection, and no retry on
  reapproval. They inspect process state, journal, fiscal data and outbox for
  raw employee details and the preview's sensitive checksum. The CLI test
  covers a Sunday deadline moving to Monday and rejects retyped report data
  and a cash approval token on the command line.
- The five broker schema tests passed using the bundled 2025 schema set and
  again with `TULOREKISTERI_TEST_XSD_DIR` set to the extracted official 2027
  ZIP. They check the generated record bodies with the repository's XSD test
  validator, including the new cash wage and replacement, 102 contribution,
  travel shapes and cancellation. The 2027 edition was not vendored. No
  live or test submission endpoint and no real company home was used.
- `scripts/ci-local.sh` passed (formatting, clippy, cargo-deny, user guide,
  builds and 1,523 tests each on stable and MSRV 1.89). The standalone
  `bash scripts/check-user-guide.sh` also passed. Development runs caught the
  correction state decoding, the help fixture registration and lint problems;
  these were resolved before the green run.
- The focused Astra [review](review.md) returned no candidates. The
  [assessment](assessment.md) records the disposition and reuse check.
  The linked model assessment receipt was verified.

## Decisions for later review

- **Storage (conductor decision):** use the existing employee lookup, exactly
  as for travel. The store is not encrypted at rest; that work remains
  independently unlaned and untriaged. Neither its schema nor the employee CLI
  changed. Real calculation inputs and the identity-derived approval token are
  private, and no raw identity or XML is kept in process state.
- **No second payroll database:** recompute and compare the ordinary exact
  Ledger seals rather than persisting a second copy of the calculation or
  trusting user-entered figures. The cash voucher's commitment binds the facts
  the postings do not retain. An already sealed payment without that proof
  cannot be retrofitted: file it in the e-service instead of booking it again.
- **Correction uses a reversal and a new exact payment:** the original is not
  edited and an arbitrary delta is not treated as a fresh calculation. Cash
  replacements keep the payer, employee, payment date, pay period and TyEL
  policy. Cancel and file a newly identified report for a change that the
  register does not allow in a replacement. A known cancellation must precede
  the new report. When the books need a different correction, including some
  closed-year accrual cases, the bookkeeper and e-service remain the route.
- **Month totals are derived, not keyed in:** local seals and accepted reports
  establish local coverage. The user must reconcile external payments because
  the program cannot see other payroll systems and bank accounts by itself.
  If these payments cannot be represented by the same verified evidence, file
  the whole month in the e-service. The existing registered-employer scope is
  unchanged. Per-payment employer health figures in a multi-payment month are
  estimates until the monthly rounding difference is reconciled in the books.
- **No new delivery mechanism or schema dependency:** reuse both existing
  workflows and check the new XML against both official schema editions.
  Features that need additional mandatory fields (such as multiple accident
  policies) remain outside this path. No YEL, fringe benefits, recoveries,
  holiday compensation, tax-card fetching or payments were added.

- **Independent check (second reader):** recorded in
  [independent-check.md](independent-check.md). A labelled reversal that is
  not exact now refuses instead of being ignored; the alternative, treating
  any labelled voucher as a reversal, would drop a payment from the month on
  the strength of a description. The commitment stays unsalted: a salt needs
  a secret kept with the home and outside git, and would strand payments
  already sealed, so it is left as a decision. The month with a fully
  reversed and cancelled wage stays an e-service case.

## Primary sources

- [Act on the Incomes Information System 53/2018, §12](https://www.finlex.fi/fi/lainsaadanto/2018/53#chp_4__sec_12)
  and the [Incomes Register's filing deadlines](https://www.vero.fi/en/incomes-register/companies-and-organisations/deadlines-for-reporting/).
- The Incomes Register's [wage income types](https://www.vero.fi/en/incomes-register/companies-and-organisations/employers/earnings-payment-data/wage-income-types/),
  [allocation of pay types](https://www.vero.fi/en/incomes-register/companies-and-organisations/employers/earnings-payment-data/wage-income-types/allocation-of-pay-types/)
  and [earnings payment report instructions](https://www.vero.fi/en/incomes-register/about-us/e-service-instructions/reporting-companies/earnings-payment-report/)
  for the ordinary 201/221 income and positive 402/413/414 deductions.
- The Incomes Register's [pension insurance instructions](https://www.vero.fi/en/incomes-register/companies-and-organisations/employers/earnings-payment-data/employers-are-obliged-to-insure-their-employees/earnings-related-pension-insurance/),
  [2027 earnings-report application instructions](https://www.vero.fi/globalassets/tulorekisteri/dokumentaatio-2027/application-instructions-on-the-data-contents-of-an-earnings-payment-report-2027.pdf)
  and [correction by cancellation instructions](https://www.vero.fi/en/incomes-register/companies-and-organisations/correcting-data/cancellation-of-data/).
- The Incomes Register's [employer's separate report instructions](https://www.vero.fi/en/incomes-register/about-us/e-service-instructions/reporting-companies/employers-separate-report/)
  for the monthly total and the Finnish Tax Administration's [employer health
  insurance contribution guidance](https://www.vero.fi/syventavat-vero-ohjeet/ohje-hakusivu/338440/tyonantajan-sairausvakuutusmaksu3/),
  §5, on calculation and the 2027 rate. The [software developer documentation](https://www.vero.fi/en/incomes-register/software-developers/documentation/)
  indexes the official technical schemas for 2025 and 2027.
