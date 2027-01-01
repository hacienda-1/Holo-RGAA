// REST API request/response types.
//
// Hand-written, unlike tools.d.ts: the axum handlers use plain serde
// derives with no schemars schema to generate from. Mirrors
// rgaa-rs/crates/rgaa-api/src/routes.rs — keep the two in step.

/**
 * `POST /audit` — unauthenticated, not licence-checked.
 * @deprecated Use `/v1/*`; the legacy audit routes bypass the licence gate.
 */
export interface AuditRequest {
  url: string;
}

/**
 * `POST /audit` and `GET /audit/{id}`.
 * @deprecated Legacy routes, not licence-checked; use `/v1/*`.
 */
export interface AuditResponse {
  audit_id: string;
  url: string;
  /** Overall conformance rate. Never read without `coverage_percent`. */
  taux_global: number;
  /**
   * Share of the catalog actually evaluated.
   *
   * A high `taux_global` over a low coverage is not a high score — it is a
   * small sample. The two are published together for that reason.
   */
  coverage_percent: number;
  etat_conformite: string;
  passed: number;
  failed: number;
  na: number;
}

/** `GET /criteria` — unauthenticated. Returns all 106. */
export interface CriteriaResponse {
  id: string;
  title: string;
  /** `Deterministe` | `IaAssiste` | `Manuel` | `PartiellementAutomatable` */
  classification: string;
}

/** `POST /v1/audit-bundles` */
export interface CreateBundleRequest {
  bundle: unknown; // rgaa_core::AuditBundle — schema version "1.0"
}

export interface BundleResponse {
  audit_id: string;
  schema_version: string;
  /** ISO 8601 */
  created_at: string;
}

/** Query string for `GET /v1/audit-bundles` */
export interface ListBundlesQuery {
  limit?: number;
  offset?: number;
}

export interface BundleSummary {
  audit_id: string;
  url: string;
  schema_version: string;
  status: string;
  created_at: string;
}

export interface ListBundlesResponse {
  bundles: BundleSummary[];
}

/** Query string for `GET /v1/findings`. `audit_id` is required. */
export interface ListFindingsQuery {
  audit_id: string;
  status?: string;
  severity?: string;
  rule?: string;
  limit?: number;
  offset?: number;
}

export interface FindingsResponse {
  findings: unknown[]; // rgaa_storage::FindingRow
}

/** `POST /v1/policy/evaluate` */
export interface PolicyEvaluateRequest {
  bundle: unknown; // rgaa_core::AuditBundle
  baseline_audit_id?: string | null;
}

export interface PolicyEvaluateResponse {
  passed: boolean;
  failures: unknown[]; // rgaa_remediation::PolicyFailure
  warnings: unknown[]; // rgaa_remediation::PolicyWarning
  counts: unknown; // rgaa_remediation::PolicyCounts
}

// Batch audits — mirrors rgaa-rs/crates/rgaa-api/src/batch.rs and campaign.rs.

/** How the pages were chosen; echoed on the results, never inferred. */
export interface BatchSamplingDeclaration {
  /** Must not be blank. */
  method: string;
  population_size?: number | null;
  note?: string | null;
}

/** A page left out on purpose. Never audited. */
export interface BatchExcludedPage {
  url: string;
  /** Must not be blank. */
  reason: string;
}

/**
 * `POST /v1/batches` — answers `202` with {@link CreateBatchResponse}.
 * Resending a `batch_id` still stored for the same account returns that
 * record's current state without restarting or extending it; once purged
 * after expiry, it can start a new batch. `400` with
 * `{ error }` when `urls` is empty, too long, has a duplicate, or a URL is not
 * an allowed audit target (malformed JSON: plain-text `400`; missing or
 * wrong-typed field: plain-text `422`); `403` when the caller is not
 * authorized for `compte_id`, or `404` when it is outside the caller's
 * organization. With client-account agreements configured, omit
 * `compte_id` and the batch is accepted but unreadable (`404`).
 */
export interface CreateBatchRequest {
  batch_id?: string | null;
  urls: string[];
  compte_id?: string | null;
  /** Overrides `config.audit_type` for every URL. */
  audit_type?: unknown | null; // rgaa_core::AuditType
  config?: unknown | null; // rgaa_core::CrawlConfig
  sampling?: BatchSamplingDeclaration | null;
  excluded_pages?: BatchExcludedPage[];
}

export type BatchState = "running" | "completed" | "failed";
export type UrlState = "pending" | "completed" | "failed" | "excluded";

export interface CreateBatchResponse {
  execution_mode: "fan_out";
  batch_id: string;
  state: BatchState;
  url_count: number;
  /** ISO 8601. Past it, reads answer `410`. */
  expires_at: string;
}

export interface UrlProgress {
  item_id: number;
  url: string;
  state: UrlState;
  /** Handle into `GET /v1/audits/{id}`. */
  audit_id: string | null;
  taux_global: number | null;
  cost?: { session_ms: number; model_calls: number };
  etat_conformite: string | null;
  error: string | null;
  /** Set only on `excluded` slots. */
  exclusion_reason?: string | null;
}

/**
 * `GET /v1/batches/{id}` — progress; poll this, not the results.
 * Optional query `?compte_id=`. `404` unknown or purged, `410` expired.
 */
export interface BatchStatusResponse {
  execution_mode: "fan_out";
  batch_id: string;
  compte_id: string | null;
  state: BatchState;
  created_at: string;
  expires_at: string;
  total: number;
  completed: number;
  failed: number;
  pending: number;
  excluded: number;
  /** Batch infrastructure failure, as opposed to one URL's audit error. */
  error: string | null;
  urls: UrlProgress[];
}

/**
 * `GET /v1/batches/{id}/results` — full aggregate. `409` until the batch is
 * `completed` (a `failed` one stays `409` until it expires). A `completed`
 * batch may still hold failed URLs: check `completion_status` and
 * `declaration_allowed` before using `taux_global_moyen`.
 * `GET /v1/batches/{id}/report` is an HTML coverage summary only.
 */
export interface BatchResultsResponse {
  execution_mode: "fan_out";
  batch_id: string;
  compte_id: string | null;
  created_at: string;
  expires_at: string;
  audited: number;
  taux_global_moyen_denominator: number;
  failed: number;
  /** `incomplete` as soon as any URL failed or is pending. */
  completion_status: "complete" | "incomplete";
  /** False unless `completion_status` is `complete`. */
  declaration_allowed: boolean;
  /** Audited share of the in-scope URLs (excluded pages not counted). */
  coverage_percent: number;
  pending: number;
  excluded: number;
  excluded_pages: BatchExcludedPage[];
  /** Same as `batch_id`. */
  campaign_id: string;
  /** 2: `grouped_findings` split per normalized `selector` (1: per rule only). */
  contract_version: number;
  sampling: BatchSamplingDeclaration | null;
  grouped_findings: unknown[]; // campaign::FindingGroup
  transverse_criteria: unknown[]; // campaign::TransverseCriterion
  domain_observations: unknown[]; // campaign::CampaignObservation
  untested_urls: string[];
  /** `null` when every URL failed: an average of nothing is not zero. */
  taux_global_moyen: number | null;
  error: string | null;
  urls: UrlProgress[];
  /** SHA-256 (hex) of the result content, without run identity (ids, dates, `audit_id`, `cost`) or `domain_observations`: same findings, same hash across reruns. */
  results_sha256: string;
}

/**
 * `/v1/*` requires `Authorization: Bearer <api-key>`, validated against
 * storage for the `audit:write` scope. Missing or unknown returns 401.
 *
 * Licensing (#87) is separate from that key: the *server* holds a licence
 * (`RGAA_LICENSE_KEY` or `rgaa licence activate`), and gated routes answer
 * with {@link LicenseHeaders} and {@link RateLimitHeaders}, or refuse with
 * 401 / 402 / 429 and a {@link LicenseErrorBody}. Clients send nothing extra.
 *
 * The legacy `POST /audit` and `GET /audit/{id}` routes are **not**
 * licence-checked and are deprecated; use `/v1/*`. They also have no
 * authentication, and the REST API sets `Access-Control-Allow-Origin: *` —
 * do not expose `rgaa-api` to a network you do not control.
 */
export type ApiKeyHeader = `Bearer ${string}`;

// ─── Licensing (#87) ────────────────────────────────────────────────────────
// Mirrors rgaa-rs/crates/rgaa-license (tiers.rs, gate.rs, error.rs).

/** Commercial tier. An installation without a licence runs as `"free"`. */
export type LicenseTier = "free" | "professional" | "team";

/** `X-License-Status`. `grace_exceeded` and `expired` run as `"free"`. */
export type LicenseStatus =
  | "unlicensed"
  | "valid"
  | "grace"
  | "expired"
  | "grace_exceeded"
  | "invalid";

/** A gated capability. */
export type LicenseFeature =
  | "static_lint"
  | "full_audit"
  | "remediation"
  | "igt"
  | "batch";

/**
 * Sent on every gated response, admitted or refused. Header names are
 * case-insensitive; they are listed in CORS `Access-Control-Expose-Headers`.
 */
export interface LicenseHeaders {
  "x-license-tier": LicenseTier;
  "x-license-status": LicenseStatus;
  /** Seconds of offline grace left. Only when status is `grace`. */
  "x-license-grace-remaining"?: string;
}

/**
 * Daily quota position. Present when the server enforces quotas (HTTP
 * servers do; local CLI and stdio do not). Values are decimal strings.
 */
export interface RateLimitHeaders {
  "x-ratelimit-limit": string;
  "x-ratelimit-remaining": string;
  /** Unix seconds of the next reset (00:00 UTC). */
  "x-ratelimit-reset": string;
  /** Seconds to wait. Only on 429 `quota_exceeded`. */
  "retry-after"?: string;
}

interface LicenseErrorBase {
  /** Human-readable, English. Old clients reading only `error` keep working. */
  error: string;
  /** Effective tier at the time of the refusal. */
  tier: LicenseTier;
  feature: LicenseFeature;
}

/** 401: a licence is installed but unusable (bad signature, malformed, not yet valid). */
export interface LicenseInvalidError extends LicenseErrorBase {
  code: "license_invalid";
}

/** 402: the licence expired, or the offline grace period ran out. */
export interface LicenseExpiredError extends LicenseErrorBase {
  code: "license_expired";
  upgrade_url?: string;
}

/** 402: the feature needs a higher tier. Waiting does not help: no `Retry-After`. */
export interface FeatureNotInTierError extends LicenseErrorBase {
  code: "feature_not_in_tier";
  required_tier: LicenseTier;
  upgrade_url?: string;
}

/** 429: the daily quota is used up. */
export interface QuotaExceededError extends LicenseErrorBase {
  code: "quota_exceeded";
  limit: number;
  remaining: number;
  /** ISO 8601, next 00:00 UTC. */
  reset_at: string;
  /** Seconds; same value as the `Retry-After` header. */
  retry_after: number;
}

/**
 * Body of a licence refusal (401 / 402 / 429). Discriminate on `code`.
 * The same object is the JSON-RPC `error.data` on the MCP transports.
 */
export type LicenseErrorBody =
  | LicenseInvalidError
  | LicenseExpiredError
  | FeatureNotInTierError
  | QuotaExceededError;

/** HTTP status for each licence error code. */
export interface LicenseErrorStatus {
  license_invalid: 401;
  license_expired: 402;
  feature_not_in_tier: 402;
  quota_exceeded: 429;
}
