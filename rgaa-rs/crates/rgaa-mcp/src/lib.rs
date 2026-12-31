//! MCP facade for the local RGAA engine and the configured agency account API.

pub mod autorisation;
pub mod groups;
pub mod license;
pub mod registry;
pub mod secrets;
pub mod server;
pub mod tool_packs;
pub mod tools;

pub use license::{
    capture_license_outcome, denial_error_data, denial_error_data_for_tool, tool_license,
    upgrade_url_from_env, LicenseOutcome, ToolLicense, UPGRADE_URL_ENV,
};
pub use server::*;
pub use tool_packs::{ToolPack, TOOL_PACKS_ENV, resolve as resolve_tool_packs};
pub use tools::*;
