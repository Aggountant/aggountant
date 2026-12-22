# Assessment: employee personal data

Implementation checked at `a343d6d`. See [review.md](review.md).

| # | Finding | Conf | Like | Read | Arch | Confidence | Recommendation |
|---|---|---|---|---|---|---|---|
| F1 | Malformed legacy tax card in masked view (`review.md:10`) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (Rule 5; applied) |
| F2 | Incomplete edit erased a prepared draft value (`review.md:19`) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (Rule 5; applied) |
| F3 | Accepted draft silently discarded a claimant change (`review.md:27`) | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (Rule 5; applied) |
| F4 | Draft accepted a partial identity code in a public field (`review.md:46`) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (Rule 5; applied) |
| F5 | Echo stayed enabled during home I/O (`review.md:53`) | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (Rule 5; applied) |
| F6 | Alternate screen can be disabled by the terminal (`review.md:61`) | CONFIRMED | RARE | NEUTRAL | MINOR | HIGH | DROP (Rule 1b: unsupported configuration; no portable check) |
| F7 | Signal could be lost while saving (`review.md:71`) | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | HIGH | FIX (Rule 5; applied) |
| F8 | Unknown id preselected a different payee (`review.md:79`) | CONFIRMED | OCCASIONAL | IMPROVES | NONE | HIGH | FIX (Rule 5; applied) |
| F9 | A no-op cancellation created a draft (`review.md:86`) | CONFIRMED | REGULAR | IMPROVES | NONE | HIGH | FIX (Rule 5; applied) |

FIX: 8 · FIX (with care): 0 · SPIN-OFF: 0 · DISCUSS: 0 · DROP: 1

The drop is the proposal to guarantee alternate-screen isolation for terminals
that ignore the very mode the form requires. The supported-terminal requirement
is documented; the opaque terminal capability is not treated as verified.
No new issue was filed.
