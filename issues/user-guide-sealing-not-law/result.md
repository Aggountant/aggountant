# Result: sealing at posting and the Accounting Act

All eight findings from the pull request #34 maintainer review were fixed. The
Finnish and English guides and the bundled agent role now distinguish
aggountant's seal-on-posting and period-close rules from the statutory ban on
changing the accounting records once financial statements have been prepared,
a return based on the records has been filed under the Act, or an interim
statement or similar document has been made public or shared externally.
Even before the ban applies, aggountant requires a new voucher to correct a
mistake in a sealed voucher. No program behavior changed.

## Verification

- `bash scripts/ci-local.sh`: passed formatting, Clippy, cargo-deny, build and
  tests on stable and Rust 1.89.0, and the guide check.
- `bash scripts/check-user-guide.sh` against the stable binary: passed all 40
  page pairs, links, site build and practice month. The legal source links
  also render in both locales.
- `cargo test --locked --bin aggountant skill::tests`: all seven tests passed.

## Decisions for later review

- Keep the statutory wording about financial statements being prepared and
  attribute the signing milestone to [the Accounting Board's 20 April 2021
  guidance](https://kirjanpitolautakunta.fi/-/kirjanpitolautakunnan-yleisohje-kirjanpidon-menetelmista-ja-aineistoista-20.4.2021),
  section 4.4.2, which reads the trigger in [Accounting Act 2:7(2)](https://www.finlex.fi/fi/lainsaadanto/1997/1336)
  together with the signing requirement in 3:7. The explanation of direct
  corrections within the applicable deadlines comes from section 3.1 of the
  guidance and does not describe an aggountant workflow.
