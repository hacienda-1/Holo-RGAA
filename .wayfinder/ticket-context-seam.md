# Ticket: Context Seam for Audit Enrichment

## Question

Add a `rgaa.context/v1` schema + loader (mirroring Analyza's `pulse_context.rs`) to attach competitor scores, platform quirks, browser version context to audits — strictly versioned, typed rejection on mismatch, non-fatal.

**Interface to design:**
```rust
// rgaa-core/src/context_seam.rs (new file)
pub const RGAA_CONTEXT_SCHEMA: &str = "rgaa.context/v1";

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ContextStatus {
    Loaded(Context),
    Rejected { path: String, reason: String, expected_schema: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Context {
    pub schema: String,  // always "rgaa.context/v1"
    pub url: String,
    pub competitor_scores: Vec<CompetitorScore>,
    pub platform_quirks: Vec<PlatformQuirk>,
    pub browser_versions: Vec<BrowserVersion>,
    pub generated_at: Option<String>,
    pub caveats: Vec<String>,
}

pub fn load(path: &str) -> ContextStatus { ... }
```

**Integration point:** `CrawlConfig.context_path: Option<String>` → `Orchestrator::run_batch` → attached to `AuditResult.context: Option<ContextStatus>`

**Decision required:** What fields in `Context`? Start minimal (competitor_scores only) and graduate fog patches. Deletion test: if removed, do callers lose enrichment context silently?

## Notes

- Source: `analyza/crates/core/src/budget/pulse_context.rs:1-172` (exact pattern: `PULSE_SNAPSHOT_SCHEMA`, `RawSnapshotV1`, `load()` with typed rejection)
- ~200 LOC, pure Rust, no deps
- Skills: `codebase-design` (seam at config → orchestrator → result), `m06-error-handling` (typed rejection), `m09-domain` (domain types for Context)
- Blocking: `CrawlConfig` in `rgaa-core` needs `context_path` field

## Type of ticket

`prototype` — stub schema + loader + one integration test