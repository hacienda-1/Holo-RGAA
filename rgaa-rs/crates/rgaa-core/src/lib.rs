pub mod audit_bundle;
pub mod audit_run;
pub mod audit_type;
pub mod autorisation;
pub mod catalog;
pub mod checkpoints;
pub mod citations;
pub mod completion;
pub mod criteria;
pub mod domain_observation;
pub mod eaa;
pub mod eaa_approbation;
pub mod echantillon;
pub mod engine_plan;
pub mod error;
pub mod evidence;
pub mod findings;
pub mod guided_observation;
pub mod methodologies;
pub mod na_detection;
pub mod native_mobile;
pub mod non_conformity;
pub mod parcours;
pub mod phash;
pub mod piece;
pub mod provenance;
pub mod provider;
pub mod qualified_id;
pub mod referentiel;
pub mod registry;
pub mod review_decision;
pub mod rgesn;
pub mod rgesn_donnees;
pub mod test_plan;
pub mod types;

pub use audit_bundle::*;
pub use audit_run::{
    AuditRun, AuditRunError, AuditRunLifecycle, AuditRunRecord, AuditRunSource,
    AUDIT_RUN_SCHEMA_VERSION,
};
pub use audit_type::AuditType;
pub use autorisation::{
    Accord, Accords, Action, Decision, ErreurAccords, MotifRefus, Role, COMPTE_TOUS,
};
pub use catalog::RgaaCatalog;
pub use checkpoints::*;
pub use citations::Citation;
pub use completion::{
    CompletionParams, LlmProvenance, ReasoningEffort, ResponseFormat, DEFAULT_MAX_TOKENS,
    DEFAULT_TEMPERATURE,
};
pub use criteria::{Criterion, RgaaCriteria};
pub use domain_observation::detail_sha256 as domain_observation_detail_sha256;
pub use domain_observation::sha256_hex;
pub use eaa::{
    EaaApplicabilityStatus, EaaCoverageStatus, EaaProfile, EaaRequirement,
    EaaRequirementClassification, EaaSource, EaaTechnicalOutcome,
};
pub use echantillon::{
    decider_echantillon, echantillon_retenu, empreinte_audit, DecisionEchantillon,
    EchantillonError, EchantillonRetenu, EtatEchantillon, PageProposee,
};
pub use engine_plan::{EnginePlan, EnginePlanEntry, PlanEngine};
pub use error::{Result, RgaaError};
pub use evidence::*;
pub use findings::*;
pub use guided_observation::{Answer, ObservationError, ObservationSource, TestObservation};
pub use methodologies::{
    Methodology, RgaaMethodologies, METHODOLOGIES_COMMIT, METHODOLOGIES_SHA256,
};
pub use native_mobile::{
    NativeAccessibilityTreeStatus, NativeEvidenceRef, NativeJourneyState, NativeMobileAction,
    NativeMobileAdapter, NativeMobileCapability, NativeMobileCollectionRequest,
    NativeMobileElement, NativeMobileEvent, NativeMobileObservation, NativeMobileObservationError,
    NativeMobilePlatform, NativeMobileScreen, NativeMobileSupport,
    NATIVE_MOBILE_OBSERVATION_SCHEMA_VERSION,
};
pub use non_conformity::{
    compare_non_conformities, impact_rank, propose_impact_for_criterion, propose_impact_for_kind,
    sort_non_conformities, ImpactReview, NonConformity, ProposedImpactKind, UserImpact,
};
pub use provenance::{
    is_verifiable_hash, Confidence, ConnectorAccess, ConnectorConsent, ConnectorProvenance,
    ConnectorWriteBatch, ConnectorWriteJournal, ObservationProvenance, ObservationStatus,
    ProvenanceError, MAX_CONNECTOR_WRITE_BATCH_SIZE,
};
pub use provider::{
    endpoint_host, is_agent_publisher_endpoint, provider, Inference, LlmCoverage, LlmMode,
    LlmSettings, ModeStatus, Provider, FORBIDDEN_AGENT_HOSTS, PROVIDERS,
};
pub use qualified_id::{QualifiedId, QualifiedIdError, KNOWN_REFERENTIALS};
pub use referentiel::{
    CritereReferentiel, ErreurReferentiel, FichierReferentiel, ReferentielCharge, ThemeReferentiel,
};
pub use registry::{
    ChromeProof, Engine, GapStatus, Mechanism, MechanismKind, MechanismRegistry, ObscuraGap,
    Outcome,
};
pub use review_decision::{BusinessImpact, Geste, ReviewDecision, ReviewSigningKey, ReviewTarget};
pub use rgesn::RgesnCatalog;
pub use rgesn_donnees::{
    BlocFiche, ErreurMapping, Exigence, Extrait, FamilleOfficielle, FicheCritere, MappingRgesn,
    NaturePreuve, NatureSeuil, ReferentielOfficiel, Seuil, SourceOfficielle,
};
pub use test_plan::{CoverageLevel, TestRoute, TestRoutePlan};
pub use types::{
    is_deterministic_source, is_site_level_criterion, pages_with_site_criteria,
    reduce_test_outcomes, AuditDomain, AuditResult, AutomatedVerdict, Classification,
    ConfigEvaluationResult, ConformityStatus, CrawlConfig, CriterionResult, CriterionStatus,
    DomainObservation, DomainObservationState, PageResult, ReviewEvent, ReviewQualification,
    TestOutcome, VerdictBasis, Violation, ViolationTarget, SITE_LEVEL_CRITERIA,
    SITE_LEVEL_NOT_EVALUATED, SITE_LEVEL_TOO_FEW_PAGES, SOURCE_CONTROLE_SEO, TRANSVERSE_PAGE_URL,
    TRANSVERSE_REFERENCE_SOURCE,
};
pub use types::{
    ApprovalState, ReviewDecision as CoreReviewDecision, ReviewOutcome,
    ReviewTarget as CoreReviewTarget,
};
