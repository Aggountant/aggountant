# Assessment — voucher-process-references (R5) focused review

- **Source review:** `issues/voucher-process-references/review.md`
- **Head assessed:** `f1d9e66`; findings fixed in `f3731f2`.
- **Generated:** 2026-12-28T17:30:00Z

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Permanent dependencies could be released through the public writer | CONFIRMED | REGULAR | IMPROVES | MINOR | HIGH | FIX |
| F2 | Natural-key reuse silently discarded newly requested dependencies | CONFIRMED | REGULAR | IMPROVES | MODERATE | HIGH | FIX |
| F3 | Legacy attribution rows were folded without proving their frozen boundary | CONFIRMED | OCCASIONAL | IMPROVES | MODERATE | HIGH | FIX |
| F4 | Same-year replay of a legacy attribution looked in the wrong table | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX |

FIX: 4   FIX (with care): 0   SPIN-OFF: 0   DISCUSS: 0   DROP: 0

- F1: Confirmed in `build_release_dependency` and the process-year verifier; release now accepts only `Obligation`. Tests `permanent_dependencies_cannot_be_released` and the verifier checks.
- F2: Confirmed in the process natural-key reuse branch; missing dependencies on a single current entry are adopted atomically with a pending effect (`process.adopt`), and split/empty reuse refuses naming the run. Tests `process_reuse_records_a_new_dependency_atomically_on_the_current_entry` and the repeated hunt test.
- F3: Confirmed in the verifier's legacy prefix handling; every changeset header must bind the same frozen legacy head equal to the table, with extension refused. Tests `legacy_attribution_extension_after_changesets_is_refused` and `legacy_prefix_bound_before_changesets_folds_and_replays_with_journal_attributions`.
- F4: Confirmed in `existing_attribution`; replay now reads the owning legacy row and the snapshot result lookup falls back to it. Covered by the legacy-prefix test.
