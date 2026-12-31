//! Tool packs: the server-side answer to tool-surface bloat.
//!
//! `RGAA_TOOL_PACKS` selects, at startup, which sub-routers are assembled
//! at all — a hidden tool is never listed and never callable, not just
//! hidden. This is strictly safer than registering-then-hiding.
//!
//! Default (unset or `all`) is the full tool surface: the stdio contract
//! is unchanged. One pack = one functional domain.

use crate::server::McpFailure;

/// The environment variable selecting the packs: `all` (default) or a
/// comma-separated subset of `core, a11y, seo, eaa, account, research`.
pub const TOOL_PACKS_ENV: &str = "RGAA_TOOL_PACKS";

/// One independently-assemblable group of tool routes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolPack {
    /// Core audit surface: a11y.analyze, a11y.audit_url, audit.batch_*,
    /// a11y.get_audit_result, a11y.list_audits, catalog.search.
    Core,
    /// Full accessibility surface: all a11y tools, remediation, igt,
    /// analysis plugins, lint, rgesn, verify_fix, verify_replay.
    A11y,
    /// SEO surface: seo.list_controls, seo.evaluate, seo.snapshot_on_audit_run,
    /// seo.collect_performance.
    Seo,
    /// EAA surface: eaa.get_profile, eaa.get_requirement.
    Eaa,
    /// Account surface: compte.*, connector tools (read-only).
    Account,
    /// Research surface: compte_proposer_recherche, compte_demander_validation.
    Research,
}

impl ToolPack {
    /// Every pack, in the canonical order.
    pub const ALL: &'static [ToolPack] = &[
        ToolPack::Core,
        ToolPack::A11y,
        ToolPack::Seo,
        ToolPack::Eaa,
        ToolPack::Account,
        ToolPack::Research,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            ToolPack::Core => "core",
            ToolPack::A11y => "a11y",
            ToolPack::Seo => "seo",
            ToolPack::Eaa => "eaa",
            ToolPack::Account => "account",
            ToolPack::Research => "research",
        }
    }

    fn parse(value: &str) -> Option<ToolPack> {
        match value.trim().to_ascii_lowercase().as_str() {
            "core" => Some(ToolPack::Core),
            "a11y" => Some(ToolPack::A11y),
            "seo" => Some(ToolPack::Seo),
            "eaa" => Some(ToolPack::Eaa),
            "account" => Some(ToolPack::Account),
            "research" => Some(ToolPack::Research),
            _ => None,
        }
    }
}

/// Resolves the `RGAA_TOOL_PACKS` value into the enabled pack set.
/// Unset, empty or `all` yields every pack (the unchanged full surface);
/// anything else must be a comma-separated list of known packs,
/// deduplicated in canonical order. Unknown names fail startup — the
/// deployment asked for a surface and must not silently get another one.
pub fn resolve(raw: Option<&str>) -> Result<Vec<ToolPack>, McpFailure> {
    let Some(value) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(ToolPack::ALL.to_vec());
    };
    if value.eq_ignore_ascii_case("all") {
        return Ok(ToolPack::ALL.to_vec());
    }
    let mut packs = Vec::new();
    for name in value.split(',') {
        let pack = ToolPack::parse(name).ok_or_else(|| {
            McpFailure::invalid(
                format!("unknown tool pack `{}` in {TOOL_PACKS_ENV}", name.trim()),
            )
        })?;
        if !packs.contains(&pack) {
            packs.push(pack);
        }
    }
    // Canonical order regardless of how the operator wrote the list.
    packs.sort_by_key(|pack| {
        ToolPack::ALL
            .iter()
            .position(|candidate| candidate == pack)
            .unwrap_or(usize::MAX)
    });
    Ok(packs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_or_all_means_every_pack() {
        for raw in [None, Some(""), Some("   "), Some("all"), Some(" ALL ")] {
            let packs = resolve(raw).expect("resolves");
            assert_eq!(packs, ToolPack::ALL.to_vec(), "{raw:?} → all");
        }
    }

    #[test]
    fn subsets_parse_in_canonical_order_without_duplicates() {
        let packs = resolve(Some("a11y,core")).expect("resolves");
        assert_eq!(packs, vec![ToolPack::Core, ToolPack::A11y]);
        let packs = resolve(Some("research, account, Research")).expect("resolves");
        assert_eq!(packs, vec![ToolPack::Account, ToolPack::Research]);
    }

    #[test]
    fn unknown_packs_fail_startup_with_the_valid_names() {
        let error = resolve(Some("core,unknown")).expect_err("unknown pack refused");
        assert_eq!(error.code(), crate::ErrorCode::InvalidInput.as_str());
        assert!(format!("{:?}", error).contains("unknown"));
    }
}