// Contrat partagé avec la skill visual-remediation : voir
// ../rgaa-consultant/skills/visual-remediation/CONTRACT.md (version 1).

export const CONTRACT_VERSION = 1;

export const TIERS = {
  automatique: 'Verdict automatique : la machine a tranché, la remédiation est à appliquer.',
  assiste: 'À relire (review) : proposition de la machine, jamais conclue « conforme » sans revue humaine.',
  irreductible: 'Contrôle humain : rien à prévisualiser de façon fiable, suivre le test guidé.',
};

// Réponse de l'outil `analyze` de rgaa-mcp-http → contrat. Les échecs déterministes sont
// `automatique`, les « à relire » sont `assiste`. Le serveur ne rend pas encore de propositions
// structurées : son texte `remediation` devient `guidance`, et les propositions viennent du
// fichier produit par la skill visual-remediation.
export function fromAnalyze(resp) {
  const r = resp?.structuredContent ?? resp;
  if (!Array.isArray(r?.findings)) throw new Error('réponse analyze sans "findings"');
  const tierOf = { fail: 'automatique', needs_review: 'assiste' };
  return {
    contract_version: CONTRACT_VERSION,
    url: r.url,
    findings: r.findings.filter((f) => f.status in tierOf).map((f) => ({
      id: f.id, criterion_id: f.criterion_id ?? undefined, target: f.target,
      description: f.description ?? f.rule, tier: f.tier ?? tierOf[f.status], // tier du catalogue si le serveur le fournit
      guidance: f.remediation ?? undefined, proposals: [],
    })),
  };
}

export async function analyzeUrl(base, token, url, fetchImpl = fetch) {
  const res = await fetchImpl(`${base.replace(/\/$/, '')}/mcp`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', ...(token && { authorization: `Bearer ${token}` }) },
    body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'analyze', arguments: { url } } }),
  });
  if (!res.ok) throw new Error(`serveur : HTTP ${res.status}`);
  const body = await res.json();
  if (body.error) throw new Error(`serveur : ${body.error.message}`);
  return fromAnalyze(body.result);
}

export function parseContract(text) {
  const spec = JSON.parse(text);
  if ((spec.contract_version ?? 1) > CONTRACT_VERSION) throw new Error(`contract_version ${spec.contract_version} non pris en charge (max ${CONTRACT_VERSION})`);
  if (!Array.isArray(spec.findings)) throw new Error('"findings" est requis');
  const ids = new Set();
  for (const f of spec.findings) {
    if (!f.id || !f.target) throw new Error(`finding invalide (id et target requis) : ${JSON.stringify(f).slice(0, 80)}`);
    if (ids.has(f.id)) throw new Error(`id de finding en double : ${f.id}`);
    ids.add(f.id);
    if (f.tier && !(f.tier in TIERS)) throw new Error(`tier inconnu : ${f.tier}`);
  }
  return spec;
}

// Seuls les champs du contrat sont conservés ; les secrets de transport et les captures restent hors stockage.
export function persistedAudit(spec) {
  let url;
  try {
    const parsed = new URL(spec.url);
    parsed.username = '';
    parsed.password = '';
    parsed.search = '';
    parsed.hash = '';
    url = parsed.href;
  } catch { url = undefined; }
  return {
    contract_version: CONTRACT_VERSION,
    ...(url && { url }),
    findings: spec.findings.map((f) => ({
      id: f.id, criterion_id: f.criterion_id, target: f.target,
      description: f.description, tier: f.tier, guidance: f.guidance,
      proposals: (f.proposals ?? []).map((p) => ({
        label: p.label, css: p.css, html: p.html, attributes: p.attributes,
        rationale: p.rationale, needs_human_review: p.needs_human_review,
      })),
    })),
  };
}

// Clé d'une proposition marquée : `|` ne collisionne pas avec un id de finding contenant `-`.
// Les anciennes clés `id-n` (sauvegardes et exports antérieurs) sont relues.
export const markKey = (id, n) => `${id}|${n}`;
export const normalizeMark = (m) => (String(m).includes('|') ? String(m) : String(m).replace(/-(\d+)$/, '|$1'));

// Portée des marques de session : URL complète (requête et fragment compris) + contrat chargé.
export async function auditScope(spec) {
  const bytes = new TextEncoder().encode(JSON.stringify({ ...persistedAudit(spec), url: spec.url }));
  const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
  return `marks:${[...hash].map((b) => b.toString(16).padStart(2, '0')).join('')}`;
}

export async function storeAudit(storage, audit) {
  const audits = (await storage.get('savedAudits')).savedAudits ?? [];
  const next = [audit, ...audits].slice(0, 20);
  await storage.set({ savedAudits: next });
  return next;
}

// Critères dans l'ordre numérique (1.1 < 1.10 < 2.1), chacun avec ses findings.
export function byCriterion(findings) {
  const m = new Map();
  for (const f of findings) {
    const c = f.criterion_id ?? 'non-mappe';
    m.set(c, [...(m.get(c) ?? []), f]);
  }
  const key = (c) => !/^\d/.test(c) ? '\uffff' : c.split('.').map((n) => String(Number(n) || 0).padStart(4, '0')).join('.');
  return [...m].sort(([a], [b]) => key(a).localeCompare(key(b)));
}

// Exécutée DANS la page (executeScript la sérialise) : doit rester autonome.
// p = null → surligne l'existant en rouge ; sinon applique la proposition en vert.
// Tout est annulable : la page n'est jamais modifiée durablement.
export function preview(sel, p) {
  window.__rgaaPreview?.revert();
  if (Array.isArray(sel)) sel = sel[sel.length - 1];
  let el;
  try { el = document.querySelector(sel); } catch { return { ok: false, error: 'sélecteur invalide' }; }
  if (!el) return { ok: false, error: 'cible introuvable dans la page' };
  const attributes = Object.entries(p?.attributes ?? {});
  // Garde locale : executeScript sérialise cette fonction sans ses imports.
  const blockedAttributeTargets = new Set([
    'applet', 'animate', 'base', 'embed', 'foreignobject', 'frame', 'frameset',
    'iframe', 'link', 'meta', 'object', 'portal', 'script', 'set', 'template',
  ]);
  const tag = el.localName.toLowerCase();
  const isFrameTitleOnly = (tag === 'iframe' || tag === 'frame') &&
    attributes.every(([name]) => name.toLowerCase() === 'title');
  if (attributes.length && blockedAttributeTargets.has(tag) && !isFrameTitleOnly) {
    return { ok: false, error: 'attributs refusés sur une cible de contenu actif' };
  }
  const undo = [];
  const revert = () => { undo.reverse().forEach((f) => f()); delete window.__rgaaPreview; };
  // Même règle que pour le html : une proposition est une donnée, jamais du code.
  const unsafe = (k, v) => {
    // Le parseur URL ignore aussi les contrôles C0 et les espaces en bordure.
    const url = String(v).replace(/[\t\n\r]/g, '').trim()
      .replace(/^[\u0000-\u0020]+|[\u0000-\u0020]+$/g, '');
    return /^on/i.test(k) || /^srcdoc$/i.test(k) || (/^(href|src|action|formaction|xlink:href)$/i.test(k) && (/^javascript:/i.test(url) || (/^(href|xlink:href)$/i.test(k) && /^data:/i.test(url))));
  };
  try {
    if (p?.css) {
      const s = document.createElement('style');
      s.textContent = p.css;
      document.head.append(s);
      undo.push(() => s.remove());
    }
    for (const [k, v] of attributes) {
      if (unsafe(k, v)) { revert(); return { ok: false, error: `attribut refusé : ${k}` }; }
      const old = el.getAttribute(k);
      v === null ? el.removeAttribute(k) : el.setAttribute(k, String(v));
      undo.push(() => (old === null ? el.removeAttribute(k) : el.setAttribute(k, old)));
    }
    let shown = el;
    if (p?.html) {
      const t = document.createElement('template');
      t.innerHTML = p.html.trim();
      // Une proposition est une donnée, jamais du code : on retire scripts, gestionnaires on* et URL javascript:.
      t.content.querySelectorAll('script,iframe,object,embed').forEach((n) => n.remove());
      for (const n of t.content.querySelectorAll('*')) {
        for (const a of [...n.attributes]) {
          if (unsafe(a.name, a.value)) n.removeAttribute(a.name);
        }
      }
      const r = t.content.firstElementChild;
      if (!r) { revert(); return { ok: false, error: 'html de la proposition vide' }; }
      const nodes = [...t.content.childNodes]; // tout le fragment, comme capture.mjs
      el.replaceWith(...nodes);
      undo.push(() => { nodes[0].replaceWith(el); nodes.slice(1).forEach((n) => n.remove()); });
      shown = r;
    }
    const oldStyle = shown.getAttribute('style');
    undo.push(() => {
      shown.style.removeProperty('outline');
      shown.style.removeProperty('outline-offset');
      // removeProperty laisse `style=""` ; on rend l'attribut tel qu'il était (absent ou valeur d'origine).
      if (oldStyle === null) { if (!shown.getAttribute('style')) shown.removeAttribute('style'); }
      else shown.setAttribute('style', oldStyle);
    });
    shown.style.setProperty('outline', `4px solid ${p ? '#006b2d' : '#c00000'}`, 'important');
    shown.style.setProperty('outline-offset', '2px', 'important');
    shown.scrollIntoView({ block: 'center' });
    window.__rgaaPreview = { revert };
    return { ok: true };
  } catch (e) {
    revert();
    return { ok: false, error: `aperçu impossible (${e.message})` };
  }
}

export function clearPreview() {
  window.__rgaaPreview?.revert();
  return { ok: true };
}
