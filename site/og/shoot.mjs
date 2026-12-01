const { chromium } = await import(process.env.PLAYWRIGHT_CORE + '/index.mjs');
const b = await chromium.launch({ executablePath: process.env.CHROME ?? '/usr/bin/google-chrome' });
const p = await b.newPage({ viewport: { width: 1200, height: 630 } });
for (const n of process.argv.slice(3)) { await p.goto(`file://${process.argv[2]}/${n}.html`); await p.waitForTimeout(200); await p.screenshot({ path: `${process.argv[2]}/${n}.png` }); }
await b.close();
