# crates/domain — rules the code does not show

Read `crates/AGENTS.md` first: the Domain is pure, deterministic and never
guesses. The rules below concern VAT, where a wrong answer is frozen into a
sealed voucher and can only be undone by a correction voucher.

- **VAT legs are expanded before the seal and live in it.** Expansion turns
  gross amount, treatment, net account, document date and the pinned policy set
  into the full posting set; the sealed voucher carries every VAT leg plus the
  treatment provenance (treatment, source amount, accounts, resolved rate,
  `policy_set`, rate-table hash, generated-leg markers). A later rate change
  therefore cannot alter an old voucher. A verifier may re-run expansion and
  compare, but the sealed bytes are the authority.
- **Treatment is never inferred from accounts.** Generated-leg markers say which
  postings are VAT legs, chart roles say an account can carry such a balance,
  and the sealed treatment decides the category. The same input/output account
  pair may serve several treatments when the active chart selects it; account
  numbers are not part of the Domain contract and come from the exact active
  chart snapshot. A missing role refuses loudly; never fall back to default
  accounts or another chart version.
- **Return fields come from sealed treatment, never from account identity.** The
  filing projection sums hash-bound generated legs and selects fields by
  treatment. A sealed treatment the field map does not cover is refused rather
  than filed as an aggregate. The `rate_class → 301/302/303` rule has one owner
  in the filing computation; do not repeat it in chart metadata or infer it
  from a percentage. The projection lists the contributing vouchers per field so
  a shared account stays auditable.
- **A return field is shown by its VSRALVKV code, stored by its old key.** A
  person or tool that transcribes the return into OmaVero or an Ilmoitin.fi
  file needs the Tax Administration's code and OmaVero label
  (`VatReturnField::code`, `label_fi`, `label_en`). Run state written by earlier
  builds keys the fields by aggountant's own former numbers, which differ from
  the codes for 310–317, so the stored key never changes and never leaves
  storage: renumbering it would move stored amounts into other fields
  silently.
- **Categories are closed and unmodelled cases refuse.** `NonEuServices` means
  services only; goods imported from outside the EU need customs-based
  treatment that does not exist yet and must not be classified as non-EU
  services. EU goods, special-rule EU services, domestic reverse charge and
  similar cases need their own explicit category or are refused.
- **An uncertain treatment is not sealed as a guess.** It stays unsealed (intake),
  or, for a known bank event that must be recorded by a deadline, it is sealed
  with a justified provisional treatment (a suspense account or non-deductible
  VAT) and corrected later. "VAT unclear" is never a reason to omit a known
  transaction.
- Every rate change ships policy test vectors, including one that crosses the
  change date, because expansion is a pure function and the easiest place in
  the system to pin with golden vectors.

## Hourly payroll (`hourly_pay`)

- Before the first wage paid in a new year, append an edition to
  `data/hourly-pay-rates.json` from the primary statutes and authority
  publications. Keep earlier editions for recalculations, record sources and
  verification dates, and test the payment-year boundary. Review and extend
  the separate no-card withholding window only after confirming that its rule
  still applies. Never fall back to the prior year’s figures: if no confirmed
  edition covers the payment date, refuse the calculation.

## Income tax (`income_tax`)

- **Rates and year rules are dated data with a source and status.** Corporate
  rate, entertainment deductibility and loss carryforward years live in
  `data/income-tax-rules.json`; the tax year is the calendar year in which the
  fiscal year ends. A year without a confirmed rate or rule is refused, never
  continued from the previous year. The one rounding rule is marked as an
  assumption in the data and shown in the computation, because the statutes do
  not state one.
- **Account treatment is data by exact chart version, never account numbers in
  code.** `data/income-tax-account-rules.json` names each edition's tax expense
  account, accrual liability and receivable accounts, non-deductible and
  half-deductible accounts, tax-free accounts and general accounts asked about
  by name. Nothing in the bundled charts is certainly tax-free as an account,
  so tax-free income is answered through the general accounts and input
  differences; do not guess it from a name or a number. The first chart edition
  has no accrual accounts and keeps the correction path.
- **The computation uses balances after the other year-end entries and never
  decides what is left to a person.** Taxable income starts from the year's
  result, adds the accounts the data marks non-deductible, adds the
  entertainment share from the year's rule, deducts tax-free income and applies
  the reasoned input differences and confirmed losses oldest first. A general
  account answer and the ownership-change answer for losses are asked once;
  group contribution, basket-sourced income, participation exemption and the tax
  return stay outside the program and are documented as such.

## Year-end statements

- **A statement layout is independent of the chart edition and immutable once
  it has bound a close.** Keep the previous projection and its serialization
  when publishing a new version, because regenerating a historical archive
  must reproduce the fiscal seal. Classify using the exact chart version;
  account names and closing signs do not establish maturity or an ambiguous
  economic category. `data/pma-rows-a.json` is A's frozen pma-1 evidence: the
  chart-edition proof compares the current `pma-rows.json` against it, so an
  old account mapping, refusal, contra/opposite rule, maturity term or row
  definition cannot drift silently; extend `pma-rows.json` for a new edition
  and never edit the frozen A baseline. A period-policy extension in
  `kpa-rows.json` is selected by exact chart version so a third-party chart
  sharing an account number keeps the legacy mapping.

## Year-end interview (`year_document`)

- **The reader is an owner on a phone who wants to answer everything in a few
  minutes.** The heading is the question and asks one concrete thing. What
  rarely happens goes on the one list of rare cases, and a named case opens its
  own question. The list is short but complete: leaving out a disclosure the
  decree requires makes "none of these" a false statement.
- **What the books hold is derived or checked, never asked.** Otherwise the
  note is the preparer's wording and the board answers for it; do not add a
  reconciliation for a rare disclosure.
- **An answer's dependencies are the facts it rests on, no more.** Too few and
  a stale answer reaches the notes; too many and unrelated postings make the
  owner answer again.

## Fixed-asset register (`closeyear`)

- **The register holds every fixed asset in the books, and the year close
  compares its total with the fixed-asset accounts in one place.** An asset
  whose depreciation the user books themselves is in it at a stated closing
  value (`book_value_end`) and without a class. Do not add a way to close a
  year that leaves an asset out or tells the comparison to accept a
  difference: the comparison is what catches a disposal nobody recorded.
- **A stored register is read by every later build, and its bytes are bound by
  a gate hash.** A sealed year's register is the next year's opening values and
  cannot be rewritten. A new field on `AssetYear` is therefore optional and
  left out of the JSON when absent, so a year sealed earlier still parses and
  a register that does not use the field serializes as before.
- **A class is dropped, never changed.** An asset that closed a year at a
  stated value is carried without a class, and nothing is computed for it until
  the user removes it and gives it again. Carrying the class would resume the
  class's rate from a value another plan produced, without anyone asking.

## Travel allowances (`travel::fi`)

- **The travel rate table is copied from the primary decision, never from a
  secondary site or memory.** Each year's edition in
  `data/fi-travel-allowances.json` comes from the Tax Administration's decision
  on tax-free travel allowances as published in Finlex, cross-checked against
  the vero.fi rendering of the same decision; the edition records the statute
  and diary number. A wrong amount is frozen into sealed claims and Incomes
  Register reports.
- **Add the next year's edition every autumn,** when the decision is
  published (October or November), before the first January trip is
  computed: a year without an edition refuses with `TRAVEL_RATES_MISSING`, and
  amounts are never carried over from another year. A new edition ships test
  vectors, including a trip across the year boundary (that day gets the lower
  of the two years' amounts) and spot checks and the row count of its foreign
  table. Refresh the single Statistics Finland municipality list at the same
  time: join the Finnish and Swedish classifications by code and update the
  bundled attribution, retrieval date and row-count test. Keep it offline so
  workplace checks are reproducible without a service.
- **Situations the decision and the guidance do not settle are refused,** with
  their own code, not computed by the nearest rule. Adding a computation for
  one needs a source or a product-owner decision recorded in the issue.
- The trip's workplace classification is an input; the Domain does not judge
  what a regular workplace is.

## Expense-claim drafts (`expense_claim`)

- **A draft trip is stored in the travel computation's own input shape.**
  `TripRecord.trip` and `DraftDrive.drive` are the JSON `claim compute` takes,
  checked by deserializing into `travel::fi::TripInput`; the draft adds only
  claim metadata (source, recording time, statutory text fields, evidence).
  Do not give the draft a second trip schema: two would drift, and a field the
  draft knew but the computation did not would be shown but never computed.
- **An answer left out is a question, never "none".** Where the computation's
  input types default an absent field (`company_paid_meals` and
  `destination_place_ids` to `[]`, `start_place_id` to none), the draft looks
  for the key in the stored JSON
  and asks when it is missing. Keep that check when the computation's input
  changes, because a silent default makes an allowance too large.
- **Questions and refusals block approval, never the write.** A write is
  refused only for input that cannot be stored or computed at all; everything
  the user still has to answer or settle is a finding in the review.
