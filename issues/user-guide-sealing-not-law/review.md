# Review: sealing at posting and the Accounting Act

Scope: Finnish and English user guides, shared agent role, skill and CLI wording about sealing and corrections. The slice changes documentation only; it does not change anything written to the ledger or sent to an authority. The statutory claims were checked directly against [Finlex, Accounting Act 2:7(2)](https://www.finlex.fi/fi/lainsaadanto/1997/1336) and [the Finnish Accounting Board's 20 April 2021 guidance, sections 3.1 and 4.4.2](https://kirjanpitolautakunta.fi/-/kirjanpitolautakunnan-yleisohje-kirjanpidon-menetelmista-ja-aineistoista-20.4.2021). No independent second reviewer was needed: the scope is wording, and the legal and product behavior could be verified directly against their sources.

Finder: `gpt-6-astra`, call `22d3b535569a4149a4c2487fb4d32110`. An initial invocation failed argument validation and produced no model call ID. The same reviewer inspected the complete corrected diff in continuation `49bebddadb4c48779932724e592aa253`, confirmed the periods wording fixed the finding, and identified no new defects. The reviewer could not retrieve KILA's PDF; the worker checked the source directly.

## Finding: the period guide still generalizes the software's rule

Should fix, high confidence. In both `concepts/periods.md` pages, the reason given for correcting closed periods in the next open period was based on figures having already been reported, and called the correction route universal. In aggountant the period is closed before the VAT return is filed. A reader or agent could therefore still mistake the software's lock for the statutory trigger in a closed but unfiled month.

Verified against the old Finnish and English paragraphs, the sealed-period guard in `crates/ledger/src/store/sqlite_fiscal.rs`, and the three triggers listed in the Accounting Act. Fixed in both languages: the paragraph now describes the product's lock, retains the next-open-period correction route, and links to the separate statutory explanation.

## Checks

- The term search over `docs/user/`, `skills/`, CLI source and scoped agent instructions found no further claims in those surfaces attributing immediate sealing, correction vouchers, or the internal lock to the Act.
- `scripts/check-user-guide.sh`: 40 language pairs, headings and links, site build and practice month passed.
- `cargo test --locked --bin aggountant skill::tests`: all seven skill tests passed.
