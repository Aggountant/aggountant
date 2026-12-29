# Review: year-end document plan

One independent finder, `claude-fable-5-2`, call `6c9201c8a59745dbb5d5de802c71574d`, and local evidence checks. No failed calls or additional verifier. Reviewed the pre-revision `plan.md` (blob `45b6704fb96da761608f61e11305a19a6dcb77e0`, code base `a90a29b4`) against the issue, examples, close and [primary texts linked in the catalogue](plan.md#question-catalogue). The risk here is a misleading implementation brief, not an executing change to a seal.

## F1 — Must fix: entered maturity (high)

Plan lines 9–11, 87. `crates/process/src/close_year.rs::resolve_entered_comparison` checks opening amounts when available but returns entered rows. `crates/domain/src/statements/pma.rs:712–713` sets both maturity fields to None. A prior 178,000 long and 36,000 current loan cannot be recovered from its total. Use verified opening detail or require evidence and bind the split.

## F2 — Must fix: display rows (high)

Plan lines 11, 87, 91. `pma.rs:894–898` stores current debt only at the aggregate. Rendering individual current parts needs one domain conversion, not HTML subtraction or a silent layout change (`crates/domain/AGENTS.md`). Also checked `crates/domain/data/pma-rows.json`: the mapped loan receivable cannot express the example's long portion. Carry evidenced missing splits through the close and archive.

## F3 — Must fix: post-seal selection (medium-high)

Plan lines 18–33, 74. `answer_close_year` uses open gates; `run_seal_year` completes the last effect. No gate remains to approve a changed signer. Specify a separate approval record for this option and refuse export by run ID alone.

## F4 — Should fix: prior note amounts (medium)

Plan lines 43, 95. `ComparisonFigures` in `crates/domain/src/statements.rs` contains neither prior staff nor collateral. Specify a verified prior package or omit optional columns, and reuse one staff figure for eligibility.

## F5 — Should fix: public equity bridge (medium-low)

Plan lines 62, 91. The long prototype publishes adjusted equity. [OYL 20:23 and 8:5](https://www.finlex.fi/fi/lainsaadanto/2006/624), [PMA 1:2–3](https://www.finlex.fi/fi/lainsaadanto/2015/1753) and [KPL 8:5](https://www.finlex.fi/fi/lainsaadanto/1997/1336) distinguish the board's action from the Oy disclosure obligation. Specify the preparer's decision and the fixture expectation.

No dropped candidates. No other silent omission identified within the supplied sections. The finder lacked commencement provisions; checked [605/2024](https://www.finlex.fi/fi/lainsaadanto/saadoskokoelma/2024/605) and [1111/2026](https://www.finlex.fi/fi/lainsaadanto/saadoskokoelma/2026/1111) directly. The seal event remains a maintainer decision. This was a plan review, with no build, rendering or live-data test.
