# Focused review: PR #38 doctor follow-up

Finder: `gpt-6-astra`, call `565a79f22a684cb9b1f3f15983468a36`, snapshot `4283e39..e6055d6`. No findings proposed; the static review covered Run discovery, VAT dispatch and the unidentified-filing warnings. Independent verifier: `claude-fable-5-2`, call `f8054353cc484ca3ac5bc7862f3eb20e`, snapshot `4283e39..2c9e221`. The verifier was called because the change touches the guard against an irreversible duplicate VAT filing. The verifier compared the old and new dispatch guards and identified a data-loss case adjacent to the change. Neither model ran the tests.

## F1: Run state without its journal looks like a lease-only directory

Should fix, high confidence. At `crates/process/src/lib.rs:1004` in the reviewed snapshot, `list` skipped any directory for which `open_journal` returned `RunNotFound`. A restore that keeps a VAT Run's state file and outbox but omits its journal is not equivalent to an empty directory left by a refused lease. The old VAT status/dispatch scan also skipped that Run, but doctor and `run list` used to expose it as unreadable. The same discovery change could hide a pending wage proposal from the employer-report guard, which reads `wage.json` before the first event exists.

Confirmed in the callers: the journal absence test alone cannot distinguish these cases, while `wage_payment_months` already reads durable proposal state for every discovered wage directory. Fixed in `53e0cc9`: only empty or lease-only directories are skipped. A directory with residual state is listed as corrupt and blocks new VAT dispatch. The synthetic partial-restore regression removes just the journal from a VAT Run parked on an unknown result and verifies a corrupt entry in `run list`, a failed doctor, rejection by `file-vat status` and `file-vat start`, and no second outbox attempt.

## Dropped candidates

- **F2 (one candidate):** when `process` itself is a broken symlink, `read_dir` and `symlink_metadata` on `process/runs` report it missing. Confirmed by the lookup semantics; the shape predates the diff and no new dispatch can use that path (`create_dir_all` fails before a new Run can send). No concrete regression or ordinary operator path, so no change or filing.

## Coverage and limits

Both review calls are logged under verified receipt `2026-12-22-llm-review-doctor-pr38-follow-up`.

The local tests cover both damaged and absent fiscal databases with journalled uncertainty. The final regression also compares file bytes and modification times before and after each doctor call. The test suite and built binary exercises use synthetic data only. The review did not exercise a live authority, concurrent writers, or a home whose entire process store was excluded from backup; no local journal-based diagnostic can recover evidence that is wholly absent.
