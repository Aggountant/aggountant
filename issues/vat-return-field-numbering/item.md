---
created: 2026-11-27
updated: 2026-12-08
type: bug
status: fixed
priority: high
provenance: other
provenance_detail: agent finding while implementing vat-zero-rated-sales-fields
source_ref: taskfleet:01m8f29v4frryht7478xt5rc4y/finding:vat-field-numbering
originating_run: 01m8f29v4frryht7478xt5rc4y
originating_run_kind: spinoff
lane: vat-filing
lane_seq: 6
collision: [crates/domain/src/vat/filing.rs]
closed: 2026-12-03
closed_by: agent
commits:
- hash: 5c8066200d40518ef5ce8211efee7c826d5e77f0
  summary: 'fix(vat): match the bilingual OmaVero field labels'
- hash: 7a17f4c3dc181f271161d4deb0f9ad1d017ea292
  summary: 'issues: close vat-return-field-numbering with result, review and assessment'
- hash: c3ef484ed36998636405b1919bfd67cf77509ade
  summary: 'vat: give VatReturnFields no default serialization'
- hash: a98906484dff5b23078ef67f9c490dfc9ea368fc
  summary: 'vat: show return fields by their VSRALVKV codes and OmaVero names'
- hash: 107b1e7ef5bcb83eae61b7a02f17a2109d4d6154
  summary: 'broker: pin the FileVATReturn bytes of a return with every field'
- hash: 48fe625625aa27a83ee933f866c96a900fc7c144
  summary: 'docs: name field 307 as the return shows it'
---

# VAT return field labels 310-317 are not the Tax Administration's VSRALVKV codes

## Description

## Problem

`VatReturnField` (crates/domain/src/vat/filing.rs) says it identifies fields by
"Verohallinto's stable field number", and the offline preview tells the user to
enter "these numbered fields in OmaVero (or send an Ilmoitin.fi file you
prepared yourself)". From 310 upwards the numbers are not the Tax
Administration's data-element codes. The VSRALVKV data-file specification
(A86/200/2016, version 1.10, 27 February 2026) numbers the return as:

| aggountant | meaning | VSRALVKV code |
|---|---|---|
| 310 | sales of goods to other EU countries | 311 |
| 311 | sales of services to other EU countries | 312 |
| 312 | purchases of goods from other EU countries | 313 |
| 313 | purchases of services from other EU countries | 314 |
| 314 | imports of goods from outside the EU | 310 |
| 315 | VAT on imports of goods from outside the EU | 304 |
| 316 | sales of construction services / scrap metal | 319 |
| 317 | purchases of construction services / scrap metal | 320 |

301–303 and 305–309 and 318 agree. The direct Vero API path files by element
name and is unaffected. A user who builds an Ilmoitin file, or who reads the
numbers against Vero's documentation, would put amounts in the wrong fields
(for example the EU goods sales of a synthetic Esimerkki Oy into "imports
from outside the EU").

## Expected

Either renumber the labels to the VSRALVKV codes (the serialized keys appear
in run state and `--json` output, so this needs a compatibility decision) or
stop calling them Verohallinto's numbers and show the OmaVero labels in the
manual-filing view.

## Source

https://www.vero.fi/en/About-us/it_developer/data-format-specifications/specifications__return_for_selfassessed/
(VSRALVKV PDF, section 7 "List of the data content").

## Decisions

### 2026-12-03T19:02:23Z · @conductor

Product owner 2026-12-03: accepted as recommended (wrong field numbers on the manual-filing path are a silent wrong figure in an authority return). Decide the serialized-key compatibility in the slice.

## Resolution

### 2026-12-03T19:42:50Z · @agent

Fields are shown by their VSRALVKV codes and OmaVero names; run state keeps the old keys internally so earlier runs keep their meaning; FileVATReturn bytes pinned unchanged. See result.md, review.md, assessment.md.
