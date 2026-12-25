//! Groupes de domaines exposés par le moteur MCP.

use std::sync::Arc;

use rgaa_license::LicenseGate;

pub use crate::registry::{canonical_for_alias, ALIASES as LEGACY_ALIASES};
/// Groupes connus par le moteur. Les noms sont ceux du contrat MCP.
pub const GROUPS: &[&str] = &[
    "a11y",
    "deliv",
    "secu",
    "obso",
    "ia",
    "moteurs_ia",
    "traceurs",
    "perf",
    "design",
    "video",
    "depot",
    "compte",
    "eaa",
    "seo",
    "research",
];

/// Décide si un groupe est installé et couvert par la licence.
pub trait GroupGate: Send + Sync {
    fn enabled(&self, group: &str) -> bool;
}

/// Groupe dont l'accès suit la licence installée.
pub struct LicenseGroups {
    license: Arc<LicenseGate>,
}

impl LicenseGroups {
    pub fn new(license: Arc<LicenseGate>) -> Self {
        Self { license }
    }
}

impl GroupGate for LicenseGroups {
    fn enabled(&self, group: &str) -> bool {
        self.license.is_group_enabled(group)
    }
}

/// Implémentation de test et de compatibilité : tous les groupes sont actifs.
#[derive(Debug, Default)]
pub struct AllGroups;

impl GroupGate for AllGroups {
    fn enabled(&self, _group: &str) -> bool {
        true
    }
}

/// The declared group of a canonical tool or its legacy alias (`None` if unregistered).
pub fn group_of_tool(name: &str) -> Option<&'static str> {
    crate::registry::entry(name).map(|entry| entry.group)
}

/// Group whose gate decides whether `name` is listed and callable. Tools that the licence
/// exempts from every group (the free SEO catalogue and audit) stay visible without the group.
pub fn gating_group(name: &str) -> Option<&'static str> {
    crate::registry::gating_group(name)
}

/// Compatibility window announced to clients still calling an alias.
pub const ALIAS_COMPATIBILITY_NOTICE: &str =
    "Alias retiré de tools/list ; appel toujours accepté jusqu'au 2027-03-23, \
     date de retrait (90 jours de dépréciation, décision produit du 2026-12-23).";

/// Retrait des alias HTTP historiques : 90 jours après leur dépréciation (décision du 2026-12-23).
pub const ALIAS_SUNSET_DATE: &str = "2027-03-23";
/// La même date au format HTTP-date, pour l'en-tête `Sunset` (RFC 8594).
pub const ALIAS_SUNSET_HTTP_DATE: &str = "Tue, 23 Mar 2027 00:00:00 GMT";

/// Returns the dispatch name for a canonical or legacy MCP tool name.
///
/// Qualified names are reduced to their final component only when their
/// group is known; legacy names are returned unchanged.
pub fn dispatch_name(name: &str) -> &str {
    match name.split_once('.') {
        Some((_, dispatch_name)) if group_of_tool(name).is_some() => dispatch_name,
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_and_legacy_names_share_a_group() {
        assert_eq!(group_of_tool("a11y.analyze"), Some("a11y"));
        assert_eq!(group_of_tool("analyze"), Some("a11y"));
        assert_eq!(group_of_tool("depot.source_map"), Some("depot"));
        assert_eq!(group_of_tool("source_map"), Some("depot"));
        assert_eq!(group_of_tool("compte_proposer_recherche"), Some("research"));
        assert_eq!(group_of_tool("compte_demander_validation"), Some("compte"));
        assert_eq!(dispatch_name("compte.verifier_rapport"), "verifier_rapport");
        assert_eq!(group_of_tool("eaa.get_profile"), Some("eaa"));
        assert_eq!(group_of_tool("eaa.get_requirement"), Some("eaa"));
        assert_eq!(group_of_tool("seo.evaluate"), Some("seo"));
        assert_eq!(gating_group("seo.collect_performance"), Some("seo"));
        assert_eq!(gating_group("seo.evaluate"), None);
        assert_eq!(gating_group("seo.list_controls"), None);
        assert_eq!(group_of_tool("unknown"), None);
        assert_eq!(group_of_tool("seo.unknown"), None);
        assert_eq!(dispatch_name("a11y.analyze"), "analyze");
        assert_eq!(dispatch_name("eaa.get_profile"), "get_profile");
        assert_eq!(dispatch_name("analyze"), "analyze");
        assert_eq!(dispatch_name("unknown.analyze"), "unknown.analyze");
    }

    #[test]
    fn alias_sunset_signals_name_the_same_day() {
        assert!(ALIAS_COMPATIBILITY_NOTICE.contains(ALIAS_SUNSET_DATE));
        let [year, month, day] = ALIAS_SUNSET_DATE.split('-').collect::<Vec<_>>()[..] else {
            panic!("ISO date expected");
        };
        let month = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ][month.parse::<usize>().expect("month") - 1];
        let http = ALIAS_SUNSET_HTTP_DATE;
        assert!(
            http.contains(&format!(
                "{} {month} {year} 00:00:00 GMT",
                day.parse::<u8>().unwrap()
            )),
            "{http} is not {ALIAS_SUNSET_DATE}"
        );
    }

    #[test]
    fn every_alias_dispatches_like_its_canonical_name() {
        for (alias, canonical) in LEGACY_ALIASES {
            assert_eq!(group_of_tool(alias), group_of_tool(canonical), "{alias}");
            assert!(canonical.contains('.'), "{canonical} is not namespaced");
            assert_eq!(canonical_for_alias(canonical), None);
        }
        assert_eq!(canonical_for_alias("analyze"), Some("a11y.analyze"));
        assert_eq!(canonical_for_alias("compte_proposer_recherche"), None);
    }

    #[test]
    fn every_registered_group_is_declared() {
        assert!(crate::registry::TOOLS
            .iter()
            .all(|entry| GROUPS.contains(&entry.group)));
    }
}
