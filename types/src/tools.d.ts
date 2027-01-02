// GENERATED FILE — DO NOT EDIT.
//
// Produced by scripts/generate-ts-types.py from types/schemas.json, which is
// itself produced by:
//
//     cargo run -p rgaa-mcp --bin dump-tool-schemas > types/schemas.json
//
// Edit the Rust types and regenerate. CI fails if this file does not match
// what the server currently registers.

/** Every tool name the server registers. */
export type RgaaToolName =
  | "a11y.analyze"
  | "a11y.audit_url"
  | "a11y.get_audit_result"
  | "a11y.get_test_methodology"
  | "a11y.igt"
  | "a11y.lint_static"
  | "a11y.list_analysis_plugins"
  | "a11y.list_audits"
  | "a11y.list_criteria"
  | "a11y.reaudit"
  | "a11y.remediate"
  | "a11y.rgesn_audit"
  | "a11y.run_analysis_plugin"
  | "a11y.valider_echantillon"
  | "a11y.verify_fix"
  | "a11y.verify_replay"
  | "analyze"
  | "audit.batch_result"
  | "audit.batch_run"
  | "audit.batch_status"
  | "audit_url"
  | "catalog.search"
  | "compte.ajouter_actif"
  | "compte.auditer_compte_client"
  | "compte.brief_de_compte"
  | "compte.cartographier_compte_client"
  | "compte.connecteur_connecter"
  | "compte.connecteur_importer"
  | "compte.connecteur_inspecter"
  | "compte.connecteur_lister"
  | "compte.connecteur_revoquer"
  | "compte.creer_compte_client"
  | "compte.get_compte_client"
  | "compte.importer_comptes_clients"
  | "compte.importer_piece"
  | "compte.list_comptes_clients"
  | "compte.opportunites_compte_client"
  | "compte.proposer_levier"
  | "compte.veille_ecarts"
  | "compte.verifier_catalogue"
  | "compte.verifier_rapport"
  | "compte_add_asset"
  | "compte_brief"
  | "compte_create"
  | "compte_demander_validation"
  | "compte_get"
  | "compte_import"
  | "compte_list"
  | "compte_proposer_levier"
  | "compte_proposer_recherche"
  | "depot.source_map"
  | "dossier.changer_etape"
  | "dossier.creer"
  | "dossier.journal"
  | "dossier.lister"
  | "dossier.lister_pieces"
  | "dossier.rattacher_audit"
  | "eaa.get_profile"
  | "eaa.get_requirement"
  | "get_audit_result"
  | "get_test_methodology"
  | "igt"
  | "lint_static"
  | "list_analysis_plugins"
  | "list_audits"
  | "list_criteria"
  | "remediate"
  | "run_analysis_plugin"
  | "seo.collect_performance"
  | "seo.evaluate"
  | "seo.list_controls"
  | "seo.snapshot_on_audit_run"
  | "source_map"
  | "verify_fix";

export type AnalyzeConfigInput = {
  "profile"?: string;
  "viewport_width"?: number;
  "viewport_height"?: number;
  "selector"?: string | null;
  "pre_scan_actions"?: Array<PreScanActionInput>;
  "cookies"?: Array<CookieInput>;
  "screenshot"?: ScreenshotInput | null;
  /** Optional per-page duration limit in milliseconds; omitted values default to 30_000 ms during MCP-to-domain conversion. */
  "timeout_ms"?: number | null;
  "retry_limit"?: number | null;
  "advanced_rules"?: string | null;
  "igt_tools"?: Array<string> | null;
  "needs_review_policy"?: NeedsReviewPolicyInput | null;
};

export type PreScanActionInput = {
  "action": "click";
  "selector": string;
} | {
  "action": "fill";
  "selector": string;
  "value": string;
} | {
  "action": "wait_for";
  "selector": string;
  "state"?: WaitForState;
};

export type WaitForState = "visible" | "attached" | "hidden" | "detached";

export type CookieInput = {
  "name": string;
  "value": string;
  "domain": string;
  "path"?: string | null;
  "same_site"?: SameSiteInput | null;
  "secure"?: boolean | null;
  "http_only"?: boolean | null;
  "expires"?: number | null;
};

export type SameSiteInput = "strict" | "lax" | "none";

export type ScreenshotInput = {
  "format"?: ScreenshotFormat | null;
  "save_to"?: string | null;
  "save"?: boolean | null;
  "inline"?: boolean | null;
};

export type ScreenshotFormat = "png" | "jpeg";

export type NeedsReviewPolicyInput = "record" | "fail";

/**
 * Analyze a URL for RGAA accessibility findings. Returns detailed per-criterion findings with criterion_id, status (Pass/Fail/NeedsReview/NotTested/NotApplicable/Error), source (axe-core/gap-fix/agent/manual), evidence, and justification. Note: Both Manuel and PartiellementAutomatable criteria map to NeedsReview status — watch this single status for human-review items.
 */
export type A11y_AnalyzeArguments = {
  "url": string;
  "config"?: AnalyzeConfigInput;
  "viewport_width"?: number | null;
  "viewport_height"?: number | null;
};

/** Scope of an audit: 25, 50 or all 106 RGAA criteria. */
export type AuditType = "rapide" | "complementaire" | "complet";

export type CrawlConfigInput = {
  "max_pages"?: number;
  "max_depth"?: number;
  "respect_robots"?: boolean;
  "sample_mode"?: boolean;
  "audit_type"?: AuditType;
  "domains"?: Array<AuditDomain>;
  /** P-00 analysis plugins to run on every page (`list_analysis_plugins`); */
  /** their proofs are stored with the audit and never set a status. */
  "plugins"?: Array<string>;
};

export type AuditDomain = "a11y" | "seo" | "securite" | "delivrabilite" | "obsolescence" | "traceurs" | "assistants_ia" | "performance" | "rgesn" | "contenu";

/**
 * Run an RGAA audit on a URL using the orchestrator pipeline. `audit_type` selects the scope: rapide (25 criteria), complementaire (50) or complet (106, the default). `timeout_ms` sets the maximum duration for crawling and auditing (positive integer; default: 600000 ms / 10 minutes; maximum: 86400000 ms / 24 hours). Only in-scope criteria are evaluated — a rapide audit makes no LLM call for the other 81. Returns a summary (audit_id, audit_type, taux_global, etat_conformite), sampled_page_urls, and `stored`: when true the full result can be read back with `get_audit_result` using `audit_id`; when false, `storage_error` says why it was not saved. A rapide audit never yields a conformity declaration. IMPORTANT: This returns a summary only — for per-criterion details with evidence, use the `analyze` tool on URLs from sampled_page_urls.
 */
export type A11y_AuditUrlArguments = {
  "url": string;
  /** Scope of the audit; absent means the full 106-criterion audit. */
  "audit_type"?: AuditType;
  "config"?: CrawlConfigInput | null;
  /** Millisecond limit for the full crawl and site audit (default: 600_000; maximum: 86_400_000). This is separate from analyze's per-page `config.timeout_ms`, which defaults to 30_000 ms during MCP-to-domain conversion. */
  "timeout_ms"?: number | null;
  /** Compte client (UUID) auquel rattacher l'audit stocké. Obligatoire en mode identité */
  /** (`RGAA_ACCORDS_CLIENTS`) : sans lui, l'audit ne serait relisible par personne (#1167). */
  "compte_id"?: string | null;
};

/**
 * Retrieve a previously run audit by the `audit_id` that `audit_url` returned with `stored: true`. Returns the status of every criterion (`pages[].criteria`, plus `site_criteria` for the set-of-pages criteria), or null when no audit with that ID is stored. Evidence per criterion stays in `analyze`.
 */
export type A11y_GetAuditResultArguments = {
  "audit_id": string;
};

/**
 * Return the official RGAA test method for one test key (e.g. "1.2.3"): the numbered verification steps from RGAA/methodologies.json (DISIC/accessibilite.numerique.gouv.fr, pinned commit). Skills cite this instead of describing a method from memory. Returns `methodology: null` when the key is not an RGAA 4.1.2 test.
 */
export type A11y_GetTestMethodologyArguments = {
  "test": string;
};

export type GuidedTestInput = {
  "id": string;
  "version": number;
  "preconditions"?: Array<string>;
  "steps": Array<GuidedStepDto>;
  "criterion_mapping"?: Array<string>;
  "evidence_requirements"?: Array<string>;
};

export type GuidedStepDto = {
  "kind": "navigate";
  "url": string;
} | {
  "kind": "accessibility_tree";
} | {
  "kind": "press_key";
  "key": string;
} | {
  "kind": "click_ref";
  "reference": string;
} | {
  "kind": "fill_ref";
  "reference": string;
  "value": string;
} | {
  "kind": "screenshot";
} | {
  "kind": "assert_state";
  "expected": unknown;
};

/**
 * [DEPRECATED] Use `analyze` with `config.igt_tools: ["keyboard"]` instead. Run a bounded, reproducible intelligent guided accessibility test (keyboard navigation). Reports keyboard-trap after 5 consecutive tabs on the same element. Sets status: incomplete with terminated_reason: ExecutionError on CDP failures.
 */
export type A11y_IgtArguments = {
  "test": GuidedTestInput;
};

/** The reference framework a lint run reports against. */
export type Profile = "rgaa-4.1" | "wcag-2.1-aa" | "section-508";

/** One in-memory source file. */
export type LintSourceInput = {
  /** Path used to pick the dialect and to label findings. It does not have to */
  /** exist on disk, but its extension must be one the linter supports */
  /** (html, htm, jsx, tsx, js, ts, mjs, vue). Limited to 4096 UTF-8 bytes. */
  "path": string;
  /** The file's text. */
  "content": string;
};

/**
 * Lint HTML, JSX/TSX or Vue source for accessibility defects without a browser: missing img alt, unlabelled form controls, nameless buttons and links. Returns line/column, rule, severity and a fix hint per finding, against a selectable profile (rgaa-4.1, wcag-2.1-aa, section-508). Sub-millisecond per file, so it suits an edit loop — it is a first pass over source, NOT a conformance verdict: use `analyze` on a rendered page for that. Pass `source_files` to have the files read from disk and findings mapped onto their real paths.
 */
export type A11y_LintStaticArguments = {
  /** Reference framework to report against. Defaults to the profile in the */
  /** user's `lint-rules.toml`, or RGAA 4.1 when there is none. */
  "profile"?: Profile | null;
  /** Sources the caller already holds, e.g. an unsaved editor buffer. */
  /** Split the batch or source if it exceeds the diagnostic budget. */
  "sources"?: Array<LintSourceInput>;
  /** Paths to read from disk. Findings are then mapped onto these real paths, */
  /** so a fix can be applied without asking where the code lives. */
  "source_files"?: Array<string>;
  /** Override the `lint-rules.toml` location. The file must exist. */
  "config_path"?: string | null;
};

/**
 * List compiled analysis plugins with their versions, RGAA tests, required models and presence. Sidecars show their exact command and executable digest. Plugins produce proofs, never statuses.
 */
export type A11y_ListAnalysisPluginsArguments = Record<string, unknown>;

/**
 * List audit summaries newest first. limit is clamped to 1..=200 and offset to a non-negative value.
 */
export type A11y_ListAuditsArguments = {
  "limit"?: number;
  "offset"?: number;
};

/**
 * List all 106 RGAA criteria with their IDs, titles, and classifications.
 */
export type A11y_ListCriteriaArguments = Record<string, unknown>;

/**
 * Compare a stored audit (`audit_id`) with the previous stored audit of the same URL, or with `reference_audit_id` when given. Nothing is re-run: both audits are read from the audit history. Returns each finding as corrigée / toujours présente / régressée / nouvelle, counts per criterion and per page (site-wide elements under `transverses`), the matching rate, both conformity rates, and the reviewer decisions of the initial audit proposed for unchanged criteria (never applied). Fails with a clear message when either audit is not stored or no previous audit of that URL exists.
 */
export type A11y_ReauditArguments = {
  /** Le réaudit : un audit enregistré. */
  "audit_id": string;
  /** L'audit initial. Absent : l'audit enregistré juste avant `audit_id` sur la même URL. */
  "reference_audit_id"?: string | null;
};

export type RemediationIssueInput = {
  "id": string;
  "rule": string;
  "element_html": string;
  "page_url": string;
  "source_locations"?: Array<SourceLocationInput>;
  "summary": string;
  "remediation": string;
  "criteria"?: Array<string>;
  "framework"?: FrameworkInput | null;
};

export type SourceLocationInput = {
  "file": string;
  "line": number;
  "column"?: number | null;
};

export type FrameworkInput = "react" | "next" | "vue" | "angular";

/**
 * Create approval-gated remediation guidance for accessibility issues.
 */
export type A11y_RemediateArguments = {
  "issues": Array<RemediationIssueInput>;
};

/**
 * Audit RGESN des 78 critères sur une URL publique ou depuis une capture JSON de fixture, avec rattachement facultatif à un audit_run. La capture URL inclut réseau et preuve de page en un seul passage. Aucun score n'est calculé ; les critères incomplets restent à revoir.
 */
export type A11y_RgesnAuditArguments = {
  /** Capture réseau au format JSON pour rejouer un fixture localement. */
  "capture_json"?: string | null;
  /** URL publique à capturer automatiquement lorsqu'aucun fixture n'est fourni. */
  "asset_url"?: string | null;
  /** Run global auquel rattacher la capture et les observations RGESN. */
  "audit_run"?: unknown;
  /** Déclaration d'équipe YAML (`reponses` / `confirmations`), facultative. */
  "declaration_yaml"?: string | null;
  /** Évidence de configuration JSON (infra, CI/CD, DB) pour critères configuration. */
  "config_json"?: string | null;
  /** Date d'évaluation `AAAA-MM-JJ` (défaut : date du système). */
  "date"?: string | null;
  /** TOML de seuils du contrôle de performance (voir `seuils.toml`). Absent : « à revoir ». */
  "seuils_toml"?: string | null;
  /** Clé hexadécimale de signature des confirmations. Sans clé, aucune */
  /** confirmation n'établit de verdict. */
  "cle_signature_hex"?: string | null;
};

/**
 * Run one analysis plugin on a URL and return its Preuve values (measurements, artefacts, hashes). No status or verdict is returned: the orchestrator and a human reviewer decide (R-P1).
 */
export type A11y_RunAnalysisPluginArguments = {
  "url": string;
  "plugin": string;
  /** Absent or explicit `null` becomes `{}` so `PluginOptions` keeps its defaults. */
  "options"?: unknown;
};

/** What the auditor decides about the proposed page sample. */
export type DecisionEchantillonInput = "accepter" | "remplacer";

/**
 * Record the auditor's decision on the page sample proposed for a stored audit (`echantillon_propose` in `get_audit_result`): `decision: accepter` keeps the proposal; `decision: remplacer` replaces it with `urls` and requires a `justification`. The audit itself is never rewritten: the decision is appended to a separate log, tied to the audit_id and to the fingerprint of the audit read. Returns the sample now in force (`etat`: propose, valide, remplace or perime) and `urls_non_auditees`, the retained URLs this audit did not cover. Until a decision is recorded, the declaration states that the sample is not validated. Local storage only for now.
 */
export type A11y_ValiderEchantillonArguments = {
  /** Stored audit whose sample is decided (from `audit_url` with `stored: true`). */
  "audit_id": string;
  "decision": DecisionEchantillonInput;
  /** Replacement URLs (http or https), with `decision: remplacer` only. */
  "urls"?: Array<string>;
  /** Why the proposal is replaced; required with `decision: remplacer`. */
  "justification"?: string | null;
  /** Auditor name. */
  "auteur": string;
};

export type CorrectedFileInput = {
  /** Repository path of the corrected file, echoed back so the caller can */
  /** correlate outcomes; it is not read from disk. */
  "path": string;
  /** The page whose re-analysis proves or disproves this file's fix. */
  "url": string;
};

/**
 * Re-verify corrected files against a reference audit bundle. Re-runs the same analysis used by `analyze` on each corrected file's page and diffs the result against the reference with the shared baseline comparison, returning findings as fixed / remaining / new, plus `unverified` for pages that could not be re-analysed. Citations from the reference audit's criterion verdicts travel with each finding. Each page gets at most 30s.
 */
export type A11y_VerifyFixArguments = {
  /** The audit the fixes were written against, as an `AuditBundle` exactly */
  /** as `audit_url` / `get_audit_result` emit one. */
  /** */
  /** Taken as raw JSON and deserialised into `rgaa_core::AuditBundle` */
  /** rather than re-declared as an MCP-side struct: a hand-copied mirror of */
  /** the bundle would drift from the real schema the first time a field was */
  /** added, and silently drop it. */
  "reference_audit": unknown;
  /** The corrected files. Each names the page that must be re-analysed to */
  /** see whether the fix landed. */
  "files": Array<CorrectedFileInput>;
  /** Per-file budget, clamped to [`MAX_PER_FILE_TIMEOUT_MS`]. */
  "per_file_timeout_ms"?: number | null;
};

/**
 * Verify one fix by replaying the reference state with Obscura: same final URL, viewport and typed actions, then axe-core re-run on the reached state. Requires `audit_id` and its `account_id`; in HTTP identity mode the audit must be bound to that account and the caller needs a Lire grant on it. Returns `target` (fixed, persisting, needs_review, or unverified with its reason) and `new_findings` on the same page and state. Missing authentication secrets are requested before replay; supplied `secrets` and `fill_values` are used for this call only and never returned or persisted.
 */
export type A11y_VerifyReplayArguments = {
  /** Stored audit that owns this replay reference. */
  "audit_id": string;
  /** Client account bound to `audit_id`. */
  "account_id": string;
  /** Replayable reference without secrets (`ReplayReference`: `finding_id`, */
  /** `final_url`, `viewport`, `config`, `actions`, `test_id`, `target`, */
  /** `provenance`, `complete`). Actions use the `rgaa_explore` trace form. */
  "reference": unknown;
  /** The reference finding to verify (`rgaa_core::Finding`). */
  "reference_finding": unknown;
  /** Every finding of the same page in the reference audit, to report new defects. */
  "reference_findings"?: Array<unknown>;
  /** Values for `fill_ref` actions that require one, keyed by action reference. */
  /** Used for this replay only: never stored nor returned. */
  "fill_values"?: Record<string, string>;
  /** Secret values keyed by the slot names in `reference.required_secrets`. */
  /** Used only for this call; never logged or returned. */
  "secrets"?: Record<string, string>;
  /** The reviewer decided that a former `NeedsReview` is resolved. */
  "reviewer_resolved"?: boolean;
  /** Whole-replay budget, clamped to [`MAX_REPLAY_TIMEOUT_MS`]. */
  "timeout_ms"?: number | null;
};

/**
 * [DEPRECATED] Use a11y.analyze.
 */
export type AnalyzeArguments = {
  "url": string;
  "config"?: AnalyzeConfigInput;
  "viewport_width"?: number | null;
  "viewport_height"?: number | null;
};

/**
 * Final aggregated result of a COMPLETED campaign: per-URL results, failures, `untested_urls`, `excluded_pages`, `coverage_percent`, `completion_status`, `declaration_allowed`, the declared `sampling`, findings grouped across URLs (`grouped_findings`), site-wide criteria decided once (`transverse_criteria`) and cross-domain `domain_observations`. `taux_global_moyen` is an average over the audited URLs only: read it with `coverage_percent`, never alone. A conformity declaration is allowed only when `declaration_allowed` is true. A running or failed campaign is refused: read `audit.batch_status` instead.
 */
export type Audit_BatchResultArguments = {
  /** Identifiant rendu par `audit.batch_run`. */
  "batch_id": string;
  /** Le compte client du lot, s'il en a un : un lot lié à un compte ne se lit pas sans lui. */
  "compte_id"?: string | null;
};

/** Échantillonnage déclaré par l'appelant : comment les pages ont été choisies
et, si connue, la taille de la population dont elles sont tirées. */
export type SamplingDeclaration = {
  "method": string;
  "population_size"?: number | null;
  "note"?: string | null;
};

/** Page volontairement hors périmètre, avec la raison déclarée. */
export type ExcludedPage = {
  "url": string;
  "reason": string;
};

/** Cible et clé de signature du webhook de la campagne. */
export type BatchWebhookInput = {
  /** URL `https://` publique, sans identifiants (2048 octets au plus). */
  "url": string;
  /** Secret de signature, 1 à 256 octets. Jamais renvoyé ni journalisé ; effacé après l'envoi. */
  "secret": string;
};

/**
 * Start a multi-page audit campaign in ONE call and return its stable `batch_id`; do not call `a11y.audit_url` page by page. Pass `urls` (1 to 1000), optionally `compte_id`, `audit_type`, the `sampling` declaration (how the pages were chosen), `excluded_pages` (each with a reason) and a `webhook` (`url` + `secret`) to be notified with a signed POST when the campaign settles (the secret is never returned or logged). The audits run in the background and the campaign is stored, so it survives a restart for 24 hours. Poll `audit.batch_status`, then read `audit.batch_result`. Metered at one unit per URL.
 */
export type Audit_BatchRunArguments = {
  /** Pages à auditer (1 à 1000, sans doublon). Une seule invocation pour toute la campagne. */
  "urls": Array<string>;
  /** Compte client de la campagne. Obligatoire ensuite pour relire le lot. */
  "compte_id"?: string | null;
  /** Périmètre de chaque audit ; absent = audit complet (106 critères). */
  "audit_type"?: AuditType;
  "config"?: CrawlConfigInput | null;
  /** Comment les pages ont été choisies ; restituée telle quelle, jamais déduite. */
  "sampling"?: SamplingDeclaration | null;
  /** Pages volontairement hors périmètre, avec leur raison. Jamais auditées. */
  "excluded_pages"?: Array<ExcludedPage>;
  /** Webhook de fin de campagne, pour cette campagne seulement : POST signé (HMAC-SHA256, en-tête `x-rgaa-signature`) une fois le lot réglé. Absent = aucun envoi. */
  "webhook"?: BatchWebhookInput | null;
};

/**
 * Progress of a campaign started by `audit.batch_run`: state (running, completed, failed), counts, and for every URL its own state, audit_id and error. A failed URL stays listed with its error; excluded pages keep their declared reason. Pass `compte_id` when the batch was started with one.
 */
export type Audit_BatchStatusArguments = {
  /** Identifiant rendu par `audit.batch_run`. */
  "batch_id": string;
  /** Le compte client du lot, s'il en a un : un lot lié à un compte ne se lit pas sans lui. */
  "compte_id"?: string | null;
};

/**
 * [DEPRECATED] Use a11y.audit_url.
 */
export type AuditUrlArguments = {
  "url": string;
  /** Scope of the audit; absent means the full 106-criterion audit. */
  "audit_type"?: AuditType;
  "config"?: CrawlConfigInput | null;
  /** Millisecond limit for the full crawl and site audit (default: 600_000; maximum: 86_400_000). This is separate from analyze's per-page `config.timeout_ms`, which defaults to 30_000 ms during MCP-to-domain conversion. */
  "timeout_ms"?: number | null;
  /** Compte client (UUID) auquel rattacher l'audit stocké. Obligatoire en mode identité */
  /** (`RGAA_ACCORDS_CLIENTS`) : sans lui, l'audit ne serait relisible par personne (#1167). */
  "compte_id"?: string | null;
};

/**
 * Search the versioned RGAA reference catalog. Explicit filters: referentiel (rgaa), type_resultat (criteres, methodologies, moteurs), critere, moteur, version (4.1.2), limit and offset. Results are stable and include referentiel version.
 */
export type Catalog_SearchArguments = {
  /** Reference catalog (currently `rgaa`). */
  "referentiel"?: string;
  /** Optional result family: `criteres`, `methodologies`, or `moteurs`. */
  "type_resultat"?: string;
  /** Exact criterion ID or test key, depending on `type_resultat`. */
  "critere"?: string | null;
  /** Exact primary engine (`AxeCore`, `Deterministic`, `Holo`, `Human`) or plugin ID. */
  "moteur"?: string | null;
  /** Exact referential version. */
  "version"?: string | null;
  "limit"?: number | null;
  "offset"?: number | null;
};

/**
 * Add a URL, domain or repository asset to an account.
 */
export type Compte_AjouterActifArguments = {
  "compte_id": string;
  "type_actif": string;
  "valeur": string;
};

/**
 * Auditer les groupes actifs d'un compte client.
 */
export type Compte_AuditerCompteClientArguments = {
  "compte_id": string;
  "groupes"?: Array<string>;
};

export type BriefPassageInput = {
  "date": string;
  "constats": Array<BriefConstatInput>;
};

export type BriefConstatInput = {
  "actif": string;
  "sujet": string;
  "description": string;
  "empreinte_preuve"?: string | null;
};

/** Référence à une règle, un actif et des preuves d’un bundle vérifié. */
export type BriefOpportunityReference = {
  /** Identifiant du bundle d’audit validé par l’API Compte. */
  "audit_id": string;
  /** Identifiant exact d’une règle du catalogue de l’instance. */
  "regle_id": string;
  /** Valeur d’un actif déjà rattaché au compte Compte. */
  "actif": string;
  /** Empreintes SHA-256 présentes dans le bundle référencé. */
  "preuves": Array<string>;
};

export type BriefFormat = "markdown" | "html" | "pdf";

/**
 * Assemble the deterministic Markdown account brief from the instance account record, structured current and previous observations, and caller references to opportunity rules, assets and evidence hashes. Opportunities, offers and validated prices are resolved from the instance catalogue; caller-supplied offer, price and validation fields are rejected. With a catalogue the brief also proposes packages priced from validated catalogue prices only. `format` selects markdown (default), html or pdf (tagged PDF, base64); html and pdf carry the agency brand from RGAA_COMPTE_MARQUE, validated like the reports (4.5:1 contrast).
 */
export type Compte_BriefDeCompteArguments = {
  "compte_id": string;
  "actifs": Array<string>;
  "passage_courant": BriefPassageInput;
  "passage_precedent"?: BriefPassageInput | null;
  "opportunites": Array<BriefOpportunityReference>;
  "date": string;
  /** `markdown` (défaut), `html` ou `pdf` (PDF balisé encodé en base64). `html` et `pdf` */
  /** portent la marque de l'agence (`RGAA_COMPTE_MARQUE`, même profil que les rapports). */
  "format"?: BriefFormat;
};

/**
 * Cartographier les actifs d'un compte client en lecture seule.
 */
export type Compte_CartographierCompteClientArguments = {
  "compte_id": string;
};

/**
 * Demander le consentement OAuth en lecture seule d'un compte client, puis finaliser avec le state et le code de retour.
 */
export type Compte_ConnecteurConnecterArguments = {
  "compte_id": string;
  "fournisseur": string;
  "signataire": string;
  "reference_document": string;
  "date_autorisation": string;
  "etat"?: string | null;
  "code"?: string | null;
};

/**
 * Importer une période datée de Search Console ou GA4 en lecture seule et conserver sa provenance dans le compte.
 */
export type Compte_ConnecteurImporterArguments = {
  "compte_id": string;
  "fournisseur": string;
  "identifiant_externe": string;
  "debut": string;
  "fin": string;
  "dimensions": Array<string>;
  "mesures"?: Array<string> | null;
};

/**
 * Inspecter une observation et sa provenance dans le compte propriétaire.
 */
export type Compte_ConnecteurInspecterArguments = {
  "compte_id": string;
  "observation_id": string;
};

/**
 * Lister les connexions actives et les observations importées d'un compte client.
 */
export type Compte_ConnecteurListerArguments = {
  "compte_id": string;
};

/**
 * Révoquer la connexion fournisseur d'un compte client.
 */
export type Compte_ConnecteurRevoquerArguments = {
  "compte_id": string;
  "fournisseur": string;
};

/**
 * Create an account as a prospect. Conversion to client remains a human action.
 */
export type Compte_CreerCompteClientArguments = {
  "nom": string;
};

/**
 * Read one agency account, including its status and whether a mandate is recorded.
 */
export type Compte_GetCompteClientArguments = {
  "id": string;
};

/**
 * Import up to 1000 accounts from a URL list or one-column CSV.
 */
export type Compte_ImporterComptesClientsArguments = {
  "urls"?: Array<string> | null;
  "csv"?: string | null;
};

/**
 * Importer une pièce (PDF, document bureautique, image) du répertoire d'import dans un dossier de mission : type réel vérifié, taille limitée, exécutables et macros refusés, empreinte SHA-256, doublon détecté, nouvelle version sans écraser la précédente. La pièce reste une référence non analysée tant qu'aucun contrôle n'a tourné et ne compte jamais comme vérifiée à l'import.
 */
export type Compte_ImporterPieceArguments = {
  /** Identifiant du dossier de mission qui reçoit la pièce. */
  "dossier_id": string;
  /** Chemin du fichier, sous le répertoire d'import configuré. */
  "chemin": string;
  /** Description donnée par l'auditeur (facultative). */
  "description"?: string | null;
};

/**
 * List agency accounts with bounded pagination; includes status and follow-up end date.
 */
export type Compte_ListComptesClientsArguments = {
  "limit"?: number | null;
  "offset"?: number | null;
};

/**
 * Lire les opportunités déterministes d'un compte client.
 */
export type Compte_OpportunitesCompteClientArguments = {
  "compte_id": string;
};

export type LevierOperation = "ajout" | "modification" | "retrait";

export type LevierContenuInput = {
  "texte": string;
  "etat": string;
  /** Date du texte, au format AAAA-MM-JJ. */
  "date": string;
  "source": string;
  "source_phrase"?: string | null;
};

/**
 * Propose adding, changing or removing a regulatory lever, with the consulted page and its date. The proposal stays pending: it never changes the published registry until a human reviewer approves it outside MCP with `rgaa leviers approve`.
 */
export type Compte_ProposerLevierArguments = {
  "operation": LevierOperation;
  "levier_id": string;
  /** Obligatoire pour un ajout ou une modification, interdit pour un retrait. */
  "contenu"?: LevierContenuInput | null;
  /** Page consultée qui motive la proposition. */
  "source_url": string;
  /** Date de consultation de cette page, au format AAAA-MM-JJ. */
  "consulte_le": string;
};

/**
 * Lire les écarts de veille d'un compte client.
 */
export type Compte_VeilleEcartsArguments = {
  "compte_id": string;
};

/**
 * Vérifie un brouillon de catalogue d'agence et sa provenance, passés en texte TOML : offres, prix absents et violations (source manquante, validation écrite). Lecture seule : ne valide aucune offre.
 */
export type Compte_VerifierCatalogueArguments = {
  /** Contenu de `catalogue.toml` (le texte, pas un chemin). */
  "catalogue_toml": string;
  /** Contenu de `catalogue.provenance.toml`. */
  "provenance_toml": string;
};

/**
 * Vérifie l’empreinte canonique du rapport, la présence d’empreintes de preuves, le compte lié et la fraîcheur des versions des sources avant la revue humaine.
 */
export type Compte_VerifierRapportArguments = {
  "rapport": string;
  "empreinte_attendue": string;
  "compte_id": string;
  "opportunites"?: Array<BriefOpportunityReference>;
};

/**
 * [DEPRECATED] Use compte.ajouter_actif.
 */
export type CompteAddAssetArguments = {
  "compte_id": string;
  "type_actif": string;
  "valeur": string;
};

/**
 * [DEPRECATED] Use compte.brief_de_compte.
 */
export type CompteBriefArguments = {
  "compte_id": string;
  "actifs": Array<string>;
  "passage_courant": BriefPassageInput;
  "passage_precedent"?: BriefPassageInput | null;
  "opportunites": Array<BriefOpportunityReference>;
  "date": string;
  /** `markdown` (défaut), `html` ou `pdf` (PDF balisé encodé en base64). `html` et `pdf` */
  /** portent la marque de l'agence (`RGAA_COMPTE_MARQUE`, même profil que les rapports). */
  "format"?: BriefFormat;
};

/**
 * [DEPRECATED] Use compte.creer_compte_client.
 */
export type CompteCreateArguments = {
  "nom": string;
};

/**
 * Create a pending human validation request; this tool never decides, approves, signs or receives a token.
 */
export type CompteDemanderValidationArguments = {
  "compte_id": string;
  "cible": string;
  "audit_id": string;
  "opportunites"?: Array<BriefOpportunityReference>;
  "rapport": string;
  "empreinte_attendue": string;
  "motif": string;
};

/**
 * [DEPRECATED] Use compte.get_compte_client.
 */
export type CompteGetArguments = {
  "id": string;
};

/**
 * [DEPRECATED] Use compte.importer_comptes_clients.
 */
export type CompteImportArguments = {
  "urls"?: Array<string> | null;
  "csv"?: string | null;
};

/**
 * [DEPRECATED] Use compte.list_comptes_clients.
 */
export type CompteListArguments = {
  "limit"?: number | null;
  "offset"?: number | null;
};

/**
 * [DEPRECATED] Use compte.proposer_levier.
 */
export type CompteProposerLevierArguments = {
  "operation": LevierOperation;
  "levier_id": string;
  /** Obligatoire pour un ajout ou une modification, interdit pour un retrait. */
  "contenu"?: LevierContenuInput | null;
  /** Page consultée qui motive la proposition. */
  "source_url": string;
  /** Date de consultation de cette page, au format AAAA-MM-JJ. */
  "consulte_le": string;
};

/**
 * Propose an Auto Research plan from a structured site description, with a deterministic cost estimate and the finalized 28-day period. Unknown fields (price, status, validation) are rejected; this tool never approves a plan and the proposal is not persisted until the storage contract lands. A human reviewer approves it outside MCP.
 */
export type CompteProposerRechercheArguments = {
  "compte_id": string;
  "description": string;
  "marche": string;
  "langue": string;
  "concurrents"?: Array<string>;
  "seeds"?: Array<string>;
  /** Pages à auditer, bornées pour éviter un plan démesuré. */
  "pages": number;
  /** Requêtes à collecter, bornées de la même façon. */
  "requetes": number;
};

/** One source file sent with the request instead of read from `source_root`. */
export type InlineSourceFile = {
  /** Relative path with `/` separators (no `..`). Never read from disk; it is */
  /** only reported back as `source_location.file`. */
  "path": string;
  "content": string;
  /** Framework of the file. Guessed from the extension of `path` when absent. */
  "framework"?: SourceFlavorDto | null;
};

export type SourceFlavorDto = "react_jsx" | "vue_sfc" | "angular" | "html";

export type SourceMapFindingInput = {
  "id": string;
  /** CSS selector of the offending node, as reported by the browser. */
  "selector"?: string | null;
  /** `outerHTML` of the offending node. Far more useful than the selector: */
  /** the selector is often purely structural (`div > p:nth-child(3)`) and */
  /** carries no literal to search for. */
  "html"?: string | null;
};

/**
 * Relocate browser findings to the template that produced them. Takes a source_root directory, inline source_files ({path, content, framework?}, e.g. unsaved buffers; either or both) and findings carrying a CSS selector and/or the element's outerHTML, and returns a source_location (file, line, column, snippet) per mapped finding. Matching is a best-effort literal search — the browser reports the rendered DOM while the repository holds templates, so there is no exact inverse. Supports React JSX, Vue SFC, Angular and vanilla HTML. Findings that stay ambiguous are returned in `unmappable` with a reason instead of a guessed location; always check `confidence` and `matched_on` before editing.
 */
export type Depot_SourceMapArguments = {
  /** Root directory of the project sources. The scan never leaves it. */
  /** Optional when `source_files` is given. */
  "source_root"?: string | null;
  /** Sources supplied inline, e.g. an unsaved editor buffer. Used next to */
  /** `source_root`, where a file with the same `path` replaces the one on disk. */
  "source_files"?: Array<InlineSourceFile>;
  "findings": Array<SourceMapFindingInput>;
};

/**
 * Set the dossier's current workflow stage explicitly and append the before/after event to its journal. This records the chosen stage; it does not check or assert that the stage's work is complete. `etape` uses one of the snake_case EtapeDossier values. Local storage only for now.
 */
export type Dossier_ChangerEtapeArguments = {
  "dossier_id": string;
  /** Une valeur de l’énumération `EtapeDossier` en snake_case : cadrage, pieces_et_perimetre, echantillon, collecte_automatique, tests_guides, revue_humaine, remediation, re_audit, revue_finale, export, publication. */
  "etape": string;
};

/**
 * Create a mission dossier (client, site, authorised scope) at the `cadrage` stage and return it with its `id`: the durable, resumable record that audits and human decisions are attached to. `referentiel_version` defaults to RGAA 4.1.2; `declared_actor` is free text declared by the caller, never an authenticated identity. Local storage only for now.
 */
export type Dossier_CreerArguments = {
  /** Entité cliente. */
  "client": string;
  /** Site ou service audité. */
  "site": string;
  /** Périmètre que le client a autorisé. */
  "perimetre": string;
  /** Défaut : `RGAA 4.1.2`. */
  "referentiel_version"?: string | null;
  /** Version du moteur. Défaut : la version de ce serveur MCP. */
  "moteur_version"?: string | null;
  /** Qui crée le dossier, tel que l'appelant le déclare (texte libre, non authentifié). */
  "declared_actor"?: string | null;
};

/**
 * Read a dossier to resume it: the dossier (current stage, versions), its audit snapshots and its full event journal, oldest first (creation, stage changes, snapshots linked, decisions with actor, reason and evidence). Local storage only for now.
 */
export type Dossier_JournalArguments = {
  "dossier_id": string;
};

/**
 * List mission dossiers, most recently updated first (limit clamped to 1..=200), to resume one after a restart. Local storage only for now.
 */
export type Dossier_ListerArguments = {
  /** Borné à 1..=200. Les dossiers modifiés le plus récemment d'abord. */
  "limit"?: number;
};

/**
 * List the files provided to a dossier, every version, oldest first, with SHA-256, size, type, processing status and reason, provenance, description and the piece replaced, never the file content. A piece not analysed is never counted as verified. An unknown dossier is refused. Local storage only for now.
 */
export type Dossier_ListerPiecesArguments = {
  "dossier_id": string;
};

/**
 * Attach a stored audit (`audit_id`) to a dossier as a snapshot, so a re-audit is a second snapshot of the same dossier. The audit itself is referenced, never copied or rewritten; attaching it twice changes nothing. An unknown dossier or audit is refused. Returns the dossier's snapshots. Local storage only for now.
 */
export type Dossier_RattacherAuditArguments = {
  "dossier_id": string;
  /** Audit déjà stocké (`audit_id` renvoyé par `audit_url` avec `stored: true`). */
  "audit_id": string;
  /** D'où vient l'audit. Défaut : `mcp`. */
  "source"?: string | null;
};

/**
 * Read the embedded EAA e-commerce profile and its sources. The profile is a technical draft and records no operator applicability, conformity or presumption.
 */
export type Eaa_GetProfileArguments = Record<string, unknown>;

/**
 * Read one requirement, its registered review controls and technical crosswalk entry from the embedded EAA draft profile. This read-only tool makes no operator applicability or conformity decision.
 */
export type Eaa_GetRequirementArguments = {
  /** Qualified ID from the embedded EAA profile, for example `eaa:annex-i-iii-c`. */
  "requirement_id": string;
};

/**
 * [DEPRECATED] Use a11y.get_audit_result.
 */
export type GetAuditResultArguments = {
  "audit_id": string;
};

/**
 * [DEPRECATED] Use a11y.get_test_methodology.
 */
export type GetTestMethodologyArguments = {
  "test": string;
};

/**
 * [DEPRECATED] Use a11y.igt.
 */
export type IgtArguments = {
  "test": GuidedTestInput;
};

/**
 * [DEPRECATED] Use a11y.lint_static.
 */
export type LintStaticArguments = {
  /** Reference framework to report against. Defaults to the profile in the */
  /** user's `lint-rules.toml`, or RGAA 4.1 when there is none. */
  "profile"?: Profile | null;
  /** Sources the caller already holds, e.g. an unsaved editor buffer. */
  /** Split the batch or source if it exceeds the diagnostic budget. */
  "sources"?: Array<LintSourceInput>;
  /** Paths to read from disk. Findings are then mapped onto these real paths, */
  /** so a fix can be applied without asking where the code lives. */
  "source_files"?: Array<string>;
  /** Override the `lint-rules.toml` location. The file must exist. */
  "config_path"?: string | null;
};

/**
 * [DEPRECATED] Use a11y.list_analysis_plugins.
 */
export type ListAnalysisPluginsArguments = Record<string, unknown>;

/**
 * [DEPRECATED] Use a11y.list_audits.
 */
export type ListAuditsArguments = {
  "limit"?: number;
  "offset"?: number;
};

/**
 * [DEPRECATED] Use a11y.list_criteria.
 */
export type ListCriteriaArguments = Record<string, unknown>;

/**
 * [DEPRECATED] Use a11y.remediate.
 */
export type RemediateArguments = {
  "issues": Array<RemediationIssueInput>;
};

/**
 * [DEPRECATED] Use a11y.run_analysis_plugin.
 */
export type RunAnalysisPluginArguments = {
  "url": string;
  "plugin": string;
  /** Absent or explicit `null` becomes `{}` so `PluginOptions` keeps its defaults. */
  "options"?: unknown;
};

/**
 * Collect PageSpeed Insights (mobile and desktop: performance, SEO, accessibility audits) and CrUX field data (URL, then origin) for one public URL with the agency Google API key, and return the `psi`, `crux` and `crux_absents` snapshot sections to merge before `seo.evaluate`. Reads no client data.
 */
export type Seo_CollectPerformanceArguments = {
  /** URL publique http(s) mesurée par PageSpeed Insights et CrUX. */
  "url": string;
};

/**
 * Evaluate every deterministic SEO/AEO/GEO/schema control on a frozen snapshot (captured pages, robots.txt, sitemaps, Search Console, GA4, CrUX, PageSpeed and Trends exports). Pure and replayable: the same snapshot yields the same report and SHA-256. Verdicts are conforme, non_conforme, a_revoir, rien_a_signaler, non_evalue or non_applicable; only an exigence can be non_conforme; no aggregated score. Search queries only appear as SHA-256 fingerprints.
 */
export type Seo_EvaluateArguments = {
  /** Instantané figé : `date`, `site`, `pages`, `robots_txt`, `sitemaps`, `gsc`, */
  /** `ga4`, `crux`, `psi`, `trends`, `seuils`. Voir `docs/seo/instantane.md`. */
  "snapshot": unknown;
  /** Ne garder que ces familles (`tech`, `onpage`, `schema`, `aeo`, `geo`, `gsc`…). */
  "familles"?: Array<string>;
  /** Ne garder que les résultats `non_conforme`, `a_revoir` ou `non_evalue`. */
  "ecarts_seulement"?: boolean;
};

/**
 * Read the versioned reference list of deterministic SEO, AEO, GEO, structured-data and RGAA-crosswalk controls: stable ID, family, data source, nature (exigence, recommandation or repere) and which engine evaluates it.
 */
export type Seo_ListControlsArguments = Record<string, unknown>;

/**
 * Freeze and deterministically evaluate a bounded SEO snapshot inside the shared global audit run. SEO observations are separate from RGAA findings and compliance rates; absent Search Console, GA4, PSI, CrUX and Matomo inputs remain explicit.
 */
export type Seo_SnapshotOnAuditRunArguments = {
  "snapshot": unknown;
  /** Collection provenance, such as `local_fixture`, `psi_crux` or `authorized_import`. */
  "source": string;
  /** Period represented by imported provider data; use an explicit value for each snapshot. */
  "period": string;
  /** Global run identifiers and binding from the shared audit-run contract. */
  "run_id": string;
  "organization_id": string;
  "account_id": string;
  "asset_id": string;
};

/**
 * [DEPRECATED] Use depot.source_map.
 */
export type SourceMapArguments = {
  /** Root directory of the project sources. The scan never leaves it. */
  /** Optional when `source_files` is given. */
  "source_root"?: string | null;
  /** Sources supplied inline, e.g. an unsaved editor buffer. Used next to */
  /** `source_root`, where a file with the same `path` replaces the one on disk. */
  "source_files"?: Array<InlineSourceFile>;
  "findings": Array<SourceMapFindingInput>;
};

/**
 * [DEPRECATED] Use a11y.verify_fix.
 */
export type VerifyFixArguments = {
  /** The audit the fixes were written against, as an `AuditBundle` exactly */
  /** as `audit_url` / `get_audit_result` emit one. */
  /** */
  /** Taken as raw JSON and deserialised into `rgaa_core::AuditBundle` */
  /** rather than re-declared as an MCP-side struct: a hand-copied mirror of */
  /** the bundle would drift from the real schema the first time a field was */
  /** added, and silently drop it. */
  "reference_audit": unknown;
  /** The corrected files. Each names the page that must be re-analysed to */
  /** see whether the fix landed. */
  "files": Array<CorrectedFileInput>;
  /** Per-file budget, clamped to [`MAX_PER_FILE_TIMEOUT_MS`]. */
  "per_file_timeout_ms"?: number | null;
};

/** Maps a tool name to its argument type. */
export interface RgaaToolArguments {
  "a11y.analyze": A11y_AnalyzeArguments;
  "a11y.audit_url": A11y_AuditUrlArguments;
  "a11y.get_audit_result": A11y_GetAuditResultArguments;
  "a11y.get_test_methodology": A11y_GetTestMethodologyArguments;
  "a11y.igt": A11y_IgtArguments;
  "a11y.lint_static": A11y_LintStaticArguments;
  "a11y.list_analysis_plugins": A11y_ListAnalysisPluginsArguments;
  "a11y.list_audits": A11y_ListAuditsArguments;
  "a11y.list_criteria": A11y_ListCriteriaArguments;
  "a11y.reaudit": A11y_ReauditArguments;
  "a11y.remediate": A11y_RemediateArguments;
  "a11y.rgesn_audit": A11y_RgesnAuditArguments;
  "a11y.run_analysis_plugin": A11y_RunAnalysisPluginArguments;
  "a11y.valider_echantillon": A11y_ValiderEchantillonArguments;
  "a11y.verify_fix": A11y_VerifyFixArguments;
  "a11y.verify_replay": A11y_VerifyReplayArguments;
  "analyze": AnalyzeArguments;
  "audit.batch_result": Audit_BatchResultArguments;
  "audit.batch_run": Audit_BatchRunArguments;
  "audit.batch_status": Audit_BatchStatusArguments;
  "audit_url": AuditUrlArguments;
  "catalog.search": Catalog_SearchArguments;
  "compte.ajouter_actif": Compte_AjouterActifArguments;
  "compte.auditer_compte_client": Compte_AuditerCompteClientArguments;
  "compte.brief_de_compte": Compte_BriefDeCompteArguments;
  "compte.cartographier_compte_client": Compte_CartographierCompteClientArguments;
  "compte.connecteur_connecter": Compte_ConnecteurConnecterArguments;
  "compte.connecteur_importer": Compte_ConnecteurImporterArguments;
  "compte.connecteur_inspecter": Compte_ConnecteurInspecterArguments;
  "compte.connecteur_lister": Compte_ConnecteurListerArguments;
  "compte.connecteur_revoquer": Compte_ConnecteurRevoquerArguments;
  "compte.creer_compte_client": Compte_CreerCompteClientArguments;
  "compte.get_compte_client": Compte_GetCompteClientArguments;
  "compte.importer_comptes_clients": Compte_ImporterComptesClientsArguments;
  "compte.importer_piece": Compte_ImporterPieceArguments;
  "compte.list_comptes_clients": Compte_ListComptesClientsArguments;
  "compte.opportunites_compte_client": Compte_OpportunitesCompteClientArguments;
  "compte.proposer_levier": Compte_ProposerLevierArguments;
  "compte.veille_ecarts": Compte_VeilleEcartsArguments;
  "compte.verifier_catalogue": Compte_VerifierCatalogueArguments;
  "compte.verifier_rapport": Compte_VerifierRapportArguments;
  "compte_add_asset": CompteAddAssetArguments;
  "compte_brief": CompteBriefArguments;
  "compte_create": CompteCreateArguments;
  "compte_demander_validation": CompteDemanderValidationArguments;
  "compte_get": CompteGetArguments;
  "compte_import": CompteImportArguments;
  "compte_list": CompteListArguments;
  "compte_proposer_levier": CompteProposerLevierArguments;
  "compte_proposer_recherche": CompteProposerRechercheArguments;
  "depot.source_map": Depot_SourceMapArguments;
  "dossier.changer_etape": Dossier_ChangerEtapeArguments;
  "dossier.creer": Dossier_CreerArguments;
  "dossier.journal": Dossier_JournalArguments;
  "dossier.lister": Dossier_ListerArguments;
  "dossier.lister_pieces": Dossier_ListerPiecesArguments;
  "dossier.rattacher_audit": Dossier_RattacherAuditArguments;
  "eaa.get_profile": Eaa_GetProfileArguments;
  "eaa.get_requirement": Eaa_GetRequirementArguments;
  "get_audit_result": GetAuditResultArguments;
  "get_test_methodology": GetTestMethodologyArguments;
  "igt": IgtArguments;
  "lint_static": LintStaticArguments;
  "list_analysis_plugins": ListAnalysisPluginsArguments;
  "list_audits": ListAuditsArguments;
  "list_criteria": ListCriteriaArguments;
  "remediate": RemediateArguments;
  "run_analysis_plugin": RunAnalysisPluginArguments;
  "seo.collect_performance": Seo_CollectPerformanceArguments;
  "seo.evaluate": Seo_EvaluateArguments;
  "seo.list_controls": Seo_ListControlsArguments;
  "seo.snapshot_on_audit_run": Seo_SnapshotOnAuditRunArguments;
  "source_map": SourceMapArguments;
  "verify_fix": VerifyFixArguments;
}
