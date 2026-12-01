# Assessment of the receipt-missing-attachment-silent review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Pre-rule receipt without attachment cannot replay | CONFIRMED | RARE | NEUTRAL | MINOR | HIGH | FIX (data integrity: a refused retry invites a second voucher under a new key; Rule 1b does not filter data integrity) — applied |

FIX: 1   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1: rare, because it needs a retry whose first attempt sealed on the build
  before this slice, but the failure points the agent toward re-keying, which
  double-books. Fixed with one read-only Ledger query; tested both the replay
  and the refusal under an unused key. No follow-up issue.

## Simplicity

- Reuses the existing `ValidationWarning` type for the dry-run warnings
  instead of a receipt-specific one, and passes the Ledger's own validation
  warnings through (they were computed and dropped before).
- No model or store change: the reason goes into the voucher description,
  which every listing, journal and `voucher show` already prints, and into the
  existing source fingerprint, appended only when present so no existing
  fingerprint changes. A new voucher field would have touched model, wire,
  ledger and reports for the same visibility.
- `no_attachment` is an object with one member so the next capture slice can
  add, for example, a replacement-document reference without a second shape.
- Left out: a warning or refusal in `voucher seal`, whose corrections, payroll
  and closing entries legitimately have no attachment and already report
  `attachment_present`; the consult path (`capture-receipt start`), which is
  off the default path.
