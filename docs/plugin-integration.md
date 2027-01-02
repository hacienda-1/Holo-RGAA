# Plugin integration guide

How a third-party client (Codex, an IDE extension, a CI job) drives the RGAA
backend. Everything here is checked against the source; where a capability
does not exist yet, this guide says so rather than describing it.

- **MCP tools** — the audit surface, over stdio or HTTP JSON-RPC.
- **REST API** — bundle storage, findings, policy evaluation.

Those are two different servers with two different auth stories. Read
[Authentication](#2-authentication) before wiring anything.

---

## 1. Setup

Build the binaries:

```bash
cd rgaa-rs
cargo build --release
```

| Binary | Crate | What it is |
|---|---|---|
| `rgaa-mcp` | `rgaa-mcp` | MCP server, **stdio** transport |
| `rgaa-mcp-http` | `rgaa-mcp-http` | MCP server, **HTTP JSON-RPC + SSE** |
| `rgaa-api` | `rgaa-api` | REST API |
| `rgaa-cli` | `rgaa-cli` | Local audit CLI |
| `rgaa` | `rgaa-tui` | Terminal UI |

### stdio transport

For a client that spawns the server as a child process, configure one server:

```json
{
  "mcpServers": {
    "rgaa-mcp": { "command": "rgaa-mcp", "args": [] }
  }
}
```

> Since #996 only `holo-agency` (plus the legacy `holo-prospection`) is listed in the
> install catalogues; the plugins below keep their sources but are no longer
> installable from the `holo-rgaa` marketplace.

In the Holo Claude Code marketplace, `rgaa-consultant` (plugin id
`rgaa-accessibility`) is the only plugin that declares this server.
`rgaa-compte` and `acces-accessibility` depend on it and do not declare their
own `.mcp.json`; installing either from this marketplace loads the shared
engine. This also installs `rgaa-accessibility`'s audit skills, a compromise
for reusing the existing base plugin instead of adding an engine-only package.
Configure `RGAA_COMPTE_BASE_URL` and `RGAA_COMPTE_API_KEY` for the `compte_*`
tools. Engine options `llm_api_key`, `license_key`, and `obscura_bin` are
configured on `rgaa-accessibility`; values previously stored for
`acces-accessibility` are not transferred automatically. The separate Codex
plugin has its own `.mcp.json` referenced by `.codex-plugin/plugin.json`; Claude
Code does not load that configuration. See the [official plugin dependency
documentation](https://code.claude.com/docs/en/plugins/dependencies).

### HTTP transport

```bash
rgaa-mcp-http --host 127.0.0.1 --port 3000 --cors-origin https://your-plugin.example

# Identical server, via the main CLI:
rgaa mcp-server --host 127.0.0.1 --port 3000 --cors-origin https://your-plugin.example
rgaa mcp-server --stdio   # same tools over stdin/stdout
```

| Flag | Env | Default |
|---|---|---|
| `--host` | `HOST` | `127.0.0.1` |
| `--port` | `PORT` | `3000` |
| `--cors-origin` | `RGAA_CORS_ORIGINS` (comma-separated) | *(none — see below)* |
| `--auth-token` | `RGAA_MCP_TOKEN` | *(none — see below)* |
| `--stdio` | — | off |

**Requests are authorized before a tool runs.** CORS alone was not enough:
it governs what a browser may *read*, not what the server will *run*. A
simple cross-origin `text/plain` POST triggers no preflight, so a page open
in the user's browser could reach `tools/call` and have `analyze` /
`audit_url` fetch attacker-chosen URLs — the page merely lost the response
(CWE-942). `POST /mcp` and `GET /mcp/events` therefore apply two checks
before dispatch:

1. **Origin.** A request carrying an `Origin` header — which is every
   cross-origin browser request — is refused with `403` unless that origin
   is on the `--cors-origin` allowlist. With no allowlist configured, every
   browser origin is refused: it fails closed.
2. **Bearer token.** When `--auth-token` / `RGAA_MCP_TOKEN` is set, every
   request must send `Authorization: Bearer <token>` or get `401`. A blank
   value counts as unset, so exporting the variable empty does not make
   `Bearer ` a valid credential. With no token configured, HTTP calls to
   `a11y.list_audits` and `a11y.get_audit_result` (including their legacy
   names) return `401` even on loopback.

Refusals come back as a JSON-RPC error envelope, so an RPC client can read
them with the parser it already has. `GET /health` stays open so a
supervisor can probe liveness without a credential.

A request with **no** `Origin` header (the CLI, curl, another service) is
not constrained by check 1 — CORS never constrained it either. The token is
what constrains it, so **set a token whenever `--host` is anything but a
loopback address**; the server refuses to start if you do not.

**Pass the token through `RGAA_MCP_TOKEN`, not `--auth-token`.** A command
line is world-readable on most systems — any local user can read it out of
`ps` or `/proc/<pid>/cmdline` — and it lands in shell history and in
process listings captured by monitoring agents. The flag exists for
symmetry with the other options and for throwaway local runs. For private
history, use a strong, unique token supplied through an owner-only secret
source (such as a restricted systemd `EnvironmentFile=`), and give it only
to trusted clients.

---

## 2. Authentication

`rgaa-mcp-http` (and `rgaa mcp-server`) accepts a shared bearer token via
`--auth-token` / `RGAA_MCP_TOKEN`, plus the Origin check described above —
see [HTTP transport](#http-transport). On loopback the token is required for
audit history reads. Starting on any other address without a non-blank token
exits with an error.

`rgaa-mcp` (stdio) has no authentication and needs none: it talks to the
process that spawned it.

Neither is a **licence** check, and the token is a single shared secret, not
a per-caller identity. Per-caller auth is not implemented.

### Licensing (#87)

The licence belongs to the **installation running the server**, not to the
caller: clients send nothing extra. Install it once on that machine:

Set `RGAA_LICENSE_PUBLIC_KEYS` to the trusted signing key before activation;
there is no built-in key yet.

```bash
export RGAA_LICENSE_PUBLIC_KEYS='k4.public.…'
rgaa licence activate <key>        # or: rgaa licence activate --file key.txt
rgaa licence status
```

or set `RGAA_LICENSE_KEY` (containers, CI; it overrides `license.toml`). The
key is a signed PASETO token verified offline against
`RGAA_LICENSE_PUBLIC_KEYS`. Without a licence the server runs as **Free**.
The grace baseline is set at activation and re-activating the same token does
not extend it. `RGAA_LICENSE_SERVER` only enables grace; this code does not
perform online revalidation.

| Tier | Features | Daily quota (HTTP servers) |
|---|---|---|
| Free | `static_lint` | 10 |
| Professional | + `full_audit`, `remediation`, `igt`, `batch` | 500 |
| Team | same as Professional | 5000 |

Quotas are counted per UTC day and enforced only by the HTTP servers
(`rgaa-api`, `rgaa-mcp-http`). Local CLI and stdio runs check the tier only.
Each URL in `POST /v1/batches` consumes one unit; the whole batch is refused
without consuming units if the remaining quota cannot cover every URL.
Units are consumed at admission and never refunded: if the server then fails
to record the batch (`500`), the units stay spent, so a client should retry a
`500` only if the remaining quota covers it. A `503` with code `usage_storage`
means the usage counter itself is unavailable and nothing was consumed.

`POST /v1/batches` is an independent `fan_out`, not a `site_campaign`. The
create, status, and results responses expose `execution_mode: "fan_out"`.
Results expose `audited` and `taux_global_moyen_denominator`; the average uses
that number of successful URL audits and is not a site conformity declaration.
The local CLI `analyze --urls-file` instead assembles one site-level audit.
The results also carry a versioned campaign contract (`campaign_id` = `batch_id`,
`contract_version`): the optional `sampling` declaration (`method`, `population_size`,
`note`) sent at creation, `excluded_pages` (`url` + mandatory `reason`, never audited
and out of the coverage denominator), `grouped_findings` (identical findings merged per rule and normalized
DOM `selector`, all source URLs kept; `contract_version` 2 since #1057, the grouping per `selector`
replaces the per-rule grouping of version 1, which stored campaigns keep reporting), `transverse_criteria` (decided once per site) and
`domain_observations` (account, asset, opaque `provenance`; never part of the RGAA
score). `results_sha256` is the SHA-256 of the result content (without batch id, dates, `audit_id` and `domain_observations`), so the same findings give the same hash across reruns. `declaration_allowed` is true only when `completion_status` is `complete`.

The MCP servers (stdio and HTTP) expose the same campaign as three tools, so an agent
never audits URL by URL (#1038): `audit.batch_run` (one call, returns the stable
`batch_id`; one licence unit per URL, `batch` feature), `audit.batch_status` and
`audit.batch_result`. They reuse `rgaa_api::batch` / `rgaa_api::campaign`, so the
responses are the REST ones. The campaign record is kept in the local audit database
(`~/.rgaa/audits.db`) for the same 24 hours as `POST /v1/batches` and survives a
restart; a campaign whose server died before it finished is reported `failed` with the
audited URLs kept and the rest listed as failed, never left `running`. A batch started
with `compte_id` is read only with that `compte_id` (and the account grant checked by
`rgaa-mcp-http`). `batch_result` is refused until the campaign is `completed`.
`audit.batch_compare` is not exposed: it needs history across campaigns, and campaigns
are kept 24 hours.

Every gated response carries `X-License-Tier`, `X-License-Status`
(`unlicensed`, `valid`, `grace`, `expired`, `grace_exceeded`, `invalid`),
`X-License-Grace-Remaining` (seconds, in `grace` only) and, where quotas
apply, `X-RateLimit-Limit`, `X-RateLimit-Remaining`, `X-RateLimit-Reset`
(Unix seconds). A refusal is `401` / `402` / `429` with this body, which is
also the JSON-RPC `error.data` on MCP (`-32002` licence required, `-32003`
quota exceeded):

```json
{
  "error": "`full_audit` requires the professional tier (current tier: free)",
  "code": "feature_not_in_tier",
  "tier": "free",
  "feature": "full_audit",
  "required_tier": "professional",
  "upgrade_url": "https://…"
}
```

`code` is one of `license_invalid` (401), `license_expired` (402),
`feature_not_in_tier` (402), `quota_exceeded` (429, adds `limit`,
`remaining`, `reset_at`, `retry_after` and a `Retry-After` header). Do not
retry a 402: waiting does not change a tier. Retry a 429 only after
`Retry-After`, and do not loop on a daily quota. TypeScript:
`LicenseErrorBody` in `@holo-rgaa/mcp-types`.

The **REST API** is split:

| Routes | Auth |
|---|---|
| `GET /health`, `GET /criteria` | none |
| `POST /audit`, `GET /audit/{id}` | **none**, no licence check (deprecated) |
| `/v1/*` | `Authorization: Bearer <api-key>`, plus the server's licence |

`/v1/*` keys are validated against storage for the `audit:write` scope; a
missing or unknown key returns `401`.

Note `POST /audit` is unauthenticated *and* the REST API sets
`Access-Control-Allow-Origin: *`. Do not expose `rgaa-api` to a network you
do not control.

---

## 3. MCP tools

49 canonical names are published. They are what `tools/list` returns; the
authoritative catalogue, with every input and output schema, is
[`types/schemas.json`](../types/schemas.json) (regenerated from the server by CI)
and the typed view of it is `types/src/tools.d.ts` (§6). Each tool's
description comes from the server, so this table keeps only the first sentence.

> **Alias dépréciés (#1035).** `tools/list` ne publie que les noms namespacés
> de la première colonne. Les noms historiques de la deuxième colonne restent
> appelables jusqu'au **2027-03-23**, date de leur retrait (90 jours de dépréciation,
> décision du 2026-12-23) ; la table alias → nom canonique est `groups::LEGACY_ALIASES`.
> Un appel par alias répond avec `Deprecation: true`,
> `Sunset: Tue, 23 Mar 2027 00:00:00 GMT`, `X-Rgaa-Tool-Replacement: <nom canonique>`,
> `result._meta.deprecation.use` et `result._meta.deprecation.sunset`.
> `compte_demander_validation` et `compte_proposer_recherche` n'ont pas de nom
> namespacé. `explore` n'est listé qu'avec la feature `dev-explore`.

| Tool | Purpose |
|---|---|
| `a11y.analyze` | Analyze a URL for RGAA accessibility findings. |
| `a11y.audit_url` | Run an RGAA audit on a URL using the orchestrator pipeline. |
| `a11y.get_audit_result` | Retrieve a previously run audit by the `audit_id` that `audit_url` returned with `stored: true`. |
| `a11y.igt` | [DEPRECATED] Use `analyze` with `config.igt_tools: ["keyboard"]` instead. |
| `a11y.lint_static` | Lint HTML, JSX/TSX or Vue source for accessibility defects without a browser: missing img alt, unlabelled form controls, nameless buttons and links. |
| `a11y.list_audits` | List audit summaries newest first. |
| `a11y.reaudit` | Compare a stored audit (`audit_id`) with the previous stored audit of the same URL, or with `reference_audit_id` when given. |
| `a11y.remediate` | Create approval-gated remediation guidance for accessibility issues. |
| `a11y.rgesn_audit` | Audit RGESN des 78 critères sur une URL publique ou depuis une capture JSON de fixture, avec rattachement facultatif à un audit_run. |
| `a11y.run_analysis_plugin` | Run one analysis plugin on a URL and return its Preuve values (measurements, artefacts, hashes). |
| `a11y.valider_echantillon` | Record the auditor's decision on the page sample proposed for a stored audit (`echantillon_propose` in `get_audit_result`): `decision: accepter` keeps the pr… |
| `a11y.verify_fix` | Re-verify corrected files against a reference audit bundle. |
| `a11y.verify_replay` | Verify one fix by replaying the reference state with Obscura: same final URL, viewport and typed actions, then axe-core re-run on the reached state. |
| `audit.batch_result` | Final aggregated result of a COMPLETED campaign: per-URL results, failures, `untested_urls`, `excluded_pages`, `coverage_percent`, `completion_status`, `decl… |
| `audit.batch_run` | Start a multi-page audit campaign in ONE call and return its stable `batch_id`; do not call `a11y.audit_url` page by page. |
| `audit.batch_status` | Progress of a campaign started by `audit.batch_run`: state (running, completed, failed), counts, and for every URL its own state, audit_id and error. |
| `catalog.search` | Search the versioned RGAA reference catalog. |
| `compte.ajouter_actif` | Add a URL, domain or repository asset to an account. |
| `compte.auditer_compte_client` | Auditer les groupes actifs d'un compte client. |
| `compte.brief_de_compte` | Assemble the deterministic Markdown account brief from the instance account record, structured current and previous observations, and caller references to op… |
| `compte.cartographier_compte_client` | Cartographier les actifs d'un compte client en lecture seule. |
| `compte.connecteur_connecter` | Demander le consentement OAuth en lecture seule d'un compte client, puis finaliser avec le state et le code de retour. |
| `compte.connecteur_importer` | Importer une période datée de Search Console ou GA4 en lecture seule et conserver sa provenance dans le compte. |
| `compte.connecteur_inspecter` | Inspecter une observation et sa provenance dans le compte propriétaire. |
| `compte.connecteur_lister` | Lister les connexions actives et les observations importées d'un compte client. |
| `compte.connecteur_revoquer` | Révoquer la connexion fournisseur d'un compte client. |
| `compte.creer_compte_client` | Create an account as a prospect. |
| `compte.get_compte_client` | Read one agency account, including its status and whether a mandate is recorded. |
| `compte.importer_comptes_clients` | Import up to 1000 accounts from a URL list or one-column CSV. |
| `compte.importer_piece` | Importer une pièce (PDF, document bureautique, image) du répertoire d'import dans un dossier de mission : type réel vérifié, taille limitée, exécutables et m… |
| `compte.list_comptes_clients` | List agency accounts with bounded pagination; includes status and follow-up end date. |
| `compte.opportunites_compte_client` | Lire les opportunités déterministes d'un compte client. |
| `compte.proposer_levier` | Propose adding, changing or removing a regulatory lever, with the consulted page and its date. |
| `compte.veille_ecarts` | Lire les écarts de veille d'un compte client. |
| `compte.verifier_catalogue` | Vérifie un brouillon de catalogue d'agence et sa provenance, passés en texte TOML : offres, prix absents et violations (source manquante, validation écrite). |
| `compte.verifier_rapport` | Vérifie l’empreinte canonique du rapport, la présence d’empreintes de preuves, le compte lié et la fraîcheur des versions des sources avant la revue humaine. |
| `compte_demander_validation` | Create a pending human validation request; this tool never decides, approves, signs or receives a token. |
| `compte_proposer_recherche` | Propose an Auto Research plan from a structured site description, with a deterministic cost estimate and the finalized 28-day period. |
| `depot.source_map` | Relocate browser findings to the template that produced them. |
| `dossier.changer_etape` | Set the dossier's current stage explicitly and append the before/after event; this does not assert that stage work is complete. |
| `dossier.creer` | Create a mission dossier (client, site, authorised scope) at the `cadrage` stage and return it with its `id`: the durable, resumable record that audits and h… |
| `dossier.journal` | Read a dossier to resume it: the dossier (current stage, versions), its audit snapshots and its full event journal, oldest first (creation, stage changes, sn… |
| `dossier.lister` | List mission dossiers, most recently updated first (limit clamped to 1..=200), to resume one after a restart. |
| `dossier.lister_pieces` | List the files provided to a dossier, every version, oldest first, with SHA-256, size, type, processing status and reason, provenance, description and… |
| `dossier.rattacher_audit` | Attach a stored audit (`audit_id`) to a dossier as a snapshot, so a re-audit is a second snapshot of the same dossier. |
| `eaa.get_profile` | Read the embedded EAA e-commerce profile and its sources. |
| `eaa.get_requirement` | Read one requirement, its registered review controls and technical crosswalk entry from the embedded EAA draft profile. |
| `seo.collect_performance` | Collect PageSpeed Insights (mobile and desktop: performance, SEO, accessibility audits) and CrUX field data (URL, then origin) for one public URL with the ag… |
| `seo.evaluate` | Evaluate every deterministic SEO/AEO/GEO/schema control on a frozen snapshot (captured pages, robots.txt, sitemaps, Search Console, GA4, CrUX, PageSpeed and… |
| `seo.list_controls` | Read the versioned reference list of deterministic SEO, AEO, GEO, structured-data and RGAA-crosswalk controls: stable ID, family, data source, nature (exigen… |
| `seo.snapshot_on_audit_run` | Freeze and deterministically evaluate a bounded SEO snapshot inside the shared global audit run. |

The 22 tools below are the older names, still callable until the sunset date above but absent from `tools/list`. Most are the canonical tool under its former name. `list_criteria`, `get_test_methodology` and `list_analysis_plugins` (also as `a11y.*`) are not in the published catalogue: they keep their former response shape, and `catalog.search` is their replacement. `compte_demander_validation` and `compte_proposer_recherche` have no other name.

| Legacy name | Canonical name |
|---|---|
| `analyze` | `a11y.analyze` |
| `audit_url` | `a11y.audit_url` |
| `compte_add_asset` | `compte.ajouter_actif` |
| `compte_brief` | `compte.brief_de_compte` |
| `compte_create` | `compte.creer_compte_client` |
| `compte_demander_validation` | `compte_demander_validation` |
| `compte_get` | `compte.get_compte_client` |
| `compte_import` | `compte.importer_comptes_clients` |
| `compte_list` | `compte.list_comptes_clients` |
| `compte_proposer_levier` | `compte.proposer_levier` |
| `compte_proposer_recherche` | `compte_proposer_recherche` |
| `get_audit_result` | `a11y.get_audit_result` |
| `get_test_methodology` | `a11y.get_test_methodology` |
| `igt` | `a11y.igt` |
| `lint_static` | `a11y.lint_static` |
| `list_analysis_plugins` | `a11y.list_analysis_plugins` |
| `list_audits` | `a11y.list_audits` |
| `list_criteria` | `a11y.list_criteria` |
| `remediate` | `a11y.remediate` |
| `run_analysis_plugin` | `a11y.run_analysis_plugin` |
| `source_map` | `depot.source_map` |
| `verify_fix` | `a11y.verify_fix` |

The Compte tools require an instance configured with `RGAA_COMPTE_BASE_URL`
and `RGAA_COMPTE_API_KEY`. Configure the optional `catalogue`, `leviers` and
`regles` file paths in the `rgaa-accessibility` plugin's `userConfig` (the
shared engine plugin required by `rgaa-compte`); `${user_config.KEY}`
substitution places them in the stdio server's `RGAA_COMPTE_CATALOGUE`,
`RGAA_COMPTE_LEVIERS` and `RGAA_COMPTE_REGLES` environment variables. Claude
Code documents this substitution for MCP server configs and environment
delivery to stdio processes in its [plugin manifest reference](https://code.claude.com/docs/en/plugins/manifest-reference#reference-a-saved-value).
If none of the three paths is configured, `compte.brief_de_compte` succeeds without
opportunities and states that no instance catalogue is configured; a partial
configuration is an error. Each file is size-bounded and must be a regular
non-symlink file. There is deliberately no tool to create a mandate
or end follow-up: these are human actions under R12/F-CPT-2.

`compte.brief_de_compte` verifies that every referenced asset belongs to the account
through `GET /v1/comptes/{id}/actifs`. The evidence fingerprints on opportunity
references are still supplied by the caller and are not verified against an
audit source; this limitation remains until F-ASN-3 (#622).

Two things clients get wrong:

1. **`a11y.audit_url` does not return per-criterion detail.** It returns a
   site-level summary plus the URLs it sampled. To answer "which criterion
   failed and why", call `a11y.analyze` on each URL in `sampled_page_urls`.
2. **`Manuel` and `PartiellementAutomatable` criteria both surface as
   `NeedsReview`.** There is no separate status for "needs a human" —
   `NeedsReview` *is* that queue.

### Calling a tool over HTTP

`POST /mcp`, JSON-RPC 2.0:

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "tools/call",
  "params": { "name": "catalog.search", "arguments": { "type_resultat": "criteres", "limit": 500 } }
}
```

Response:

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "content": [{ "type": "text", "text": "…" }],
    "structuredContent": { "total": 106, "items": [ … ] },
    "isError": false
  }
}
```

Read `structuredContent`. The `content` array carries the same value
serialized as text, for clients that only render text.

Other methods: `initialize`, `tools/list`, and the notifications
`notifications/initialized` / `notifications/cancelled` (which answer `204`
with no body).

### Progress events

`GET /mcp/events` is a Server-Sent Events stream. Each tool call emits
`tool_started` and `tool_completed`, both carrying `{ "event": …, "tool": … }`.
Keep-alive every 15s.

The stream is a broadcast of *all* activity on the server, not a
per-request channel: it carries no request id, so a client running
concurrent calls cannot attribute an event to one of them. Subscribe before
issuing the call you want to watch.

---

## 4. REST API

| Method | Path | Auth | Notes |
|---|---|---|---|
| `GET` | `/health` | — | Returns the string `OK` (not JSON) |
| `GET` | `/criteria` | — | The 106 criteria |
| `POST` | `/audit` | — | Run an audit |
| `GET` | `/audit/{id}` | — | Fetch one; `404` if unknown |
| `POST` | `/v1/audit-bundles` | Bearer | Upload a bundle |
| `GET` | `/v1/audit-bundles` | Bearer | List |
| `GET` | `/v1/audit-bundles/{id}` | Bearer | Fetch one; `404` if unknown |
| `DELETE` | `/v1/audit-bundles/{id}` | Bearer | `204`; `400` if the id is not a UUID |
| `GET` | `/v1/findings` | Bearer | List findings |
| `POST` | `/v1/policy/evaluate` | Bearer | Evaluate policy |
| `GET` | `/v1/audits` | Bearer | List audit results (`limit` ≤ 200, `offset`) |
| `POST` | `/v1/audits` | Bearer | Store an `AuditResult`; `400` if `audit_id` is not a UUID |
| `GET` | `/v1/audits/{id}` | Bearer | Fetch one; `404` if unknown |
| `POST` | `/v1/batches` | Bearer | Start a batch audit; `202`. Resending a `batch_id` returns the retained record's current state without restarting or extending it |
| `GET` | `/v1/batches/{id}` | Bearer | Progress (`total` / `completed` / `failed` / `pending` / `excluded`) |
| `GET` | `/v1/batches/{id}/results` | Bearer | Full aggregate; `409` until the batch is `completed` |
| `GET` | `/v1/batches/{id}/report` | Bearer | HTML coverage summary: coverage, declaration status, per-page outcome. No average, no findings: read `/results` for those |

`/audit` and `/audit/{id}` sit behind a concurrency limit with load
shedding and a timeout: under load they return `503` rather than queueing.
`/health` and `/criteria` deliberately sit outside that, so liveness stays
answerable while audits are being shed.

`POST /v1/batches` is licence-metered per URL. A batch reads `404` when unknown
or outside the caller's organization, and `410` once past `expires_at` while
the expired record is still stored. Resending an idempotency key returns that
record's current state without restarting or extending it, even while it is
expired. A later batch creation purges expired records; after that purge, the
same id can start a new batch.

Poll the status route; `results` answers `409` until `state` is `completed`,
and a `failed` batch answers `409` until it expires. A `completed` batch is
settled, not necessarily complete: URLs may have failed. `results` then
answers `200` with `completion_status: "incomplete"`,
`declaration_allowed: false` and a `taux_global_moyen` over the successful
URLs only. **Check `completion_status` and `declaration_allowed` before
using the average.**

When the server has client-account agreements configured, send `compte_id`
on creation: a batch created without one is accepted (and metered) but every
read of it answers `404`, even to its submitter.

Real-time progress: `GET /v1/batches/{id}/events` is a server-sent event
stream (`progress`, `url_completed`, `batch_completed`) that closes once the
batch settles; a new connection replays every URL already settled, so a
reconnect loses nothing. A tenant with a registered webhook also receives a
signed `batch.completed` POST (see [batch-webhooks.md](batch-webhooks.md)).
Polling the status route keeps working.

---

## 5. Error reference

### MCP tool errors

A tool failure comes back as a JSON-RPC `error`. The message is prefixed
with a stable code, and the same code is repeated in `error.data.code` —
**match on `data.code`, never on the message text.**

| `data.code` | JSON-RPC code | Meaning |
|---|---|---|
| `INVALID_INPUT` | `-32602` | Arguments rejected (bad URL, bad shape) |
| `UNSUPPORTED_CONFIGURATION` | `-32602` | Config the server will not run (e.g. unsupported schema version) |
| `EMPTY_RESULT` | `-32602` | The run produced nothing usable |
| `POLICY_DENIED` | `-32603` | Refused by policy |
| `EXECUTION_FAILED` | `-32603` | Browser, network, LLM, storage, rate limit, timeout |
| `INCOMPLETE_RESULT` | `-32603` | Ran, but the evidence is incomplete — **not a pass** |

`INCOMPLETE_RESULT` is the one to handle deliberately. An analysis that
returns incomplete with no errors is rejected rather than reported clean: a
partial audit read as a passing audit is the failure mode that matters here.

Error messages are redacted before leaving the server — values under keys
that look secret (`password`, `secret`, `token`, …) are stripped.

### Transport-level JSON-RPC errors

| Code | When |
|---|---|
| `-32700` | Body is not valid JSON |
| `-32601` | Unknown `method` |
| `-32602` | `params` missing or undeserializable; unknown tool name |
| `-32002` | Licence required: invalid, expired, or feature not in tier (`error.data` is a `LicenseErrorBody`) |
| `-32003` | Daily quota exceeded (`error.data.retry_after` in seconds) |

### REST status codes

| Status | When |
|---|---|
| `200` / `202` / `204` | Success (`202`: batch accepted) |
| `400` | Malformed path parameter (e.g. a non-UUID id), malformed JSON (plain text), or a batch body refused by validation (`{ "error": … }`) |
| `415` | JSON body sent without `Content-Type: application/json` |
| `422` | JSON body with a missing or wrong-typed field (plain text) |
| `401` | Missing or unrecognised bearer key on `/v1/*`, or `license_invalid` |
| `402` | `feature_not_in_tier` or `license_expired` — do not retry |
| `403` | Authenticated caller is not authorized for the requested client account |
| `404` | Unknown id |
| `409` | Batch results requested before the batch completed (or after it failed) |
| `410` | Batch past its `expires_at` |
| `429` | `quota_exceeded` — honour `Retry-After` |
| `500` | Storage or internal failure |
| `503` | Shed by the concurrency limiter, or timed out |

---

## 6. TypeScript types

`types/` holds the published package. The MCP tool types are **generated
from the server**, not written by hand:

```bash
cargo run -p rgaa-mcp --bin dump-tool-schemas > types/schemas.json
python3 scripts/generate-ts-types.py
```

Hand-written client types rot silently, and a wrong type is worse than a
wrong doc because it compiles. This repo has already had that failure: the
plugin docs described three tools for a six-tool server and named three
that no server has ever registered (#161).

`types/schemas.json` (the catalogue dumped from the server) and
`types/src/tools.d.ts` (generated from it, offline, by the stdlib-only
script) are **committed**. The `ts-types` CI job regenerates both from the
server and fails on any difference, so a PR that changes a tool schema must
commit the regenerated files. `release.yml` still regenerates from the binary
it publishes.

---

## 7. Worked example

`examples/codex-client/` is a runnable Node client that starts from nothing
and performs a real end-to-end tool call over HTTP. See its README.
