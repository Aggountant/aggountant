# Assessment: claimant municipality codes

Assessed [the focused review](review.md) against `ea59838`. Confidence in
both classifications is high. No issue was filed from the review.

| Finding | Confirmation | Likelihood | Readability | Architectural impact | Decision and evidence |
| --- | --- | --- | --- | --- | --- |
| F1: replacement id loses workplace role | CONFIRMED | OCCASIONAL | IMPROVES | MINOR | FIX. An in-force fact could be skipped during an ordinary correction. The regression produced `SpecialWorkPlace` before the fix. At either endpoint the replacement now refuses until the existing fact is corrected. |
| F2: two unresolved assertions need correction order | CONFIRMED | OCCASIONAL | IMPROVES | NONE | FIX. Legacy postal-district text can affect both places. The test verifies both blocked write orders and the successful retraction/correction sequence named in the refusal. No automatic suspension or temporary role is introduced. |

## Simplicity

The write and snapshot use the same domain comparison, the existing place
confirmation and the existing assertion JSON. The new guard follows the
register's own replacement links rather than storing a second status. Keeping
the comparison fail-closed and explaining the existing correction order is
smaller than adding a batch-correction operation. There is no separate place
schema, data migration, date-indexed municipality table or doctor command.
