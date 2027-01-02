//! The INPUT section of every command that reads JSON on stdin.
//!
//! Each constant is the `after_help` of one command: the stdin shape with field
//! meanings, which fields are required, and exactly one synthetic example in a
//! fenced `json` block. The help is the one description of the shape; skills
//! point here instead of keeping a copy. The tests below walk the command tree
//! so a stdin command without an INPUT section, or an example its command would
//! refuse to parse, fails the build.

/// The `vat_code` paragraph shared by the draft, seal and validate help: one
/// description of where a manual voucher's VAT code goes and its grammar.
macro_rules! vat_code_input {
    () => {
        r#"  vat_code (optional, per posting) is how a manually prepared voucher reaches
  the VAT return. Put it on the VAT base line (the net sales or expense
  posting), never on the VAT account line, which carries no code: the VAT
  return derives each tagged posting's VAT at the rate in force on
  document_date and reconciles it against the VAT accounts, so a code on the
  VAT line would count VAT on VAT and an untagged base line is missing from
  the return. The derived VAT is round(base x rate / 100); for a margin code
  it is extracted from within the tagged margin, round(margin x rate /
  (100 + rate)). Book the VAT line at that derived amount (with -deduct<NN>,
  the deductible share of it).
  Grammar: <direction>-<rate class>. direction is sales (output VAT) or
  purchase (deductible input VAT); the rate class comes from the dated rate
  table, e.g. sales-domestic-standard, purchase-domestic-reduced-1,
  sales-eu-goods (needs buyer_vat_id). A purchase code takes a -deduct<NN>
  suffix (NN 1..99) for partial deduction: purchase-domestic-standard-deduct50.
  A margin-scheme sale is sales-margin-<used-goods|art|antiques|collectibles|
  vehicle>, tagged on the VAT-inclusive margin, not the price. Refused:
  purchase-eu-* (an EU acquisition is reverse-charged), -deduct on a sales
  code, purchase-margin-*. List the codes valid on a document date (offline):
    aggountant --json voucher vat-codes --document-date 2026-01-15
"#
    };
}

pub(crate) const VOUCHER_DRAFT: &str = concat!(
    r#"INPUT (JSON on stdin)
  Required draft fields: document_date and posting_date (ISO YYYY-MM-DD), a
  non-empty description, and postings (at least two balanced entries).
  Each posting requires account, amount, and side. amount is exactly
  {"amount":"decimal string","currency":"EUR"}; side is "debit" or "credit".
  Account IDs must come from the chart selected by posting_date; after
  initializing the example home, inspect them with:
    aggountant --home ./accounting --json chart list --at 2026-01-15
  Optional draft fields: attachment_ref (singular sha256 returned for an existing
  file by `aggountant --home ./accounting --json artifact attach --file ./receipt.pdf`),
  buyer_vat_id, corrects_vat_period, opening_balance.
  corrects_vat_period (YYYY-MM or YYYY-Qn) marks the voucher as a correction to
  the already filed VAT return of an earlier period: its VAT is then counted in
  that period's replacement return (`file-vat replace`) and left out of the
  return of the period it is posted in. posting_date stays in an open period;
  keep document_date at the original document's date, since the VAT rate is
  resolved from it. Refused unless the named period is sealed and its return
  filed (VAT_PERIOD_NOT_FILED). Leave it out for a small error corrected in
  the current period's return.
  opening_balance (optional boolean, default false) marks the voucher that
  brings in opening balances from another program during the fiscal year. It is
  not a business event, so the year-end interview treats its balances as the
  opening position and questions before the move stay visible. Give the
  replacement opening voucher the same flag; an exact reversal of an opening
  voucher cancels with it.
  Omit optional fields when absent.
"#,
    vat_code_input!(),
    r#"

Example JSON (input-shape demonstration only, not VAT or classification advice):
```json
{"document_date":"2026-01-15","posting_date":"2026-01-15","description":"Fictional service transaction","postings":[{"account":"7690","amount":{"amount":"125.00","currency":"EUR"},"side":"debit"},{"account":"1910","amount":{"amount":"125.00","currency":"EUR"},"side":"credit"}]}
```
Run the printed example after selecting account IDs from the chart selected by
posting_date:
  aggountant --home ./accounting --json voucher draft < draft.json"#
);

pub(crate) const VOUCHER_VALIDATE: &str = r#"INPUT (JSON on stdin), one of two shapes
  1. The `voucher seal` envelope: {"draft":{...},"natural_key":"...","actor":"..."}.
     Validate the same file you seal. It is read exactly as `voucher seal` reads
     it (see `voucher seal --help`) and checked as seal checks it, including the
     fiscal calendar and period state (PERIOD_CLOSING, PERIOD_SEALED). A
     natural_key that already sealed this same content gives the warning
     NATURAL_KEY_ALREADY_SEALED (seal will replay that voucher); a natural_key
     bound to different content is refused with IDEMPOTENCY_KEY_REUSE, as seal
     would refuse it.
  2. A bare draft, the object under "draft" above (see `voucher draft --help`).
     Checked against the chart and artifacts only, not period state.
  Both shapes check that every posting account exists in the chart selected by
  posting_date, VAT rate-class mistags, and that a referenced attachment is stored. Warnings do
  not stop a seal; each carries a code and a message.

Example JSON (input-shape demonstration only, not VAT or classification advice):
```json
{"draft":{"document_date":"2026-01-15","posting_date":"2026-01-15","description":"Fictional service transaction","postings":[{"account":"7690","amount":{"amount":"125.00","currency":"EUR"},"side":"debit"},{"account":"1910","amount":{"amount":"125.00","currency":"EUR"},"side":"credit"}]},"natural_key":"fictional-service-2026-01-15","actor":"example-agent"}
```
Run it after `aggountant --home ./accounting --json init`, then seal the same file:
  aggountant --home ./accounting --json voucher validate < seal.json
  aggountant --home ./accounting --json voucher seal < seal.json"#;

pub(crate) const VOUCHER_SEAL: &str = concat!(
    r#"INPUT (JSON on stdin)
  Required fields: draft (the complete draft-input object described below) and
  natural_key (a non-empty caller-chosen idempotency key). Optional actor defaults
  to "cli". Do not add ledger-output fields or a policy_set field.
  Draft fields: document_date and posting_date (ISO YYYY-MM-DD), non-empty
  description, and at least two balanced postings. Each posting requires account,
  amount {"amount":"decimal string","currency":"EUR"}, and side "debit" or
  "credit". Account IDs must come from the chart selected by posting_date; after
  initializing the example home, inspect them with:
    aggountant --home ./accounting --json chart list --at 2026-01-15
  Optional draft fields: attachment_ref (singular sha256 returned for an existing
  file by `aggountant --home ./accounting --json artifact attach --file ./receipt.pdf`),
  buyer_vat_id, corrects_vat_period, opening_balance.
  corrects_vat_period (YYYY-MM or YYYY-Qn) marks the voucher as a correction to
  the already filed VAT return of an earlier period: its VAT is then counted in
  that period's replacement return (`file-vat replace`) and left out of the
  return of the period it is posted in. posting_date stays in an open period;
  keep document_date at the original document's date, since the VAT rate is
  resolved from it. Refused unless the named period is sealed and its return
  filed (VAT_PERIOD_NOT_FILED). Leave it out for a small error corrected in
  the current period's return.
  opening_balance (optional boolean, default false) marks the voucher that
  brings in opening balances from another program during the fiscal year. It is
  not a business event, so the year-end interview treats its balances as the
  opening position and questions before the move stay visible. Give the
  replacement opening voucher the same flag; an exact reversal of an opening
  voucher cancels with it.
  Omit optional fields when absent.
"#,
    vat_code_input!(),
    r#"

Example JSON (input-shape demonstration only, not VAT or classification advice):
```json
{"draft":{"document_date":"2026-01-15","posting_date":"2026-01-15","description":"Fictional service transaction","postings":[{"account":"7690","amount":{"amount":"125.00","currency":"EUR"},"side":"debit"},{"account":"1910","amount":{"amount":"125.00","currency":"EUR"},"side":"credit"}]},"natural_key":"fictional-service-2026-01-15","actor":"example-agent"}
```
Run the printed example after `aggountant --home ./accounting --json init` and
after selecting account IDs from the chart selected by posting_date. Dry-run the same file with
`voucher validate` first; it accepts this envelope unchanged:
  aggountant --home ./accounting --json voucher validate < seal.json
  aggountant --home ./accounting --json voucher seal < seal.json"#
);

pub(crate) const CAPTURE_RECEIPT_RECORD: &str = r#"INPUT (JSON on stdin)
  Facts read from the receipt go under source; the agent's proposed treatment
  goes under proposal. The preparation hash binds both separately. Unknown
  fields are refused.
  natural_key     required. A stable key derived from the source. The same key
                  and content again replays the sealed voucher (replayed: true);
                  the same key with other content is refused.
  actor           optional, default "cli". Who prepared the entry.
  source          required object (a missing fact is CAPTURE_FACT_REQUIRED):
    amount          required, {"amount":"decimal string","currency":"EUR"}.
                    Gross for domestic-input; net for reverse-charge and no-vat.
                    With lines: the invoice total, which must equal the sum of
                    the line amounts (CAPTURE_SOURCE_TOTAL_MISMATCH otherwise).
    document_date   required, YYYY-MM-DD. The receipt or invoice date, not the
                    bank date; it selects the dated VAT rate.
    description     required, non-empty.
    attachment_ref  The sha256 `artifact attach --file <file>` returned as
                    attachment_ref (artifact_ref is accepted as an alias);
                    attach the source first so the voucher carries its evidence.
    no_attachment   {"reason":"..."}, only when there is no source file (for
                    example the user reports the receipt lost). The reason is
                    written on the voucher. Recording without attachment_ref
                    and without this statement is refused as
                    CAPTURE_ATTACHMENT_REQUIRED; giving both is
                    CAPTURE_ATTACHMENT_CONFLICT. The dry-run reports
                    attachment_present and warns ATTACHMENT_MISSING or
                    ATTACHMENT_ABSENCE_STATED, naming the receipt.
    vat             optional, the VAT total the invoice states. It is sealed
                    instead of the VAT derived from the gross when it is within
                    0.01 of it, and refused as VAT_SOURCE_OUTSIDE_ROUNDING with
                    both figures and the difference otherwise. Only
                    domestic-input amounts carry invoice VAT. With lines: when
                    exactly one domestic-input line has no vat of its own, it
                    takes this total less the other lines' vat; otherwise the
                    total must equal the VAT the lines seal.
    lines           optional, when the invoice's amounts take different
                    accounts or VAT treatments: at least two
                    {"amount":{...},"vat":{...}} entries (vat optional, the
                    line's invoice VAT, same 0.01 rule), paired in order with
                    proposal.lines. One voucher with one attachment and one
                    contra leg for the total is sealed; each line files in the
                    VAT return as it would as a receipt of its own.
  proposal        required object:
    posting_date    required, YYYY-MM-DD.
    net_account     required without lines. The expense account (`chart list --at <posting_date>`).
    contra_account  required. How the purchase was paid: a payable when the
                    company account or card paid it (the bank line later clears
                    it), a short-term liability when the owner paid, cash when
                    paid from the till. Never the bank account itself.
    vat             required without lines. An explicit claim, tagged by "type":
      {"type":"domestic-input","rate_class":"..."}
          deductible domestic input VAT; source.amount is gross.
      {"type":"reverse-charge","rate_class":"...","scope":"..."}
          scope is eu-services, eu-goods or non-eu-services; source.amount is
          net. The chart's VAT roles for the scope receive the legs.
      {"type":"no-vat"}
          only when VAT-free status is confirmed by the source or practice.
          It takes no other member: a rate_class or scope on it is refused.
      {"type":"clarification-required","question":"..."}
          a deciding fact is missing: refused as CAPTURE_CLARIFICATION_REQUIRED.
      {"type":"unsupported","treatment":"...","reason":"..."}
          outside this path: refused as CAPTURE_UNSUPPORTED_TREATMENT.
    lines           with source.lines, instead of net_account and vat: one
                    {"net_account":"...","vat":{...}} per source line, same
                    order. Lines in only one of source and proposal, a count
                    that differs or is below two, or net_account/vat next to
                    lines is CAPTURE_LINES_MISMATCH.
    rate_class names the Finnish rate that applies, a domestic class of the
    dated VAT rate table such as domestic-standard, domestic-reduced-1 or
    domestic-reduced-2, also for a reverse charge (scope says EU or non-EU).
    An unknown class is refused; the zero-rated sale classes eu-goods,
    eu-services and zero-rated are refused as VAT_TREATMENT_CLASS_MISMATCH,
    except for one booking: an intra-Community acquisition of goods that is
    exempt in Finland is
      {"type":"reverse-charge","rate_class":"zero-rated","scope":"eu-goods"}
    and files its value in the EU goods purchases with zero tax. Use it only
    when the exemption is confirmed: an invoice without VAT does not make the
    acquisition exempt, and a taxable one takes the domestic class.

Example JSON (input-shape demonstration only, not VAT or classification advice):
```json
{
  "natural_key": "receipt:fictional-vendor-2026-01-15",
  "actor": "example-agent",
  "source": {
    "amount": {"amount": "125.50", "currency": "EUR"},
    "document_date": "2026-01-15",
    "description": "Fictional service purchase"
  },
  "proposal": {
    "posting_date": "2026-01-16",
    "net_account": "7690",
    "contra_account": "2700",
    "vat": {"type": "domestic-input", "rate_class": "domestic-standard"}
  }
}
```
A multi-line invoice (goods at 25.5 % and coffee at 13.5 %, the coffee
line's VAT as the invoice states it) replaces amount, net_account and vat with:
  "source": {"amount": {"amount": "85.45", "currency": "EUR"}, ...,
             "lines": [{"amount": {"amount": "62.75", "currency": "EUR"}},
                       {"amount": {"amount": "22.70", "currency": "EUR"},
                        "vat": {"amount": "2.70", "currency": "EUR"}}]},
  "proposal": {"posting_date": "2026-01-16", "contra_account": "2700",
               "lines": [{"net_account": "7700", "vat": {"type": "domestic-input", "rate_class": "domestic-standard"}},
                         {"net_account": "5500", "vat": {"type": "domestic-input", "rate_class": "domestic-reduced-1"}}]}
Preview, get the user's approval, then record with the returned hash:
  aggountant --home ./accounting --json capture-receipt record --dry-run < receipt.json
  aggountant --home ./accounting --json capture-receipt record \
    --approved-preparation-hash HASH < receipt.json"#;

pub(crate) const CAPTURE_RECEIPT_START: &str = r#"INPUT (JSON on stdin)
  All fields are required unless marked optional; unknown fields are refused.
  period                  YYYY-MM or YYYY-Qn, the period the voucher belongs to.
  topic                   a coarse, non-sensitive consult tag.
  question                the question put to the consult.
  facts                   [{"key":"...","value":"..."}]: the allowlisted facts
                          disclosed to the consult; nothing else leaves.
  raw_source              the receipt text. Never disclosed; only its hash is
                          stamped into provenance.
  nature                  the agent's reading of the expense: fully-deductible,
                          apportionable, passenger-car-mixed-use or
                          reverse-charge-eu-service.
  receipt_vat             the receipt's VAT, {"amount":"...","currency":"EUR"}.
  claimed_business_share  the user's claimed business-use share as a canonical
                          decimal string between 0 and 1 (e.g. "1", "0.7"). A
                          claim; the law computes the deductible VAT.
  document_date           the receipt date, YYYY-MM-DD.
  obligation              optional {"kind","description","deadline":YYYY-MM-DD}:
                          a genuine open follow-up, opened when the voucher seals.
  knowledge_slug          slug of the knowledge candidate distilled from the consult.
  draft                   the proposed voucher draft (see `voucher draft --help`).
                          Tag the VAT base posting with its vat_code (e.g.
                          purchase-domestic-standard) and leave the VAT-account
                          leg untagged: the VAT return counts only tagged VAT.
                          Its deductible VAT must equal the assessed amount or
                          sealing is refused (CAPTURE_VAT_MISMATCH).
  tool_results            optional [{"tool":"...","result":<any JSON>}]: scripted
                          local tool results, used in order.

Example JSON (input-shape demonstration only, not VAT or classification advice):
```json
{
  "period": "2026-03",
  "topic": "vat-deductibility",
  "question": "Is VAT fully deductible for this fictional business service?",
  "facts": [{"key": "business_use", "value": "full"}],
  "raw_source": "FICTIONAL SERVICE RECEIPT\nNET EUR 100.00\nVAT EUR 25.50\nTOTAL EUR 125.50",
  "nature": "fully-deductible",
  "receipt_vat": {"amount": "25.50", "currency": "EUR"},
  "claimed_business_share": "1",
  "document_date": "2026-02-28",
  "knowledge_slug": "fictional-service-vat",
  "draft": {
    "document_date": "2026-02-28", "posting_date": "2026-03-10",
    "description": "Fictional business service",
    "postings": [
      {"account": "7690", "amount": {"amount": "100.00", "currency": "EUR"}, "side": "debit",
       "vat_code": "purchase-domestic-standard"},
      {"account": "1763", "amount": {"amount": "25.50", "currency": "EUR"}, "side": "debit"},
      {"account": "1910", "amount": {"amount": "125.50", "currency": "EUR"}, "side": "credit"}
    ]
  }
}
```
Run it:
  aggountant --home ./accounting --json capture-receipt start < consult.json"#;

pub(crate) const HUNT_RECEIPTS_START: &str = r#"INPUT (JSON on stdin)
  {"transactions":[...]}: the bank transactions to hunt evidence for. Each
  transaction requires every field below; unknown fields are refused.
  bank_account     the bank account identifier the transaction is on.
  txn_id           the bank's transaction id; unique together with bank_account.
  counterparty     the counterparty name the pulls search for.
  amount           {"amount":"decimal string","currency":"EUR"}.
  date             the bank date, YYYY-MM-DD.
  evidence_status  "missing" is hunted; any other value is skipped. At least one
                   transaction must be missing.
  proposed_draft   the voucher draft to seal when evidence is found (see
                   `voucher draft --help`); its attachment_ref is filled in from
                   the found artifact.

Example JSON (input-shape demonstration only, not VAT or classification advice):
```json
{
  "transactions": [{
    "bank_account": "FI2112345600000785", "txn_id": "t1",
    "counterparty": "Example Vendor",
    "amount": {"amount": "124.00", "currency": "EUR"}, "date": "2026-03-14",
    "evidence_status": "missing",
    "proposed_draft": {
      "document_date": "2026-03-14", "posting_date": "2026-03-14",
      "description": "Fictional online purchase",
      "postings": [
        {"account": "7690", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "debit"},
        {"account": "1910", "amount": {"amount": "124.00", "currency": "EUR"}, "side": "credit"}
      ]
    }
  }]
}
```
Run it:
  aggountant --home ./accounting --json hunt-receipts start < hunt.json"#;

pub(crate) const CLOSE_YEAR_DOCUMENT_SHOW: &str = r#"INPUT (JSON on stdin when --run-id is not given)
  The same ordinary close-year input as `close-year start` reads: year,
  comparison, assets, removed_assets, accruals, corrections, income_tax and
  maturity.
  Unknown fields are refused. With --run-id the command reads no stdin and
  follows that run's saved input and statements instead.

OUTPUT
  With --output FILE the draft is a new HTML file that only you can read. The
  file must not exist (OUTPUT_EXISTS), so give each draft its own name. stdout
  carries the summary: output, year, revision, binding, stable_keys, numbered points,
  warnings, blockers and next_action. Without --output (or with --output -) the
  draft goes to stdout: the HTML itself in text mode, and in "content" with
  "output":"-" with --json.

  `points` lists everything between the draft and signing, in the owner's words
  and with stable keys. `blockers` and each warning's `message` say the same
  with codes, for the agent. Nothing in the books, a run or the archive changes.

Example JSON (input-shape demonstration only, not accounting advice):
```json
{
  "year": 2026,
  "comparison": {"kind": "first_fiscal_year"},
  "income_tax": {"mode": "not_computed"}
}
```

    aggountant --home ./accounting --json close-year document show \
      --output luonnos-2026-1.html < close-year-2026.json
    aggountant --home ./accounting --json close-year document show --run-id cy-… \
      --output luonnos-2026-2.html"#;

pub(crate) const CLOSE_YEAR_DOCUMENT_UPDATE: &str = r#"INPUT (JSON on stdin)
  Copy year, revision and binding from `document show`. Use the stable key
  from the numbered point; a number is only a reference in that draft.
  Context is {"kind":"input","close":{...same close JSON...}} or
  {"kind":"run","run_id":"cy-…"}. Copy the date of the source, not a
  guessed signature date. Provide the information itself as a retained excerpt
  in evidence, not just a path. A correction also needs reason.

  Example (invented; replace all show values and evidence):
```json
  {"year":2026,"revision":1,"binding":"…",
   "context":{"kind":"run","run_id":"cy-…"},
   "answer":{"key":"staff","value":{"current":"0","previous":"0"}},
   "respondent":"Board chair","source":"Payroll records",
   "source_date":"2026-12-31","evidence":"No employees in either period."}
```

ANSWER VALUES BY KEY
  Dates are "YYYY-MM-DD" and amounts strings such as "480.00". WORDS is
  {"kind":"none"} or {"kind":"disclose","text":"..."}, the note text in Finnish.
  opening_balances   {vouchers:[VOUCHER_NUMBER,...]}: the closing year's
                     vouchers that bring in opening balances from another
                     system, including any replaced opening; [] for none.
                     Asked only when the books do not already mark them.
  company            {name, business_id, domicile, private_oy: true|false,
                     prefer_small_rules?: true|false}
  people             {board:[PERSON], deputies:[PERSON],
                     managing_directors:[PERSON], auditor, articles_require_audit}
                     PERSON {name, since?, until?}: since only when the person
                     started during or after the year, until when they left.
                     auditor {"kind":"none"}, {"kind":"firm","name"} or
                     {"kind":"individual","name","deputy"}
  staff              {current, previous}: averages; previous null in the first year
  special_cases      {apply:[KEY,...]}: the keys listed in the point's
                     interview.items that the owner named; [] for none of them
  exceptional, own_shares, revaluation, other_information   {text}
  accounting         {own_depreciation: WORDS, deviations: WORDS}
  management         {loans:[{body, opening, increases, repayments, closing,
                     terms}], other_borrowers, guarantees_and_pensions: WORDS}
                     body: board, managing_director, equivalent
  interested_parties WORDS
  group              {parent: null|{name, domicile}, consolidated_statements,
                     securities_holding_company}
  commitments        {payments:[{description, remaining}], arrangements: WORDS,
                     uninsured_pensions: WORDS, collateral_given}
  collateral         {items:[{kind, value, obligation, basis, for_party}]}
                     kind: pledge, property_mortgage, business_mortgage,
                     vehicle_mortgage, other; for_party: own, group, associate,
                     other
  loans              {repayments:[{due, amount}]}: long-term instalments only
  maturity           {confirmed: true}: the owner confirmed the due-date
                     classification shown in the draft
  equity_movements   {explanations:[{movement, reason}], before_move?:[...]}:
                     movement is a key in interview.items; reason {"kind"}:
                     dividend, capital_return, investment, opening_balance,
                     error_correction (with text), other (with text).
                     before_move is for a pre-move movement when both increases
                     and decreases happened: {movement, increases, decreases,
                     reason}, each non-negative and their difference equal to
                     the listed movement.
  going_concern      {continues, grounds}
  after_period       {through: today's date, events: WORDS}
  capital_loss       {qualifying_capital_loans, prudent_excess_value,
                     explanation, notice_date: null|date, public_reason: null|text}
  proposal           {"kind":"retain"} or {"kind":"dividend", amount, shares?,
                     restrictions, solvent_after}

OUTPUT
  Returns revision, key, proposed note text and next_action. --dry-run returns
  the proposed wording without writing. Show again to refresh the points.
  This command does not approve any gate or change the books.

    aggountant --home ./accounting --json close-year document update < answer.json"#;

pub(crate) const CLOSE_YEAR_START: &str = r#"INPUT (JSON on stdin)
  Unknown fields are refused.
  year         required. The calendar year the fiscal year ends in.
  assets       optional list of depreciable fixed assets that the previous
               sealed year does not carry; the Domain computes every
               depreciation amount. Land, advances, investments and
               non-current receivables on `1060`, `1100`, `1190` and `12xx`
               are outside the register and are not given here.
               Each requires asset_id, acquisition_cost (straight-line base) and
               book_value_start (reducing-balance base; equals the cost in the
               first year), both {"amount":"...","currency":"EUR"}; plus
               expense_account (debited) and accumulated_account (credited)
               whenever the run books a depreciation line for the asset. An
               asset with no depreciation at all (for example no asset_class
               and book_value_end equal to book_value_start) may leave both
               accounts out and is refused with
               ASSET_DEPRECIATION_ACCOUNTS_REQUIRED if it would need them.
               And one or both of:
                 asset_class (a class of the depreciation rate table:
                 koneet-ja-kalusto, rakennukset, aineettomat-oikeudet): the
                 run computes and books the year's depreciation at the
                 class's maximum rate.
                 book_value_end: the asset's book value at the end of the
                 year as your own entries leave it. See DEPRECIATION YOU
                 BOOK YOURSELF.
  removed_assets
               optional list of asset_ids that leave the register in this year
               (sold or scrapped), or that are given again in `assets` with
               other values. They get no depreciation from the run unless
               given again.
  accruals     optional list of accruals (jaksotukset). Each requires
               accrual_id, description, debit_account, credit_account, amount.
  corrections  optional list of entries for the closing year that the program
               does not calculate (a reclassification, an error found in the
               closed months, a depreciation calculated elsewhere). Each is
               sealed on its own approval (`close-year seal-correction`) before
               ApproveAdjustments is approved. Each requires
               correction_id, description, debit_account, credit_account, amount.
  income_tax   optional; the corporate income tax computation, or the choice to
               give the tax as a correction. Omitted on the second chart edition
               computes it from the balances after the other adjustments,
               accruals and corrections. On the first chart edition, which has no
               income-tax accrual accounts, omitted means the program does not
               compute it; give the tax in `corrections`. `{"mode":
               "not_computed"}` chooses the same correction path on either
               edition. The statements then say the program did not compute the
               tax. The tax year is the calendar year in which the fiscal year
               ends (also for a year of another length). The corporate rate and
               the rules are data by tax year with source and status: 20 % for
               2026, 18 % from 2027; a year without a confirmed rate is refused
               (INCOME_TAX_RATE_UNCONFIRMED).
               The chart edition data names accounts that are fully
               non-deductible, half-deductible (entertainment) or tax-free, and
               general accounts that may hold such items. A non-zero general
               account is asked about by name once: give its amount and reason in
               `differences` with its `account`. Differences the books do not
               show are given as:
                 {"kind": "non_deductible", "amount": MONEY, "account": "7790",
                  "reason": "..."}
                 {"kind": "tax_free_income", "amount": MONEY, "reason": "..."}
                 {"kind": "depreciation_difference", "amount": MONEY,
                  "reason": "..."}
               `account` is required for a general account and absent for
               depreciation differences; a positive depreciation difference adds
               to taxable income and a negative one deducts. A reason is required
               for every difference, and an account may be answered once.
                 "losses": [{"year": 2024, "amount": MONEY,
                             "ownership_change": "none"}]
               gives confirmed earlier losses, oldest first, with their year and
               amount. Each loss entry requires `ownership_change`: `none` (no
               change over half), `forfeited` (a change forfeited that loss, not
               deducted) or `permission_granted` (the Tax Administration granted
               permission, deducted); the program asks for each loss year and
               does not decide whether a change forfeits it. A loss for the
               year gives no tax and shows the loss and the last year it can be
               deducted. Prepayments are the balance booked on the tax expense
               account; the proposed entry books the difference against the
               second edition's accrual liability 2761 or receivable 1751, and a
               person approves it with the other adjustments. If a tax entry is
               already booked by hand, no second entry is booked: the computation
               compares it with the calculated tax and reports the difference.
               Rounding is the one named rule shown as an assumption: taxable
               income stays to the cent and the tax is rounded half up to the
               cent. The program does not decide group contribution, basket-
               sourced income, participation exemption, or the tax return itself.
  comparison   the previous fiscal year's figures beside this year's statements.
               Omit it when the previous year is sealed in aggountant: its
               figures are recomputed from the ledger and, if it was sealed
               with an earlier statement layout, reclassified account by
               account in the current layout with a notice; its sealed
               statements are unchanged. The comparison carries the previous
               year's statement rows; a row that only one of the two years
               shows is zero for the other year. When the previous year is
               open with real activity, the existing
               `previous-year-not-sealed` blocker applies instead. Otherwise
               one of:
                 {"kind": "first_fiscal_year"}
                   the company's very first fiscal year, stated explicitly; it
                   has no comparison and says so. This is refused when a
                   previous year is sealed in aggountant, and when the ledger
                   has earlier fiscal-year activity beyond the company's own
                   opening balance at the start. A mid-year change of system in
                   the first fiscal year is allowed; if its opening balances
                   carry an earlier year's result or retained earnings, the
                   warning CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT names the
                   account, and an opening-only voucher dated the previous
                   fiscal year's last day warns with
                   CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY. Missing `comparison`
                   is never taken as a first year.
                 {"kind": "entered", "fiscal_year": 2025,
                  "start": "YYYY-MM-DD", "end": "YYYY-MM-DD",
                  "rows": [{"row_id": "IS-1",
                            "amount": {"amount": "10000.00", "currency": "EUR"}}]}
                   the rows of the adopted financial statements of a previous
                   year kept outside the program, in the current PMA row ids
                   (the same `row_id`s the statements show). `start` and `end`
                   may be omitted when the fiscal calendar gives the previous
                   year's dates, and are required when it cannot; given dates
                   must be that year's own dates. A previous year of another
                   length keeps its dates in the comparison. Rows must add
                   up, the balance sheet must agree with the opening balances
                   when the ledger has earlier-year activity or an opening
                   voucher dated in the closing year, and the result must agree
                   with equity; an "of which" row without its parent or larger
                   than its parent is refused, and a refusal names the row.
                   When the ledger has neither earlier-year activity nor an
                   opening voucher in the closing year, the row, balance and
                   result checks still run and the comparison records that the
                   opening cross-check was unavailable. If the
                   previous year is sealed in aggountant but its figures cannot
                   be shown in the current layout, give its adopted rows this
                   way instead: without them the start refuses naming the
                   account and the dry run reports the `comparison-required`
                   blocker. The comparison is part of the statements approval
                   and the year seal: a changed comparison needs a new
                   approval.
  maturity       optional evidenced maturity schedule, version 1:
                 {"version": 1, "entries": [{"period": "current"|"entered",
                  "row_id": "BS-A-BII4", "long_term": {"amount": "4000.00",
                  "currency": "EUR"}, "source": "Dated loan agreement"}]}
                 It fills only a maturity split the statements' accounts cannot
                 establish for that row (or an entered comparison row); it
                 refuses to override a classified long/current split or a row
                 the chart can express with a long-term account. The amount
                 must be 0..row balance in EUR; explicit 0.00 confirms the
                 whole balance is current. `current` is the year being closed,
                 `entered` the previous year when `comparison` is entered, or an
                 unsupplemented row of a sealed comparison whose previous chart
                 has no long-term account for it; a split the prior chart's
                 accounts express is refused, and a sealed previous year's
                 verified supplement is read for the next comparison. The
                 schedule is supplemental display data
                 bound into the statements hash; it changes no statement figure.
                 A changed balance that makes the split invalid, or a changed
                 schedule, refuses or invalidates the approval.

Example JSON (input-shape demonstration only, not accounting advice):
```json
{
  "year": 2026,
  "comparison": {"kind": "first_fiscal_year"},
  "assets": [{
    "asset_id": "machine-1", "asset_class": "koneet-ja-kalusto",
    "expense_account": "6000", "accumulated_account": "1160",
    "acquisition_cost": {"amount": "10000.00", "currency": "EUR"},
    "book_value_start": {"amount": "8000.00", "currency": "EUR"}
  }],
  "accruals": [{
    "accrual_id": "electricity", "description": "Fictional electricity accrual",
    "debit_account": "7010", "credit_account": "2760",
    "amount": {"amount": "300.00", "currency": "EUR"}
  }],
  "corrections": []
}
```
THE ASSET REGISTER
  Sealing a year stores its assets and their closing book values. The next
  year's close carries them from there: each opens at the value the sealed
  year closed it at, and is depreciated without being named in `assets`. Give
  in `assets` only what the register does not hold: new acquisitions, or, in
  the first close of a home that has no register yet, every asset with its
  book value at the start of the year. A carried asset given again must repeat
  the carried figures exactly; anything else is refused. To replace a carried
  asset's figures on purpose, name it in `removed_assets` and give it again.
  The register must match the depreciable fixed-asset account balances after
  this run's planned entries; otherwise the start is refused with
  `asset-register-mismatch`, giving the accounts, ledger balance, register
  value and difference. A company with fixed-asset balances but no register
  gets the same refusal with guidance. Balances on fixed-asset accounts
  outside the register's scope (land and advances, and investments and
  non-current receivables on 12xx) are not compared; they give the warning
  `CLOSE_YEAR_ASSET_OUTSIDE_REGISTER` naming each account and balance. A
  carried asset without a class for which nothing was booked this year gives
  `CLOSE_YEAR_ASSET_NOT_DEPRECIATED` (except a fully written-off asset at
  0.00).

DEPRECIATION YOU BOOK YOURSELF
  The classes depreciate at the maximum rate. For an asset on another plan,
  an asset that is not depreciated, or any asset in a fiscal year that is not
  12 months (computed depreciation is refused there), give the asset without
  asset_class and with book_value_end, and give its depreciation in
  `corrections`:
    {"asset_id": "machine-1", "expense_account": "6000",
     "accumulated_account": "1160",
     "acquisition_cost": {"amount": "10000.00", "currency": "EUR"},
     "book_value_start": {"amount": "10000.00", "currency": "EUR"},
     "book_value_end": {"amount": "9000.00", "currency": "EUR"}}
  The register closes the asset at book_value_end and stores it without a
  class, so later years compute nothing for it: it is carried at that value,
  and a year in which you depreciate it restates it in `assets` with the
  carried figures and that year's book_value_end. An asset that is not
  depreciated at all may leave expense_account and accumulated_account out.
  To return it to computed depreciation, name it in `removed_assets` and give
  it again with asset_class. An asset without asset_class and without
  book_value_end is refused with ASSET_BOOK_VALUE_END_REQUIRED; a
  book_value_end that is negative, not whole cents in EUR, or above
  book_value_start with ASSET_BOOK_VALUE_END_INVALID. A stated value is not
  taken on trust: the register total must still equal the fixed-asset
  accounts to the cent.
  book_value_end together with asset_class books the computed depreciation
  and closes the asset at the stated value. That is the remedy when a
  rejected run already sealed a depreciation that was wrong: give the same
  asset with the same figures (its voucher is reused), reverse the voucher
  and book the right depreciation in `corrections`, and state the resulting
  book_value_end. The asset is stored without a class. An already sealed
  depreciation that rounded up under the older half-up rule is reused when
  you give the same asset with its class; to correct it, give it with its
  class and book_value_end plus the reversal and right amount as corrections
  as above. If an older build sealed depreciation from a lower mistyped
  opening value that cannot reach the true closing value, give that old
  asset unchanged with book_value_end 0.00, reverse its voucher, and give
  the real asset under a new asset_id with the right figures.

BLOCKERS AND WARNINGS
  The fiscal year must have ended: closing on its last day or earlier is
  refused with the blocker `year-not-ended` naming the first possible day.
  Only one close-year run may be open for a fiscal year; starting another is
  refused with `CLOSE_YEAR_ALREADY_OPEN`, naming the existing run and how to
  continue or reject it. A changed figure for an adjustment already sealed
  under the same asset, accrual or correction id is refused with
  `CLOSE_YEAR_ADJUSTMENT_CHANGED`, naming the voucher; keep the sealed entry
  unchanged and add the difference as a new accrual or correction (for a
  depreciation, reverse it and book the right amount as corrections and
  state the asset's book_value_end). A new run reuses the posting date of an
  adjustment already sealed and attributed to the year.

  `warnings` lists non-blocking findings, also shown at the gates:
  `CLOSE_YEAR_NEGATIVE_EQUITY`, `CLOSE_YEAR_VAT_UNFILED`,
  `CLOSE_YEAR_ASSET_NOT_DEPRECIATED` (a carried asset without a class whose
  depreciation was not booked this year),
  `CLOSE_YEAR_ASSET_OUTSIDE_REGISTER` (balances on fixed-asset accounts the
  register does not cover), `CLOSE_YEAR_FIRST_YEAR_PRIOR_RESULT` (a
  `first_fiscal_year` declaration whose opening balances carry an earlier
  year's result or retained earnings; the message names the account) and
  `CLOSE_YEAR_FIRST_YEAR_PRIOR_ACTIVITY` (an opening-only voucher dated in an
  earlier fiscal year; earlier activity beyond it is refused). They do not
  stop the close because the figures can be correct.

DRY RUN
  `close-year start --dry-run` takes the same input and writes nothing. It
  shows `asset_register` (per asset: source carried|input, book_value_start,
  depreciation, book_value_end, and asset_class unless you book its
  depreciation yourself), `depreciation` (method and rate_percent per
  computed asset), `accruals`, `corrections`, `opening_register_year` (the sealed year
  the carried assets come from, null when there is none), `statements`,
  `comparison_missing`, `warnings`, `blockers` and `would_start`.
  When the close needs a previous-year comparison and the input omits it, the
  dry run still returns every other blocker, the warnings and the current
  year's draft statements, with `comparison_missing` true and no comparison
  column; `blockers` includes `comparison-required` saying what to give. This
  includes a sealed previous year whose figures cannot be shown in the current
  layout: the blocker names the account and asks for its adopted rows as
  `entered`. The real start still refuses that input before creating a run,
  and a comparison that is given but wrong is refused by row in the dry run
  too. No statements without a comparison can be approved or sealed.
  `income_tax` shows the tax computation line by line (each line with its
  accounts or input and the rule it follows), the rounding assumption, the
  prepayments, the proposed entry or the comparison with a hand-booked entry, or
  `not_computed` with the plain statement that the program did not compute it.
  `statements` is the income statement and balance sheet as they would be with
  this input's depreciation, accruals and corrections included, through the
  same projection the real run uses after sealing them: its `income` and
  `balance` rows, `result` (profit for the year), `assets_total`, `balanced`,
  `maturity_notice` and `comparison` (the previous year's rows beside the
  current figures, `reclassified` when the previous layout differed, `entered`
  when given from adopted statements, or `first_fiscal_year`). It is absent
  when the previous year is still open.
  A figure the statement layout cannot classify is listed in `blockers` as
  `statements-refused`, naming the account, as the first approval would refuse
  it. `statements.maturity` holds the supplemental display splits from the
  maturity schedule when one was given (or read from the sealed previous year),
  without changing any statement amount. `maturity_notice` (also inside
  `statements`) lists receivables and debt presented as current (`accounts`)
  and long-term (`long_term_accounts`) from their accounts, and reminds that a
  long-term balance's instalment due within one year must be reclassified. `{"year": N}` alone shows what the register
  carries into year N. Depreciation is rounded down to the cent each year; a
  straight-line plan's last year takes the cent remainder so the asset is fully
  depreciated on plan.

Run it:
  aggountant --home ./accounting --json close-year start --dry-run < close-year.json
  aggountant --home ./accounting --json close-year start < close-year.json"#;

pub(crate) const EMPLOYEE_ADD: &str = r#"INPUT (JSON on stdin)
  employee_id, name and hetu are required; unknown fields are refused. The
  record replaces any earlier one with the same employee_id. For human entry
  use employee edit. Personal data is kept only in the
  home's separate PII store (masterdata/pii.sqlite), which the home's
  .gitignore keeps out of git; it is not encrypted at rest in this version.
  employee_id  stable id used by run-payroll and file-wage. Use a short name
               or identifier for new records, never a HETU or IBAN.
  name         the employee's name.
  hetu         Finnish personal identity code; checked when a payroll Run starts.
  iban         payment account; null or omitted if missing.
  tax_card     {"withholding_pct":"decimal string"}: the effective withholding
               percentage, 0..100; null or omitted if missing.
  payment      optional {kind, why_iban, why_tax_card}; see employee draft for
               the accepted payment and missing-reason values.

Example JSON (input-shape demonstration only; fictional person):
```json
{"employee_id":"employee-1","name":"Maija Meikäläinen","hetu":"070379-934E","iban":"FI8399999900054320","tax_card":{"withholding_pct":"20.00"}}
```
Run it:
  aggountant --home ./accounting --json employee add < employee.json"#;

pub(crate) const EMPLOYEE_DRAFT: &str = r#"INPUT (JSON on stdin)
  All fields are optional; unknown fields are refused. Never supply a HETU
  or IBAN. Give the returned edit command to the person to run directly,
  without capturing the output. --discard deletes the draft and reads no input.

  name, confirmed_by    names (of the person and the facts' confirmer).
  paid                  wage or travel_only.
  relationship          employee, managing_director, board_member, unpaid_owner,
                        or other_fee_recipient; only for the first relationship.
  valid_from            YYYY-MM-DD for the first relationship and/or ownership.
  part_owner            boolean, only for the first ownership fact.
  tax_card              {"withholding_pct":"20.50"} (example, 0..100).
  why_iban, why_tax_card later or no_wages_yet (for wage payees without these).
  ask                   field names to visit before other missing fields:
                        use the names above, or hetu or iban.

Example JSON (fictional person):
```json
{"name":"Maija Meikäläinen","paid":"travel_only","confirmed_by":"Olli Esimerkki"}
```
To open a registered person's draft at the bank account, use {"ask":["iban"]}.
Run it:
  aggountant --home ./accounting --json employee draft maija < draft.json"#;

pub(crate) const RUN_PAYROLL_START: &str = r#"INPUT (JSON on stdin)
  Legacy shape, shown only for reference. New calculations are refused; use
  `payroll compute`. Unknown fields are refused.
  payment_date  YYYY-MM-DD. Drives the rate edition and the Incomes Register
                deadline.
  employees     list of {employee_id, gross, tulolaji}:
    employee_id   a registered employee with an IBAN and tax card.
    gross         {"amount":"...","currency":"EUR"}, positive, whole cents.
    tulolaji      an Incomes Register income type code supported for payroll,
                  for example "201" (time-rate pay).

Example JSON (input-shape demonstration only, not payroll advice):
```json
{"payment_date":"2026-02-27","employees":[{"employee_id":"employee-1","gross":{"amount":"3000.00","currency":"EUR"},"tulolaji":"201"}]}
```
Run it (returns PAYROLL_RATES without creating a run):
  aggountant --home ./accounting --json run-payroll start < payroll.json"#;

pub(crate) const PAYROLL_COMPUTE: &str = concat!(
    r#"INPUT (JSON on stdin)
  One cash wage, in EUR. The example uses synthetic policy rates and the
  practice chart. Read your chart with `chart list`; select accounts by role.
  Dates are YYYY-MM-DD. Decimal amounts and percentages are strings. Unknown
  fields are refused. Use an opaque employee label and a unique non-personal
  pay reference.

  Each line is hourly or weekly; do not mix their fields. On hourly lines use
  hours, hourly_eur and optional sunday for the explicitly agreed
  Sunday/holiday premium. Sunday is refused on a weekly line. Use a weekly
  line when the wage was agreed per week; do not convert it to an hourly rate.
  For example, set earnings_start to 2026-12-01 and replace lines with:
    [{"weeks":"3","weekly_eur":"500.00","partial_weeks":[{"hours":"10","agreed_hours":"37.5"}]}]
  Give weeks as a whole-number string without leading zeros ("0" for partial
  weeks only) and always supply it on a weekly line. Omit partial_weeks for
  whole weeks only. A partial week is paid as weekly_eur x hours divided by
  agreed_hours, the divisor from the agreement for that week: normally that
  week's agreed hours, or another divisor if the agreement requires one. Give
  in hours all hours the weekly wage is paid for, including paid absence during
  the week such as a midweek public holiday, paid sick leave or annual leave;
  giving only hours actually worked underpays. The program does not decide
  agreed hours. Count a week as whole if all its agreed hours, including paid
  absence, fall in this earnings month, even if a day off is in another month.
  If the week's agreed hours, including paid absence, fall across two months,
  enter it as a partial week in each month with that month's hours; absence
  hours belong to the month containing the absence dates, and it is not a whole
  week in either. Include only the weeks earned in the earnings period. Weekly
  lines do not calculate Sunday/holiday premiums or overtime. A wage may
  contain both kinds on separate lines.

  Viikkopalkka: käytä yllä olevaa viikkoriviä, kun palkka on sovittu viikolta.
  Anna täydet viikot kentässä weeks ("0", jos on vain vajaita viikkoja) ilman
  etunollia; weeks on annettava viikkoriville. Anna kullekin vajaalle viikolle
  tehdyt tunnit (hours) ja jakaja (agreed_hours). Vajaan viikon palkka
  lasketaan kaavalla weekly_eur × hours ÷ agreed_hours, jossa agreed_hours on
  sopimuksen mukainen jakaja: tavallisesti sen viikon sovitut tunnit, tai muu
  jakaja, jos sopimus niin määrää. Anna hours-kenttään kaikki tunnit, joista
  viikkopalkka maksetaan, myös palkallinen poissaolo kuten keskellä viikkoa
  oleva juhlapäivä, sairausloma ja vuosiloma; pelkät todella tehdyt tunnit
  alimaksavat. Ohjelma ei päätä sovittuja tunteja. Viikko on täysi, jos kaikki
  sovitut tunnit, myös palkallinen poissaolo, kohdistuvat samaan
  ansaintakuukauteen, vaikka vapaapäivä osuisi toiseen kuukauteen. Jos viikon
  sovitut tunnit, myös palkallinen poissaolo, kohdistuvat kahteen kuukauteen,
  merkitse viikko vajaaksi viikoksi kumpaankin kuukauteen sen kuukauden
  tunneilla; poissaolotunnit kuuluvat sen kuukauden mukaan, johon
  poissaolopäivät osuvat, eikä viikko ole täysi kummassakaan. Ilmoita vain
  ansaintajakson viikot. Jätä partial_weeks pois, jos viikot ovat täysiä. Tunti- ja
  viikkopalkkaa voi yhdistää eri riveillä, mutta rivin kenttiä ei saa
  sekoittaa. Viikkoriville ei anneta sunnuntai-kenttää. Viikkorivi ei laske
  sunnuntai- tai pyhätyökorotuksia eikä ylityötä.

  Confirm ordinary Finnish TyEL employment and a monthly tax period. List any
  unsupported other_pay_cases (benefits_in_kind, distraint, holiday_pay,
  group_life_insurance, temporary_employer, non_monthly_tax_period) or supply [].
  only_payment_in_month is for the whole employer, not just this employee.
  estimated_annual_unemployment_payroll includes this payment and must fall
  above the billing threshold within the ordinary lower bracket.

  Use the dated payment-year card and provide its earlier earnings counter.
  Only when no card or prior-year rate applies, use
  {"status":"no_card","prior_year_rate_applies":false}. Missing tax_card refuses.
  Confirm the payment-year total TyEL rate with the insurer. Set accident rate
  to zero only if no premium is due, not when unknown; unknown omits drafts.
  Set daily_allowance_applies after checking the annual income threshold; omit
  if unknown (the calculation still comes out, but a payslip refuses until the
  fact is stated).
  Use explicit zero year_totals_before for the year's confirmed first payment;
  omit the object if totals are unknown. They are separate from the card counter.

  payslip (only needed with --payslip): {employer, employee}. Employer:
    name, address and pension_insurer are given in the input. business_id and
    contact are read from .aggountant/tulorekisteri.json or vero-filing.json
    when omitted; give business_id or contact only when the home lacks it. If
    the profiles give different Business IDs the command refuses.
  Employee: {name, number, employment_start, employment_end?} uses YYYY-MM-DD
    and names the employer's own employee number. These facts go to the
    template, not into a stored employee record. A personal identity code or
    bank account number in any payslip text is refused; the page never shows
    one. Period and payment date come from the wage input, and the tax card,
    insurer and year's totals from the calculation. A payslip needs
    year_totals_before and daily_allowance_applies, and refuses a holiday_pay
    case (HOLIDAY_PAY_UNSUPPORTED) instead of approximating holiday compensation.

OUTPUT
  Review the resolved account ids and names. If voucher_blocker is set, the
  wage figures are available but there are no voucher proposals. For each
  proposal pass only {draft,natural_key} to `voucher validate` and `voucher seal`.
  A cross-year payment names requires_accrual_natural_key. If both are proposed,
  seal the accrual first; if it is refused, do not seal the payment voucher.
  A matching accrual already sealed is not proposed again. If it is missing
  and cannot be sealed, or it differs, ask the bookkeeper how to record the wage.

  With --payslip the command also writes the employee's payslip as one
  self-contained Finnish HTML file in the Maksu layout:
  <home>/payslips/<pay_reference>-<calculation_id>.html. The directory is
  owner-only (0700) with its own .gitignore and the file is owner-only (0600),
  so the personal document stays out of git and world-readable files. The
  payload says path and calculation_id; the page and its file name both name
  the calculation, so a corrected wage gets its own payslip instead of another
  one with the same reference. The command sends nothing; give the file to the
  employee.

Example JSON (Esimerkki Oy):
```json
"#,
    include_str!("../data/hourly-pay-example.json"),
    r#"```
Run it:
  aggountant --home ./accounting --json payroll compute < hourly-pay.json
Write the payslip:
  aggountant --home ./accounting --json payroll compute --payslip < hourly-pay.json"#
);

pub(crate) const IMPORT_CAMT_SEAL: &str = r#"INPUT (JSON on stdin)
  {"assignments":[...],"existing_vouchers":[...],"actor":"..."}. One assignment
  or one existing_vouchers binding (never both) for every booked entry of the
  statement (`import camt parse` lists them with their bank_ref); an entry
  without either refuses the whole batch (MISSING_ASSIGNMENT). Unknown
  top-level, assignment and binding fields are refused.
  actor             optional, default "cli".
  existing_vouchers optional list of {bank_ref, bank_account, voucher_number}:
                    entries already booked by a voucher sealed outside the
                    import (for example with `voucher seal`). The entry is
                    bound to that voucher instead of sealing a new one; see
                    VOUCHERS SEALED OUTSIDE THE IMPORT below.
  Each assignment:
    bank_ref         required. The entry's bank_ref from `parse`.
    bank_account     required. The ledger account of the bank leg, e.g. 1910.
                     The same for every assignment and binding of a statement
                     (INVALID_ASSIGNMENT otherwise).
    contra_postings  required, non-empty list of {account, amount, vat_code?}.
                     Amounts are gross and sum exactly to the entry's amount.
                     vat_code is optional and only a zero-rate code is accepted.
    vat_treatment    optional; purchase (money-out) entries only, with exactly
                     one contra posting. Expands the VAT legs:
                       {"type":"domestic-input","rate_class":"..."} (gross)
                       {"type":"reverse-charge","rate_class":"...","scope":
                        "eu-services|eu-goods|non-eu-services"} (net)
                       {"type":"no-vat"}
                     and the -partial variants of the first two with
                       "deductibility":{"numerator":N,"denominator":D,
                        "provenance":{"source":"documented-use-allocation",
                        "reference":"..."}}  (0 < N < D).
                     A partial deduction needs the -partial type; a member
                     that does not belong to the type is refused. rate_class
                     is a domestic class (domestic-standard, ...), also for a
                     reverse charge; eu-goods, eu-services and zero-rated are
                     sale classes, refused as VAT_TREATMENT_CLASS_MISMATCH,
                     except an intra-Community acquisition of goods exempt in
                     Finland: {"type":"reverse-charge","rate_class":
                     "zero-rated","scope":"eu-goods"} (zero tax, value in the
                     EU goods purchases), only when the exemption is confirmed.
                     Sales VAT is not expanded here; do not import such an entry.
    document_date    YYYY-MM-DD, the source document's date. Required with
                     vat_treatment (it selects the VAT rate; the bank date stays
                     the posting date). Otherwise optional.
    description      optional; defaults to counterparty and remittance info.
    not_booked_by    optional list of voucher numbers you have checked do not
                     book this entry; silences BANK_ENTRY_POSSIBLY_BOOKED for
                     exactly those vouchers.
    not_imported_bank_accounts
                     optional list of accounts you have checked are not bank
                     accounts whose statements are imported, although the
                     import once sealed a voucher with its bank leg on one (a
                     statement imported to the wrong account); silences
                     CONTRA_IS_IMPORTED_BANK_ACCOUNT for exactly those accounts.
                     The entry's own bank_account or a repeated account is
                     INVALID_ASSIGNMENT.
  A payment whose receipt is recorded with `capture-receipt record` against a
  payable is assigned to that payable here, without VAT.

Example JSON (input-shape demonstration only, not VAT or classification advice):
```json
{
  "actor": "example-agent",
  "assignments": [
    {"bank_ref": "BANKREF-0001", "bank_account": "1910",
     "document_date": "2026-03-14",
     "contra_postings": [{"account": "7690", "amount": {"amount": "124.00", "currency": "EUR"}}],
     "vat_treatment": {"type": "domestic-input", "rate_class": "domestic-standard"}},
    {"bank_ref": "BANKREF-0002", "bank_account": "1910",
     "contra_postings": [{"account": "2700", "amount": {"amount": "62.00", "currency": "EUR"}}]}
  ]
}
```
TRANSACTIONS ALREADY IN THE BOOKS
  A transaction's event key is its natural_key (bank reference and account), so
  the same transaction in an overlapping export is recognised. An assignment is
  still required for it, and it must be the one its voucher was sealed with.
  Every entry resolves to one outcome:
    new_voucher                    sealed now, with this file as attachment.
    duplicate_source_observation   same bank facts and same booking as voucher
                                   voucher_number: nothing is sealed; the file
                                   is recorded as a source it was seen in.
    bound_existing_voucher         bound to the existing voucher
                                   voucher_number: nothing is sealed.
  and any of these stops the whole batch before anything is written (user
  error; details.conflicts lists every conflicting entry with its voucher):
    SOURCE_FACTS_CHANGED           the bank's facts differ (amount, dates,
                                   direction, parties, remittance), or the file
                                   lists a booked transaction as not booked.
    POSTING_PROJECTION_CHANGED     same facts, different booking (accounts,
                                   amounts, VAT, dates or description).
    SOURCE_IDENTITY_UNKNOWN        a voucher holds the key but its transaction
                                   cannot be read back from its attachment.
    BANK_ENTRY_POSSIBLY_BOOKED     a voucher sealed outside the import may
                                   already book a new entry (below).
    BANK_VOUCHER_MISMATCH          a binding's voucher does not book the entry,
                                   is bound to another transaction, or the
                                   transaction is bound to another voucher.
    CONTRA_IS_IMPORTED_BANK_ACCOUNT  a new entry's contra posting is another
                                   bank account whose statements are imported
                                   (below).
  Outputs and conflict details carry new_voucher_count,
  duplicate_observation_count, bound_count, conflict_count and
  backfilled_count (vouchers sealed by an earlier release whose identity was
  read from their statement).
  `import camt observations` lists which transactions each file contained.

VOUCHERS SEALED OUTSIDE THE IMPORT
  A bank transaction booked with `voucher seal` has no event key, so before a
  new voucher is sealed for an entry the import searches every voucher not yet
  bound to a bank transaction. One whose natural key or description names the
  entry's bank_ref (evidence bank_reference), or that posts the entry's amount
  on the entry's side of its bank_account dated within 7 days of the booking or
  value date (evidence account_amount_date), stops the batch with
  BANK_ENTRY_POSSIBLY_BOOKED; details.conflicts names each voucher. Then either
  - the voucher books the entry: move the entry from assignments to
    existing_vouchers with that voucher_number. Its bank leg must match (same
    account, amount, side, and a date within 7 days) or the batch stops with
    BANK_VOUCHER_MISMATCH. The voucher is not changed; later exports of the
    entry need the same binding; or
  - it does not: add its number to the assignment's not_booked_by.
  A voucher is bound to at most one bank transaction, and a bound voucher
  stays a candidate for other entries (one voucher can book several
  payments). If it books another entry too, reverse that part of it with a
  correction voucher before the import books the entry, then list it in
  not_booked_by.

TRANSFERS BETWEEN IMPORTED ACCOUNTS
  A ledger account is an imported bank account once a voucher the import
  sealed has its bank leg on it. A transfer between two such accounts appears
  on both statements, and each statement books only its own leg: assign both
  entries against one clearing account (1730 in the bundled chart), which
  nets to zero once both are imported. A contra posting on the other imported
  account would book the transfer twice and stops the batch with
  CONTRA_IS_IMPORTED_BANK_ACCOUNT; details.conflicts names a voucher that
  shows the account is imported. A voucher the import sealed for another
  account that already posts this entry's amount on this entry's side of
  its bank_account (a transfer booked directly before both accounts were
  imported) stops it with BANK_ENTRY_POSSIBLY_BOOKED; it cannot be bound, so
  move its leg to the clearing account with a correction voucher, assign the
  entry against the clearing account and list the voucher in not_booked_by.
  A statement imported to the wrong account (say 1730) marks that account
  too, and the mark stays after the vouchers are corrected. Once those
  vouchers are corrected and no statement of that account is imported, list
  it in the assignment's not_imported_bank_accounts on each entry that posts
  to it. Do so only when the user confirms it: listing a real imported bank
  account books the transfer twice.

PREVIEW AND APPROVAL
  --dry-run prepares and validates every voucher exactly as the seal would
  (accounts, split totals, VAT expansion, period state, transactions already in
  the books) and writes nothing. It returns the vouchers, the statement's period and balances, and a
  preparation_hash that binds the actor, the chart, the statement bytes and every
  voucher. Show the vouchers to the user; after approval, seal with
  --approved-preparation-hash. Any change since the preview (statement file,
  assignments, actor, chart) refuses the seal with IMPORT_PREPARATION_CHANGED
  before anything is written. A seal without the flag is not bound to a preview.

EMPTY REPORT
  A statement with no booked entries is not an error: {"assignments":[]}
  previews and seals it with no vouchers, retaining only the file. Parse,
  preview and seal then carry empty_report {account_iban, periods,
  unbooked_count, message}. A wrong account, a wrong period or a truncated
  export looks the same, so confirm with the user that the bank shows no
  transactions for that account and period before sealing it as a quiet month.

Run it:
  aggountant --home ./accounting --json import camt seal --file statement.xml --dry-run < assignments.json
  aggountant --home ./accounting --json import camt seal --file statement.xml \
    --approved-preparation-hash sha256:v1:... < assignments.json"#;

pub(crate) const VERO_FI_CONFIGURE: &str = r#"INPUT (JSON on stdin)
  The fields to change in vero-filing.json. They are merged into the stored
  profile (JSON merge patch): a field left out keeps its stored value, null
  clears it, and members of attestations merge one by one. The output lists
  every changed field under changes, before and after; check them with
  --dry-run first. A whole profile is accepted as well.
  The evidence the verify commands record (attestations.test_verification,
  attestations.portal_verification) is kept: an input that would clear or
  change it is refused (VERO_EVIDENCE_WOULD_BE_DROPPED). --replace writes the
  input as the whole profile instead, dropping every field it leaves out; it
  is also the way to overwrite a stored profile that is not valid
  (VERO_PROFILE_INVALID). Unknown fields are refused.
  schema_version  1. Required when there is no stored profile (or --replace).
  mode            "disabled" or "production"; required when there is no stored
                  profile (or --replace). A production profile is written only
                  when readiness is ready (otherwise VERO_NOT_READY).
  business_id     optional, Business ID 1234567-8 with a valid check digit.
  contact_name    optional, 1..70 characters.
  contact_phone   optional, 5..15 digits with phone punctuation (+ - space ()).
  attestations    optional object, every member optional (false when unset):
                  software_registered, api_agreement_active,
                  production_verification_completed,
                  production_permission_active (booleans),
                  activation_certificate_fingerprint_sha256 (64 hex),
                  test_verification and portal_verification (evidence the
                  verify commands record; leave them out).
  credential_path optional. Platform-local credential bundle path, stored in
                  the platform configuration, not in the profile; absent or
                  null leaves the stored path unchanged.

Example JSON (input-shape demonstration only; fictional company):
```json
{
  "schema_version": 1,
  "mode": "disabled",
  "business_id": "1234567-1",
  "contact_name": "Maija Meikäläinen",
  "contact_phone": "+358 40 1234567",
  "attestations": {
    "software_registered": false,
    "api_agreement_active": false,
    "production_verification_completed": false,
    "production_permission_active": false
  }
}
```
Check first, then write:
  aggountant --home ./accounting --json vero-fi configure --dry-run < vero-filing.json
  aggountant --home ./accounting --json vero-fi configure < vero-filing.json
Change one field of a stored profile:
  echo '{"contact_phone":"+358 40 7654321"}' | aggountant --home ./accounting --json vero-fi configure --dry-run"#;

pub(crate) const TULOREKISTERI_CONFIGURE: &str = r#"INPUT (JSON on stdin)
  The Incomes Register channel settings in .aggountant/tulorekisteri.json. They
  are merged into the stored profile (JSON merge patch): a field left out keeps
  its stored value and null clears credentials_file. The output lists every
  changed field under changes, before and after, and the resulting readiness;
  check them with --dry-run first. --replace writes the input as the whole set
  of settings instead. Unknown fields are refused; employer_report is refused
  here and kept as stored, also with --replace (`file-wage employer-report
  configure` writes it). The profile holds no secrets.
  schema_version               1.
  mode                         "disabled" or "production". A production profile
                               is written only when readiness is ready
                               (otherwise TULOREKISTERI_NOT_READY, naming each
                               blocker).
  business_id                  the company's own Business ID, 1234567-8 with a
                               valid check digit; the credential's must match.
  reporting_permission_active  the user's statement that the Incomes Register
                               wage reporting permission is granted (not just
                               applied for). The program cannot check it.
  credentials_file             optional absolute path of a separate credential
                               bundle (same format as the Vero one), outside the
                               home; absent or null uses the Vero credential path.
  The first four are required when there is no stored profile (or --replace).

Example JSON (input-shape demonstration only; fictional company):
```json
{
  "schema_version": 1,
  "mode": "production",
  "business_id": "1234567-1",
  "reporting_permission_active": true,
  "credentials_file": null
}
```
Check first, then write; `tulorekisteri status` shows readiness offline later:
  aggountant --home ./accounting --json tulorekisteri configure --dry-run < tulorekisteri.json
  aggountant --home ./accounting --json tulorekisteri configure < tulorekisteri.json
  aggountant --home ./accounting --json tulorekisteri status"#;

pub(crate) const FILE_VAT_START: &str = concat!(
    r#"INPUT (JSON on stdin)
  Take the figures from `file-vat preview`; they are derived again from the
  sealed books and a difference is refused (VAT_FIGURES_MISMATCH). Unknown
  fields are refused.
  period         required, the VAT period (YYYY-MM or YYYY-Qn).
  sales_vat      required, {"amount":"...","currency":"EUR"}.
  purchase_vat   required, {"amount":"...","currency":"EUR"}.
  payee_iban     optional when `tax-payments set` has stored it, and refused
                 when it differs from the stored one (TAX_PAYEE_IBAN_MISMATCH);
                 without either, TAX_PAYEE_IBAN_MISSING. Goes only into the
                 local payment proposal; nothing is paid.
  The payment proposal also carries the company's VAT reference from
  `tax-payments set` (general_reference, else self_assessed_reference; never
  the payment arrangement reference). Without one the start is refused before
  a Run exists (TAX_PAYMENT_REFERENCE_MISSING). There is no stdin field for it.
  business_id, contact_name, contact_phone
                 optional; taken from vero-filing.json and refused when they
                 differ from it (VERO_FILING_PROFILE_MISMATCH). Required only
                 under the AGGOUNTANT_BROKER_SCRIPT test seam.
  vat_reconciliation_acknowledgement
                 optional {"reason":"...","vouchers":[N,...]}: file although
                 untagged VAT-account postings remain, which otherwise refuse
                 the start (VAT_ACCOUNTS_UNRECONCILED). reason must be
                 non-empty and vouchers exactly the ones the preview lists; an
                 acknowledgement that does not match, or is given when nothing
                 needs it, is refused (VAT_RECONCILIATION_ACK_MISMATCH).

Example JSON (input-shape demonstration only, not VAT advice):
```json
{"period":"2026-08","sales_vat":{"amount":"33.59","currency":"EUR"},"purchase_vat":{"amount":"45.68","currency":"EUR"},"payee_iban":"FI2112345600000785"}
```
Run it:
  aggountant --home ./accounting --json file-vat start < start.json

"#,
    vero_transport_help!()
);

pub(crate) const FILE_VAT_REPLACE: &str = concat!(
    r#"INPUT (JSON on stdin)
  The `file-vat start` input (see `file-vat start --help`) for a period whose
  return is already filed, plus the reason. Take the figures from `file-vat
  preview` of that period: they include later vouchers sealed with
  `corrects_vat_period` for it. Unknown fields are refused.
  period, sales_vat, purchase_vat
                 required, as for `file-vat start`.
  payee_iban     optional, as for `file-vat start`. Recorded only: a
                 replacement Run pays nothing, so it does not need the VAT
                 reference, and carries it when one is stored.
  replacement_reasons
                 required, one or more of calculation-error, legal-practice,
                 tax-audit-guidance, law-interpretation (FileVATReturn/v2
                 ReplacementReason CLC, LGL, TXA, LAW).
  business_id, contact_name, contact_phone, vat_reconciliation_acknowledgement
                 optional, as for `file-vat start`.
  Refused: a period with no filed return (VAT_PERIOD_NOT_FILED); a return the
  Tax Administration has not processed yet (VERO_VAT_RETURN_NOT_PROCESSED);
  figures the Tax Administration already shows
  (VAT_REPLACEMENT_CHANGES_NOTHING); an earlier filing whose outcome is open
  (VAT_FILING_UNRESOLVED).

Example JSON (input-shape demonstration only, not VAT advice):
```json
{"period":"2026-10","sales_vat":{"amount":"504.00","currency":"EUR"},"purchase_vat":{"amount":"45.68","currency":"EUR"},"payee_iban":"FI2112345600000785","replacement_reasons":["calculation-error"]}
```
Run it:
  aggountant --home ./accounting --json file-vat replace < replace.json

"#,
    vero_transport_help!()
);

pub(crate) const FILE_WAGE_REPORT: &str = r#"INPUT (JSON on stdin)
  One tax-free travel earnings report. The JSON carries no personal identity
  code: the earner is an employee_id stored with `employee add`. Every field is
  required; unknown fields are refused.
  business_id       the payer's Business ID (1234567-8 with a valid check digit).
  source_reference  the payer's own stable reference, 1..200 bytes.
  employee_id       an id stored with `employee add`.
  payment_date      YYYY-MM-DD, 2019-01-01 or later and at most 45 days ahead.
                    The report is due on the 5th of the following month,
                    or the next business day when the 5th is not one. One
                    report may combine a month's payments to one earner; it
                    then carries the latest payment date.
  period_start, period_end
                    YYYY-MM-DD, the earning period, given explicitly.
  joint_owner       true or false: joint ownership (IncomeEarnerType 2), stated
                    explicitly, not inferred from a role.
  contact_name      1..70 characters.
  contact_phone     5..15 digits with phone punctuation.
  lines             1..100 lines, each tagged by income_type; amount is a
                    positive decimal string in EUR cents:
                      {"income_type":"311","amount":"...","kilometers":N}
                          kilometre allowance, positive whole kilometres.
                      {"income_type":"331","amount":"...","allowance_codes":[N,...]}
                          daily allowance: one amount and every per diem
                          type it contains, distinct, 1 meal, 2 partial,
                          3 full, 4 international (a month with partial and
                          full per diems is one line with [2,3]). The output
                          of `claim compute` has this shape. A single type
                          may also be given as "allowance_code":N, and a
                          one-type line is printed that way.

Example JSON (input-shape demonstration only; fictional company and person):
```json
{
  "business_id": "1234567-1",
  "source_reference": "expense-payment-2026-09-001",
  "employee_id": "employee-1",
  "payment_date": "2026-10-25",
  "period_start": "2026-09-01",
  "period_end": "2026-09-30",
  "joint_owner": true,
  "contact_name": "Maija Meikäläinen",
  "contact_phone": "+358 40 1234567",
  "lines": [
    {"income_type": "311", "amount": "120.00", "kilometers": 218},
    {"income_type": "331", "amount": "79.00", "allowance_codes": [2, 3]}
  ]
}
```
Preview, then start with the same timestamp:
  aggountant --home ./accounting --json file-wage preview --timestamp 2026-10-25T12:00:00Z < report.json
  aggountant --home ./accounting --json file-wage start --timestamp 2026-10-25T12:00:00Z < report.json
A replacement of the accepted report (`file-wage correction ... --action
replace`) reads the same shape: the whole report, corrected, with the accepted
report's business_id, source_reference, employee_id, payment_date,
period_start and period_end. `--action cancel` reads nothing:
  aggountant --home ./accounting --json file-wage correction preview wr-DIGEST --action replace --timestamp 2026-11-02T08:00:00Z < corrected.json
  aggountant --home ./accounting --json file-wage correction submit wr-DIGEST --action replace --timestamp 2026-11-02T08:00:00Z --record-hash HASH < corrected.json"#;

pub(crate) const EMPLOYER_REPORT_CONFIGURE: &str = r#"INPUT (JSON on stdin, only when no field flag is given)
  The employer_report block of .aggountant/tulorekisteri.json, which must
  already exist. Every field is required; unknown fields are refused.
  registered_from     YYYY-MM, 2019-01 or later: the first month of the
                      employer-register entry. A report is due for every month
                      from it on.
  contact_name        1..70 characters.
  contact_phone       5..15 digits with phone punctuation.
  pension_insurances  list of {"provider_code":N,"policy_number":"..."}, at most
                      20; provider_code is the Incomes Register PensionProvIdCode
                      (1..99999), policy_number 1..11 characters. An empty list
                      states that there is no obligation to insure (for example
                      only YEL-insured owners).

Example JSON (input-shape demonstration only; fictional company):
```json
{"registered_from":"2020-02","contact_name":"Maija Meikäläinen","contact_phone":"+358 40 1234567","pension_insurances":[{"provider_code":46,"policy_number":"12-3456789"}]}
```
Run it:
  aggountant --home ./accounting --json file-wage employer-report configure --offline --dry-run < employer-report.json"#;

pub(crate) const KNOWLEDGE_COMPANY_ADD: &str = r#"INPUT (JSON on stdin)
  Every field is required; unknown fields are refused.
  id         lowercase kebab-case, at most 128 characters; must not exist yet.
  statement  the fact or practice, in prose.
  scope      prose: when it applies and its important limits.
  source     {"reference":"...","date":"YYYY-MM-DD"}: a human-readable pointer
             to the evidence or decision, and the date of that source (not
             today's date).

Example JSON (input-shape demonstration only):
```json
{"id":"bank-fees-practice","statement":"Bank service fees are booked to 8490.","scope":"All bank accounts.","source":{"reference":"user decision 2026-09-12","date":"2026-09-12"}}
```
Run it:
  aggountant --home ./accounting --json knowledge company add < fact.json"#;

pub(crate) const KNOWLEDGE_COMPANY_UPDATE: &str = r#"INPUT (JSON on stdin)
  The new revision. Unknown fields are refused.
  id         optional; see FACT ID.
  statement  required, the revised fact or practice.
  scope      required, the revised scope.
  source     required, {"reference":"...","date":"YYYY-MM-DD"}.
  reason     required, why the earlier understanding changed.

FACT ID
  Give the id positionally, with --id, or as "id" in the stdin JSON. When the
  JSON id and the argument are both given they must be the same id.

Example JSON (input-shape demonstration only):
```json
{"statement":"Bank service fees are booked to 8490.","scope":"All bank accounts.","source":{"reference":"user decision 2026-10-01","date":"2026-10-01"},"reason":"Scope widened."}
```
Run it:
  aggountant --home ./accounting --json knowledge company update bank-fees-practice < update.json"#;

pub(crate) const KNOWLEDGE_COMPANY_RETIRE: &str = r#"INPUT (JSON on stdin)
  Unknown fields are refused.
  id      optional; see FACT ID.
  source  required, {"reference":"...","date":"YYYY-MM-DD"}.
  reason  required, why the fact no longer holds.

FACT ID
  Give the id positionally, with --id, or as "id" in the stdin JSON. When the
  JSON id and the argument are both given they must be the same id.

Example JSON (input-shape demonstration only):
```json
{"source":{"reference":"user decision 2026-11-01","date":"2026-11-01"},"reason":"Bank account closed."}
```
Run it:
  aggountant --home ./accounting --json knowledge company retire bank-fees-practice < retire.json"#;

pub(crate) const CLAIMANT_PLACE_ADD: &str = r#"INPUT (JSON on stdin)
  Supply either municipality or foreign. All other fields except replaces are
  required; unknown fields are refused. The person must be in the
  personal-data register (`employee add`). A place is
  never edited: record a corrected place under a new id and correct the entries
  that name it.
  employee_id   the person the place belongs to.
  place_id      1-64 characters of a-z, 0-9 and '-'; unique for the person.
  kind          company_premises, group_company_premises (a company in the
                same interest group), home, self_arranged_space, customer_site,
                venue (fair, training or meeting venue) or other.
  label         a name the user recognises.
  location      the address distances are measured from.
  municipality  the official Finnish or Swedish municipality name (case and
                surrounding whitespace do not matter), e.g. Helsinki or
                Helsingfors. Unknown names are refused: check the municipality,
                not the postal district. Åland uses its municipality names.
  foreign       an object with country (uppercase two-letter code other than
                FI or AX) and locality (nonblank), e.g.
                {"country":"SE","locality":"Stockholm"}. If the locality
                matches a Finnish municipality name, set confirm_finnish_name
                to true only after the user confirms the place is abroad.
  replaces      optional, the id of a place this one corrects (same place,
                corrected details). The old place can then no longer be named:
                correct the entries that name it to name the new place.
  confirmed_by  who confirmed the place.

  Output includes municipality_identity: the Finnish code and official names,
  or the foreign country and locality.

Example JSON (input-shape demonstration only):
```json
{"employee_id":"maija","place_id":"home","kind":"home","label":"Koti ja yhtiön toimitila","location":"Esimerkkikatu 1, 33100 Tampere","municipality":"Tampere","confirmed_by":"Maija Meikäläinen"}
```
Run it:
  aggountant --home ./accounting --json claimant place add < place.json"#;

pub(crate) const CLAIMANT_ADD: &str = r#"INPUT (JSON on stdin)
  One dated fact the user confirmed; unknown fields are refused. Record only
  what the user confirms: the program never infers these facts.
  employee_id    required, a person in the personal-data register.
  valid_from     required, the first day the fact holds (YYYY-MM-DD).
  valid_to       optional, the last day it holds; absent means open-ended.
  confirmed_by   required, who confirmed the fact.
  evidence_hash  optional, sha256 of an evidence artifact (`artifact attach`).
  fact           required, one of:
    {"kind":"workplace","role":ROLE,"place_id":"...","basis":BASIS,
     "basis_explanation":"..."}
       ROLE: regular_primary (varsinainen työpaikka), regular_other (another
       regular workplace), secondary (toissijainen työpaikka), tracked_site
       (erityinen työntekemispaikka the register follows) or none (no regular
       workplace, for example an outside board member; no place_id).
       BASIS, with the roles it can justify and the guidance it rests on
       (VH/630/00.01.00/2026):
         works_there_regularly             regular_*   3.1
         company_premises_in_home          regular_*   3.4 (place kind home)
         agreed_home_work_occasional_visits regular_*  3.4, 10.7 (home or
                                                       self-arranged space)
         mobile_work_base                  regular_*   3.5
         remote_work_by_choice             regular_*   10.7 (employer premises)
         employer_premises_weekly          regular_*   5.2.2, 10.7, KHO 2017:178
                                                       (employer premises)
         premises_in_another_municipality  secondary   4.1, 5.2.2
         occasional_visits                 tracked_site 5.2.1
         fixed_term_assignment             tracked_site 5.2.2, 5.3
         board_member_only                 none        10.1
         mobile_work_no_base               none        3.5
         other                             any role; basis_explanation required
    {"kind":"relationship","relationship":R}
       R: employee, managing_director, board_member, unpaid_owner or
       other_fee_recipient (EPL 13 §). contractor is refused: a contractor's
       travel costs belong on their own invoice.
    {"kind":"part_owner","part_owner":true|false}
       Whether the person is a part-owner of the company (the Incomes
       Register's "osakasasemassa maksajaan").
  An entry that contradicts another one in force on overlapping dates is
  refused (CLAIMANT_FACT_CONFLICT): correct the existing entry instead.
  Workplace facts return the resolved municipality code or foreign country.
  A secondary and primary workplace cannot be in the same municipality. A
  Finnish and a foreign workplace pass this location check; the program does
  not compare two foreign workplaces or determine their tax treatment.

Example JSON (input-shape demonstration only):
```json
{"employee_id":"maija","valid_from":"2024-01-01","fact":{"kind":"workplace","role":"regular_primary","place_id":"home","basis":"company_premises_in_home"},"confirmed_by":"Maija Meikäläinen"}
```
Run it:
  aggountant --home ./accounting --json claimant add < fact.json"#;

pub(crate) const CLAIMANT_CORRECT: &str = r#"INPUT (JSON on stdin)
  Unknown fields are refused. The corrected row is never edited: the new row
  supersedes it, so what was known before the correction stays answerable
  (`claimant show --as-known-at`). A row is corrected once; to correct again,
  correct the newest row.
  employee_id    required.
  fact_id        required, the row to correct (`claimant history`).
  reason         required, why the earlier entry was wrong.
  confirmed_by   required.
  evidence_hash  optional.
  replacement    the corrected fact, same shape and kind as in `claimant add`:
                 {"valid_from":"...","valid_to":"...","fact":{...}}
                 Leave out the derived workplace_municipality from history.
  retract        true to remove the fact without a replacement.
  Give exactly one of replacement and retract.

Example JSON (input-shape demonstration only):
```json
{"employee_id":"maija","fact_id":3,"reason":"The office lease ended at the turn of the year.","confirmed_by":"Maija Meikäläinen","replacement":{"valid_from":"2024-01-01","valid_to":"2024-12-31","fact":{"kind":"workplace","role":"regular_primary","place_id":"office","basis":"works_there_regularly"}}}
```
Run it:
  aggountant --home ./accounting --json claimant correct < correction.json"#;

pub(crate) const CLAIMANT_SNAPSHOT: &str = r#"INPUT (JSON on stdin)
  Unknown fields are refused.
  employee_id            required.
  date                   required, the trip's start date (YYYY-MM-DD): a place
                         is judged by the circumstances when the trip is made.
  start_place_id         optional, the registered place the trip starts from.
  destination_place_ids  optional, the registered places the trip goes to. A
                         destination the register does not name is a special
                         work site (erityinen työntekemispaikka).
  as_known_at            optional RFC 3339 instant; default now.
  Output: the register in force with its facts_digest, each place's role and
  classification, and the trip's workplace as `claim compute` uses it:
  special_work_place, secondary_workplace (travel and lodging only),
  regular_workplace (no tax-free allowance), or null when a secondary
  workplace and a registered special site are both destinations (split the
  trip). Refused: CLAIMANT_RELATIONSHIP_UNKNOWN, REGULAR_WORKPLACE_UNKNOWN,
  TRIP_TO_HOME (the home listed as a destination; list the places the trip
  went to for work), PLACE_REPLACED (correct any fact still naming the old
  place before retrying), MUNICIPALITY_UNKNOWN (check the named place),
  SECONDARY_WORKPLACE_INVALID, FOREIGN_WORKPLACES_NOT_COMPARED (a program
  limit, not a tax judgement).

Example JSON (input-shape demonstration only):
```json
{"employee_id":"maija","date":"2026-03-04","start_place_id":"home","destination_place_ids":["customer-turku"]}
```
Run it:
  aggountant --home ./accounting --json claimant snapshot < trip.json"#;

#[cfg(test)]
mod tests {
    use clap::CommandFactory;
    use serde::de::DeserializeOwned;

    use crate::Cli;

    /// Every command that reads JSON on stdin, with the type its handler parses
    /// the input into. A new stdin command belongs here and needs an INPUT
    /// section; the tree walk below fails otherwise.
    type ParseCheck = fn(&str) -> Result<(), String>;

    fn stdin_commands() -> Vec<(&'static str, ParseCheck)> {
        fn parses<T: DeserializeOwned>(json: &str) -> Result<(), String> {
            serde_json::from_str::<T>(json)
                .map(drop)
                .map_err(|e| e.to_string())
        }
        vec![
            ("voucher draft", parses::<aggountant_domain::DraftInput>),
            ("voucher validate", parses::<crate::SealInput>),
            ("voucher seal", parses::<crate::SealInput>),
            (
                "capture-receipt record",
                parses::<aggountant_process::StructuredReceiptInput>,
            ),
            (
                "capture-receipt start",
                parses::<aggountant_process::CaptureReceiptInput>,
            ),
            (
                "hunt-receipts start",
                parses::<aggountant_process::HuntReceiptsInput>,
            ),
            (
                "close-year start",
                parses::<aggountant_process::CloseYearInput>,
            ),
            (
                "close-year document show",
                parses::<aggountant_process::CloseYearInput>,
            ),
            (
                "close-year document update",
                parses::<aggountant_process::DocumentUpdate>,
            ),
            ("employee add", parses::<aggountant_ledger::EmployeeState>),
            ("employee draft", parses::<crate::employee::Draft>),
            (
                "run-payroll start",
                parses::<aggountant_domain::PayrollIntent>,
            ),
            (
                "payroll compute",
                parses::<aggountant_domain::hourly_pay::Input>,
            ),
            ("import camt seal", parses::<crate::ImportSealInput>),
            (
                "claim compute",
                parses::<aggountant_domain::travel::fi::ClaimInput>,
            ),
            ("vero-fi configure", |json| {
                crate::vero_fi::apply_configure_input(None, json, false)
                    .map(drop)
                    .map_err(|e| e.message)
            }),
            (
                "tulorekisteri configure",
                parses::<aggountant_broker::tulorekisteri::WageProfile>,
            ),
            ("tax-payments set", |json| {
                aggountant_process::TaxPaymentDetails::from_json(json)
                    .map(drop)
                    .map_err(|e| e.to_string())
            }),
            ("file-vat start", parses::<crate::CliFileVatInput>),
            ("file-vat replace", parses::<crate::CliFileVatInput>),
            ("file-wage preview", parse_wage_report),
            ("file-wage start", parse_wage_report),
            ("file-wage correction preview", parse_wage_report),
            ("file-wage correction submit", parse_wage_report),
            ("file-wage employer-report configure", |json| {
                let profile: aggountant_broker::tulorekisteri::EmployerReportProfile =
                    serde_json::from_str(json).map_err(|e| e.to_string())?;
                profile.validate()
            }),
            (
                "knowledge company add",
                parses::<aggountant_process::AddCompanyKnowledge>,
            ),
            (
                "knowledge company update",
                parses::<crate::knowledge::UpdateInput>,
            ),
            (
                "knowledge company retire",
                parses::<crate::knowledge::RetireInput>,
            ),
            (
                "claimant place add",
                parses::<aggountant_domain::workplace::NewPlace>,
            ),
            (
                "claimant add",
                parses::<aggountant_domain::workplace::FactInput>,
            ),
            ("claimant correct", |json| {
                let input: aggountant_domain::workplace::CorrectionInput =
                    serde_json::from_str(json).map_err(|e| e.to_string())?;
                input.into_new_fact().map(|_| ()).map_err(|e| e.to_string())
            }),
            (
                "claimant snapshot",
                parses::<aggountant_domain::workplace::SnapshotRequest>,
            ),
            (
                "claim trip add",
                parses::<aggountant_domain::expense_claim::TripRecord>,
            ),
            (
                "claim trip revise",
                parses::<aggountant_domain::expense_claim::TripRecord>,
            ),
            (
                "claim line add",
                parses::<aggountant_domain::expense_claim::LineRecord>,
            ),
            (
                "claim line revise",
                parses::<aggountant_domain::expense_claim::LineRecord>,
            ),
        ]
    }

    fn parse_wage_report(json: &str) -> Result<(), String> {
        let report: aggountant_domain::WageReport =
            serde_json::from_str(json).map_err(|e| e.to_string())?;
        report
            .validate(aggountant_model::Date::parse("2026-10-25").unwrap().inner())
            .map_err(|e| e.to_string())
    }

    /// `(path, after_help)` for every leaf command.
    fn leaves(cmd: &clap::Command, prefix: &str, out: &mut Vec<(String, String)>) {
        for sub in cmd.get_subcommands() {
            let path = format!("{prefix}{}", sub.get_name()).trim().to_string();
            if sub.has_subcommands() {
                leaves(sub, &format!("{path} "), out);
            } else {
                let help = sub
                    .get_after_help()
                    .map(|h| h.to_string())
                    .unwrap_or_default();
                out.push((path, help));
            }
        }
    }

    fn only_json_example(help: &str) -> &str {
        let mut blocks = help.split("```json\n").skip(1);
        let block = blocks.next().expect("INPUT section has a JSON example");
        assert!(blocks.next().is_none(), "exactly one JSON example");
        block.split_once("\n```").expect("JSON example is closed").0
    }

    #[test]
    fn every_stdin_command_has_an_input_section_and_only_those_do() {
        let mut all = Vec::new();
        leaves(&Cli::command(), "", &mut all);
        let expected: Vec<&str> = stdin_commands().iter().map(|(p, _)| *p).collect();
        for path in &expected {
            let (_, help) = all
                .iter()
                .find(|(p, _)| p == path)
                .unwrap_or_else(|| panic!("no command {path:?}"));
            assert!(help.starts_with("INPUT (JSON on stdin"), "{path}: {help}");
        }
        for (path, help) in &all {
            if help.starts_with("INPUT") {
                assert!(
                    expected.contains(&path.as_str()),
                    "{path} has an INPUT section but is not listed as a stdin command"
                );
            }
        }
        // A command whose own description says it reads stdin is a stdin command.
        let cli = Cli::command();
        for (path, _) in &all {
            let mut cmd = &cli;
            for part in path.split(' ') {
                cmd = cmd.find_subcommand(part).expect("leaf path resolves");
            }
            let about = format!(
                "{} {}",
                cmd.get_about().map(|a| a.to_string()).unwrap_or_default(),
                cmd.get_long_about()
                    .map(|a| a.to_string())
                    .unwrap_or_default()
            );
            if about.contains("stdin") {
                assert!(
                    expected.contains(&path.as_str()),
                    "{path} mentions stdin but has no INPUT section"
                );
            }
        }
    }

    #[test]
    fn every_input_example_parses_as_its_command_reads_it() {
        let mut all = Vec::new();
        leaves(&Cli::command(), "", &mut all);
        for (path, check) in stdin_commands() {
            let help = &all.iter().find(|(p, _)| p == path).unwrap().1;
            let example = only_json_example(help);
            check(example).unwrap_or_else(|e| panic!("{path} example refused: {e}"));
            assert!(
                help.contains(&format!("aggountant --home ./accounting --json {path}")),
                "{path}: the help shows how to run the example"
            );
        }
    }

    #[test]
    fn the_claimant_add_help_lists_every_basis_code() {
        for code in aggountant_domain::workplace::BasisCode::ALL {
            let name = serde_json::to_value(code).unwrap();
            let name = name.as_str().unwrap();
            assert!(
                super::CLAIMANT_ADD.contains(&format!("  {name} ")),
                "basis {name} is missing from the claimant add help"
            );
        }
    }

    #[test]
    fn the_bank_import_help_states_the_date_tolerance_the_ledger_applies() {
        let days = format!("within {} days", aggountant_ledger::DATE_TOLERANCE_DAYS);
        assert_eq!(super::IMPORT_CAMT_SEAL.matches(&days).count(), 2);
    }
}
