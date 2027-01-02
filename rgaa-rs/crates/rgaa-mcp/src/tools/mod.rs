pub mod analyze;
pub mod batch;
pub mod compte;
pub mod connector_context;
pub mod dossier;
pub mod eaa;
#[cfg(feature = "dev-explore")]
pub mod explore;
pub mod igt;
pub mod lint;
pub(crate) mod path_guard;
pub mod pieces;
pub mod remediate;
pub mod rgesn;
pub mod seo;
pub mod source_map;
pub mod verify_fix;
pub mod verify_replay;

pub use analyze::*;
pub use batch::{BatchRefInput, BatchRunInput};
pub use compte::*;
pub use connector_context::*;
pub use dossier::{
    DossierCreerInput, DossierDecisionInput, DossierEtapeInput, DossierListerInput,
    DossierRattacherInput, DossierRefInput,
};
pub use eaa::*;
#[cfg(feature = "dev-explore")]
pub use explore::*;
pub use igt::*;
pub use lint::*;
pub use pieces::*;
pub use remediate::*;
pub use rgesn::*;
pub use seo::{
    collecter_performance, AssetKind, AssetRecord, CollectPerformanceInput, EvaluateSeoInput,
    NoSeoImports, SeoImport, SeoImportProvider, SeoRunBinding, SeoSnapshotInput,
};
pub use source_map::*;
pub use verify_fix::*;
pub use verify_replay::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    InvalidInput,
    PolicyDenied,
    UnsupportedConfiguration,
    ExecutionFailed,
    IncompleteResult,
    EmptyResult,
}

impl ErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidInput => "INVALID_INPUT",
            Self::PolicyDenied => "POLICY_DENIED",
            Self::UnsupportedConfiguration => "UNSUPPORTED_CONFIGURATION",
            Self::ExecutionFailed => "EXECUTION_FAILED",
            Self::IncompleteResult => "INCOMPLETE_RESULT",
            Self::EmptyResult => "EMPTY_RESULT",
        }
    }
}
