# Result: vat-return-field-numbering

## What was wrong

`VatReturnField` called its numbers "Verohallinto's stable field number". For
301–303, 305–309 and 318 they were. For the other fields they were
aggountant's own. Checked against the VSRALVKV specification (A86/200/2016,
version 1.10, 27 February 2026, section 7 "List of the data content"; the
table in the issue is correct):

| meaning | aggountant showed | VSRALVKV code |
|---|---|---|
| sales of goods to other EU countries | 310 | 311 |
| sales of services to other EU countries | 311 | 312 |
| purchases of goods from other EU countries | 312 | 313 |
| purchases of services from other EU countries | 313 | 314 |
| imports of goods from outside the EU | 314 | 310 |
| tax on imports of goods from outside the EU | 315 | 304 |
| sales of construction services / scrap metal | 316 | 319 |
| purchases of construction services / scrap metal | 317 | 320 |

The doc comment also had the edition wrong. It called 304 a numbering gap
(304 is the tax on imports) and named the pre-2025 relief fields 319–321
(they are 315–317).

## What changed

- `VatReturnField` has semantic variants in the order of the return form.
  Each has one `match` for its VSRALVKV `code()`, one for its `label_fi()` and
  one for its `label_en()`. The codes were checked against the VSRALVKV
  specification. The labels were checked against the actual December 2026
  OmaVero/MyTax form in both languages; the three domestic sales fields include
  their group heading, and 302 retains a note about the previous reduced rate.
  A test pins all 17 bilingual labels, codes and their order. A private
  `stored_key()` holds the old number.
- `file-vat preview --json` now has `return_fields`: a list in form order of
  `{code, label_fi, label_en, amount}`. It replaces `filing_fields`.
  `VatValueDifference` (in the output of `file-vat replace`, `status` and
  `reconcile`) has `code` (a string) instead of `return_field` (a number).
  Error messages, the filing instruction, the CLI help, the user guide (fi/en)
  and the `vero-fi` skill name codes and OmaVero names.
- The FileVATReturn/v2 request is unchanged byte for byte. A pin
  (`every_field_projects_to_the_same_bytes_as_before`, every field with its
  own amount) was committed before the rename and passes after it.

## Compatibility decision

Only one place persists the fields: `FileVatState.filing_fields` in a Run's
`file_vat_state.json`. It is written at `file-vat start` and compared with the
books again before the filing is sent. It was keyed by the old numbers, so a
plain renumber would have read stored `311` (EU services sales) as code 311
(EU goods sales).

The stored keys stay as they are, as an internal identifier that never leaves
storage. `to_stored_value()` writes the same bytes earlier builds wrote, and
`from_stored_value()` reads them back into the same fields. A run prepared by
an earlier build therefore continues with the same meaning, and no version
marker is needed, because nothing has ever written a code-keyed state. Named
keys with a read path that also accepted the numbers were rejected: the run
state would then hold two key families, and the numeric family would still be
ambiguous with the codes. `VatReturnFields` has no default serialization, so
a writer has to choose `rows()` or `to_stored_value()` by name (review F1).

Tests: `stored_form_written_by_earlier_builds_reads_back_with_the_same_meaning`
(domain) reads an old-form state with every field and gets the same amounts
in the same fields and the same bytes back.
`zero_rated_and_eu_sales_are_filed_in_309_311_312` (process) checks that a
new run state is in the old form, refuses a state keyed by codes
(`VAT_FILING_SOURCE_CHANGED`), and files from a state in the old form on
resume.

For the JSON contract, the old keys are removed instead of renumbered, so a
consumer that reads `filing_fields["310"]` gets nothing rather than another
field's amount. The `file-vat` payloads carry no `schema_version` yet, so the
break is documented as **Breaking** in CHANGELOG `[Unreleased]`.

No fiscal store migration: sealed vouchers and filing records hold no field
numbers.

## For the product owner

A company that filed by hand from a preview with EU trade, imports or
construction-service reverse charge could have entered amounts in the wrong
fields. The CHANGELOG asks such users to check those returns against
OmaVero's field names. A return sent through the direct API was not affected.

## Not done here

- The doc comment on `Money` (`crates/model/src/newtype.rs`) says equality is
  scale-sensitive, but `rust_decimal` compares numerically. This predates the
  slice and nothing here depends on it. The state comparison is now typed,
  and every field amount has two decimals, so the result is the same as the
  old textual comparison.
- No `schema_version` on `file-vat` output; that is a canon gap across the
  command family, not this field.
