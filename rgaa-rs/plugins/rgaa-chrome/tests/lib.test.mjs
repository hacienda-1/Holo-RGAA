import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { analyzeUrl, auditScope, byCriterion, markKey, normalizeMark, fromAnalyze, parseContract, persistedAudit, storeAudit } from '../lib.js';

const fixture = readFileSync(new URL('../../rgaa-consultant/tests/fixtures/visual/input.json', import.meta.url), 'utf8');

test('le contrat de la skill visual-remediation est accepté tel quel', () => {
  assert.equal(parseContract(fixture).findings.length, 4);
});

test('critères triés numériquement, findings regroupés', () => {
  const r = byCriterion([{ criterion_id: '1.10' }, { criterion_id: '1.2' }, { criterion_id: '1.2' }, {}]);
  assert.deepEqual(r.map(([c, f]) => [c, f.length]), [['1.2', 2], ['1.10', 1], ['non-mappe', 1]]);
});

test('contrat invalide refusé', () => {
  assert.throws(() => parseContract('{"findings":[{"id":"a"}]}'), /target/);
  assert.throws(() => parseContract('{"findings":[{"id":"a","target":"x","tier":"zzz"}]}'), /tier/);
  assert.throws(() => parseContract('{"findings":[{"id":"a","target":"x"},{"id":"a","target":"y"}]}'), /en double/);
  assert.throws(() => parseContract('{}'), /findings/);
});

const analyzed = { url: 'https://x.test', findings: [
  { id: 'a', status: 'fail', rule: 'image-alt', criterion_id: '1.1', target: 'img', description: 'Sans alt', remediation: 'Ajouter alt' },
  { id: 'b', status: 'needs_review', rule: 'r', target: 'p' },
  { id: 'c', status: 'pass', rule: 'r', target: 'h1' },
] };

test('analyze → contrat : échecs automatiques, à relire assistés, conformes écartés', () => {
  const spec = fromAnalyze({ structuredContent: analyzed });
  assert.deepEqual(spec.findings.map((f) => [f.id, f.tier]), [['a', 'automatique'], ['b', 'assiste']]);
  assert.equal(spec.findings[0].guidance, 'Ajouter alt');
  assert.doesNotThrow(() => parseContract(JSON.stringify(spec)));
  assert.throws(() => fromAnalyze({}), /findings/);
});

test('analyzeUrl envoie le jeton et propage les erreurs du serveur', async () => {
  let seen;
  const ok = async (u, init) => { seen = { u, init }; return { ok: true, json: async () => ({ result: { structuredContent: analyzed } }) }; };
  assert.equal((await analyzeUrl('http://s/', 'tok', 'https://x.test', ok)).findings.length, 2);
  assert.equal(seen.u, 'http://s/mcp');
  assert.equal(seen.init.headers.authorization, 'Bearer tok');
  assert.equal(JSON.parse(seen.init.body).params.arguments.url, 'https://x.test');
  await assert.rejects(analyzeUrl('http://s', '', 'u', async () => ({ ok: false, status: 401 })), /401/);
  await assert.rejects(analyzeUrl('http://s', '', 'u', async () => ({ ok: true, json: async () => ({ error: { message: 'boom' } }) })), /boom/);
});

test('contract_version : absent = 1, supérieure refusée ; tier du serveur prioritaire', () => {
  assert.doesNotThrow(() => parseContract('{"contract_version":1,"findings":[]}'));
  assert.throws(() => parseContract('{"contract_version":2,"findings":[]}'), /contract_version/);
  const spec = fromAnalyze({ findings: [{ id: 'a', status: 'fail', rule: 'r', target: 't', tier: 'assiste' }] });
  assert.equal(spec.findings[0].tier, 'assiste');
  assert.equal(spec.contract_version, 1);
});

test('la sauvegarde garde le contrat utile, sans secret URL ni champs hors contrat', () => {
  const saved = persistedAudit({
    contract_version: 1, url: 'https://user:password@example.test/path?token=secret#fragment',
    token: 'secret', screenshot: 'data:image/png;base64,secret',
    findings: [{ id: 'a', target: 'img', description: 'Sans alt', guidance: 'Ajouter alt', extra: 'secret' }],
  });
  assert.equal(saved.url, 'https://example.test/path');
  assert.equal('token' in saved, false);
  assert.equal('screenshot' in saved, false);
  assert.equal('extra' in saved.findings[0], false);
  assert.doesNotMatch(JSON.stringify(saved), /password|token=secret|data:image/);
});

test('une erreur quota de stockage laisse les sauvegardes existantes intactes', async () => {
  const existing = [{ id: 'existing' }];
  const storage = {
    get: async () => ({ savedAudits: existing }),
    set: async () => { throw new Error('QUOTA_BYTES quota exceeded'); },
  };
  await assert.rejects(storeAudit(storage, { id: 'new' }), /QUOTA_BYTES/);
  assert.deepEqual(existing, [{ id: 'existing' }]);
});

test('clé de marque sans collision, anciennes clés relues', () => {
  assert.equal(markKey('a-1', 0), 'a-1|0');
  assert.notEqual(markKey('a-1', 0), markKey('a', 10));
  assert.equal(normalizeMark('a-1-0'), 'a-1|0');
  assert.equal(normalizeMark('a-1|0'), 'a-1|0');
});

test('portée des marques : même audit = même clé, autre URL ou autre contrat = autre clé', async () => {
  const spec = { url: 'https://x.test/p', findings: [{ id: 'a', target: 'img', proposals: [{ label: 'l' }] }] };
  const scope = await auditScope(spec);
  assert.equal(await auditScope({ ...spec, user_marked_proposals: ['a|0'], token: 't' }), scope);
  assert.notEqual(await auditScope({ ...spec, url: 'https://x.test/q' }), scope);
  assert.notEqual(await auditScope({ ...spec, url: 'https://x.test/p?id=2' }), scope);
  assert.notEqual(await auditScope({ ...spec, url: 'https://x.test/p#/route' }), scope);
  assert.notEqual(await auditScope({ ...spec, findings: [{ id: 'b', target: 'img' }] }), scope);
});
