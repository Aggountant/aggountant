# Focused review: VAT status before first dispatch

**Risk:** An irreversible VAT submission could overwrite an outside return or repeat an uncertain attempt. **Snapshot:** the finder read the implementation diff before the single-attempt broker change; the verifier read the final executable diff (`cac2708`). Both reviewed surrounding code statically, independently of local tests.

- Finder `gpt-6-astra`, call `93a3dbedb29a4d0494dc2bb70f5ab356`: no concrete regression. Traced approval, Planned resume, bindings, withdrawal and receipt replay. Local inspection after the finder snapshot also found that plain `Broker::fetch` retries transient failures. The final implementation uses `fetch_once` only before dispatch; a scripted timeout followed by a healthy response proves the command cannot use that second response.
- Verifier `claude-fable-5-2`, call `09de3673d7864389bcf6d4c201aace41`: no confirmed data-integrity finding on the named risks. Traced why `Planned` cannot follow a send, the no-attempt read failure path, the single-attempt budget, and fiscal non-adoption for a Planned effect.

## F1 — Should fix: document the CLI continuation after an approved-before-send interruption

`docs/user/en/tasks/file-vat-direct.md` and the Finnish counterpart documented re-approval after a read failure, but not after a crash. `run resume` uses `resume_file_vat_before_filing` and does not dispatch an approved proposal. For a still-Planned proposal the real CLI continuation is the same explicit `approve-filing`; the process crash seam and the CLI retry test reach the same approved/Planned journal state. Both guide pages now explain when to repeat that command and distinguish it from resending an attempt.

## F2 — Unverified: visibility of a pending external replacement

The shared rule in `read_fileable_vero_period` accepts every matching replacement period status except `Expired`, then `read_replaced_return` requires a processed return. If the authority still answers `Processed` with the old return while a newer one is pending, the guard cannot see the newer one. This is the documented visibility limit, not a confirmed regression or evidence of a particular status combination. The Tax Administration's public Vero API overview lists the operations but does not specify their combined live behaviour, and its linked sandbox developer portal prompted for sign-in. No endpoint was called. Do not invent a status rule or treat this as guaranteed detection of a recent send.

## Simplicity and verification

A single dispatch guard serves both callers. It reuses the start-time period rule, the replacement read and the stored return snapshot; no alternate projection, new run state, recovery route or retry loop. `fetch_once` reuses broker read interpretation without changing the existing preview/recovery policy. Verified with the copied-home, timeout/retry and changed replacement CLI tests, Planned-resume tests, existing reconciliation tests and mTLS mock request ordering. No observed employer/wage duplicates or live authority checks; the analogous local path is separately documented in `result.md`.
