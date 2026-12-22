# Focused review: claimant municipality codes

- Scope: `266db5b..24bfe14` implementation, the SQLite claimant register,
  trip classification and allowance calculation, and draft readiness. The
  financial boundary is whether an invalid workplace pair can produce
  tax-free costs or an approvable draft. The independent pass specifically
  checked missed cases at that boundary, including the upgrade correction flow.
- Finder: `gpt-6-astra`, call `9b7a0d78e33247898c887149883212fa`.
  Verifier: `claude-fable-5-2`, call `78eb63b5b1f24ce08a305e5e685f1cc2`.
  Both returned. Models inspected source; the worker ran the tests.

## F1 (must-fix, high confidence): replacement id lost the workplace role

- Location: `crates/domain/src/workplace.rs`, `trip_place`.
- Evidence: a new place with `replaces` had no fact under its new id. The
  old id was refused, but a trip using the new id was classified as a special
  work site while the workplace assertion still referred to its predecessor.
  The existing correction flow made this reachable; refusing unresolvable
  legacy names makes that flow more likely. The focused `office-2` regression
  reproduced `SpecialWorkPlace` before the fix.
- Fix in `ea59838`: refuse affected endpoints while a fact in force names a
  predecessor. Use the existing recorded replacements and the requested
  as-known-at view. A corrected fact restores classification; unrelated
  endpoints are not refused. Both start and destination and the historical
  view between the two correction writes are tested.

## F2 (should-fix, high confidence): two unresolved assertions needed a correction order

- Location: `crates/domain/src/workplace.rs`, `validate_workplace`.
- Evidence: with the overlapping primary and secondary entered as postal
  districts, correcting either assertion to a valid place hit the other
  assertion's unresolved municipality. It blocked calculation correctly but
  the refusal only suggested a correction, not how to make it possible.
- Fix in `ea59838`: the refusal gives the existing retraction/correction
  sequence. The test verifies both blocked directions, then successfully
  retracts the secondary, corrects the primary and records the eligible
  secondary again. No incomplete pair is accepted by weakening validation.

## Coverage and limits

- Direct inspection and synthetic tests confirmed the bilingual legacy pair
  refuses at either trip endpoint; a draft earns no allowance from it, refuses
  linked lodging, remains unready and can still carry an unrelated receipt.
  The register comparison uses the [Tax Administration guidance, §4.1][tax].
- Verified both write orders, mixed and two-foreign pairs, unresolved legacy
  names, the unchanged old JSON/digest after reopen and dated correction,
  and all 308 bilingual data rows against the fetched source lists.
- No production register, authority filing, approval or sealing was exercised.
  Draft approval and sealing are not implemented in this slice. No residual
  findings or drops.

[tax]: https://www.vero.fi/syventavat-vero-ohjeet/ohje-hakusivu/48013/tyomatkakustannusten-korvaukset-verotuksessa7/
