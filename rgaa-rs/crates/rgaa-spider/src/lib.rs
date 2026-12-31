//! Spider crawler integration for RGAA.
//!
//! Provides a Rig `Tool` that crawls a website and returns discovered
//! pages as `PageSummary` structs for LLM-based page selection.

mod egress;
pub mod error;
pub mod inventory;
pub mod spider_tool;
pub mod types;

pub use egress::{
    download_public_bytes_accounting, download_public_pdf, download_public_pdf_accounting,
    download_public_pdf_with_limit, download_public_source, forbidden_domain, is_forbidden_ip,
    public_http_url, PublicResolver,
};
pub use error::SpiderError;
pub use inventory::{inventory, measure_coverage, Asset, AssetCoverage, AssetInventory, AssetKind};
// Le parseur vit dans `rgaa-robots` pour les crates qui n'ont pas besoin du crawler.
pub use rgaa_robots::{Decision, RobotsTxt};
pub use spider_tool::SpiderTool;
pub use types::{CrawlSiteArgs, CrawlSiteOutput, CrawlStats, PageSummary};
