# Plan: let the user release an account marked by a mistaken import

## Decision

Give `CONTRA_IS_IMPORTED_BANK_ACCOUNT` an explicit, per-assignment override,
`not_imported_bank_accounts: [account]`, the way `not_booked_by` overrides
`BANK_ENTRY_POSSIBLY_BOOKED`. Rewrite the refusal so it no longer sends the user
to "for example 1730" and names the override. Document the way out in the
bank-import guide pages (en, fi), the error-code tables, the input help and the
capture-receipt skill.

## Options rejected

- **Ignore import vouchers that a correction reversed.** The books have no
  machine-readable link from a correction voucher to the voucher it corrects
  (`voucher correct` is not built). Deciding which import vouchers were
  reversed would mean reading voucher shapes and amounts, and a wrong guess
  drops the mark from a real bank account, so a direct transfer is booked
  twice. That is the silently wrong bookkeeping the refusal exists to stop.
- **A durable "this account is not a bank account" record.** Needs a new
  fiscal-store table or masterdata file, its own audit and a way to undo it.
  Out of proportion for a rare mistake; the per-entry list costs an agent one
  field.
- **Reuse `not_booked_by`.** Its meaning is "this voucher does not book this
  entry". The contra refusal is about an account, and the voucher it names is
  only the latest of possibly many that mark it.

## Safety

The override is a user assertion, like `not_booked_by`. Listing a real
imported bank account books a direct transfer twice, so the skill and guide
tell the agent to ask the user and to confirm only after the mistaken vouchers
are corrected. The list is framed into the preparation hash only when non-empty,
so an approval binds it and earlier input hashes as before.

## Simplicity

- Reused: the existing early-conflict path, the `BankEventBooking::New` shape,
  the preparation-hash framing and the CLI mapping that `not_booked_by` already
  takes. No new error code, store, or command.
- Repetition: the field travels `Assignment` → `BankEventBooking::New` →
  `PreparedEntryBinding`, the same three hops as `not_booked_by`; the Ledger
  cannot depend on `import`, so the copy is the layering, not duplication.
- Left out: validation that the listed account is actually marked (a stale
  entry is harmless and still bound by the hash), and any automatic clearing.

## Tests

`an_account_marked_by_a_mistaken_import_can_be_ruled_out_as_an_imported_bank_account`
in `crates/cli/tests/it/import_camt.rs`: a savings statement imported to 1730
marks it; a later transfer through 1730 is refused with a message that names
the override and not 1730; the same entry with the override previews and seals.
