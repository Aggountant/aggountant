# Assessment of the vat-return-field-numbering review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | The shown form was the type's default serialization | CONFIRMED (latent) | PLAUSIBLE | IMPROVES | MINOR | HIGH | FIX (applied) |

FIX: 1   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1: no current call site persisted the display form. Writing state with
  `to_value(&fields)` is, however, exactly what the code did before this
  slice, and that call would compile silently and store amounts under codes.
  Removing the default serialization is small, and the compiler now refuses
  the mistake. Fixed in the slice.

No confirmed finding remains open, and nothing was filed.

## Simplicity

- Reused: the existing `FileVatState.filing_fields` value. It keeps its
  stored keys and bytes, so the run state needs no version field and no
  store migration. The `VatReturnFields` map and its insertion rules are
  unchanged.
- One owner per rule: `VatReturnField` holds the code, both labels and the
  stored key, one `match` each, and a single test pins all three against the
  specification. The broker's error message, the differences' `code` and the
  preview rows all read `code()`; the old `number()`, which mixed storage and
  display, is gone.
- Repetition removed: the meaning of a field is no longer carried by its
  number in variant names (`Field310`), so comments, guards and error
  messages name the field or its code.
- Left out on purpose: a `schema_version` on `file-vat preview` (no
  `file-vat` payload has one yet; that is a separate canon gap), renaming the
  stored keys or adding a second read path for code-keyed state (nothing ever
  wrote one), a rate-aware label that reads the period (the 13,5 % / 14 %
  label names both rates), and writing Ilmoitin.fi files.
