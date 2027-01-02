//! French declaration: the 7 DINUM sections as semantic HTML.
//!
//! The template is parameterized, never hard-coded: every legal sentence
//! comes from the metrics and the pack. Other countries get their own
//! template from the UE 2018/1523 core.

use std::collections::HashSet;
use std::fmt::Write;

use indexmap::{IndexMap, IndexSet};
use rgaa_analysis::Preuve;
use rgaa_core::{
    AuditBundle, AuditType, Classification, CriterionResult, CriterionStatus, EtatEchantillon,
    Finding,
};
use serde_json::Value;

use crate::guard::{Contact, ContenuNonSoumis, Derogation, PageEchantillon};
use crate::packs::{etat_fr, RECOURS_FR};
use crate::{compute_metrics, verified_status_for, ReportError, SiteMetrics, RGAA_41};

/// One test environment actually used during an audit, mirroring Ara's
/// `TestEnvironment`. Every field is optional: an environment is declared only
/// to the extent it is known, and no reference environment is invented by
/// default. An assistive technology belongs here only when a reviewer cited
/// it in a decision or the screen-reader plugin ran.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TestEnvironment {
    /// Platform, e.g. `ordinateur` or `mobile`.
    pub plateforme: Option<String>,
    /// Operating system, e.g. `Windows 11`.
    pub systeme: Option<String>,
    /// Assistive technology, e.g. `NVDA`. `None` when none was used.
    pub technologie_assistance: Option<String>,
    /// Browser used for this environment, e.g. `Firefox`.
    pub navigateur: Option<String>,
}

impl TestEnvironment {
    fn est_vide(&self) -> bool {
        [
            &self.plateforme,
            &self.systeme,
            &self.technologie_assistance,
            &self.navigateur,
        ]
        .iter()
        .all(|champ| champ.as_deref().is_none_or(|v| v.trim().is_empty()))
    }
}

/// Builds the environments the declaration must publish: the browser that
/// actually ran the audit is always added automatically, followed by the
/// environments that were really used. Nothing is invented when the list is
/// empty — the absence of assistive technology is stated instead.
#[must_use]
pub fn environnements_utilises(
    navigateur_audit: Option<&str>,
    environnements: &[TestEnvironment],
) -> Vec<TestEnvironment> {
    let mut reels =
        Vec::with_capacity(environnements.len() + usize::from(navigateur_audit.is_some()));
    if let Some(navigateur) = navigateur_audit.filter(|n| !n.trim().is_empty()) {
        reels.push(TestEnvironment {
            navigateur: Some(navigateur.to_string()),
            ..Default::default()
        });
    }
    reels.extend(environnements.iter().filter(|e| !e.est_vide()).cloned());
    reels
}

/// Identité d'un environnement : technology d'assistance et navigateur
/// réduits au premier mot, en minuscules. « NVDA » et « NVDA 2026.3.1 »
/// désignent le même environnement et ne doivent donc pas être déclarés deux
/// fois. L'ordre d'apparition est conservé par [`IndexMap`].
fn cle_environnement(environnement: &TestEnvironment) -> String {
    fn premier_mot(valeur: Option<&str>) -> String {
        valeur
            .unwrap_or_default()
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_lowercase()
    }
    format!(
        "{}|{}",
        premier_mot(environnement.technologie_assistance.as_deref()),
        premier_mot(environnement.navigateur.as_deref())
    )
}

/// Déduit un environnement de test de la chaîne
/// `"<technologie> <version> + <navigateur> <version>"` portée par
/// `mesures.environnement` (recherche P-10 §4.2). Le système est déduit de la
/// technologie d'assistance quand elle est connue ; rien d'autre n'est inventé.
fn environnement_depuis_texte(texte: &str) -> Option<TestEnvironment> {
    let (assistance, navigateur) = texte.split_once('+')?;

    /// Sépare « Nom version » en nom et version, en normalisant les espaces.
    /// L'en-tête du journal étant saisi à la main dans la VM, la mise en
    /// espaces autour de `+` et entre nom/version peut varier : un écart ne
    /// doit pas faire disparaître l'environnement de la déclaration.
    fn nom_et_version(partie: &str) -> Option<(&str, String)> {
        let mut morceaux = partie.split_whitespace();
        let nom = morceaux.next()?;
        let version = morceaux.collect::<Vec<_>>().join(" ");
        (!version.is_empty()).then_some((nom, version))
    }

    let (nom_assistance, version_assistance) = nom_et_version(assistance.trim())?;
    let (nom_navigateur, version_navigateur) = nom_et_version(navigateur.trim())?;
    // Une technologie inconnue (JAWS, Narrateur…) reste déclarée, sans système
    // deviné : l'écarter ferait écrire « aucune technologie d'assistance ».
    let systeme = match nom_assistance.to_ascii_lowercase().as_str() {
        "nvda" => Some("Windows"),
        "voiceover" => Some("macOS"),
        "orca" => Some("Linux"),
        _ => None,
    };
    Some(TestEnvironment {
        plateforme: Some("ordinateur".into()),
        systeme: systeme.map(Into::into),
        technologie_assistance: Some(format!("{nom_assistance} {version_assistance}")),
        navigateur: Some(format!("{nom_navigateur} {version_navigateur}")),
    })
}

/// Environnements déclarés par les preuves `screenreader-*` d'un audit.
/// Une preuve sans environnement, ou mal formée, est ignorée avec un
/// avertissement : jamais de panique, jamais d'environnement inventé (R-P1).
#[must_use]
pub fn environnements_depuis_preuves(preuves: &[Preuve]) -> Vec<TestEnvironment> {
    let mut trouvailles: IndexMap<String, TestEnvironment> = IndexMap::new();
    for preuve in preuves {
        if !preuve.plugin.starts_with("screenreader-") {
            continue;
        }
        let Some(texte) = preuve.mesures.get("environnement").and_then(Value::as_str) else {
            tracing::warn!(plugin = %preuve.plugin, "preuve screenreader sans environnement : ignorée");
            continue;
        };
        match environnement_depuis_texte(texte) {
            Some(environnement) => {
                trouvailles
                    .entry(cle_environnement(&environnement))
                    .or_insert(environnement);
            }
            None => tracing::warn!(
                plugin = %preuve.plugin,
                environnement = %texte,
                "environnement screenreader mal formé : ignoré"
            ),
        }
    }
    trouvailles.into_values().collect()
}

/// Fusion de #430 et des preuves P-00 : navigateur d'audit, environnements
/// déclarés à la main puis environnements révélés par les preuves
/// `screenreader-*`. La fusion est dédoublonnée et suit l'ordre d'apparition.
#[must_use]
pub fn environnements_utilises_avec_preuves(
    navigateur_audit: Option<&str>,
    environnements: &[TestEnvironment],
    preuves: &[Preuve],
) -> Vec<TestEnvironment> {
    let mut fusion: IndexMap<String, TestEnvironment> = IndexMap::new();
    for environnement in environnements_utilises(navigateur_audit, environnements) {
        fusion
            .entry(cle_environnement(&environnement))
            .or_insert(environnement);
    }
    for environnement in environnements_depuis_preuves(preuves) {
        fusion
            .entry(cle_environnement(&environnement))
            .or_insert(environnement);
    }
    fusion.into_values().collect()
}

fn format_environnement(environnement: &TestEnvironment) -> Option<String> {
    let mut parties: Vec<String> = Vec::with_capacity(4);
    for (libelle, valeur) in [
        ("Plateforme", &environnement.plateforme),
        ("Système", &environnement.systeme),
        ("Navigateur", &environnement.navigateur),
        (
            "Technologie d'assistance",
            &environnement.technologie_assistance,
        ),
    ] {
        if let Some(valeur) = valeur.as_deref().filter(|v| !v.trim().is_empty()) {
            parties.push(format!("{libelle} : {valeur}"));
        }
    }
    (!parties.is_empty()).then(|| parties.join(" ; "))
}

/// French rendering of the declared environments. When none of them names an
/// assistive technology, the text says so instead of falling back to a
/// reference environment nobody used.
#[must_use]
pub fn environnements_en_texte(environnements: &[TestEnvironment]) -> String {
    let declares: Vec<String> = environnements
        .iter()
        .filter_map(format_environnement)
        .collect();
    let mut texte = declares.join(" ; ");
    let navigateur_enregistre = environnements.iter().any(|environment| {
        environment
            .navigateur
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
    });
    if !navigateur_enregistre {
        if !texte.is_empty() {
            texte.push_str(" ; ");
        }
        texte.push_str("navigateur non enregistré");
    }
    let avec_assistance = environnements.iter().any(|e| {
        e.technologie_assistance
            .as_deref()
            .is_some_and(|v| !v.trim().is_empty())
    });
    if !avec_assistance {
        if !texte.is_empty() {
            texte.push_str(" ; ");
        }
        texte.push_str("aucune technologie d'assistance utilisée");
    }
    texte
}

/// One proven non-conformity, built only from a fully proved finding.
pub struct NcEntry {
    pub intitule: String,
    pub url: String,
    pub preuve: String,
    pub recommandation: String,
}

impl NcEntry {
    /// Returns `None` when the finding lacks any of the 4 proofs.
    pub fn from_finding(finding: &Finding) -> Option<Self> {
        let intitule = finding
            .description
            .clone()
            .filter(|d| !d.trim().is_empty())?;
        let recommandation = finding
            .remediation
            .clone()
            .filter(|r| !r.trim().is_empty())?;
        if finding.url.trim().is_empty() || finding.evidence.is_empty() {
            return None;
        }
        let preuve = finding
            .evidence
            .iter()
            .map(|e| {
                let court: String = e.hash.chars().take(8).collect();
                e.location
                    .clone()
                    .unwrap_or_else(|| format!("{}:{court}", e.kind))
            })
            .collect::<Vec<_>>()
            .join("; ");
        Some(Self {
            intitule,
            url: finding.url.clone(),
            preuve,
            recommandation,
        })
    }
}

/// Declared when the auditor has not yet accepted or replaced the proposed sample.
pub const ECHANTILLON_NON_VALIDE_FR: &str = "Échantillon non validé : les pages auditées sont une proposition de l'outil que l'auditeur n'a ni acceptée ni remplacée ; cet échantillon n'est pas définitif.";

/// No decision of the auditor holds for this audit: none yet, or only on another
/// fingerprint of it (`Perime`). `None` means pages entered by the auditor.
pub(crate) fn echantillon_non_valide(etat: Option<EtatEchantillon>) -> bool {
    matches!(
        etat,
        Some(EtatEchantillon::Propose | EtatEchantillon::Perime)
    )
}

/// Gates of a signed RGAA declaration (#1058, decision 30): a complete audit
/// of every sampled page, no blocking error, every criterion verified and every
/// non-deterministic one decided by a person. Returns the metrics and the
/// non-conformities the declaration must list.
///
/// # Errors
///
/// Returns [`ReportError::InvalidInput`] naming the first gate that fails.
pub fn gates_declaration_rgaa(
    bundle: &AuditBundle,
) -> Result<(SiteMetrics, Vec<NcEntry>), ReportError> {
    refuse_partial_declaration(bundle.config.audit_type)?;
    let refus = |motif: String| Err(ReportError::invalid_input(motif));
    if bundle.audit_complete != Some(true) {
        return refus("audit incomplet ou sans état de complétude".into());
    }
    if bundle.summary.errors > 0
        || bundle.pages.is_empty()
        || bundle
            .pages
            .iter()
            .any(|page| !page.completed || !page.errors.is_empty())
    {
        return refus("erreurs bloquantes : aucune page ou une page en erreur".into());
    }
    let attendus = bundle.config.audit_type.criterion_ids();
    for page in &bundle.pages {
        let evalues: HashSet<&str> = page
            .criteria
            .iter()
            .chain(&bundle.site_criteria)
            .map(|c| c.criterion_id.as_str())
            .collect();
        if let Some(absent) = attendus.iter().find(|id| !evalues.contains(id.as_str())) {
            return refus(format!("critère {absent} non évalué sur {}", page.url));
        }
    }
    let criteres: Vec<CriterionResult> = bundle
        .pages
        .iter()
        .flat_map(|page| &page.criteria)
        .chain(&bundle.site_criteria)
        .cloned()
        .collect();
    for critere in &criteres {
        if verified_status_for(critere).is_none() {
            return refus(format!("critère {} non vérifié", critere.criterion_id));
        }
        if critere.classification != Classification::Deterministe
            && critere.review_events.is_empty()
        {
            return refus(format!(
                "critère {} sans validation humaine",
                critere.criterion_id
            ));
        }
    }
    // Each failing page needs its own proof; a site criterion (`None`) has no page.
    let echoue = |c: &&CriterionResult| verified_status_for(c) == Some(CriterionStatus::Fail);
    let non_conformes: IndexSet<(Option<&str>, &str)> = bundle
        .pages
        .iter()
        .flat_map(|page| {
            page.criteria
                .iter()
                .filter(echoue)
                .map(|c| (Some(page.url.as_str()), c.criterion_id.as_str()))
        })
        .chain(
            bundle
                .site_criteria
                .iter()
                .filter(echoue)
                .map(|c| (None, c.criterion_id.as_str())),
        )
        .collect();
    let mut entrees: IndexMap<(&str, &str), NcEntry> = IndexMap::new();
    let mut prouvees: HashSet<(Option<&str>, &str)> = HashSet::new();
    for finding in bundle
        .findings
        .iter()
        .chain(bundle.pages.iter().flat_map(|page| &page.findings))
    {
        let Some(id) = finding
            .criterion_id
            .as_ref()
            .filter(|q| q.referential() == "rgaa")
            .map(|q| q.id())
        else {
            continue;
        };
        let cles = [(Some(finding.url.as_str()), id), (None, id)];
        if !cles.iter().any(|cle| non_conformes.contains(cle)) {
            continue;
        }
        if let Some(entree) = NcEntry::from_finding(finding) {
            prouvees.extend(cles);
            entrees.entry((&finding.url, &finding.id)).or_insert(entree);
        }
    }
    if let Some((page, id)) = non_conformes.iter().find(|cle| !prouvees.contains(*cle)) {
        return refus(format!(
            "non-conformité {id} ({}) sans intitulé, preuve et recommandation",
            page.unwrap_or("site")
        ));
    }
    Ok((
        compute_metrics(&criteres, &RGAA_41),
        entrees.into_values().collect(),
    ))
}

/// Everything the French template needs, nothing it doesn't.
pub struct DeclarationFrInput<'a> {
    /// Scope the declaration would be based on. A rapide audit is partial and
    /// can never produce a conformity declaration.
    pub audit_type: AuditType,
    pub service: &'a str,
    pub organisme: &'a str,
    pub metrics: &'a SiteMetrics,
    pub non_conformites: &'a [NcEntry],
    pub derogations: &'a [Derogation],
    pub non_soumis: &'a [ContenuNonSoumis],
    pub contact: &'a Contact,
    pub date_declaration: &'a str,
    pub technologies: &'a [String],
    pub pages: &'a [PageEchantillon],
    /// State of the sample recorded with the audit (#452). `None` when the
    /// pages were entered by the auditor directly; `Propose` or `Perime`
    /// (from `rgaa_core::echantillon_retenu`) adds [`ECHANTILLON_NON_VALIDE_FR`]
    /// so a proposal is never shown as final.
    pub etat_echantillon: Option<EtatEchantillon>,
    /// Environments that were actually used (reviewer decisions citing an
    /// assistive technology, screen-reader plugin runs).
    pub environnements: &'a [TestEnvironment],
    /// Browser that ran the audit; added to the declaration automatically.
    pub navigateur_audit: Option<&'a str>,
    /// P-00 evidence of the audit: the environment of every `screenreader-*`
    /// run (e.g. "NVDA 2026.3.1 + Firefox 141.0") is declared automatically
    /// (#437, #430).
    pub preuves: &'a [Preuve],
    /// « Méthode et usage de l'IA » (#448), from `lignes_methode(bundle)`. Always
    /// rendered: left empty it reads « non renseigné », never a blank.
    pub methode: &'a [String],
    pub schema_pluriannuel_url: Option<&'a str>,
    pub plan_action_url: Option<&'a str>,
}

/// The declaration's method lines, or the explicit « non renseigné » when none were given.
pub(crate) fn methode_ou_non_renseigne(methode: &[String]) -> Vec<String> {
    if methode.is_empty() {
        vec!["Méthode et usage de l'IA : non renseigné.".to_owned()]
    } else {
        methode.to_vec()
    }
}

pub fn echappe(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Renders `url` as a link only for safe schemes (HTTP/S or site-relative);
/// anything else becomes plain text so no executable scheme lands in `href`.
fn lien_sur(url: &str, texte: &str) -> String {
    let cible = url.trim();
    if cible.starts_with("https://") || cible.starts_with("http://") || cible.starts_with('/') {
        format!("<a href=\"{}\">{}</a>", echappe(cible), echappe(texte))
    } else {
        echappe(cible)
    }
}

/// Refuse to render a conformity declaration from a partial audit.
///
/// A *rapide* audit checks 25 of 106 criteria and a *complémentaire* 50: any
/// "conforme" statement drawn from either would be a claim the measurement
/// cannot support (#428). The caller still gets the audit report, which says
/// "audit partiel, ne vaut pas déclaration de conformité".
///
/// # Errors
///
/// Returns [`ReportError::InvalidInput`] for a scope that cannot support a
/// declaration.
pub fn refuse_partial_declaration(audit_type: AuditType) -> Result<(), ReportError> {
    if audit_type.allows_conformity_declaration() {
        Ok(())
    } else {
        Err(ReportError::invalid_input(format!(
            "audit {} : audit partiel, aucune déclaration de conformité ne peut être produite",
            audit_type.as_str()
        )))
    }
}

/// Renders the French declaration, ready to publish on `/accessibilite`.
/// Fails when no feedback destination exists: a declaration without
/// feedback is invalid on its face. Also fails for a partial audit scope.
pub fn render_declaration_fr(input: &DeclarationFrInput) -> Result<String, ReportError> {
    render_declaration_fr_with_brand(input, None)
}

/// Renders the French declaration with an optional validated cabinet identity.
///
/// # Errors
///
/// Returns [`ReportError::InvalidInput`] if the declaration cannot be generated from `input`.
#[must_use = "traiter les erreurs de validation de la déclaration"]
pub fn render_declaration_fr_with_brand(
    input: &DeclarationFrInput,
    brand: Option<&crate::CabinetBrand>,
) -> Result<String, ReportError> {
    refuse_partial_declaration(input.audit_type)?;
    let destination = crate::guard::destination_contact(input.contact).ok_or_else(|| {
        ReportError::invalid_input(
            "destination du contact de retour d'information manquante".to_string(),
        )
    })?;
    let mut out = String::new();
    let _ = writeln!(out, "<!DOCTYPE html>");
    let _ = writeln!(out, "<html lang=\"fr\">");
    let _ = writeln!(out, "<head><meta charset=\"utf-8\">");
    if let Some(brand) = brand {
        let _ = writeln!(
            out,
            "{}<style>header {{ padding: 1rem; }}</style>",
            brand.style_html()
        );
    }
    let _ = writeln!(
        out,
        "<title>Déclaration d'accessibilité — {}</title></head>",
        echappe(input.service)
    );
    let _ = writeln!(out, "<body><main>");
    if let Some(brand) = brand {
        let _ = writeln!(out, "<header>{}</header>", brand.identity_html());
        out.push_str(&brand.header_details_html());
    }
    let _ = writeln!(out, "<h1>Déclaration d'accessibilité</h1>");
    let _ = writeln!(
        out,
        "<p>Type d'audit : {} ({} critères).</p>",
        echappe(input.audit_type.label()),
        input.audit_type.count()
    );

    let _ = writeln!(out, "<h2>1. Engagement</h2>");
    let _ = writeln!(
        out,
        "<p><strong>{}</strong> s'engage à rendre son service <em>{}</em> accessible conformément à l'article 47 de la loi n° 2005-102 du 11 février 2005.</p>",
        echappe(input.organisme),
        echappe(input.service)
    );

    let _ = writeln!(out, "<h2>2. État de conformité</h2>");
    let _ = writeln!(
        out,
        // #203 recommendation 4: the rate never appears without the coverage it rests on.
        // This sentence used to publish `taux_global` alone, which is exactly how a rate
        // of 81.08 % went out over an audit that had never tested 48 criteria.
        "<p><strong>{}</strong> est <strong>{}</strong> avec le Référentiel Général d'Amélioration de l'Accessibilité (RGAA), version 4.1.2. Le taux de conformité s'élève à <strong>{:.1} %</strong>, établi sur <strong>{:.1} %</strong> de la surface testable ({} critères conformes, {} non conformes, {} non applicables, {} non testés).{}</p>",
        echappe(input.service),
        etat_fr(&input.metrics.etat_conformite),
        input.metrics.taux_global,
        input.metrics.coverage_percent,
        input.metrics.conformes,
        input.metrics.non_conformes,
        input.metrics.non_applicables,
        input.metrics.non_testes,
        if input.metrics.rate_is_a_conformance_claim() {
            ""
        } else {
            " <strong>Audit incomplet : ce taux est une mesure, pas une déclaration de conformité.</strong>"
        }
    );

    let _ = writeln!(
        out,
        "<h2>3. Résultats des tests et contenus non accessibles</h2>"
    );
    let _ = writeln!(out, "<h3>Non-conformités</h3>");
    if input.non_conformites.is_empty() {
        let _ = writeln!(out, "<p>Aucune non-conformité relevée.</p>");
    } else {
        let _ = writeln!(out, "<ul>");
        for nc in input.non_conformites {
            let _ = writeln!(
                out,
                "<li>{} — {} (preuve : {} ; recommandation : {}).</li>",
                echappe(&nc.intitule),
                echappe(&nc.url),
                echappe(&nc.preuve),
                echappe(&nc.recommandation)
            );
        }
        let _ = writeln!(out, "</ul>");
    }
    let _ = writeln!(out, "<h3>Dérogations pour charge disproportionnée</h3>");
    if input.derogations.is_empty() {
        let _ = writeln!(out, "<p>Aucune dérogation.</p>");
    } else {
        let _ = writeln!(out, "<ul>");
        for derogation in input.derogations {
            let _ = writeln!(
                out,
                "<li>{} (motif : {}) : alternative = {} ; réexamen le {}.</li>",
                echappe(&derogation.contenu),
                echappe(&derogation.motif),
                echappe(&derogation.alternative),
                echappe(&derogation.date_reexamen)
            );
        }
        let _ = writeln!(out, "</ul>");
    }
    let _ = writeln!(out, "<h3>Contenus non soumis à l'obligation</h3>");
    if input.non_soumis.is_empty() {
        let _ = writeln!(out, "<p>Aucun contenu non soumis.</p>");
    } else {
        let _ = writeln!(out, "<ul>");
        for contenu in input.non_soumis {
            let _ = writeln!(
                out,
                "<li>{} : {}.</li>",
                echappe(&contenu.categorie),
                echappe(&contenu.justification)
            );
        }
        let _ = writeln!(out, "</ul>");
    }

    let environnements = environnements_utilises_avec_preuves(
        input.navigateur_audit,
        input.environnements,
        input.preuves,
    );
    let environnements_texte = environnements_en_texte(&environnements);
    let _ = writeln!(out, "<h2>4. Établissement de cette déclaration</h2>");
    let _ = writeln!(
        out,
        "<p>Déclaration établie le {}. Technologies utilisées : {}. Environnements de test : {}. Pages auditées : {}.</p>",
        echappe(input.date_declaration),
        echappe(&input.technologies.join(", ")),
        echappe(&environnements_texte),
        echappe(
            &input
                .pages
                .iter()
                .map(|p| p.page_type.clone())
                .collect::<Vec<_>>()
                .join(", ")
        )
    );

    if echantillon_non_valide(input.etat_echantillon) {
        let _ = writeln!(out, "<p><strong>{ECHANTILLON_NON_VALIDE_FR}</strong></p>");
    }
    let _ = writeln!(out, "<h3>{}</h3>", crate::methode::TITRE_METHODE);
    out.push_str(&crate::methode::liste_html(&methode_ou_non_renseigne(
        input.methode,
    )));

    let justifiees: Vec<&PageEchantillon> = input
        .pages
        .iter()
        .filter(|p| {
            p.justification
                .as_deref()
                .is_some_and(|j| !j.trim().is_empty())
        })
        .collect();
    if !justifiees.is_empty() {
        let _ = writeln!(out, "<p>Justification de l'échantillon :</p><ul>");
        for p in justifiees {
            let _ = writeln!(
                out,
                "<li>{} : {}</li>",
                echappe(&p.url),
                echappe(p.justification.as_deref().unwrap_or_default())
            );
        }
        let _ = writeln!(out, "</ul>");
    }

    let _ = writeln!(out, "<h2>5. Retour d'information et contact</h2>");
    let _ = writeln!(out, "<p>Contact : {}.</p>", echappe(destination));

    let _ = writeln!(out, "<h2>6. Voies de recours</h2>");
    let _ = writeln!(out, "<p>{}</p>", RECOURS_FR);

    let _ = writeln!(out, "<h2>7. Schéma pluriannuel et plan d'action</h2>");
    match (input.schema_pluriannuel_url, input.plan_action_url) {
        (Some(schema), Some(plan)) => {
            let _ = writeln!(
                out,
                "<p>Voir le {} et le {}.</p>",
                lien_sur(schema, "schéma pluriannuel"),
                lien_sur(plan, "plan d'action de l'année en cours")
            );
        }
        _ => {
            let _ = writeln!(
                out,
                "<p>Schéma pluriannuel et plan d'action en cours de publication.</p>"
            );
        }
    }

    if let Some(brand) = brand {
        out.push_str(&brand.closing_details_html());
    }
    let _ = writeln!(out, "</main></body></html>");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Contact, RGAA_41};
    use rgaa_core::{Classification, CriterionStatus};

    fn proved_finding() -> Finding {
        let mut finding = Finding::new("finding-1");
        finding.rule = "rgaa-1.1".into();
        finding.url = "https://example.test/contact".into();
        finding.target = "#main".into();
        finding.status = CriterionStatus::Fail;
        finding.description = Some("image sans alternative".into());
        finding.remediation = Some("ajouter un alt".into());
        finding.evidence = vec![rgaa_core::EvidenceRef::new("dom", "abc123")];
        finding
    }

    fn input<'a>(
        metrics: &'a SiteMetrics,
        ncs: &'a [NcEntry],
        contact: &'a Contact,
    ) -> DeclarationFrInput<'a> {
        static DEROGATIONS: std::sync::OnceLock<Vec<Derogation>> = std::sync::OnceLock::new();
        static NON_SOUMIS: std::sync::OnceLock<Vec<ContenuNonSoumis>> = std::sync::OnceLock::new();
        static TECHNOLOGIES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        static PAGES: std::sync::OnceLock<Vec<PageEchantillon>> = std::sync::OnceLock::new();
        DeclarationFrInput {
            audit_type: AuditType::Complet,
            service: "Service Client",
            organisme: "Ministère Exemple",
            metrics,
            non_conformites: ncs,
            derogations: DEROGATIONS.get_or_init(Vec::new),
            non_soumis: NON_SOUMIS.get_or_init(Vec::new),
            contact,
            date_declaration: "2026-09-19",
            technologies: TECHNOLOGIES.get_or_init(|| vec!["HTML5".into()]),
            pages: PAGES.get_or_init(Vec::new),
            etat_echantillon: None,
            environnements: &[],
            navigateur_audit: None,
            preuves: &[],
            methode: &[],
            schema_pluriannuel_url: Some("https://example.test/schema"),
            plan_action_url: Some("https://example.test/plan"),
        }
    }

    fn bundle_complet() -> AuditBundle {
        let criteres: Vec<Value> = AuditType::Complet
            .criterion_ids()
            .into_iter()
            .map(|id| {
                serde_json::json!({
                    "criterion_id": id, "title": "t", "classification": Classification::Deterministe,
                    "status": CriterionStatus::Pass, "violations": [], "confidence": null,
                    "justification": null, "source": "axe-core",
                    "evidence": [rgaa_core::EvidenceRef::new("dom", "abc123")],
                })
            })
            .collect();
        let mut bundle = AuditBundle::new("a", "https://example.test/", Default::default());
        bundle.audit_complete = Some(true);
        bundle.pages.push(rgaa_core::PageAudit {
            page_id: "P01".into(),
            url: "https://example.test/".into(),
            title: None,
            criteria: serde_json::from_value(Value::Array(criteres)).expect("critères"),
            findings: Vec::new(),
            errors: Vec::new(),
            completed: true,
            duration_ms: 1,
        });
        bundle
    }

    #[test]
    fn les_gates_de_la_decision_30_ferment_la_declaration() {
        let (metrics, ncs) = gates_declaration_rgaa(&bundle_complet()).expect("complet");
        assert_eq!((metrics.non_testes, ncs.len()), (0, 0));

        let refuse = |modifier: fn(&mut AuditBundle), motif: &str| {
            let mut bundle = bundle_complet();
            modifier(&mut bundle);
            let erreur = gates_declaration_rgaa(&bundle)
                .err()
                .expect(motif)
                .to_string();
            assert!(erreur.contains(motif), "{erreur}");
        };
        refuse(|b| b.audit_complete = None, "incomplet");
        refuse(|b| b.pages[0].completed = false, "erreurs bloquantes");
        refuse(
            |b| {
                b.pages[0].criteria.pop();
            },
            "non évalué",
        );
        refuse(
            |b| b.pages[0].criteria[0].status = CriterionStatus::NeedsReview,
            "non vérifié",
        );
        refuse(
            |b| b.pages[0].criteria[0].classification = Classification::IaAssiste,
            "sans validation humaine",
        );
        refuse(
            |b| b.pages[0].criteria[0].status = CriterionStatus::Fail,
            "sans intitulé, preuve",
        );
        // A proof from another referential or another page does not count.
        refuse(
            |b| {
                b.pages[0].criteria[0].status = CriterionStatus::Fail;
                let mut ailleurs = proved_finding();
                ailleurs.criterion_id = "rgaa:1.1".parse().ok();
                b.findings.push(ailleurs);
                let mut eaa = proved_finding();
                eaa.url = b.pages[0].url.clone();
                eaa.criterion_id = "eaa:1.1".parse().ok();
                b.findings.push(eaa);
            },
            "sans intitulé, preuve",
        );
    }

    #[test]
    fn chaque_page_en_echec_exige_sa_propre_preuve() {
        let mut bundle = bundle_complet();
        let premiere = bundle.pages[0].url.clone();
        let mut seconde = bundle.pages[0].clone();
        seconde.page_id = "P02".into();
        seconde.url = "https://example.test/autre".into();
        bundle.pages.push(seconde);
        bundle.pages[0].criteria[0].status = CriterionStatus::Fail;
        bundle.pages[1].criteria[0].status = CriterionStatus::Fail;
        let mut finding = proved_finding();
        finding.url = premiere;
        finding.criterion_id = "rgaa:1.1".parse().ok();
        bundle.findings.push(finding);

        let erreur = gates_declaration_rgaa(&bundle)
            .err()
            .expect("la seconde page n'a pas de preuve");
        assert!(erreur.to_string().contains("https://example.test/autre"));
    }

    /// A rendered declaration built from the same fixtures the other tests use.
    fn render_for_test() -> String {
        let metrics = metrics_80();
        let ncs: Vec<NcEntry> = Vec::new();
        let contact = Contact {
            canal: "email".into(),
            email: Some("aide@example.test".into()),
            telephone: None,
            formulaire: None,
            delai_reponse: None,
        };
        render_declaration_fr(&input(&metrics, &ncs, &contact)).expect("rendu")
    }

    #[test]
    fn echantillon_seulement_propose_est_declare_non_valide() {
        let metrics = metrics_80();
        let ncs: Vec<NcEntry> = Vec::new();
        let contact = Contact {
            canal: "email".into(),
            email: Some("aide@example.test".into()),
            telephone: None,
            formulaire: None,
            delai_reponse: None,
        };
        let mut declaration = input(&metrics, &ncs, &contact);
        let rendu = |d: &DeclarationFrInput| render_declaration_fr(d).expect("rendu");
        assert!(!rendu(&declaration).contains(ECHANTILLON_NON_VALIDE_FR));
        declaration.etat_echantillon = Some(EtatEchantillon::Perime);
        assert!(rendu(&declaration).contains(ECHANTILLON_NON_VALIDE_FR));
        declaration.etat_echantillon = Some(EtatEchantillon::Propose);
        assert!(rendu(&declaration).contains(ECHANTILLON_NON_VALIDE_FR));
        #[cfg(feature = "pdf-native")]
        {
            let pdf = crate::pdf_native::declaration_fr_blocks(&declaration).expect("blocs");
            assert!(pdf.iter().any(|b| matches!(
                b,
                crate::pdf_native::Block::Paragraph(t) if t == ECHANTILLON_NON_VALIDE_FR
            )));
        }
        for etat in [EtatEchantillon::Valide, EtatEchantillon::Remplace] {
            declaration.etat_echantillon = Some(etat);
            assert!(!rendu(&declaration).contains(ECHANTILLON_NON_VALIDE_FR));
        }
    }

    #[test]
    fn declaration_rend_la_justification_de_l_echantillon_echappee() {
        let metrics = metrics_80();
        let ncs: Vec<NcEntry> = Vec::new();
        let contact = Contact {
            canal: "email".into(),
            email: Some("aide@example.test".into()),
            telephone: None,
            formulaire: None,
            delai_reponse: None,
        };
        let pages = vec![PageEchantillon {
            id: "P01".into(),
            page_type: "Gabarit G01".into(),
            url: "https://example.test/produit/1".into(),
            justification: Some("gabarit /produit/{id}, 412 pages <b>".into()),
        }];
        let mut declaration = input(&metrics, &ncs, &contact);
        declaration.pages = &pages;
        let html = render_declaration_fr(&declaration).expect("rendu");
        assert!(html.contains("gabarit /produit/{id}, 412 pages &lt;b&gt;"));
        assert!(!html.contains("412 pages <b>"));
    }

    #[test]
    fn declaration_accepts_brand_and_escapes_its_name() {
        let metrics = metrics_80();
        let ncs: Vec<NcEntry> = Vec::new();
        let contact = Contact {
            canal: "email".into(),
            email: Some("aide@example.test".into()),
            telephone: None,
            formulaire: None,
            delai_reponse: None,
        };
        let declaration = input(&metrics, &ncs, &contact);
        let brand = crate::CabinetBrand::new("<script>", None, "#123456", "#234567")
            .expect("marque valide");
        let html =
            render_declaration_fr_with_brand(&declaration, Some(&brand)).expect("déclaration");
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("<header><script>"));
        assert!(html.contains("linear-gradient(135deg, #123456, #234567)"));
    }

    #[test]
    fn declaration_marquee_affiche_les_details_du_cabinet() {
        let metrics = metrics_80();
        let ncs: Vec<NcEntry> = Vec::new();
        let contact = Contact {
            canal: "email".into(),
            email: Some("aide@example.test".into()),
            telephone: None,
            formulaire: None,
            delai_reponse: None,
        };
        let mut brand =
            crate::CabinetBrand::new("Agence", None, "#123456", "#234567").expect("marque valide");
        brand.coordonnees = Some("contact@example.test".into());
        brand.mentions = Some("SIRET 123".into());
        brand.police = Some("Avenir Next".into());
        brand.introduction = Some("Introduction".into());
        brand.conclusion = Some("Conclusion".into());
        brand.mention_preparation = true;

        let html = render_declaration_fr_with_brand(&input(&metrics, &ncs, &contact), Some(&brand))
            .expect("déclaration");
        for expected in [
            "contact@example.test",
            "SIRET 123",
            "font-family: Avenir Next, sans-serif",
            "Introduction",
            "Conclusion",
            "Préparé avec Holo-RGAA",
        ] {
            assert!(
                html.contains(expected),
                "{expected} absent de la déclaration"
            );
        }
    }

    fn metrics_80() -> SiteMetrics {
        crate::compute_metrics(
            &[
                rgaa_core::CriterionResult {
                    criterion_id: "1.1".into(),
                    title: "t".into(),
                    classification: Classification::Deterministe,
                    status: CriterionStatus::Pass,
                    violations: Vec::new(),
                    confidence: None,
                    raw_confidence: None,
                    justification: None,
                    source: "t".into(),
                    citations: Vec::new(),
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: Vec::new(),
                    evidence: vec![rgaa_core::EvidenceRef::new("test", "sha256:pass")],
                    confidence_calibration_version: None,
                    review_required: false,
                    review_reason: None,
                    verified_status: None,
                    review_events: Vec::new(),
                },
                rgaa_core::CriterionResult {
                    criterion_id: "1.2".into(),
                    title: "t".into(),
                    classification: Classification::Deterministe,
                    status: CriterionStatus::Fail,
                    violations: Vec::new(),
                    confidence: None,
                    raw_confidence: None,
                    justification: None,
                    source: "t".into(),
                    citations: Vec::new(),
                    considered_sources: vec![],
                    tests: vec![],
                    automated_verdict: None,
                    verdict_basis: Vec::new(),
                    evidence: vec![rgaa_core::EvidenceRef::new("test", "sha256:fail")],
                    confidence_calibration_version: None,
                    review_required: false,
                    review_reason: None,
                    verified_status: None,
                    review_events: Vec::new(),
                },
            ],
            &RGAA_41,
        )
    }

    #[test]
    fn golden_fr_partiellement_conforme() {
        let metrics = metrics_80();
        let ncs = [NcEntry::from_finding(&proved_finding()).expect("preuve complète")];
        let contact = Contact {
            canal: "email".into(),
            email: Some("aide@example.test".into()),
            telephone: None,
            formulaire: None,
            delai_reponse: None,
        };
        let html = render_declaration_fr(&input(&metrics, &ncs, &contact)).expect("rendu");
        for section in [
            "1. Engagement",
            "2. État de conformité",
            "3. Résultats des tests",
            "4. Établissement",
            "5. Retour d'information",
            "6. Voies de recours",
            "7. Schéma pluriannuel",
        ] {
            assert!(html.contains(section), "section {section} absente");
        }
        assert!(html.contains("partiellement conforme"));
        assert!(html.contains("(1 critères conformes, 1 non conformes"));
        assert!(html.contains("Défenseur des droits"));
        assert!(html.contains("https://example.test/schema"));
        assert!(html.contains("image sans alternative"));
    }

    #[test]
    fn nc_non_prouvee_rejetee_du_rendu() {
        let mut finding = proved_finding();
        finding.remediation = None;
        assert!(NcEntry::from_finding(&finding).is_none());
    }

    #[test]
    fn contact_vide_bloque_le_rendu() {
        let metrics = metrics_80();
        let contact = Contact {
            canal: "   ".into(),
            email: None,
            telephone: None,
            formulaire: None,
            delai_reponse: None,
        };
        let ncs: [NcEntry; 0] = [];
        assert!(render_declaration_fr(&input(&metrics, &ncs, &contact)).is_err());
    }

    /// #203 recommendation 4, at the surface that matters: the published declaration is
    /// the document a client is handed, and it used to state the rate with no coverage
    /// beside it. Sourcery flagged on #209 that the new helpers were never wired in.
    /// #428: a 25-criteria audit is a partial measurement, never a claim.
    #[test]
    fn partial_audits_cannot_produce_a_conformity_declaration() {
        let metrics = metrics_80();
        let contact = Contact {
            canal: "email".into(),
            email: Some("accessibilite@example.test".into()),
            telephone: None,
            formulaire: None,
            delai_reponse: None,
        };
        for partial in [AuditType::Rapide, AuditType::Complementaire] {
            let mut declaration = input(&metrics, &[], &contact);
            declaration.audit_type = partial;
            let error = render_declaration_fr(&declaration)
                .expect_err("partial audits must never yield a conformity declaration");
            assert!(error.to_string().contains("audit partiel"), "{error}");
            assert!(refuse_partial_declaration(partial).is_err());
        }
        assert!(refuse_partial_declaration(AuditType::Complet).is_ok());
    }

    #[test]
    fn the_declaration_never_publishes_a_rate_without_its_coverage() {
        let html = render_for_test();
        assert!(
            html.contains("surface testable"),
            "the coverage must appear beside the rate: {html}"
        );
        let rate_pos = html.find("taux de conformité").expect("the rate is stated");
        let coverage_pos = html
            .find("surface testable")
            .expect("the coverage is stated");
        assert!(
            coverage_pos > rate_pos,
            "the coverage must qualify the rate in the same sentence"
        );
    }

    /// An incomplete audit must say so in the document, not only in the status word —
    /// and a complete one must not carry the caveat.
    #[test]
    fn only_an_incomplete_audit_is_labelled_in_the_declaration() {
        let complete = render_for_test();
        assert!(
            !complete.contains("Audit incomplet"),
            "a complete audit must not be labelled incomplete: {complete}"
        );

        let mut metrics = metrics_80();
        metrics.non_testes = 7;
        let ncs: Vec<NcEntry> = Vec::new();
        let contact = Contact {
            canal: "email".into(),
            email: Some("aide@example.test".into()),
            telephone: None,
            formulaire: None,
            delai_reponse: None,
        };
        let incomplete = render_declaration_fr(&input(&metrics, &ncs, &contact)).expect("rendu");
        assert!(
            incomplete.contains("Audit incomplet"),
            "7 criteria nobody closed must not read as a conformance declaration: {incomplete}"
        );
        assert!(
            incomplete.contains("mesure, pas une déclaration de conformité"),
            "the caveat must say what the number is: {incomplete}"
        );
    }

    // ---- #430: environnements réellement utilisés ----

    fn environnement_test(
        navigateur: Option<&str>,
        technologie_assistance: Option<&str>,
    ) -> super::TestEnvironment {
        super::TestEnvironment {
            plateforme: None,
            systeme: None,
            technologie_assistance: technologie_assistance.map(str::to_string),
            navigateur: navigateur.map(str::to_string),
        }
    }

    fn contact_test() -> Contact {
        Contact {
            canal: "email".into(),
            email: Some("aide@example.test".into()),
            telephone: None,
            formulaire: None,
            delai_reponse: None,
        }
    }

    fn input_avec_environnements<'a>(
        metrics: &'a SiteMetrics,
        ncs: &'a [NcEntry],
        contact: &'a Contact,
        navigateur_audit: Option<&'a str>,
        environnements: &'a [super::TestEnvironment],
    ) -> DeclarationFrInput<'a> {
        static DEROGATIONS: std::sync::OnceLock<Vec<Derogation>> = std::sync::OnceLock::new();
        static NON_SOUMIS: std::sync::OnceLock<Vec<ContenuNonSoumis>> = std::sync::OnceLock::new();
        static TECHNOLOGIES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        static PAGES: std::sync::OnceLock<Vec<PageEchantillon>> = std::sync::OnceLock::new();
        DeclarationFrInput {
            audit_type: AuditType::Complet,
            service: "Service Client",
            organisme: "Ministère Exemple",
            metrics,
            non_conformites: ncs,
            derogations: DEROGATIONS.get_or_init(Vec::new),
            non_soumis: NON_SOUMIS.get_or_init(Vec::new),
            contact,
            date_declaration: "2026-09-19",
            technologies: TECHNOLOGIES.get_or_init(|| vec!["HTML5".into()]),
            pages: PAGES.get_or_init(Vec::new),
            etat_echantillon: None,
            environnements,
            navigateur_audit,
            preuves: &[],
            methode: &[],
            schema_pluriannuel_url: Some("https://example.test/schema"),
            plan_action_url: Some("https://example.test/plan"),
        }
    }

    #[test]
    fn la_declaration_porte_toujours_la_methode() {
        let (metrics, contact) = (metrics_80(), contact_test());
        let mut saisie = input_avec_environnements(&metrics, &[], &contact, None, &[]);
        let html = render_declaration_fr(&saisie).expect("déclaration");
        assert!(html.contains("Méthode et usage de l'IA"), "{html}");
        assert!(
            html.contains("Méthode et usage de l'IA : non renseigné."),
            "{html}"
        );
        let lignes = vec!["Modèles d'IA invoqués : aucun.".to_owned()];
        saisie.methode = &lignes;
        let html = render_declaration_fr(&saisie).expect("déclaration");
        assert!(html.contains("Modèles d'IA invoqués : aucun."), "{html}");
    }

    #[test]
    fn la_declaration_marquee_garde_la_methode() {
        let (metrics, contact) = (metrics_80(), contact_test());
        let lignes = vec!["Modèles d'IA invoqués : aucun.".to_owned()];
        let mut saisie = input_avec_environnements(&metrics, &[], &contact, None, &[]);
        saisie.methode = &lignes;
        let brand =
            crate::CabinetBrand::new("Agence", None, "#123456", "#234567").expect("marque valide");
        let html = render_declaration_fr_with_brand(&saisie, Some(&brand)).expect("déclaration");
        assert!(html.contains("Méthode et usage de l'IA"), "{html}");
        assert!(html.contains("Modèles d'IA invoqués : aucun."), "{html}");
        let html = render_declaration_fr_with_brand(
            &input_avec_environnements(&metrics, &[], &contact, None, &[]),
            Some(&brand),
        )
        .expect("déclaration");
        assert!(
            html.contains("Méthode et usage de l'IA : non renseigné."),
            "{html}"
        );
    }

    #[test]
    fn le_navigateur_d_audit_est_ajoute_automatiquement() {
        let envs = super::environnements_utilises(Some("Obscura"), &[]);
        assert_eq!(
            envs.len(),
            1,
            "le navigateur d'audit doit être déclaré seul"
        );
        assert_eq!(envs[0].navigateur.as_deref(), Some("Obscura"));
        assert_eq!(envs[0].technologie_assistance, None);
    }

    #[test]
    fn aucune_technologie_assistance_n_est_inventee() {
        let envs = super::environnements_utilises(Some("Chrome via Claude for Chrome"), &[]);
        let texte = super::environnements_en_texte(&envs);
        assert!(texte.contains("Chrome via Claude for Chrome"), "{texte}");
        assert!(
            texte.contains("aucune technologie d'assistance utilisée"),
            "sans technologie d'assistance, le texte doit le dire : {texte}"
        );
        assert!(
            !texte.contains("NVDA"),
            "rien ne justifie NVDA ici : {texte}"
        );
    }

    #[test]
    fn une_technologie_assistance_citee_declaree_sans_le_deni() {
        let envs = super::environnements_utilises(
            Some("Obscura"),
            &[environnement_test(None, Some("NVDA"))],
        );
        let texte = super::environnements_en_texte(&envs);
        assert!(texte.contains("NVDA"), "{texte}");
        assert!(
            !texte.contains("aucune technologie d'assistance utilisée"),
            "le déni serait faux ici : {texte}"
        );
    }

    #[test]
    fn la_declaration_ne_publie_que_les_environnements_utilises() {
        let metrics = metrics_80();
        let contact = contact_test();
        let envs = [
            environnement_test(Some("Firefox"), None),
            environnement_test(None, Some("NVDA")),
        ];
        let html = render_declaration_fr(&input_avec_environnements(
            &metrics,
            &[],
            &contact,
            Some("Obscura"),
            &envs,
        ))
        .expect("rendu");
        assert!(html.contains("Navigateur : Obscura"), "{html}");
        assert!(html.contains("Navigateur : Firefox"), "{html}");
        assert!(html.contains("Technologie d'assistance : NVDA"), "{html}");
        assert!(
            !html.contains("Firefox + NVDA"),
            "aucun environnement de référence codé en dur : {html}"
        );
    }

    #[test]
    fn la_declaration_sans_technologie_assistance_le_dit() {
        let metrics = metrics_80();
        let contact = contact_test();
        let html = render_declaration_fr(&input_avec_environnements(
            &metrics,
            &[],
            &contact,
            Some("Obscura"),
            &[],
        ))
        .expect("rendu");
        assert!(
            html.contains("aucune technologie d'assistance utilisée"),
            "{html}"
        );
        assert!(!html.contains("Firefox + NVDA"), "{html}");
    }

    #[test]
    fn la_declaration_indique_quand_le_navigateur_n_est_pas_enregistre() {
        let metrics = metrics_80();
        let contact = contact_test();
        let html = render_declaration_fr(&input_avec_environnements(
            &metrics,
            &[],
            &contact,
            None,
            &[],
        ))
        .expect("rendu");
        assert!(html.contains("navigateur non enregistré"), "{html}");
    }

    // ---- P-10.a : environnement déclaré par une preuve screenreader ----

    fn preuve_screenreader(environnement: Option<&str>) -> rgaa_analysis::Preuve {
        let mesures = match environnement {
            Some(valeur) => serde_json::json!({"environnement": valeur}),
            None => serde_json::json!({}),
        };
        serde_json::from_value(serde_json::json!({
            "plugin": "screenreader-nvda",
            "version_plugin": "0.1.0",
            "version_modele": null,
            "tests": ["7.1.1"],
            "sujet": "Page",
            "portee": "Mesuree",
            "mesures": mesures,
            "indice": null,
            "artefacts": [],
            "empreinte_entree": "sha256:abc"
        }))
        .expect("preuve P-00 valide")
    }

    #[test]
    fn une_preuve_screenreader_ajoute_l_environnement_a_la_declaration() {
        let preuve = preuve_screenreader(Some("NVDA 2026.3.1 + Firefox 141.0"));
        let envs = super::environnements_utilises_avec_preuves(Some("Obscura"), &[], &[preuve]);
        assert_eq!(
            envs.len(),
            2,
            "navigateur d'audit + environnement screenreader"
        );
        assert_eq!(
            envs[1].technologie_assistance.as_deref(),
            Some("NVDA 2026.3.1")
        );
        assert_eq!(envs[1].navigateur.as_deref(), Some("Firefox 141.0"));

        // `environnements_utilises` est déjà appliqué par le rendu : on lui
        // passe la liste fusionnée sans navigateur d'audit pour éviter un
        // doublon, exactement comme le fera le pipeline qui alimente #430.
        let html = render_declaration_fr(&input_avec_environnements(
            &metrics_80(),
            &[],
            &contact_test(),
            None,
            &envs,
        ))
        .expect("rendu");
        assert!(
            html.contains("Technologie d'assistance : NVDA 2026.3.1"),
            "{html}"
        );
        assert!(html.contains("Navigateur : Firefox 141.0"), "{html}");
        assert!(
            !html.contains("aucune technologie d'assistance utilisée"),
            "{html}"
        );
    }

    /// #437 : le rendu fusionne lui-même les preuves, sans que l'appelant
    /// n'ait à appeler `environnements_depuis_preuves`.
    #[test]
    fn le_rendu_declare_l_environnement_des_preuves_screenreader() {
        let preuves = [preuve_screenreader(Some("NVDA 2026.3.1 + Firefox 141.0"))];
        let metrics = metrics_80();
        let contact = contact_test();
        let mut entree = input_avec_environnements(&metrics, &[], &contact, None, &[]);
        entree.preuves = &preuves;
        let html = render_declaration_fr(&entree).expect("rendu");
        assert!(
            html.contains("Technologie d'assistance : NVDA 2026.3.1"),
            "{html}"
        );
        assert!(html.contains("Navigateur : Firefox 141.0"), "{html}");
    }

    #[test]
    fn une_technologie_inconnue_est_declaree_sans_systeme_devine() {
        let envs =
            environnements_depuis_preuves(&[preuve_screenreader(Some("JAWS 2025 + Chrome 141.0"))]);
        assert_eq!(envs.len(), 1);
        assert_eq!(envs[0].technologie_assistance.as_deref(), Some("JAWS 2025"));
        assert_eq!(envs[0].systeme, None);
    }

    #[test]
    fn un_environnement_deja_declare_n_est_pas_duplique() {
        let manual = environnement_test(Some("Firefox"), Some("NVDA"));
        let preuve = preuve_screenreader(Some("NVDA 2026.3.1 + Firefox 141.0"));
        let envs = super::environnements_utilises_avec_preuves(None, &[manual], &[preuve]);
        assert_eq!(
            envs.len(),
            1,
            "la déclaration manuelle gagne versions incluses"
        );
        assert_eq!(envs[0].technologie_assistance.as_deref(), Some("NVDA"));
    }

    #[test]
    fn un_environnement_absent_ou_malforme_est_ignore_sans_panique() {
        let preuves = [
            preuve_screenreader(None),
            preuve_screenreader(Some("NVDA sans navigateur")),
            preuve_screenreader(Some("NVDA 2026.3.1 + Firefox 141.0")),
        ];
        let envs = super::environnements_utilises_avec_preuves(None, &[], &preuves);
        assert_eq!(envs.len(), 1, "seul l'environnement bien formé est déclaré");
        assert_eq!(envs[0].navigateur.as_deref(), Some("Firefox 141.0"));
    }

    #[test]
    fn un_environnement_avec_espaces_irreguliers_est_quand_meme_reconnu() {
        // L'en-tête `# environnement:` du journal est saisi à la main : un
        // écart de mise en espaces ne doit pas taire une technologie utilisée.
        let preuves = [
            preuve_screenreader(Some("NVDA   2026.3.1 +  Firefox   141.0")),
            preuve_screenreader(Some("VoiceOver 26.2+Safari 26.2")),
        ];
        let envs = super::environnements_utilises_avec_preuves(None, &[], &preuves);
        assert_eq!(envs.len(), 2);
        assert_eq!(
            envs[0].technologie_assistance.as_deref(),
            Some("NVDA 2026.3.1")
        );
        assert_eq!(envs[0].navigateur.as_deref(), Some("Firefox 141.0"));
        assert_eq!(
            envs[1].technologie_assistance.as_deref(),
            Some("VoiceOver 26.2")
        );
        assert_eq!(envs[1].navigateur.as_deref(), Some("Safari 26.2"));
    }

    #[test]
    fn l_ordre_des_environnements_est_celui_des_preuves_sans_doublon() {
        let preuves = [
            preuve_screenreader(Some("NVDA 2026.3.1 + Firefox 141.0")),
            preuve_screenreader(Some("NVDA 2026.3.1 + Firefox 141.0")),
            preuve_screenreader(Some("VoiceOver 26.2 + Safari 26.2")),
        ];
        let envs = super::environnements_utilises_avec_preuves(None, &[], &preuves);
        assert_eq!(envs.len(), 2);
        assert_eq!(
            envs[0].technologie_assistance.as_deref(),
            Some("NVDA 2026.3.1")
        );
        assert_eq!(
            envs[1].technologie_assistance.as_deref(),
            Some("VoiceOver 26.2")
        );
    }

    #[test]
    fn une_preuve_hors_screenreader_ne_declare_rien() {
        let mut preuve = preuve_screenreader(Some("NVDA 2026.3.1 + Firefox 141.0"));
        preuve.plugin = "contrast".into();
        let envs = super::environnements_utilises_avec_preuves(None, &[], &[preuve]);
        assert!(
            envs.is_empty(),
            "seules les preuves screenreader-* comptent"
        );
    }
}
