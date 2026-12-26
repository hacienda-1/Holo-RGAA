// #429 — évaluation unique des blocs transverses dans le gap-fix (jsdom, sans navigateur).
//
// Le script gap-fix pose `globalThis.__rgaa_kept` quand la page a des blocs
// transverses déjà évalués ailleurs (`ObscuraBridge::build_gap_fix_script`). Les
// règles qui jugent un élément seul (1.1, 1.2, 1.9, 2.1, 10.1) ignorent alors
// les éléments de ces blocs. Les règles qui lisent toute la page (12.7, 8.5,
// `label[for]` de 11.1/11.4, descriptions de tableaux 5.1/5.4) doivent rendre
// exactement le même résultat : rien n'est retiré du DOM (régression de #1150).
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { JSDOM } = require('jsdom');

const snippets = {};
const gapFix = fs.readFileSync(path.join(__dirname, '../../src/gap_fix.rs'), 'utf8');
const open = /"(\d+\.\d+)"\s*\.into\(\)\s*,\s*(r(#+))"/g;
let match;
while ((match = open.exec(gapFix)) !== null) {
  const terminator = `"${match[3]}`;
  const end = gapFix.indexOf(terminator, open.lastIndex);
  snippets[match[1]] = gapFix.slice(open.lastIndex, end);
  open.lastIndex = end + terminator.length;
}
const plan = fs.readFileSync(path.join(__dirname, '../../src/plan_snippets.rs'), 'utf8');
for (const m of plan.matchAll(/"(\d+\.\d+)",\s*r#"([\s\S]*?)"#,?\s*\),/g)) snippets[m[1]] = m[2];

const page = `<!DOCTYPE html><html lang="fr"><head><title>Page</title></head><body>
  <header id="transverse">
    <a href="#contenu">Aller au contenu</a>
    <img src="logo.png">
    <iframe src="about:blank"></iframe>
    <svg aria-hidden="true"><title>Logo</title></svg>
    <font>ancien</font>
    <figure><img src="a.png"><figcaption>Légende</figcaption></figure>
    <label for="q">Recherche</label>
    <p id="desc">Ventes par région</p>
  </header>
  <main id="contenu">
    <h1>Titre</h1>
    <input id="q" type="text">
    <table aria-describedby="desc"><thead><tr><th>A</th></tr><tr><th>B</th></tr></thead></table>
    <table aria-labelledby="desc"><tr><td>1</td></tr></table>
  </main>
</body></html>`;

function run(id, excludeHeader) {
  assert.ok(snippets[id], `aucun snippet pour ${id}`);
  const w = new JSDOM(page, { runScripts: 'outside-only' }).window;
  if (excludeHeader) {
    w.eval("globalThis.__rgaa_kept = el => !document.getElementById('transverse').contains(el);");
  }
  return JSON.parse(w.eval(snippets[id]));
}

let checked = 0;

// Règles locales : le témoin voit l'en-tête, l'exclusion le retire.
const local = [
  ['1.1', (r) => r.outcome === 'fail', (r) => r.outcome !== 'fail'],
  ['1.2', (r) => r.outcome === 'fail', (r) => r.outcome !== 'fail'],
  ['1.9', (r) => r.pass === false, (r) => r.pass === true],
  ['2.1', (r) => r.pass === false, (r) => r.pass === true],
  ['10.1', (r) => r.pass === false, (r) => r.pass === true],
];
for (const [id, seen, ignored] of local) {
  const witness = run(id, false);
  assert.ok(seen(witness), `${id} témoin doit voir l'en-tête : ${JSON.stringify(witness)}`);
  const excluded = run(id, true);
  assert.ok(ignored(excluded), `${id} doit ignorer l'en-tête exclu : ${JSON.stringify(excluded)}`);
  checked += 1;
}

// Règles de page : résultat identique avec ou sans exclusion.
for (const id of ['12.7', '8.5', '11.1', '11.4', '5.1', '5.4']) {
  assert.deepEqual(run(id, true), run(id, false), `${id} ne doit pas dépendre de l'exclusion`);
  checked += 1;
}
assert.equal(run('12.7', true).pass, true, "12.7 trouve le lien d'évitement de l'en-tête exclu");
assert.equal(run('11.1', true).pass, true, "11.1 résout le label[for] de l'en-tête exclu");
assert.equal(run('5.1', true).outcome, 'review', "5.1 résout la description dans l'en-tête exclu");
assert.equal(run('5.4', true).pass, true, "5.4 résout le titre dans l'en-tête exclu");
checked += 4;

console.log(`transverse_exclusion_check: ${checked} vérifications OK`);
