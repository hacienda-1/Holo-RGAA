import { TIERS, analyzeUrl, auditScope, byCriterion, markKey, normalizeMark, parseContract, persistedAudit, storeAudit, preview, clearPreview } from './lib.js';

const $ = (id) => document.getElementById(id);
const say = (t) => { $('status').textContent = t; };
let criteria = [];
let auditSpec = null;
let auditTabId = null; // l'onglet audité est fixé au chargement : changer d'onglet ne déplace pas l'aperçu
let i = 0; // index du critère courant
let userMarkedProposals = new Set(); // IDs des propositions marquées par l'utilisateur (stockage session)
let currentTierFilter = 'all'; // filtre : all/automatique/assist/irreductible
let currentSpec = null;
let markScope = null; // clé storage.session des marques de l'audit chargé
const saveMarks = () => chrome.storage.session.set({ [markScope]: [...userMarkedProposals] });

async function savedAudits() { return (await chrome.storage.local.get('savedAudits')).savedAudits ?? []; }

async function refreshSavedAudits(selected = '') {
  const audits = await savedAudits();
  const select = $('saved-audits');
  select.replaceChildren(h('option', { value: '', textContent: 'Choisir un audit sauvegardé' }));
  for (const audit of audits) {
    select.append(h('option', { value: audit.id, textContent: `${new Date(audit.savedAt).toLocaleString()} — ${audit.spec.url ?? 'sans URL'}` }));
  }
  select.value = selected;
  $('restore-audit').disabled = $('delete-audit').disabled = !select.value;
}

function h(tag, props, ...kids) {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...kids.filter((k) => k != null));
  return e;
}

// L'onglet audité : l'actif de la fenêtre, hors pages de l'extension elle-même.
async function targetTab() {
  const own = chrome.runtime.getURL('');
  const tabs = (await chrome.tabs.query({ lastFocusedWindow: true })).filter((t) => !t.url?.startsWith(own));
  return tabs.find((t) => t.active) ?? tabs.at(-1);
}

async function run(func, args) {
  const id = auditTabId ?? (await targetTab())?.id;
  if (!id) return { ok: false, error: 'aucun onglet actif' };
  try {
    const [r] = await chrome.scripting.executeScript({ target: { tabId: id }, func, args });
    return r.result;
  } catch (e) {
    return { ok: false, error: `page non accessible (${e.message})` };
  }
}

async function capture(img, link) {
  try {
    const tab = await chrome.tabs.get(auditTabId ?? (await targetTab()).id);
    await chrome.tabs.update(tab.id, { active: true }); // captureVisibleTab ne voit que l'onglet visible
    const url = await chrome.tabs.captureVisibleTab(tab.windowId, { format: 'png' });
    img.src = url; img.hidden = false;
    link.href = url; link.hidden = false;
  } catch (e) { say(`Capture impossible : ${e.message}`); }
}

function renderFinding(f) { // userMarkedProposals et currentTierFilter sont captés via closure from show()
  const img = h('img', { alt: `Capture de la cible ${f.id}`, hidden: true });
  const dl = h('a', { textContent: 'Télécharger la capture', download: `${f.id}.png`, hidden: true });
  const tier = f.tier && h('p', { className: 'tier', textContent: TIERS[f.tier] });
  const userMarkedBadge = f.tier === 'irreductible' ? h('span', { className: 'badge irreductible', title: 'Contrôle humain requis, pas de prévisualisation automatique', textContent: 'contrôle humain' }) : null;
  const showExisting = h('button', { textContent: 'Voir l’existant' });
  showExisting.onclick = async () => say((await run(preview, [f.target, null])).error ?? 'Existant surligné en rouge.');
  const snap = h('button', { textContent: 'Capturer' });
  snap.onclick = () => capture(img, dl);
  const props = (f.proposals ?? []).map((p, n) => {
    const key = markKey(f.id, n);
    const isMarked = userMarkedProposals.has(key);
    const markedCtx = isMarked ? ' (marquée)' : '';
    const markBtn = h('button', { className: 'mark-btn small', textContent: isMarked ? '✓ retenue' : '⟳ marquer', title: 'Marquer cette proposition comme retenue' });
    markBtn.onclick = async () => {
      userMarkedProposals.has(key) ? userMarkedProposals.delete(key) : userMarkedProposals.add(key);
      await saveMarks();
      await show();
    };
    const b = h('button', { textContent: `Aperçu ${n + 1} : ${p.label}` });
    b.onclick = async () => say((await run(preview, [f.target, p])).error ?? `Proposition ${n + 1} appliquée en aperçu (vert).`);
    return h('li', {}, markBtn, b, ' ', h('span', { textContent: (p.needs_human_review ? '⚠ à valider — ' : '') + (p.rationale ?? '') }), markedCtx);
  });
  return h('article', { },
    h('h3', { textContent: f.description ?? f.id }),
    h('p', {}, 'Cible : ', h('code', { textContent: String(f.target) })),
    tier,
    userMarkedBadge,
    f.guidance && h('p', { textContent: `Piste du serveur : ${f.guidance}` }),
    h('p', {}, showExisting, ' ', snap),
    props.length ? h('ol', {}, ...props) : h('p', { textContent: 'Aucune proposition.' }),
    img, dl);
}

async function show() {
  await run(clearPreview, []);
  if (!criteria.length) return;
  const [crit, fs] = criteria[i];
  // Appliquer le filtre de tier
  let filtered = fs;
  if (currentTierFilter !== 'all') {
    const tierFilterMap = { automatique: 'automatique', assiste: 'assiste', irreductible: 'irreductible' };
    filtered = fs.filter(f => tierFilterMap[f.tier] === currentTierFilter);
  }
  $('pos').textContent = `Critère ${i + 1} / ${criteria.length} — ${filtered.length} finding(s)`;
  $('crit').textContent = `Critère ${crit}`;
  $('findings').replaceChildren(...filtered.map(f => renderFinding(f)));
  $('prev').disabled = i === 0;
  $('next').disabled = i === criteria.length - 1;
  $('crit').focus();
  // Annonce ARIA de la mise à jour
  $('status').textContent = `Critère ${i + 1} sur ${criteria.length}, ${filtered.length} finding(s) affichés`;
}

// Écouteur de filtre de tier au chargement de la page
document.addEventListener('DOMContentLoaded', () => {
  const filterRadios = document.querySelectorAll('#filter-all, #filter-auto, #filter-assiste, #filter-irreductible');
  filterRadios.forEach(radio => {
    radio.addEventListener('change', (e) => {
      currentTierFilter = e.target.value;
      show();
    });
  });
});

// marked absent : on reprend les marques de session de ce même audit (URL + contrat).
async function load(spec, tabId, marked, scope) {
    await run(clearPreview, []); // annule l'aperçu de l'audit précédent, dans son onglet
    auditTabId = tabId ?? (await targetTab())?.id ?? null;
    currentSpec = persistedAudit(spec);
    auditSpec = spec;
    criteria = byCriterion(spec.findings);
    markScope = scope ?? await auditScope(spec); // scope : celui de l'audit restauré, calculé sur son URL complète
    marked ??= (await chrome.storage.session.get(markScope))[markScope];
    userMarkedProposals.clear();
    const validMarks = new Set(spec.findings.flatMap((f) => (f.proposals ?? []).map((_, n) => markKey(f.id, n))));
    for (const mark of Array.isArray(marked) ? marked : []) if (validMarks.has(normalizeMark(mark))) userMarkedProposals.add(normalizeMark(mark));
    await chrome.storage.session.set({ currentAudit: { spec: currentSpec, scope: markScope, tabId: auditTabId } });
    await saveMarks();
    if (!criteria.length) {
      i = 0;
      $('export').hidden = true; $('export').disabled = true;
      $('review').hidden = true; $('findings').replaceChildren();
      $('prev').disabled = $('next').disabled = true;
      return say('Aucun finding.');
    }
    i = 0; $('review').hidden = false;
    $('export').hidden = false; $('export').disabled = false;
    say(`${spec.findings.length} finding(s), ${criteria.length} critère(s) — ${spec.url ?? ''}`);
    show();
}

$('save-audit').onclick = async () => {
  if (!currentSpec?.findings.length) return say('Aucun audit à sauvegarder.');
  const audit = { id: crypto.randomUUID(), savedAt: Date.now(), spec: currentSpec, user_marked_proposals: [...userMarkedProposals] };
  try {
    await storeAudit(chrome.storage.local, audit);
  } catch (err) {
    return say(`Sauvegarde impossible : ${err.message}`);
  }
  try {
    await refreshSavedAudits(audit.id);
  } catch (err) {
    return say(`Audit sauvegardé, liste indisponible : ${err.message}`);
  }
  say('Audit sauvegardé localement. Le jeton et les captures ne sont pas enregistrés.');
};
$('saved-audits').onchange = () => {
  $('restore-audit').disabled = $('delete-audit').disabled = !$('saved-audits').value;
};
$('restore-audit').onclick = async () => {
  const audit = (await savedAudits()).find((a) => a.id === $('saved-audits').value);
  if (!audit) return say('Sauvegarde introuvable.');
  try { await load(parseContract(JSON.stringify(audit.spec)), undefined, audit.user_marked_proposals ?? []); }
  catch (err) { say(`Sauvegarde invalide : ${err.message}`); }
};
$('delete-audit').onclick = async () => {
  const id = $('saved-audits').value;
  await chrome.storage.local.set({ savedAudits: (await savedAudits()).filter((a) => a.id !== id) });
  await refreshSavedAudits();
  say('Sauvegarde supprimée.');
};
refreshSavedAudits();
// Réouverture du panneau : l'audit de la session revient avec ses marques.
// L'onglet audité n'est repris que s'il existe encore, sinon load() prend l'onglet actif.
chrome.storage.session.get('currentAudit').then(async ({ currentAudit: a }) => {
  if (!a) return;
  const tab = a.tabId == null ? null : await chrome.tabs.get(a.tabId).catch(() => null);
  await load(a.spec, tab?.id, undefined, a.scope);
});

// Navigation clavier (flèches directionnelles)
document.addEventListener('keydown', (e) => {
  if (e.target.closest('input, select, textarea') || !criteria.length) return; // les flèches restent aux champs
  if (e.key === 'ArrowLeft' && i > 0) { i--; show(); }
  if (e.key === 'ArrowRight' && i < criteria.length - 1) { i++; show(); }
});

$('file').onchange = async (e) => {
  try {
    const spec = parseContract(await e.target.files[0].text());
    await load(spec, undefined, spec.user_marked_proposals); // un export relu garde ses marques
  }
  catch (err) { say(`Fichier invalide : ${err.message}`); }
};

$('server').value = localStorage.getItem('server') ?? '';
chrome.storage.session.get('token').then((v) => { $('token').value = v.token ?? ''; });
$('analyze').onclick = async () => {
  const tab = await targetTab();
  if (!tab?.url || !$('server').value) return say("URL du serveur et onglet http(s) requis.");
  localStorage.setItem('server', $('server').value);
  chrome.storage.session.set({ token: $('token').value });
  say('Analyse en cours…');
  try { await load(await analyzeUrl($('server').value, $('token').value, tab.url), tab.id); }
  catch (err) { say(`Analyse impossible : ${err.message}`); }
};
$('prev').onclick = () => { i = Math.max(0, i - 1); show(); };
$('next').onclick = () => { i = Math.min(criteria.length - 1, i + 1); show(); };
$('export').onclick = () => {
  if (!auditSpec) return;
  const payload = JSON.stringify({ ...auditSpec, user_marked_proposals: [...userMarkedProposals] }, null, 2);
  const url = URL.createObjectURL(new Blob([payload], { type: 'application/json' }));
  const link = h('a', { href: url, download: 'rgaa-audit.json' });
  link.click(); URL.revokeObjectURL(url);
};
