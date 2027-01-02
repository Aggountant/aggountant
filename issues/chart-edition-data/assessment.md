# Assessment of the chart edition data review

Review: [review.md](review.md). All three findings were confirmed locally and fixed before landing; the regression tests exercise each path.

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | [Upgrade installs a sidecar despite detecting a conflict](review.md#f1--upgrade-installs-a-sidecar-despite-detecting-a-conflict) | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (rule 5): skip the conflicting missing sidecar and keep the old selection usable. |
| F2 | [Balance-only legacy homes acquire a new retained-role requirement](review.md#f2--balance-only-legacy-homes-acquire-a-new-retained-role-requirement) | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (rule 5): keep the legacy evidence hash when no result rolls. |
| F3 | [The production PMA preservation check compares the policy with itself](review.md#f3--the-production-pma-preservation-check-compares-the-policy-with-itself) | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX (rule 5): compare current pma-rows against frozen A evidence. |

FIX: 3 · FIX with care: 0 · SPIN-OFF: 0 · DISCUSS: 0 · DROP: 0.

- **F1 — fixed.** A missing sidecar whose frozen roles conflict with the home's own root table is reported `Unavailable` and not written; the pre-upgrade selection continues to open.
- **F2 — fixed.** `opening_role_policy_hash` keeps the legacy whole-file hash for a balance-only prior year on a chart without a legacy or sidecar definition; a rollover still requires the retained-earnings role.
- **F3 — fixed.** `crates/domain/data/pma-rows-a.json` freezes A's pma-1 policy and `verify_chart_extension` compares the extended policy against it, so old mapping/refusal/contra/opposite/maturity/row changes are refused.
