//! Unique registry of canonical MCP tools (#1036).
//!
//! [`TOOLS`] is the single source of truth for every canonical tool's name,
//! group, availability, licence rule, schema and handler. Discovery
//! (`ToolServer::tool_names`, `available_tool_names`, `available_tools`,
//! `tools/list`) and admission (`group_of_tool`, `gating_group`, `tool_license`,
//! `ToolServer::admit`) are derived from it. [`ALIASES`] maps compatibility
//! names onto entries of this registry; they never become distinct tools.
//!
//! The JSON schema and callable handler are generated once by `#[tool_router]`
//! in [`crate::server`]. [`ToolEntry::route`] resolves that single registration,
//! so no schema or handler is duplicated. Contract tests assert that every
//! router route has a registry entry (or an explicit alias) and that aliases
//! stay out of `tools/list`.

use rgaa_license::Feature;

use crate::groups::GroupGate;
use crate::license::ToolLicense;

/// Whether a canonical tool's discovery and dispatch follow its group's gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// Listed and callable only when the entry's group is enabled.
    Gated,
    /// Licence-exempt from the group gate (free SEO product-call surface, dev explore).
    Always,
}

/// Capability profile used to filter discovery and dispatch independently of licensing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CapabilityProfile {
    /// Core audit and catalogue tools.
    #[default]
    Minimal,
    /// Accessibility and EAA tools.
    A11y,
    /// SEO tools.
    Seo,
    /// Account and connector tools.
    Account,
    /// Every registered tool, including `explore` when compiled in.
    Developer,
}

impl CapabilityProfile {
    /// Parse a configured profile name.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "minimal" => Some(Self::Minimal),
            "a11y" => Some(Self::A11y),
            "seo" => Some(Self::Seo),
            "account" => Some(Self::Account),
            "developer" => Some(Self::Developer),
            _ => None,
        }
    }

    /// Profile name as accepted by [`Self::parse`].
    pub const fn name(self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::A11y => "a11y",
            Self::Seo => "seo",
            Self::Account => "account",
            Self::Developer => "developer",
        }
    }

    /// Narrowest profile that lists `entry`, so the published reference follows [`Self::includes`].
    pub fn narrowest_for(entry: &ToolEntry) -> Self {
        [Self::Minimal, Self::A11y, Self::Seo, Self::Account]
            .into_iter()
            .find(|profile| profile.includes(entry))
            .unwrap_or(Self::Developer)
    }

    /// Whether the profile includes a canonical registry entry.
    pub fn includes(self, entry: &ToolEntry) -> bool {
        match self {
            Self::Minimal => matches!(
                entry.name,
                "a11y.analyze"
                    | "a11y.audit_url"
                    | "audit.batch_run"
                    | "audit.batch_status"
                    | "audit.batch_result"
                    | "a11y.get_audit_result"
                    | "a11y.list_audits"
                    | "catalog.search"
            ),
            Self::A11y => matches!(entry.group, "a11y" | "depot" | "eaa"),
            Self::Seo => matches!(entry.group, "seo"),
            Self::Account => {
                matches!(entry.group, "compte" | "research")
                    && !matches!(
                        entry.name,
                        "compte.creer_compte_client"
                            | "compte.ajouter_actif"
                            | "compte.importer_comptes_clients"
                            | "compte.connecteur_connecter"
                            | "compte.connecteur_importer"
                            | "compte.connecteur_revoquer"
                            | "compte.importer_piece"
                    )
            }
            Self::Developer => true,
        }
    }
}

impl std::str::FromStr for CapabilityProfile {
    type Err = String;

    /// Lets a CLI flag or environment variable name a profile (`--profile minimal`).
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::parse(name).ok_or_else(|| {
            format!("unknown profile {name:?}: expected minimal, a11y, seo, account or developer")
        })
    }
}

/// Contract of one canonical MCP tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolEntry {
    /// Unique namespaced canonical name announced by `tools/list`.
    pub name: &'static str,
    /// Explicit RGAA domain group (one of [`crate::groups::GROUPS`]).
    pub group: &'static str,
    /// Group-gate availability.
    pub availability: Availability,
    /// Explicit licence rule enforced by `ToolServer::admit`.
    pub license: ToolLicense,
    /// Router key of the `#[tool]` handler that executes this entry.
    pub handler: &'static str,
}

impl ToolEntry {
    /// The group whose gate decides discovery, or `None` when licence-exempt.
    pub const fn gating_group(&self) -> Option<&'static str> {
        match self.availability {
            Availability::Gated => Some(self.group),
            Availability::Always => None,
        }
    }

    /// Whether the installed plugins/licence gate allows this tool to be announced.
    pub fn is_available(&self, gate: &dyn GroupGate) -> bool {
        self.gating_group().is_none_or(|group| gate.enabled(group))
    }

    /// The tool's registered schema and handler, from the unique `#[tool_router]`.
    ///
    /// Builds the router for a single lookup; prefer [`ToolEntry::route_in`] when
    /// resolving several entries so the router is constructed once per listing.
    pub fn route(&self) -> Option<rmcp::model::Tool> {
        self.route_in(&crate::server::ToolServer::tool_router())
    }

    /// The tool's registered schema and handler, from an already-built router.
    pub fn route_in(
        &self,
        router: &rmcp::handler::server::router::tool::ToolRouter<crate::server::ToolServer>,
    ) -> Option<rmcp::model::Tool> {
        router.get(self.handler).cloned()
    }
}

macro_rules! define_registry {
    ($(
        $(#[$meta:meta])*
        $name:literal => $group:literal, $availability:ident, $license:expr;
    )*) => {
        /// All canonical tools, in the order advertised by `tools/list`.
        pub const TOOLS: &[ToolEntry] = &[
            $(
                $(#[$meta])*
                ToolEntry {
                    name: $name,
                    group: $group,
                    availability: Availability::$availability,
                    license: $license,
                    handler: $name,
                },
            )*
        ];

        /// Canonical names, derived from [`TOOLS`] (no second list to drift).
        pub const CANONICAL_NAMES: &[&str] = &[
            $( $(#[$meta])* $name, )*
        ];
    };
}

define_registry! {
    #[cfg(feature = "dev-explore")]
    "explore" => "a11y", Always, ToolLicense::Exempt;
    "seo.list_controls" => "seo", Always, ToolLicense::Exempt;
    "seo.evaluate" => "seo", Always, ToolLicense::Exempt;
    "seo.snapshot_on_audit_run" => "seo", Gated, ToolLicense::Metered(Feature::Seo, 1);
    "seo.collect_performance" => "seo", Gated, ToolLicense::Metered(Feature::Seo, 1);
    "eaa.get_profile" => "eaa", Gated, ToolLicense::Access(Feature::EaaDossier);
    "eaa.get_requirement" => "eaa", Gated, ToolLicense::Access(Feature::EaaDossier);
    "a11y.rgesn_audit" => "a11y", Gated, ToolLicense::Metered(Feature::FullAudit, 1);
    "a11y.analyze" => "a11y", Gated, ToolLicense::Metered(Feature::FullAudit, 1);
    "a11y.remediate" => "a11y", Gated, ToolLicense::Metered(Feature::Remediation, 1);
    "a11y.igt" => "a11y", Gated, ToolLicense::Metered(Feature::Igt, 1);
    "a11y.audit_url" => "a11y", Gated, ToolLicense::Metered(Feature::FullAudit, 1);
    "audit.batch_run" => "a11y", Gated, ToolLicense::Access(Feature::Batch);
    "audit.batch_status" => "a11y", Gated, ToolLicense::Access(Feature::Batch);
    "audit.batch_result" => "a11y", Gated, ToolLicense::Access(Feature::Batch);
    "a11y.get_audit_result" => "a11y", Gated, ToolLicense::Access(Feature::FullAudit);
    "a11y.list_audits" => "a11y", Gated, ToolLicense::Access(Feature::FullAudit);
    "a11y.valider_echantillon" => "a11y", Gated, ToolLicense::Access(Feature::FullAudit);
    "dossier.creer" => "a11y", Gated, ToolLicense::Access(Feature::FullAudit);
    "dossier.lister" => "a11y", Gated, ToolLicense::Access(Feature::FullAudit);
    "dossier.rattacher_audit" => "a11y", Gated, ToolLicense::Access(Feature::FullAudit);
    "dossier.journal" => "a11y", Gated, ToolLicense::Access(Feature::FullAudit);
    "dossier.changer_etape" => "a11y", Gated, ToolLicense::Access(Feature::FullAudit);
    "dossier.lister_pieces" => "a11y", Gated, ToolLicense::Access(Feature::FullAudit);
    "a11y.reaudit" => "a11y", Gated, ToolLicense::Metered(Feature::FullAudit, 1);
    "catalog.search" => "a11y", Gated, ToolLicense::Exempt;
    "a11y.lint_static" => "a11y", Gated, ToolLicense::Metered(Feature::StaticLint, 1);
    "depot.source_map" => "depot", Gated, ToolLicense::Metered(Feature::Remediation, 1);
    "a11y.verify_fix" => "a11y", Gated, ToolLicense::Metered(Feature::Remediation, 1);
    "a11y.verify_replay" => "a11y", Gated, ToolLicense::Metered(Feature::Remediation, 1);
    "a11y.run_analysis_plugin" => "a11y", Gated, ToolLicense::Exempt;
    "compte.list_comptes_clients" => "compte", Gated, ToolLicense::Exempt;
    "compte.get_compte_client" => "compte", Gated, ToolLicense::Exempt;
    "compte.creer_compte_client" => "compte", Gated, ToolLicense::Exempt;
    "compte.ajouter_actif" => "compte", Gated, ToolLicense::Exempt;
    "compte.importer_comptes_clients" => "compte", Gated, ToolLicense::Exempt;
    "compte.brief_de_compte" => "compte", Gated, ToolLicense::Exempt;
    "compte.proposer_levier" => "compte", Gated, ToolLicense::Exempt;
    "compte.cartographier_compte_client" => "compte", Gated, ToolLicense::Exempt;
    "compte.auditer_compte_client" => "compte", Gated, ToolLicense::Exempt;
    "compte.opportunites_compte_client" => "compte", Gated, ToolLicense::Exempt;
    "compte.veille_ecarts" => "compte", Gated, ToolLicense::Exempt;
    "compte.connecteur_connecter" => "compte", Gated, ToolLicense::Exempt;
    "compte.connecteur_lister" => "compte", Gated, ToolLicense::Exempt;
    "compte.connecteur_importer" => "compte", Gated, ToolLicense::Exempt;
    "compte.connecteur_inspecter" => "compte", Gated, ToolLicense::Exempt;
    "compte.connecteur_revoquer" => "compte", Gated, ToolLicense::Exempt;
    "compte_proposer_recherche" => "research", Gated, ToolLicense::Metered(Feature::Research, 1);
    "compte_demander_validation" => "compte", Gated, ToolLicense::Exempt;
    "compte.verifier_catalogue" => "compte", Gated, ToolLicense::Exempt;
    "compte.verifier_rapport" => "compte", Gated, ToolLicense::Exempt;
    "compte.importer_piece" => "compte", Gated, ToolLicense::Exempt;
}

/// Legacy un-namespaced names, each with the canonical namespaced tool that replaces it.
///
/// Aliases are an HTTP/stdio compatibility contract only: they are not listed by
/// `tools/list` (#1035) but keep dispatching to the canonical handler, so licence and
/// behaviour are identical. Names with no namespaced twin (`compte_proposer_recherche`,
/// `compte_demander_validation`) are canonical and absent here.
pub const ALIASES: &[(&str, &str)] = &[
    ("analyze", "a11y.analyze"),
    ("remediate", "a11y.remediate"),
    ("igt", "a11y.igt"),
    ("audit_url", "a11y.audit_url"),
    ("get_audit_result", "a11y.get_audit_result"),
    ("list_audits", "a11y.list_audits"),
    ("lint_static", "a11y.lint_static"),
    ("source_map", "depot.source_map"),
    ("verify_fix", "a11y.verify_fix"),
    ("list_criteria", "catalog.search"),
    ("get_test_methodology", "catalog.search"),
    ("list_analysis_plugins", "catalog.search"),
    ("a11y.list_criteria", "catalog.search"),
    ("a11y.get_test_methodology", "catalog.search"),
    ("a11y.list_analysis_plugins", "catalog.search"),
    ("run_analysis_plugin", "a11y.run_analysis_plugin"),
    ("compte_list", "compte.list_comptes_clients"),
    ("compte_get", "compte.get_compte_client"),
    ("compte_create", "compte.creer_compte_client"),
    ("compte_add_asset", "compte.ajouter_actif"),
    ("compte_import", "compte.importer_comptes_clients"),
    ("compte_brief", "compte.brief_de_compte"),
    ("compte_proposer_levier", "compte.proposer_levier"),
];

/// Stable Markdown reference generated from [`TOOLS`] and [`ALIASES`].
pub fn markdown_reference() -> String {
    let mut output = String::from(
        "<!-- Generated by rgaa_mcp::registry::markdown_reference; do not edit. -->\n\n| Outil canonique | Groupe | Profil | Licence | Handler |\n|---|---|---|---|---|\n",
    );
    for entry in TOOLS {
        use std::fmt::Write as _;
        let profile = CapabilityProfile::narrowest_for(entry).name();
        let license = match entry.license {
            ToolLicense::Exempt => "exempt".to_owned(),
            ToolLicense::Access(feature) => format!("access:{feature}"),
            ToolLicense::Metered(feature, amount) => format!("metered:{feature}:{amount}"),
        };
        let _ = writeln!(
            output,
            "| `{}` | `{}` | `{profile}` | `{license}` | `{}` |",
            entry.name, entry.group, entry.handler
        );
    }
    {
        use std::fmt::Write as _;
        let _ = write!(
            output,
            "\n## Alias de compatibilité\n\nCes alias ne figurent plus dans `tools/list` mais restent appelables jusqu'au **{}**, date de leur retrait (décision produit du 2026-12-23 : 90 jours de dépréciation). Chaque appel par un alias renvoie les en-têtes `Deprecation: true`, `Sunset: {}` (RFC 8594) et `X-Rgaa-Tool-Replacement`, ainsi que `_meta.deprecation.sunset` dans le résultat.\n\n| Alias HTTP | Remplacé par |\n|---|---|\n",
            crate::groups::ALIAS_SUNSET_DATE,
            crate::groups::ALIAS_SUNSET_HTTP_DATE
        );
    }
    for (alias, canonical) in ALIASES {
        use std::fmt::Write as _;
        let _ = writeln!(output, "| `{alias}` | `{canonical}` |");
    }
    output
}

/// Match rmcp's stdio output schema filtering for MCP 2025-03-26.
pub fn filter_output_schemas_2025_03_26(tools: &mut [rmcp::model::Tool]) {
    for tool in tools {
        tool.output_schema.take_if(|schema| {
            schema.get("type").and_then(serde_json::Value::as_str) != Some("object")
        });
    }
}

/// The canonical tool name when `name` is a legacy alias.
pub fn canonical_for_alias(name: &str) -> Option<&'static str> {
    ALIASES
        .iter()
        .find_map(|(alias, canonical)| (*alias == name).then_some(*canonical))
}

/// The canonical entry for a canonical name or a registered legacy alias.
pub fn entry(name: &str) -> Option<&'static ToolEntry> {
    let canonical = canonical_for_alias(name).unwrap_or(name);
    TOOLS.iter().find(|tool| tool.name == canonical)
}

/// Group whose gate decides whether `name` is listed and callable.
pub fn gating_group(name: &str) -> Option<&'static str> {
    entry(name).and_then(ToolEntry::gating_group)
}
