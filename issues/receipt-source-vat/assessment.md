# Assessment of the receipt-source-vat review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | One-cent tolerance applied at a 0 % rate | CONFIRMED | RARE | NEUTRAL | MINOR | HIGH | FIX (silently wrong deductible VAT is data integrity, not filtered by rarity) — applied |

FIX: 1   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1: rare, because only one rate class has had a 0 % window, but the result
  would be a deductible cent with no basis in the invoice, sealed and filed.
  The fix narrows the rule to what its justification covers; tested.

## Simplicity

- Reuses the existing expansion for every line: a multi-line voucher is the
  lines expanded exactly as single receipts, with their contra legs replaced by
  one. There is no second expansion algorithm, so the VAT return equivalence
  holds by construction and the test confirms it.
- One accessor, `vat_expansions()`, replaced `vat_expansion()` so the compiler
  found every reader; none can ignore the lines of a multi-line voucher.
- The stored form keeps `vat_expansion` for one expansion and adds
  `vat_expansion_lines` only for two or more, so no existing voucher, hash or
  bank projection changes; each form has one encoding.
- `source_vat` is recorded only when it differs from the derived figure, so
  verification stays a pure recompute and an invoice that agrees seals the
  same bytes as before.
- The rounding rule lives in the Domain (`invoice_vat`), the one place both
  the seal and the later verification run.
- Left out: a net amount input (gross and VAT determine it), per-line
  descriptions (a posting has no description field), dividing a VAT total
  across several unstated lines (that would be a guess, so the total is
  checked instead), and multi-line input for `import camt` (see result.md).
