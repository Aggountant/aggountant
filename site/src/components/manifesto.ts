// The short manifesto: one lead sentence and four commitments. The manifesto
// page and the front page's § 1 both show it, so its words live here once.
export const manifesto = {
  fi: {
    title: 'aggountantin manifesti',
    description:
      'Avoin kirjanpidon perusta: kirjanpito kuuluu yritykselle, säännöt ovat koodissa, Suomen laki ensin.',
    lead: 'Jokaisen yrityksen on pidettävä kirjanpitoa, mutta sille ei ole avointa perustaa, jonka päälle rakentaa. aggountant on se perusta: yhteistä infrastruktuuria kaikille ja oman kokonaisuutemme pohja.',
    points: [
      ['Kirjanpito kuuluu yritykselle.', 'Avoin tietovarasto omalla koneellasi. Et tarvitse tiliä etkä meidän palvelintamme, ja palveluna ajaminen on vaihtoehto, ei ehto. Voit lähteä ja viedä kaiken mukanasi.'],
      ['Säännöt ovat koodissa, eivät kehotteissa.', 'ALV, kausien lukitus ja ilmoitukset ovat deterministisiä ja testattuja. Jokaisen luvun voi jäljittää tositteeseen ja kuittiin.'],
      ['Avointa lähdekoodia MIT-lisenssillä.', 'Kuka tahansa voi rakentaa sen päälle, myös yritykset ja me itse. Maksettu työ jättää yhteisen projektin paremmaksi: adapterin, testitapauksen, säännön.'],
      ['Suomen laki ensin.', 'Kunnolla täällä ennen muita maita.'],
    ],
    short: 'Lyhyesti: avoin kirjanpidon perusta. Kirjanpito kuuluu yritykselle, säännöt ovat koodissa, Suomen laki ensin.',
    why: 'Miksi teemme tätä: lue pitempi teksti',
    whyTitle: 'Miksi teemme tätä',
    back: 'Manifesti',
    footer: [['Etusivu', '/'], ['Käyttäjän opas', '/guide/'], ['Lähde mukaan', '/start/early-users/']],
  },
  en: {
    title: 'The aggountant manifesto',
    description:
      'Open bookkeeping infrastructure: the books belong to the company, the rules live in code, Finnish law first.',
    lead: 'Every company must keep books, yet there is no open base layer to build them on. aggountant is that layer: shared infrastructure for everyone, and the base of our own stack.',
    points: [
      ['The books belong to the company.', 'An open store on your own machine. No account or server of ours is needed, and hosting is an option, never a condition. You can leave with everything.'],
      ['Rules live in code, not in prompts.', 'VAT, period locks and filings are deterministic and tested. Every number traces back to its voucher and receipt.'],
      ['Open source under MIT.', 'Anyone can build on it, businesses included, us too. Paid work leaves the shared project better: an adapter, a test case, a rule.'],
      ['Finnish law first.', 'Done properly here before anywhere else.'],
    ],
    short: 'In short: open bookkeeping infrastructure. The books belong to the company, the rules live in code, Finnish law first.',
    why: 'Why we are doing this: read the longer text',
    whyTitle: 'Why we are doing this',
    back: 'Manifesto',
    footer: [['Front page', '/en/'], ['User guide', '/en/guide/'], ['Join as an early user', '/en/start/early-users/']],
  },
} as const;

export type Lang = keyof typeof manifesto;
export const prefixOf = (lang: Lang) => (lang === 'fi' ? '/' : '/en/');
