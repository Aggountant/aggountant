# Assessment of the independent second chart-activate-command review

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Dead runs blocked activation and rollback permanently | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX (Rule 5) |
| F2 | Read-only opening skipped the schema version guard | CONFIRMED | RARE | IMPROVES | MINOR | HIGH | FIX (Rule 5) |

FIX: 2   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

Both confirmed findings were fixed in `70258823`; no issues were staged.
