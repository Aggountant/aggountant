# Assessment: claimant municipality codes

Assessed [the focused review](review.md) against `01713ea`. Confidence in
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

## Maintainer review follow-up

| Point | Decision and evidence |
| --- | --- |
| 1–2: a colon typo or country prefix makes a Finnish place foreign | Confirmed end to end on the original PR tip. `St:Michel`, `St:Karins` and `St:Mårtens` each produced country `ST`, and `SE:Helsinki` produced `SE`; all four registered and classified as secondary workplaces. The new input separates country and locality from the municipality name. The same official FI/SV lookup rejects matching foreign locality names unless explicitly confirmed by the user. Regression tests cover writes, snapshots, aliases, and the displayed identity. |
| 3: diagnostic without a caller | Confirmed by reference search. Removed the function, its type and its test rather than maintaining a second read path for a future doctor check. |
| 4: older readers and downgrade scope | A binary from `main` refused a new workplace assertion with `STORE_ERROR`, exit 2, and labelled its unknown field corrupt. Also confirmed incompatibility when an older binary reads an explicit foreign place. Corrected the changelog to cover all new workplace facts with a place, not only primary and secondary; verified the old binary also refuses `regular_other` and `tracked_site` rows. Current readers say an unreadable entry may have been written by a newer build; already released readers cannot be changed. |
| 5–6: remedy and commit references | The old remedy did not tell the user to correct the fact when the request already names the replacement; both languages now do. `git range-diff` matched the pre-rebase commits to the reachable hashes. |
| 7: legacy trip endpoint | Reproduced `MUNICIPALITY_UNKNOWN` with a role-less legacy `Tikkurila` destination. Now only the secondary comparison requires a resolved identity on trips. The legacy fixture verifies the role-less trip succeeds while an unverified secondary still blocks at either endpoint. |

### Compatibility trade-off

Keep PII store version 2. A version bump would explain the downgrade before
any read but would lock older builds out of the entire PII store, even where
records are still readable. Without a bump, older builds fail when reading an
affected claimant register. Legacy SQLite text stays untouched; new foreign
places use a distinct SQLite BLOB value for their structured country and
locality in the existing column. That keeps old free text from ever acquiring
foreign meaning, and needs neither a schema change nor a reserved text prefix.
A pre-change domestic register's workplace JSON and facts digest matched on
both binaries. Do not downgrade once affected rows have been written.

### Focused review assessment

The follow-up review had no new findings to classify or file. The guard
reuses the existing FI/SV normalization and the one secondary-location
comparison. It does not infer a foreign country, add a second catalog or
require a municipality from unrelated endpoints. The three observations in
the review do not show a defect under the agreed comparison rule and current
catalog; none warrants an issue.
