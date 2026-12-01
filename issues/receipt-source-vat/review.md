# Review of receipt-source-vat

`/llm-review`, critical rigor: the slice changes the voucher's stored form,
the seal-time verification and the VAT return projection, so a defect would
be wrong figures sealed or filed with the Tax Administration. Finder:
gpt-6-astra (one call, diff 1bbd953..HEAD with the model, voucher, expansion,
filing and capture sources attached, repository readable). Finder result: no
findings. Because the surface is high-risk, one focused false-negative call to
the verifier claude-fable-5-2 on the riskiest boundary: does any reader of VAT
provenance, VAT-account postings or generated legs mishandle a voucher with
several expansions or a `source_vat`, and does any serialized form of an
existing voucher, draft or bank projection change bytes. Two model calls in
total.

## F1 (should-fix): the one-cent tolerance also applied at a 0 % rate

- Location: `crates/domain/src/vat/expand.rs`, `invoice_vat`.
- Claim: a `domestic-input` amount whose rate class resolves to 0 % on its
  document date (passenger transport in January to April 2023) accepted a
  stated invoice VAT of 0.01, sealed a 0.01 input-VAT leg and filed it as
  deductible. The tolerance's justification is the rounding of `N × r / 100`,
  and at 0 % nothing is rounded.
- Evidence: verifier reading of `invoice_vat` against the dated rate table;
  confirmed locally, the derived figure is 0.00 and `abs(0.01) > 0.01` is
  false.
- Fix: the tolerance is zero at a 0 % rate. Test
  `at_a_zero_rate_only_a_zero_invoice_vat_is_accepted` in
  `crates/domain/src/vat/tests_lines.rs`.

## Dropped candidates

None proposed beyond F1.

## Coverage

The verifier enumerated and read every reader of the expansions: the filing
projection and its verification, VAT-account reconciliation, the ledger's seal
checks and untagged-VAT warnings, `file-vat`, camt import and the bank-event
projection hash, the consult capture run's deductible-VAT check, close-year,
reports and the CLI voucher output. Each iterates every expansion or reads
postings only. Byte stability for zero or one expansion without `source_vat`
is pinned locally by the golden test
`single_amount_receipts_keep_fingerprint_preparation_hash_and_sealed_bytes`
(values produced by the build before this slice, four treatments) and by the
existing wire, model and bank-event tests. The VAT return equivalence of a
multi-line voucher and its lines as separate receipts is tested through
`file-vat preview` (fields, totals and reconciliation status). Not covered by
a model: the guide and skill prose (self-reviewed).
