# Result: receipt-source-vat

One invoice is one voucher, also when its lines take different accounts or VAT
treatments, and the voucher carries the VAT the invoice states when it is
within rounding of the derived figure.

## What changed

- `capture-receipt record` takes `source.lines` (each `{amount, vat?}`) and
  `proposal.lines` (each `{net_account, vat}`), paired in order, at least two,
  instead of `proposal.net_account` and `proposal.vat`. `source.amount` is then
  the invoice total and must equal the lines' sum
  (`CAPTURE_SOURCE_TOTAL_MISMATCH`, with both figures and the difference);
  unpaired lines or a mix of shapes are `CAPTURE_LINES_MISMATCH`. The voucher
  has one attachment and one contra leg for the total, which the bank line
  clears as one payment. The attachment rules apply to the whole receipt.
- `source.vat` (the invoice's VAT total) and `source.lines[].vat` give the VAT
  the invoice states, on `domestic-input` amounts only. Within 0.01 of the
  figure derived from the gross it is sealed (the net takes the rest);
  otherwise `VAT_SOURCE_OUTSIDE_ROUNDING` shows the stated and derived figures
  and the difference, and nothing is written. With lines, a single
  domestic-input line without its own figure takes the total less the others;
  with several such lines the total is checked against what seals and never
  divided.
- Model: a voucher with lines stores one expansion per line in
  `vat_expansion_lines`; `VatExpansion` records `source_vat` only when the
  invoice figure differs from the derived one. Every reader goes through
  `vat_expansions()`: the VAT return projection, recompute verification at the
  seal and at filing, VAT-account reconciliation, `file-vat` and the bank
  projection hash.
- INPUT help, guide (record-receipts and error codes, fi and en), skill
  `capture-receipt` and CHANGELOG.

## The rounding rule and its source

Verohallinto, *Laskutusvaatimukset arvonlisäverotuksessa*
(VH/3634/00.01.00/2023, chapter 5.1.10): the tax amount is stated to two
decimals, rounded half up, and rounding is done on the invoice total. The
guidance names no tolerance. aggountant derives VAT from the gross; for a
correctly rounded invoice that figure is always the invoice's or a cent either
side (shown algebraically in `SOURCE_VAT_TOLERANCE`'s comment and checked
exhaustively for every net up to 200 euros at every rate in the table). One
cent per amount is therefore the smallest tolerance that accepts every
correctly rounded invoice. A supplier that rounds item by item states those
items' VAT, and they are entered as lines, each checked against the same cent.
At a 0 % rate the tolerance is zero (review F1).

## Decisions taken without the parent

- A VAT total is used for one unstated domestic line and only checked
  otherwise, because dividing it would be a guess.
- No net amount input: gross and VAT determine it.
- Line descriptions left out: a posting has no description field.

## import camt and the bank-import receipt path

Not needed. A purchase with a receipt is booked by `capture-receipt` against
the payable, and the bank line clears the payable without VAT; the multi-line
voucher has one contra leg for the total, so that clearing is unchanged. A
line booked from the statement alone (a bank fee) has one treatment. No
follow-up filed.

## Compatibility

Single-amount receipts keep their source fingerprints, preparation hashes and
sealed bytes: golden test over four treatments with values produced by the
build before this slice. Existing vouchers and bank projection hashes are
unchanged (single expansion keeps `vat_expansion`; new members are omitted
when empty). No store migration and no schema version change. A voucher
sealed with lines carries `vat_expansion_lines`, which a build before this
one refuses to read, so a home that has sealed one must not go back to an
older build.

## Tests

- `crates/process/tests/multi_line_receipt.rs`: goods and fee as one voucher
  with one attachment, replay and bound approval; VAT return of a multi-line
  voucher equals that of its lines as separate receipts (through `file-vat
  preview`: every field, totals, reconciliation status) with domestic 25.5 %,
  13.5 %, no-vat, EU goods reverse charge and an invoice VAT figure; invoice
  VAT within and beyond the cent; VAT total assignment and check; shape and
  total refusals; attachment rules.
- `crates/process/tests/structured_receipt.rs`: golden single-amount hashes
  and sealed voucher hashes.
- `crates/domain/src/vat/tests_lines.rs`: rounding rule, zero rate, the
  exhaustive premise check, line composition, recompute and tamper refusal,
  canonical stored forms.
- `crates/cli/tests/capture_structured_cli.rs`: the help's multi-line example
  end to end and the refusal's code and hint.
- `scripts/ci-local.sh` and the user-guide gate pass.

Review: `review.md` (critical rigor, finder plus focused verifier),
`assessment.md`.
