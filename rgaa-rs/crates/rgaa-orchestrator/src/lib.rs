pub mod eaa_dossier;
pub mod eaa_journey;
pub mod eaa_pdf;
pub mod eaa_review_readiness;
pub mod eaa_service_info;
pub mod egress;
pub mod gabarits;
pub mod merge;
pub mod pipeline;
pub(crate) mod seo_content;
// shortcut: débranché de pipeline.rs par #1079 ; la PR de restauration (116zoo/restore-1079) le rebranche et retire cet allow.
#[allow(dead_code)]
pub(crate) mod seo_controles;
pub(crate) mod site_comparison;
pub(crate) mod sitemap_links;
pub mod transverse;

pub use merge::{merge_candidates, merge_results};
pub use pipeline::{
    aggregate_site_compliance, assemble_page_audit, assemble_site_audit, AuditEvent, AuditPhase,
    BatchObserver, Orchestrator,
};
pub use transverse::{
    apply_transverse_pages, detect_transverse_landmarks, exclusion_plan, normalized_subtree_hash,
    page_landmarks_from_contexts, transverse_page_from, LandmarkNode, LandmarkSubtree,
    PageLandmarks, PageTransverseContext, TransverseSignature, TRANSVERSE_PAGE_URL,
    TRANSVERSE_REFERENCE_SOURCE, TRANSVERSE_THRESHOLD,
};
