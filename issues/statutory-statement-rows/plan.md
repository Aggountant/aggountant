# Statutory statement rows

## Historical seal boundary

The existing row table, fold, serialized fields and provenance string must retain their byte-level behavior. An old approved statement or breakdown must not acquire new fields, rows or chart identifiers when read, verified or written back to the archive. Keep the legacy calculation available under its original version. Recomputations at an existing close's approval gate must use the calculation and chart pinned to that close, not the current default. Immutable chart snapshots continue to resolve old vouchers. The home upgrade must not regenerate an old archive or change its anchors.

Test with a synthetic home sealed by the unmodified binary: capture the year lock, archived statements and stored gate content, then open and verify the upgraded home, check the old bytes and hash, and exercise the new layout separately. Do not treat successful verification of the voucher chain as a check of the archive: also compare the saved statement bytes against the original year lock's hash.

## New projection

Use one hierarchy for Government Decree 1753/2015 (PMA), Annex I (by nature of expense) and Annex V. The hierarchy supplies ordering, row labels and subtotal membership; an abbreviated presentation reuses the parent rows. Classify each account by exact chart edition, taking a balance-sheet item's opposite sign across the sheet only where the account's economic nature identifies a destination. Do not infer clearing across separate accounts or unrelated periods. Preserve existing account IDs and kinds, and refuse a nonzero amount by account when evidence does not identify its row. Use decree-derived expected figures in tests rather than calculating expected figures from the production table.
