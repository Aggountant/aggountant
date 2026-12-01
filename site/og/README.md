# Social share cards

`make.py OUTDIR` writes the four cards (front page and manifesto, Finnish
and English) as 1200×630 HTML pages in the site's ledger identity, and
`shoot.mjs OUTDIR og-fi og-en og-manifesto-fi og-manifesto-en` screenshots
them with playwright-core (`PLAYWRIGHT_CORE=<path to playwright-core>`) and
Chrome at `/usr/bin/google-chrome`. Copy the PNGs to `../public/og/`.
`src/components/Head.astro` picks the card for each page.
