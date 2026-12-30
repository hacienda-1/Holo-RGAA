// Exécute la vraie sonde 12.11 (plan_snippets.rs) sous jsdom contre les fixtures du corpus.
// Un cas par remarque CodeRabbit de #1241, plus les verdicts d'origine de #799.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { JSDOM } = require('jsdom');
const source = fs.readFileSync(path.join(__dirname, '../../src/plan_snippets.rs'), 'utf8');
const probe = source.match(/"12\.11",\s*r#"([\s\S]*?)"#,?\s*\),/)[1];
const dir = path.join(__dirname, '../../../rgaa-test-corpus/criteria');
const run = (html) => {
  const dom = new JSDOM(html, { runScripts: 'dangerously', pretendToBeVisual: true });
  return JSON.parse(dom.window.eval(probe));
};
const fixture = (name) => run(fs.readFileSync(path.join(dir, `${name}.html`), 'utf8'));
// Une infobulle valide (survol, focus, Échap) accompagne chaque page : sans la garde :hover, la page passerait.
const VALID = '<button id="v" aria-describedby="vh">Valide</button><div id="vh" role="tooltip" hidden>Aide</div>';
const VALID_JS = "var v=document.getElementById('v'),vh=document.getElementById('vh');function s(){vh.removeAttribute('hidden')}function h(){vh.setAttribute('hidden','')}v.addEventListener('mouseenter',s);v.addEventListener('focus',s);v.addEventListener('blur',h);v.addEventListener('mouseleave',h);document.addEventListener('keydown',function(e){if(e.key==='Escape')h()});";
const page = (style, bodyHtml, script = '') => run(`<!doctype html><html><head><style>${style}</style></head><body>${bodyHtml}${VALID}<script>${VALID_JS}${script}</script></body></html>`);
let checked = 0;
const check = (name, action) => {
  try { action(); checked++; console.log('ok   ', name); }
  catch (error) { error.message = `${name}: ${error.message}`; throw error; }
};
const expectOutcome = (name, outcome) => check(`${name} -> ${outcome}`, () => {
  const r = fixture(name);
  assert.equal(r.outcome, outcome, JSON.stringify(r));
});

// Verdicts d'origine (#799).
expectOutcome('12.11-t1-disclosure-pass', 'pass');                  // + lien clavier valide dans le contenu (4)
expectOutcome('12.11-t1-disclosure-fail', 'fail');
expectOutcome('12.11-t1-disclosure-hover-css', 'review');
expectOutcome('12.11-t1-disclosure-title-review', 'review');
expectOutcome('12.11-t1-disclosure-tabindex-review', 'review');
expectOutcome('12.11-keyboard-access-pass', 'pass');
expectOutcome('12.11-keyboard-access-fail', 'fail');
// 1. Garde :hover, quelle que soit la propriété.
expectOutcome('12.11-t1-disclosure-hover-maxheight', 'review');
for (const decl of ['height:auto', 'transform:none', 'clip-path:none', 'clip:auto', 'overflow:visible', 'position:static', 'left:0', 'top:0']) {
  check(`:hover { ${decl} } -> review`, () => {
    const r = page(`.tip .help{display:block;height:0;overflow:hidden}.tip:hover .help{${decl}}`,
      '<div class="tip"><button id="t">Aide</button><div class="help">Aide</div></div>');
    assert.equal(r.outcome, 'review', JSON.stringify(r));
  });
}
check(':hover dans @media -> review', () => {
  const r = page('@media screen{.tip:hover .help{max-height:10rem}}', '<div class="tip"><button id="t">Aide</button><div class="help">Aide</div></div>');
  assert.equal(r.outcome, 'review', JSON.stringify(r));
});
check(':hover sans lien avec un déclencheur -> la règle ne bloque pas le pass', () => {
  const r = page('.nope:hover .x{max-height:1px}', '<main><p>texte</p></main>');
  assert.equal(r.outcome, 'pass', JSON.stringify(r));
});
check('le même cas sans règle :hover passe (contrôle négatif des cas ci-dessus)', () => {
  const r = page('.tip .help{display:block}', '<div class="tip"><button id="t">Aide</button><div class="help">Aide</div></div>');
  assert.equal(r.outcome, 'pass', JSON.stringify(r));
});
// 2. Équivalence survol/focus : un nœud partagé ne suffit pas.
expectOutcome('12.11-t1-disclosure-focus-other-content-review', 'review');
check('survol [conteneur, A] / focus [conteneur, B] -> pas de pass', () => {
  assert.match(fixture('12.11-t1-disclosure-focus-other-content-review').reason, /autre contenu/);
});
// 3. Déclencheur non focalisable : chemin clavier par les descendants.
expectOutcome('12.11-t1-disclosure-wrapper-pass', 'pass');
expectOutcome('12.11-t1-disclosure-wrapper-review', 'review');
check('déclencheur non focalisable sans descendant focalisable -> fail', () => {
  assert.equal(fixture('12.11-t1-disclosure-fail').outcome, 'fail');
});
// 4. Contrôles du contenu révélé atteignables au clavier.
expectOutcome('12.11-t1-disclosure-inner-control-fail', 'fail');
check('contrôle cliquable avec tabindex négatif -> review', () => {
  const html = fs.readFileSync(path.join(dir, '12.11-t1-disclosure-inner-control-fail.html'), 'utf8')
    .replace('<span onclick', '<span tabindex="-1" onclick');
  const r = run(html);
  assert.equal(r.outcome, 'review', JSON.stringify(r));
});
console.log(`${checked} contrôle(s) ok`);
