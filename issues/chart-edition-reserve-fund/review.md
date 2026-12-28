# Review: second chart edition reserve fund

Finder `gpt-6-astra`, call `a01d4171a42c47a1829bcfdc9d59e4b5` (wrapper attempt
`d167660c90914b4f83c25775885dc2b0`), reviewed commit `24db6a9` against
`07eda2b`. The finder reviewed the attached complete diff; no context request
was needed. No builds or tests were run by the finder.

Risk reviewed: edition B's new account, mapping and digest could change an old
account row or edition A's statement bytes, or leave the A-to-B proof or a
digest pin inconsistent. Scope inspected: the complete diff
`07eda2b..24db6a9`, `crates/domain/data/pma-rows.json` and the frozen
`pma-rows-a.json` baseline, B's chart and frozen role sidecar, the registries
and proof code, the statement projection and the new tests.

No findings. The finder's own qualification is that it did not independently
recompute the digest or the updated close-package golden. The host checked both
locally: the B content digest computed from the canonical chart document matches
the new `fi-general-2026@212add...302e` pins across the chart data, proof
charts, role registries, sidecar and tests; the additive proof test passes; the
frozen-A statement/hash tests and the old-home upgrade test pass; the new
reserve-fund row tests pass; and the full local CI gate, including the updated
close-package golden, passed before the review.

## Dropped candidates

None.

## Coverage and residual risk

The finder read the changed source and data as far as its read-only tools
allowed; the host verified the digest pins, ran the focused domain and ledger
tests and the full local CI gate. Not reviewed: the economic advisability of
the account number beyond the checked neighbouring reserve accounts, and future
editions. No unresolved review uncertainty remains.
