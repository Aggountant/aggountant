"""Write the four social share cards (1200x630) as HTML in aggountant.dev's
ledger identity: front page and manifesto, Finnish and English."""
import sys
out = sys.argv[1]
LOGO = '<svg viewBox="0 0 26 26"><rect x="1.5" y="1.5" width="23" height="23" fill="none" stroke="#1f2a33" stroke-width="1.5"/><path d="M6 9h14M6 13h14M6 17h9" stroke="#1f2a33" stroke-width="1.5"/><path d="M9 2.25v21.5" stroke="#b4493c" stroke-width="1.5"/></svg>'
BASE = '''<!doctype html><html><head><meta charset="utf-8"><style>
:root{--serif:'Iowan Old Style','Palatino Linotype',Palatino,'Book Antiqua',Charter,Cambria,Georgia,serif;--sans:system-ui,-apple-system,'Segoe UI',Roboto,Arial,sans-serif;--mono:ui-monospace,'SF Mono','DejaVu Sans Mono',Menlo,Consolas,monospace;
--paper:#f5f1e6;--card:#fffdf7;--ink:#1f2a33;--soft:#55606a;--rule:rgba(80,120,140,.13);--edge:#d8d0bb;--margin:#b4493c;--seal:#2f5d50}
html,body{margin:0;width:1200px;height:630px;overflow:hidden}
body{position:relative;background:var(--paper) repeating-linear-gradient(to bottom,transparent 0,transparent 31px,var(--rule) 31px,var(--rule) 32px);color:var(--ink);font-family:var(--serif)}
.mline{position:absolute;left:64px;top:0;bottom:0;width:2px;background:var(--margin);opacity:.55}
.brand{position:absolute;left:100px;top:52px;display:flex;align-items:center;gap:14px;font:30px var(--mono)}
.brand svg{width:38px;height:38px}
.url{position:absolute;left:100px;bottom:50px;font:22px var(--sans);color:var(--soft);letter-spacing:.02em}
.url b{color:var(--ink);font-weight:600}
h1{position:absolute;left:100px;top:150px;width:560px;margin:0;font-weight:400;font-size:62px;line-height:1.1;letter-spacing:-.01em}
.sub{position:absolute;left:100px;top:395px;width:540px;font-size:25px;line-height:1.4;color:var(--soft)}
.card{position:absolute;background:var(--card);border:1px solid var(--edge);box-shadow:0 1px 0 var(--edge),0 18px 40px -22px rgba(31,42,51,.45);box-sizing:border-box}
.v{right:70px;top:110px;width:440px;padding:24px 26px 22px;font:18px var(--mono);transform:rotate(1.2deg)}
.v .head{font:600 13px var(--sans);letter-spacing:.12em;text-transform:uppercase;color:var(--soft)}
.v .title{font:22px var(--serif);margin:4px 0 14px}
.v table{width:100%;border-collapse:collapse;font-variant-numeric:tabular-nums}
.v th{text-align:left;font-weight:400;font-size:13px;color:var(--soft);border-bottom:1px solid var(--ink);padding:4px 0}
.v th.n,.v td.n{text-align:right;padding-left:12px}
.v td{padding:7px 0;border-bottom:1px dotted var(--edge)}
.v tr.t td{font-weight:700;border-bottom:3px double var(--ink)}
.stamp{position:absolute;right:26px;bottom:30px;transform:rotate(-9deg);color:var(--seal);border:2.5px solid var(--seal);border-radius:4px;padding:4px 10px;font:800 15px var(--sans);letter-spacing:.14em;opacity:.9}
.turns{display:grid;grid-template-columns:auto 1fr;gap:8px 18px;align-items:end;margin-top:18px}
.turns dt{font:12px var(--sans);letter-spacing:.12em;text-transform:uppercase;color:var(--soft);padding-bottom:4px}
.turns dd{margin:0;border-bottom:1px dotted var(--ink);font:22px var(--mono)}
.turns dd.you{font:italic 22px var(--serif)}
.sheet{right:60px;top:135px;width:570px;padding:8px 30px 14px;list-style:none;margin:0}
.sheet li{display:grid;grid-template-columns:38px 1fr;padding:17px 0;border-bottom:1px dotted var(--edge);font-size:26px;line-height:1.3}
.sheet li:last-child{border-bottom:3px double var(--ink)}
.sheet .n{font:22px var(--mono);color:var(--margin);padding-top:2px}
h1.m{top:160px;width:500px;font-size:58px}
.sub.m{top:330px;width:470px}
</style></head><body><div class="mline"></div>
<div class="brand">@LOGO@ aggountant</div>@BODY@<div class="url"><b>aggountant.dev</b>@TAIL@</div></body></html>'''

def fill(body, tail):
    return BASE.replace('@LOGO@', LOGO).replace('@BODY@', body).replace('@TAIL@', tail)

def front(h1, sub, v, url_tail):
    head, title, cols, rows, tot, prep, appr, you, stamp = v
    trs = ''.join(f'<tr><td>{a}</td><td class="n">{d}</td><td class="n">{c}</td></tr>' for a, d, c in rows)
    card = f'''<div class="card v"><span class="stamp">{stamp}</span><div class="head">{head}</div><div class="title">{title}</div>
<table><tr><th>{cols[0]}</th><th class="n">{cols[1]}</th><th class="n">{cols[2]}</th></tr>{trs}<tr class="t"><td>{tot[0]}</td><td class="n">{tot[1]}</td><td class="n">{tot[2]}</td></tr></table>
<dl class="turns"><dt>{prep}</dt><dd>agentti</dd><dt>{appr}</dt><dd class="you">{you}</dd></dl></div>'''
    return fill(f'<h1>{h1}</h1><div class="sub">{sub}</div>' + card, url_tail)

def mani(h1, sub, points, url_tail):
    lis = ''.join(f'<li><span class="n">{i+1}</span><span>{p}</span></li>' for i, p in enumerate(points))
    return fill(f'<h1 class="m">{h1}</h1><div class="sub m">{sub}</div><ol class="card sheet">{lis}</ol>', url_tail)

pages = {
 'og-fi': front('Hoida firmasi kirjanpito omalla agentillasi.', 'Agentti valmistelee, ohjelma tarkistaa, sinä hyväksyt. Avointa lähdekoodia.',
   ('Tosite 47 · Esimerkki Oy', 'Ohjelmistolisenssi, maaliskuu', ['Tili', 'Debet', 'Kredit'],
    [['IT-kulut', '98,80', ''], ['ALV-saaminen 25,5 %', '25,20', ''], ['Pankkitili', '', '124,00']], ['Yhteensä', '124,00', '124,00'],
    'Laatinut', 'Hyväksynyt', 'Sinä', 'SINETÖITY'), ''),
 'og-en': front("Do your company's books with your own agent.", 'The agent prepares, the program checks, you approve. Open source.',
   ('Voucher 47 · Esimerkki Oy', 'Software licence, March', ['Account', 'Debit', 'Credit'],
    [['IT expenses', '98.80', ''], ['VAT receivable 25.5%', '25.20', ''], ['Bank account', '', '124.00']], ['Total', '124.00', '124.00'],
    'Prepared by', 'Approved by', 'You', 'SEALED'), '/en'),
 'og-manifesto-fi': mani('aggountantin manifesti', 'Avoin perusta kirjanpidolle, jota jokaisen yrityksen on pidettävä.',
   ['Kirjanpito kuuluu yritykselle.', 'Säännöt ovat koodissa, eivät kehotteissa.', 'Avointa lähdekoodia MIT-lisenssillä.', 'Suomen laki ensin.'], '/manifesto'),
 'og-manifesto-en': mani('The aggountant manifesto', 'An open base layer for the books every company must keep.',
   ['The books belong to the company.', 'Rules live in code, not in prompts.', 'Open source under MIT.', 'Finnish law first.'], '/en/manifesto'),
}
for name, html in pages.items():
    open(f'{out}/{name}.html', 'w', encoding='utf-8').write(html.replace('agentti</dd>', ('agent' if 'en' in name.split('-')[-1] else 'agentti') + '</dd>'))
