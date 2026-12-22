//! Groupes de domaines exposés par le moteur MCP.

use std::sync::Arc;

use rgaa_license::LicenseGate;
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

/// Vérifie qu'un nom MCP appartient au groupe indiqué.
pub fn group_of_tool(name: &str) -> Option<&str> {
    if name == "compte.verifier_rapport" {
        return Some("compte");
    }
    if let Some((group, tool)) = name.split_once('.') {
        if group == "compte" && tool == "verifier_rapport" {
            return Some("compte");
        }
        return GROUPS.contains(&group).then_some(group);
    }
    Some(match name {
        "analyze"
        | "remediate"
        | "igt"
        | "audit_url"
        | "get_audit_result"
        | "list_audits"
        | "list_criteria"
        | "get_test_methodology"
        | "lint_static"
        | "verify_fix"
        | "list_analysis_plugins"
        | "run_analysis_plugin" => "a11y",
        "source_map" => "depot",
        "compte_list"
        | "compte_get"
        | "compte_create"
        | "compte_add_asset"
        | "compte_import"
        | "compte_brief"
        | "compte_proposer_levier"
        | "compte_proposer_recherche"
        | "compte_demander_validation" => "compte",
        _ => return None,
    })
}

/// Group whose gate decides whether `name` is listed and callable. Tools that the licence
/// exempts from every group (the free SEO catalogue and audit) stay visible without the group.
pub fn gating_group(name: &str) -> Option<&str> {
    const UNGATED: &[&str] = &["seo.list_controls", "seo.evaluate"];
    if UNGATED.contains(&name) {
        return None;
    }
    group_of_tool(name)
}

/// Legacy un-namespaced names, each with the canonical namespaced tool that replaces it.
///
/// Aliases are an HTTP/stdio compatibility contract only: they are not listed by
/// `tools/list` (#1035) but keep dispatching to the canonical handler, so licence and
/// behaviour are identical. Names with no namespaced twin (`compte_proposer_recherche`,
/// `compte_demander_validation`) are canonical and absent here.
pub const LEGACY_ALIASES: &[(&str, &str)] = &[
    ("analyze", "a11y.analyze"),
    ("remediate", "a11y.remediate"),
    ("igt", "a11y.igt"),
    ("audit_url", "a11y.audit_url"),
    ("get_audit_result", "a11y.get_audit_result"),
    ("list_audits", "a11y.list_audits"),
    ("list_criteria", "a11y.list_criteria"),
    ("lint_static", "a11y.lint_static"),
    ("source_map", "depot.source_map"),
    ("verify_fix", "a11y.verify_fix"),
    ("get_test_methodology", "a11y.get_test_methodology"),
    ("list_analysis_plugins", "a11y.list_analysis_plugins"),
    ("run_analysis_plugin", "a11y.run_analysis_plugin"),
    ("compte_list", "compte.list_comptes_clients"),
    ("compte_get", "compte.get_compte_client"),
    ("compte_create", "compte.creer_compte_client"),
    ("compte_add_asset", "compte.ajouter_actif"),
    ("compte_import", "compte.importer_comptes_clients"),
    ("compte_brief", "compte.brief_de_compte"),
    ("compte_proposer_levier", "compte.proposer_levier"),
];

/// Compatibility window announced to clients still calling an alias.
pub const ALIAS_COMPATIBILITY_NOTICE: &str =
    "Alias retiré de tools/list ; appel toujours accepté pendant la période de compatibilité \
     (au moins deux versions mineures de rgaa-mcp, retrait annoncé au CHANGELOG).";

/// The canonical tool name when `name` is a legacy alias.
pub fn canonical_for_alias(name: &str) -> Option<&'static str> {
    LEGACY_ALIASES
        .iter()
        .find_map(|(alias, canonical)| (*alias == name).then_some(*canonical))
}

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
        assert_eq!(group_of_tool("compte_proposer_recherche"), Some("compte"));
        assert_eq!(group_of_tool("compte_demander_validation"), Some("compte"));
        assert_eq!(dispatch_name("compte.verifier_rapport"), "verifier_rapport");
        assert_eq!(group_of_tool("eaa.get_profile"), Some("eaa"));
        assert_eq!(group_of_tool("eaa.get_requirement"), Some("eaa"));
        assert_eq!(group_of_tool("seo.evaluate"), Some("seo"));
        assert_eq!(gating_group("seo.collect_performance"), Some("seo"));
        assert_eq!(gating_group("seo.evaluate"), None);
        assert_eq!(gating_group("seo.list_controls"), None);
        assert_eq!(group_of_tool("unknown"), None);
        assert_eq!(dispatch_name("a11y.analyze"), "analyze");
        assert_eq!(dispatch_name("eaa.get_profile"), "get_profile");
        assert_eq!(dispatch_name("analyze"), "analyze");
        assert_eq!(dispatch_name("unknown.analyze"), "unknown.analyze");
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
    fn all_declared_groups_are_known() {
        assert!(GROUPS
            .iter()
            .all(|group| group_of_tool(&format!("{group}.tool")) == Some(*group)));
    }
}
