//! Audit RGESN (ticket #612, ADR 0008 accepté) : le référentiel 2024 est chargé
//! en données, les contrôles déclarés dans `controles.toml`, et **rien ne
//! s'affirme sans preuve**.
//!
//! État honnête de la version 1 :
//! - vingt-neuf contrôles déclarés dans `controles.toml`, portés par la capture
//!   réseau : `rgesn:6.1` (poids/requêtes, seuils de l'agence — assisté,
//!   plafonné « à revoir » tant qu'ils ne sont pas fixés), `rgesn:6.3`
//!   (compression — peut conclure non-conforme), `rgesn:4.8` (polices — peut
//!   conclure sur les deux seuils cités par la fiche), `rgesn:5.1` (formats
//!   d'image, motif à examiner, ne conclut jamais seul), `rgesn:6.7`
//!   (ressources statiques, manquement prouvable, mais le silence ne vaut pas
//!   conformité), `rgesn:3.3` (HTTPS observable ; IPv6/TLS 1.3 seulement s'ils
//!   sont vus dans la capture), `rgesn:6.2` (réutilisation du cache non
//!   observable dans Obscura 0.2.4) et vingt-deux contrôles complémentaires
//!   (médias, images, services tiers, formulaires, notifications, profil
//!   matériel, connexion bas débit, navigateur, responsive) qui lèvent des
//!   motifs à revoir sans inventer de verdict ;
//! - 6.3, 4.8, 3.3 (HTTPS) et 6.5 (ressources inutilisées) sont les seuls
//!   contrôles dont la fiche autorise une conclusion de conformité, et elle
//!   n'est rendue que sur mesure complète (voir `checks.rs`) ; les 51 critères
//!   sans contrôle sortent « à revoir » : leur preuve est hors de portée d'un
//!   audit automatisé v1 (déclaration d'écoconception, contrat d'hébergement,
//!   jugement éditorial) ;
//! - **aucun taux de conformité n'est calculé.** Un taux est une affirmation :
//!   comme pour le RGAA (cap « partielle », `coverage_percent`), il n'apparaît
//!   que lorsqu'une couverture réelle le porte. Publier un score RGESN sur
//!   vingt-neuf contrôles serait une non-conformité inventée dans 51 branches.

pub mod checks;
pub mod declaration;
pub mod page;
pub mod preuve;
pub mod rapport_markdown;

use declaration::{Declaration, DeclarationStatut};
use rgaa_audit_performance::AuditeurPerformance;
use rgaa_core::{CriterionStatus, MappingRgesn, NaturePreuve, QualifiedId, RgesnCatalog};
use rgaa_obscura::NetworkCapture;
use serde::Serialize;

const CONTROLES_TOML: &str = include_str!("../controles.toml");

/// Niveau d'automatisation d'un contrôle, comme le plan #612.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Automatisation {
    Automatique,
    Assiste,
    Irreductible,
}

/// Un contrôle déclaré, servi par une mesure et rattaché à un critère du
/// référentiel chargé.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ControleRgesn {
    pub id: String,
    pub critere: QualifiedId,
    pub automatisation: Automatisation,
    /// Identifiant `nom@revision` du contrôle mesurable (`src/checks.rs`).
    #[serde(default)]
    pub check: Option<String>,
    /// Un contrôle qui ne peut pas établir la conformité ne lève que des
    /// manquements ou des motifs : son silence ne vaut pas `Pass`.
    #[serde(default)]
    pub etablit_conformite: bool,
    /// Codes de motif stables que ce contrôle peut émettre.
    #[serde(default)]
    pub motifs: Vec<String>,
    pub source: String,
    pub preuve: String,
    pub limite: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ReferentielControles {
    pub schema_version: u32,
    pub referentiel: String,
    pub version_referentiel: String,
    /// Hôtes considérés « contrôlés par le service » pour les contrôles
    /// réseau. Absent : tout hôte du domaine enregistrable du document.
    #[serde(default)]
    pub domaines_controles: Vec<String>,
    pub controles: Vec<ControleRgesn>,
}

/// Le référentiel des contrôles, chargé une fois et validé : chaque critère
/// servi existe dans `RgesnCatalog`, et le fichier parle bien du RGESN.
///
/// # Errors
/// TOML malformé, référentiel autre que `rgesn`, critère inconnu du catalogue.
pub fn controles() -> Result<&'static ReferentielControles, String> {
    static CONTROLES: std::sync::OnceLock<Result<ReferentielControles, String>> =
        std::sync::OnceLock::new();
    CONTROLES
        .get_or_init(|| {
            let parsed: ReferentielControles = toml::from_str(CONTROLES_TOML)
                .map_err(|e| format!("controles.toml invalide : {e}"))?;
            if parsed.referentiel != "rgesn" {
                return Err(format!(
                    "controles.toml déclare le référentiel {:?}, pas rgesn",
                    parsed.referentiel
                ));
            }
            if parsed.version_referentiel != RgesnCatalog::version() {
                return Err(format!(
                    "controles.toml vise le référentiel {} mais le catalogue chargé est {}",
                    parsed.version_referentiel,
                    RgesnCatalog::version()
                ));
            }
            for controle in &parsed.controles {
                if controle.critere.referential() != "rgesn" {
                    return Err(format!(
                        "le contrôle {} ne sert pas un critère rgesn ({})",
                        controle.id, controle.critere
                    ));
                }
                if RgesnCatalog::by_id(&controle.critere.to_string()).is_none() {
                    return Err(format!(
                        "le contrôle {} sert le critère {} absent du catalogue",
                        controle.id, controle.critere
                    ));
                }
            }
            Ok(parsed)
        })
        .as_ref()
        .map_err(|e| e.clone())
}

/// Le statut d'une exigence (unité réellement jugeable, `6.3/compression-texte`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatutExigence {
    pub id: String,
    /// Nature de la preuve qui peut trancher cette exigence, telle que déclarée
    /// dans le mapping (`mesure`, `configuration`, `declaration`).
    pub nature: Option<NaturePreuve>,
    pub statut: CriterionStatus,
    /// Verdict proposé par une déclaration non encore confirmée, ou échue.
    pub proposition: Option<CriterionStatus>,
    /// Une réponse déclarative confirmée par une personne rend le verdict établi.
    pub etabli: bool,
    pub provenance: Option<String>,
    /// Codes de motifs stables émis par le contrôle, avec leur sujet.
    #[serde(default)]
    pub motifs: Vec<checks::Motif>,
    pub justification: String,
}

/// Le statut d'un critère RGESN pour cet audit. Le verdict du critère est le
/// plus prudent de ses exigences (une seule exigence en échec fait échouer le
/// critère ; toutes conformes le rendent conforme).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatutCritere {
    /// Identifiant canonique `rgesn:theme.numero`.
    pub id: String,
    pub priorite: Option<String>,
    pub statut: CriterionStatus,
    /// Le contrôle qui a produit le verdict, s'il existe.
    pub controle: Option<String>,
    pub justification: String,
    /// Exigences découvertes dans le mapping : les 78 critères sont découpés
    /// en rév. 4. Une liste vide signifierait un mapping non chargé, pas un
    /// critère sans preuve.
    #[serde(default)]
    pub exigences: Vec<StatutExigence>,
    /// Motifs de tous les contrôles ayant contribué au verdict du critère.
    #[serde(default)]
    pub motifs: Vec<checks::Motif>,
}

/// L'audit RGESN complet d'un service : un statut par critère du référentiel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RapportRgesn {
    pub version_referentiel: String,
    /// Empreinte canonique de la capture **masquée** : la preuve de ce qui a
    /// été mesuré, sans secret. `None` si aucune capture n'a été fournie.
    #[serde(default)]
    pub empreinte_capture: Option<String>,
    /// Empreinte canonique de la déclaration prise en compte, le cas
    /// échéant : la déclaration exacte qui étaye les verdicts établis.
    #[serde(default)]
    pub empreinte_declaration: Option<String>,
    /// Date d'évaluation (`AAAA-MM-JJ`) : la date à laquelle les validités
    /// (`expire_le`) ont été comparées. `None` quand elle n'est pas fournie.
    #[serde(default)]
    pub date_evaluation: Option<String>,
    pub criteres: Vec<StatutCritere>,
}

impl RapportRgesn {
    /// Audite tous les critères du référentiel, sans déclaration d'équipe.
    /// `capture` est la capture réseau de la page, `page_evidence` est la preuve
    /// de page optionnelle (DOM, médias, formulaires, etc.), et une preuve de
    /// configuration optionnelle (infra, CI/CD, DB). Aucune requête n'est faite
    /// ici : l'audit ne télécharge rien.
    #[must_use]
    pub fn auditer(
        capture: Option<&NetworkCapture>,
        page_evidence: Option<&page::PageEvidence>,
    ) -> Self {
        let mut rapport =
            Self::auditer_avec_config(capture, page_evidence, None, None, "9999-12-31", None, None);
        rapport.date_evaluation = None;
        rapport
    }

    /// Audite avec une déclaration d'équipe, une date d'évaluation
    /// (`AAAA-MM-JJ`), une preuve de page optionnelle, et, optionnellement,
    /// les seuils du contrôle de performance (sinon, le verdict de 6.1 reste
    /// « à revoir »). Une réponse déclarative **propose** un verdict ; une
    /// confirmation signée par la clé de l'équipe le rend **établi**. Une
    /// réponse échue ne propose que. Le résultat ne porte toujours aucun score :
    /// la conformité RGESN n'est pas une mesure que l'outil puisse calculer.
    #[must_use]
    pub fn auditer_avec(
        capture: Option<&NetworkCapture>,
        page_evidence: Option<&page::PageEvidence>,
        declaration: Option<&Declaration>,
        date: &str,
        seuils: Option<&rgaa_audit_performance::Seuils>,
        cle_signature: Option<&rgaa_core::ReviewSigningKey>,
    ) -> Self {
        Self::auditer_avec_config(
            capture,
            page_evidence,
            None,
            declaration,
            date,
            seuils,
            cle_signature,
        )
    }

    /// Variante de [`Self::auditer_avec`] avec une preuve de configuration.
    #[must_use]
    pub fn auditer_avec_config(
        capture: Option<&NetworkCapture>,
        page_evidence: Option<&page::PageEvidence>,
        config_evidence: Option<&rgaa_config_collector::ConfigEvidence>,
        declaration: Option<&Declaration>,
        date: &str,
        seuils: Option<&rgaa_audit_performance::Seuils>,
        cle_signature: Option<&rgaa_core::ReviewSigningKey>,
    ) -> Self {
        let controles_ok = controles().ok();
        // Hôtes « contrôlés par le service » : ceux déclarés dans
        // `controles.toml`, sinon tout hôte du domaine enregistrable du
        // document chargé.
        // Hôtes « contrôlés par le service » : ceux qui partagent le domaine
        // enregistrable du document, plus ceux déclarés explicitement dans
        // `controles.toml` (`domaines_controles`, p. ex. un CDN tiers du service).
        let domaines_controles: Vec<String> = controles_ok
            .map(|c| c.domaines_controles.clone())
            .unwrap_or_default();
        let declaration_hors_perimetre = declaration_hors_perimetre(declaration, capture);
        let mut criteres = Vec::with_capacity(RgesnCatalog::count());
        for theme in RgesnCatalog::all() {
            for critere in &theme.criteria {
                let id = critere.id("rgesn", theme.number);
                let controle = controles_ok.and_then(|c| {
                    c.controles
                        .iter()
                        .find(|controle| controle.critere.to_string() == id)
                });
                let mapping = MappingRgesn::pour_criterion(&id);
                let mut exigences = Vec::with_capacity(mapping.len());
                for exigence in mapping {
                    let contexte = ContexteAudit {
                        date,
                        hotes: &domaines_controles,
                        page_evidence,
                        cle_signature,
                        declaration_hors_perimetre: declaration_hors_perimetre.as_deref(),
                        seuils,
                        config_evidence,
                    };
                    exigences.push(statut_exigence(
                        exigence,
                        declaration,
                        capture,
                        controle,
                        &contexte,
                    ));
                }

                let (statut, justification) = if !exigences.is_empty() {
                    (
                        reduire_exigences(&exigences),
                        format!(
                            "{} exigence(s) découpée(s) dans le mapping : le verdict du critère \
                             est le plus prudent de ses exigences",
                            exigences.len()
                        ),
                    )
                } else {
                    // Vérifie si le contrôle est un contrôle basé sur la preuve de page.
                    let est_controle_page = controle
                        .as_ref()
                        .and_then(|c| c.check.as_deref())
                        .is_some_and(|check_id| {
                            matches!(
                                check_id.split('@').next().unwrap_or(check_id),
                                "technologies-standards"
                                    | "composants-natifs"
                                    | "medias-pertinents"
                                    | "format-saisie-page"
                                    | "fichiers-annonces"
                                    | "info-impact"
                                    | "pas-dark-patterns"
                                    | "controles-usage"
                                    | "definition-video-page"
                            )
                        });
                    match (controle, capture) {
                        // Contrôle basé sur la preuve de page.
                        (Some(controle), _) if est_controle_page => {
                            let check = checks::run_page(
                                controle.check.as_deref().unwrap(),
                                capture.unwrap_or(&NetworkCapture::default()),
                                &domaines_controles,
                                page_evidence,
                            )
                            .unwrap_or_else(|| {
                                panic!("check page inexistant : {:?}", controle.check)
                            });
                            let statut =
                                statut_depuis_check(&check, controle.etablit_conformite);
                            let justification = format!(
                                "{} : {} observation(s), motifs {:?}. {}",
                                controle.id,
                                check.observations.len(),
                                check.motifs.iter().map(|m| m.code).collect::<Vec<_>>(),
                                controle.limite
                            );
                            (statut, justification)
                        }
                        // Un contrôle mesurable déclaré dans controles.toml (capture réseau).
                        (Some(controle), Some(capture)) if controle.check.is_some() => {
                            let check = checks::run(
                                controle.check.as_deref().unwrap(),
                                capture,
                                &domaines_controles,
                            )
                            .unwrap_or_else(|| {
                                panic!("check inexistant : {:?}", controle.check)
                            });
                            let statut =
                                statut_depuis_check(&check, controle.etablit_conformite);
                            let justification = format!(
                                "{} : {} observation(s), motifs {:?}. {}",
                                controle.id,
                                check.observations.len(),
                                check.motifs.iter().map(|m| m.code).collect::<Vec<_>>(),
                                controle.limite
                            );
                            (statut, justification)
                        }
                        // Le contrôle de performance mesure ce que la capture a vu.
                        // Même règle qu'un contrôle mesuré : sans le drapeau
                        // `etablit_conformite`, un `Pass` devient « à revoir ».
                        (Some(controle), Some(capture)) => {
                            let rapport = match seuils {
                                Some(seuils) => {
                                    AuditeurPerformance::auditer_avec_seuils(capture, seuils)
                                }
                                None => AuditeurPerformance::auditer(capture),
                            };
                            let statut = if rapport.statut == CriterionStatus::Pass
                                && !controle.etablit_conformite
                            {
                                CriterionStatus::NeedsReview
                            } else {
                                rapport.statut
                            };
                            let justification = format!(
                                "{} : {}. {}",
                                controle.id, rapport.libelle, controle.limite
                            );
                            (statut, justification)
                        }
                        // Le contrôle est déclaré mais aucune capture : pas une
                        // observation d'absence, la mesure n'a pas tournée.
                        (Some(controle), None) => (
                            CriterionStatus::NotTested,
                            format!(
                                "{} : aucune capture réseau fournie — mesure non exécutée. {}",
                                controle.id, controle.limite
                            ),
                        ),
                        // Aucun contrôle v1 : un critère sans preuve est un critère
                        // à revoir, jamais conforme.
                        (None, _) => (
                            CriterionStatus::NeedsReview,
                            "à revoir : aucun contrôle automatisé en version 1 ; la preuve exigée \
                             par le référentiel (déclaration d'écoconception, contrat d'hébergement \
                             ou jugement éditorial) est hors de portée de l'audit automatisé"
                                .to_owned(),
                        ),
                    }
                };
                let motifs: Vec<checks::Motif> = if !exigences.is_empty() {
                    exigences
                        .iter()
                        .flat_map(|exigence| exigence.motifs.iter().cloned())
                        .collect()
                } else {
                    let check_id = controle.and_then(|c| c.check.as_deref());
                    let est_page = check_id.is_some_and(|id| {
                        matches!(
                            id.split('@').next().unwrap_or(id),
                            "technologies-standards"
                                | "composants-natifs"
                                | "medias-pertinents"
                                | "format-saisie-page"
                                | "fichiers-annonces"
                                | "info-impact"
                                | "pas-dark-patterns"
                                | "controles-usage"
                                | "definition-video-page"
                        )
                    });
                    if est_page {
                        check_id
                            .zip(Some(capture.unwrap_or(&NetworkCapture::default())))
                            .and_then(|(id, cap)| {
                                checks::run_page(id, cap, &domaines_controles, page_evidence)
                            })
                            .map_or_else(Vec::new, |resultat| resultat.motifs)
                    } else {
                        check_id
                            .zip(capture)
                            .and_then(|(id, capture)| checks::run(id, capture, &domaines_controles))
                            .map_or_else(Vec::new, |resultat| resultat.motifs)
                    }
                };
                criteres.push(StatutCritere {
                    id,
                    priorite: critere.priorite.clone(),
                    statut,
                    controle: controle.map(|c| c.id.clone()),
                    justification,
                    exigences,
                    motifs,
                });
            }
        }
        let empreinte_capture = capture.and_then(|capture| {
            serde_json::to_value(capture).ok().map(|mut valeur| {
                preuve::masquer(&mut valeur);
                preuve::empreinte_contenu(&valeur)
            })
        });
        Self {
            version_referentiel: RgesnCatalog::version().to_owned(),
            empreinte_capture,
            empreinte_declaration: declaration.map(Declaration::empreinte),
            date_evaluation: Some(date.to_owned()),
            criteres,
        }
    }
}

/// Convertit l'issue d'un contrôle en statut. Un `SansObjet` qui porte des
/// motifs n'est pas « non applicable » : il y a quelque chose à examiner, donc
/// « à revoir ». Un contrôle qui ne peut pas établir la conformité ne produit
/// jamais `Pass` sur son seul silence.
fn statut_depuis_check(
    resultat: &checks::ResultatCheck,
    etablit_conformite: bool,
) -> CriterionStatus {
    match resultat.issue {
        checks::Issue::Conforme if etablit_conformite => CriterionStatus::Pass,
        checks::Issue::Conforme => CriterionStatus::NeedsReview,
        checks::Issue::NonConforme => CriterionStatus::Fail,
        checks::Issue::SansObjet if !resultat.motifs.is_empty() => CriterionStatus::NeedsReview,
        checks::Issue::SansObjet => CriterionStatus::NotApplicable,
        checks::Issue::NonEvalue => CriterionStatus::NotTested,
    }
}

/// Contexte commun à toutes les exigences d'un audit : ce qui est vrai pour
/// toute l'audit — la date, les hôtes contrôlés, la clé du relecteur, la
/// portée de la déclaration, l'évidence de configuration — et non pour une
/// exigence en particulier.
struct ContexteAudit<'a> {
    date: &'a str,
    hotes: &'a [String],
    page_evidence: Option<&'a page::PageEvidence>,
    cle_signature: Option<&'a rgaa_core::ReviewSigningKey>,
    declaration_hors_perimetre: Option<&'a str>,
    seuils: Option<&'a rgaa_audit_performance::Seuils>,
    config_evidence: Option<&'a rgaa_config_collector::ConfigEvidence>,
}

/// Verdict d'une exigence : mesure, déclaration ou configuration projet.
fn statut_exigence(
    exigence: &rgaa_core::Exigence,
    declaration: Option<&Declaration>,
    capture: Option<&NetworkCapture>,
    controle: Option<&ControleRgesn>,
    contexte: &ContexteAudit<'_>,
) -> StatutExigence {
    let ContexteAudit {
        date,
        hotes,
        page_evidence,
        cle_signature,
        declaration_hors_perimetre,
        seuils,
        config_evidence,
    } = *contexte;
    let base =
        |statut: CriterionStatus, justification: String, provenance: Option<&str>| StatutExigence {
            id: exigence.id.clone(),
            nature: Some(exigence.nature),
            statut,
            proposition: None,
            etabli: false,
            provenance: provenance.map(str::to_owned),
            motifs: Vec::new(),
            justification,
        };

    match exigence.nature {
        NaturePreuve::Mesure => {
            // Sans capture, aucune mesure n'a tourné : « non évalué », jamais
            // une absence d'observation présentée comme conforme ou sans objet.
            if capture.is_none() {
                return base(
                    CriterionStatus::NotTested,
                    "aucune capture réseau fournie — mesure non exécutée".to_owned(),
                    None,
                );
            }
            // Le mapping porte l'identifiant `nom@revision` du contrôle : on
            // l'exécute, ou on dit explicitement qu'il n'existe pas encore.
            // Ce que l'exigence déclare prime : le TOML ne fait que fournir le
            // drapeau de conformité, et seulement si son identifiant de
            // contrôle est le même que celui de l'exigence.
            let exigence_check = exigence.controle();
            let toml_check = controle.and_then(|c| c.check.as_deref());
            let (check_id, politique_toml) = match (exigence_check, toml_check) {
                (Some(ex), Some(toml)) if ex == toml => (Some(ex), true),
                (Some(ex), _) => (Some(ex), false),
                (None, toml) => (toml, true),
            };
            if let (Some(id), Some(capture)) = (check_id, capture) {
                let resultat_check = if matches!(
                    id.split('@').next().unwrap_or(id),
                    "technologies-standards"
                        | "composants-natifs"
                        | "medias-pertinents"
                        | "format-saisie-page"
                        | "fichiers-annonces"
                        | "info-impact"
                        | "pas-dark-patterns"
                        | "controles-usage"
                        | "definition-video-page"
                ) {
                    checks::run_page(id, capture, hotes, page_evidence)
                } else {
                    checks::run(id, capture, hotes)
                };
                if let Some(resultat_check) = resultat_check {
                    let statut = statut_depuis_check(
                        &resultat_check,
                        controle.is_some_and(|c| c.etablit_conformite) && politique_toml,
                    );
                    let mut resultat = base(
                        statut,
                        format!(
                            "{} : {} observation(s), motifs {:?}",
                            id,
                            resultat_check.observations.len(),
                            resultat_check
                                .motifs
                                .iter()
                                .map(|motif| motif.code)
                                .collect::<Vec<_>>()
                        ),
                        Some("mesure"),
                    );
                    resultat.etabli = matches!(
                        resultat.statut,
                        CriterionStatus::Pass | CriterionStatus::Fail
                    );
                    resultat.motifs = resultat_check.motifs;
                    return resultat;
                }
            }
            // Un contrôle de performance déclaré sans `check` (6.1) est
            // servi par l'auditeur de performance, avec les seuils de l'agence.
            if check_id.is_none() {
                if let Some(controle) = controle {
                    let capture = capture.expect("capture vérifiée plus haut");
                    let rapport = match seuils {
                        Some(seuils) => {
                            rgaa_audit_performance::AuditeurPerformance::auditer_avec_seuils(
                                capture, seuils,
                            )
                        }
                        None => rgaa_audit_performance::AuditeurPerformance::auditer(capture),
                    };
                    let statut = if rapport.statut == CriterionStatus::Pass
                        && !controle.etablit_conformite
                    {
                        CriterionStatus::NeedsReview
                    } else {
                        rapport.statut
                    };
                    let mut resultat = base(
                        statut,
                        format!("{} : {}", controle.id, rapport.libelle),
                        Some("mesure"),
                    );
                    resultat.etabli = matches!(
                        resultat.statut,
                        CriterionStatus::Pass | CriterionStatus::Fail
                    );
                    return resultat;
                }
            }
            let nom = check_id.map_or("aucun contrôle déclaré".to_owned(), |name| {
                format!("contrôle {name} non implémenté en version 1")
            });
            base(
                CriterionStatus::NeedsReview,
                format!("à revoir : {nom} — aucune mesure ne tranche cette exigence"),
                None,
            )
        }
        NaturePreuve::Declaration => {
            if let Some(service) = declaration_hors_perimetre {
                return base(
                    CriterionStatus::NeedsReview,
                    format!(
                        "à revoir : déclaration d'un autre service (déclaré pour `{service}`) — non applicable à l'audit en cours"
                    ),
                    None,
                );
            }
            let Some(reponse) =
                declaration.and_then(|d| d.statut_de(&exigence.id, date, cle_signature))
            else {
                return base(
                    CriterionStatus::NeedsReview,
                    "à revoir : aucune réponse de l'équipe pour cette exigence".to_owned(),
                    None,
                );
            };
            let DeclarationStatut {
                statut,
                etabli,
                expiree,
                auteur,
                justification,
                publication,
            } = reponse;
            let justification = if expiree {
                format!("à confirmer (proposé) : déclaration échue de {auteur} — {justification}")
            } else if etabli {
                format!("déclaration confirmée par {auteur} — {justification}")
            } else {
                format!("à confirmer (proposé par {auteur}) — {justification}")
            };
            let justification = match publication {
                Some(publication) if !publication.trim().is_empty() => {
                    format!("{justification} Publication : {publication}")
                }
                _ => justification,
            };
            let mut resultat = base(
                if etabli {
                    statut.clone()
                } else {
                    CriterionStatus::NeedsReview
                },
                justification,
                Some("declaration"),
            );
            resultat.etabli = etabli;
            if !etabli {
                resultat.proposition = Some(statut);
            }
            resultat
        }
        NaturePreuve::Configuration => {
            // Utilise l'évidence de configuration si disponible
            if let Some(config_evidence) = config_evidence {
                let resultat = rgaa_config_collector::evaluate_configuration_requirement(
                    &exigence.id,
                    Some(config_evidence),
                );
                let statut = resultat.status;
                StatutExigence {
                    id: exigence.id.clone(),
                    nature: Some(exigence.nature),
                    etabli: matches!(&statut, CriterionStatus::Pass | CriterionStatus::Fail),
                    statut,
                    proposition: None,
                    provenance: Some("configuration".into()),
                    motifs: Vec::new(),
                    justification: resultat.evidence.join(" ; "),
                }
            } else {
                base(
                    CriterionStatus::NeedsReview,
                    "à revoir : la configuration du projet n'est pas fournie — impossible de trancher le critère configuration".to_owned(),
                    None,
                )
            }
        }
    }
}

/// La déclaration de l'équipe ne s'applique qu'au service qu'elle décrit
/// (champ `service`) : si la capture montre un document servi par un autre
/// domaine, la déclaration n'établit rien pour cet audit. `None` quand la
/// comparaison est impossible (pas de capture, pas de document, pas de
/// `service` déclaré) — la portée est alors indéterminée, pas élargie.
fn declaration_hors_perimetre(
    declaration: Option<&Declaration>,
    capture: Option<&NetworkCapture>,
) -> Option<String> {
    let declaration = declaration?;
    let service = declaration.service.as_ref()?;
    let capture = capture?;
    let document = capture
        .requests
        .iter()
        .find(|r| r.resource_type.as_deref() == Some("Document"))?;
    let hote = checks::host(&document.url);
    if hote.is_empty() {
        return None;
    }
    let hote_nu = hote.trim_start_matches("www.");
    let service = service.trim_start_matches("www.");
    // Comparaison stricte sur les sous-domaines : « app.exemple.fr » est dans
    // la portée de « exemple.fr », « autre.fr » ne l'est jamais.
    if hote_nu == service || hote_nu.ends_with(&format!(".{service}")) {
        return None;
    }
    Some(service.to_owned())
}

/// Le verdict du critère est le plus prudent de ses exigences.
fn reduire_exigences(exigences: &[StatutExigence]) -> CriterionStatus {
    if exigences
        .iter()
        .any(|exigence| exigence.statut == CriterionStatus::Fail)
    {
        return CriterionStatus::Fail;
    }
    if exigences
        .iter()
        .any(|exigence| exigence.statut == CriterionStatus::NotTested)
    {
        return CriterionStatus::NotTested;
    }
    if exigences
        .iter()
        .any(|exigence| exigence.statut == CriterionStatus::NeedsReview)
    {
        return CriterionStatus::NeedsReview;
    }
    if exigences
        .iter()
        .all(|exigence| exigence.statut == CriterionStatus::NotApplicable)
    {
        return CriterionStatus::NotApplicable;
    }
    CriterionStatus::Pass
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_obscura::NetworkRequest;
    use std::collections::HashSet;

    fn req(bytes: u64, kind: &str, content_type: &str, status: Option<u16>) -> NetworkRequest {
        NetworkRequest {
            id: bytes.to_string(),
            url: "https://example.test/a".into(),
            status,
            resource_type: Some(kind.into()),
            transferred_bytes: None,
            decoded_bytes: Some(bytes),
            third_party: false,
            remote_ip: None,
            tls_protocol: None,
            response_headers: std::collections::HashMap::from([(
                String::from("Content-Type"),
                content_type.into(),
            )]),
        }
    }

    fn capture(requests: Vec<NetworkRequest>) -> NetworkCapture {
        NetworkCapture {
            content_encoding_collecte: true,

            requests,
            cookies: None,
        }
    }

    fn sans_libelles_de_rendu(json: &str) {
        // R14 : aucune sortie ne présente les mesures comme des indicateurs de rendu.
        for interdit in ["Core Web Vitals", "LCP", "INP", "CLS"] {
            assert!(!json.contains(interdit), "libellé interdit : {interdit}");
        }
    }

    /// L'audit couvre tout le référentiel, exactement une ligne par critère.
    #[test]
    fn l_audit_couvre_les_78_criteres_une_fois_chacun() {
        let rapport = RapportRgesn::auditer(None, None);
        assert_eq!(rapport.version_referentiel, "2024");
        assert_eq!(rapport.criteres.len(), 78);
        let uniques: HashSet<&String> = rapport.criteres.iter().map(|c| &c.id).collect();
        assert_eq!(uniques.len(), 78);
    }

    /// Sans capture, le critère contrôlé n'est pas exécuté — jamais conclu.
    #[test]
    fn sans_capture_le_critere_controle_n_est_pas_execute() {
        let rapport = RapportRgesn::auditer(None, None);
        let six_un = rapport
            .criteres
            .iter()
            .find(|c| c.id == "rgesn:6.1")
            .expect("6.1 présent");
        assert_eq!(six_un.statut, CriterionStatus::NotTested);
        assert_eq!(six_un.controle.as_deref(), Some("rgesn.perf.structure"));
        assert!(six_un
            .exigences
            .iter()
            .filter(|ex| ex.nature == Some(rgaa_core::NaturePreuve::Mesure))
            .all(|ex| ex.justification.contains("aucune capture")));
    }

    /// Les critères sans contrôle v1 sortent « à revoir » : jamais Pass.
    #[test]
    fn les_criteres_sans_controle_sont_a_revoir() {
        let rapport = RapportRgesn::auditer(
            Some(&capture(vec![req(100, "Document", "text/html", Some(200))])),
            None,
        );
        let sans_controle: Vec<&StatutCritere> = rapport
            .criteres
            .iter()
            .filter(|c| c.controle.is_none())
            .collect();
        assert_eq!(
            sans_controle.len(),
            44,
            "78 critères − 34 contrôles uniques (certains critères ont plusieurs contrôles)"
        );
        for critere in &sans_controle {
            assert_eq!(
                critere.statut,
                CriterionStatus::NeedsReview,
                "{}",
                critere.id
            );
            if critere.exigences.is_empty() {
                assert!(critere.justification.contains("à revoir"), "{}", critere.id);
            } else {
                // Les critères découpés portent le « à revoir » sur chaque
                // exigence sans preuve, pas sur la phrase d'agrégation.
                assert!(
                    critere
                        .exigences
                        .iter()
                        .all(|ex| ex.justification.contains("revoir")
                            || ex.justification.contains("à confirmer")),
                    "{}",
                    critere.id
                );
            }
        }
    }

    /// Le critère contrôlé suit la mesure : échoue sur une page lourde, passe
    /// avec des seuils d'agence respectés — l'audit n'invente aucun seuil.
    #[test]
    fn le_critere_controle_suit_la_mesure_avec_les_seuils_de_l_agence() {
        let seuils_agence = rgaa_audit_performance::Seuils {
            poids_max_octets: Some(2 * 1024 * 1024),
            requetes_max: Some(80),
        };
        let lourde = capture(vec![
            req(2_000, "Document", "text/html", Some(200)),
            req(
                3 * 1024 * 1024,
                "Script",
                "application/javascript",
                Some(200),
            ),
        ]);
        let rapport = RapportRgesn::auditer(Some(&lourde), None);
        let six_un = rapport
            .criteres
            .iter()
            .find(|c| c.id == "rgesn:6.1")
            .unwrap();
        assert_eq!(six_un.statut, CriterionStatus::NeedsReview);
        assert!(six_un
            .exigences
            .iter()
            .filter(|ex| ex.nature == Some(rgaa_core::NaturePreuve::Mesure))
            .all(|ex| ex.statut == CriterionStatus::NeedsReview));

        // Avec les seuils de l'agence, la même page échoue franchement —
        // vérifié à travers l'API publique, pas en réimplémentant la mesure.
        let rapport_seuils = RapportRgesn::auditer_avec(
            Some(&lourde),
            None,
            None,
            "2026-12-17",
            Some(&seuils_agence),
            None,
        );
        let six_un_seuils = rapport_seuils
            .criteres
            .iter()
            .find(|c| c.id == "rgesn:6.1")
            .unwrap();
        assert_eq!(six_un_seuils.statut, CriterionStatus::Fail);
    }

    /// Les contrôles P1 lèvent des manquements prouvés ou des motifs à revoir,
    /// jamais un verdict non étayé, et le rapport les expose.
    #[test]
    fn les_controles_p1_sont_repris_dans_le_rapport_avec_leurs_motifs() {
        let textes_non_compresses: Vec<_> = (0..6)
            .map(|i| rgaa_obscura::NetworkRequest {
                id: i.to_string(),
                url: format!("https://example.test/f{i}.css"),
                status: Some(200),
                resource_type: Some("Stylesheet".to_owned()),
                transferred_bytes: None,
                decoded_bytes: Some(1000),
                third_party: false,
                remote_ip: None,
                tls_protocol: None,
                response_headers: std::collections::HashMap::from([(
                    "content-type".to_owned(),
                    "text/css".to_owned(),
                )]),
            })
            .collect();
        let mut requetes = vec![rgaa_obscura::NetworkRequest {
            id: "doc".to_owned(),
            url: "https://example.test/".to_owned(),
            status: Some(200),
            resource_type: Some("Document".to_owned()),
            transferred_bytes: None,
            decoded_bytes: Some(2000),
            third_party: false,
            remote_ip: None,
            tls_protocol: None,
            response_headers: std::collections::HashMap::from([(
                "content-type".to_owned(),
                "text/html".to_owned(),
            )]),
        }];
        requetes.extend(textes_non_compresses);
        for i in 0..5 {
            requetes.push(rgaa_obscura::NetworkRequest {
                id: format!("police-{i}"),
                url: format!("https://example.test/p{i}.woff2"),
                status: Some(200),
                resource_type: Some("Font".to_owned()),
                transferred_bytes: None,
                decoded_bytes: Some(100_000),
                third_party: false,
                remote_ip: None,
                tls_protocol: None,
                response_headers: std::collections::HashMap::from([(
                    "content-type".to_owned(),
                    "font/woff2".to_owned(),
                )]),
            });
        }
        requetes.push(req(500, "Image", "image/png", Some(200)));
        requetes.push(rgaa_obscura::NetworkRequest {
            id: "autre-domaine".to_owned(),
            url: "https://cdn.example.test/a.css".to_owned(),
            status: Some(200),
            resource_type: Some("Stylesheet".to_owned()),
            transferred_bytes: None,
            decoded_bytes: Some(100),
            third_party: false,
            remote_ip: None,
            tls_protocol: None,
            response_headers: std::collections::HashMap::from([(
                "content-type".to_owned(),
                "text/css".to_owned(),
            )]),
        });
        let capture = capture(requetes);
        let rapport = RapportRgesn::auditer(Some(&capture), None);

        let etat = |id: &str| {
            rapport
                .criteres
                .iter()
                .find(|c| c.id == id)
                .unwrap_or_else(|| panic!("{id} absent"))
        };
        assert_eq!(etat("rgesn:6.3").statut, CriterionStatus::Fail);
        assert!(etat("rgesn:6.3")
            .motifs
            .iter()
            .any(|m| m.code == "texte_non_compresse"));
        assert_eq!(etat("rgesn:4.8").statut, CriterionStatus::Fail);
        assert!(etat("rgesn:4.8")
            .motifs
            .iter()
            .any(|m| m.code == "trop_de_polices"));
        assert_eq!(
            etat("rgesn:5.1").statut,
            CriterionStatus::NeedsReview,
            "le format seul ne tranche pas 5.1"
        );
        assert!(etat("rgesn:5.1")
            .motifs
            .iter()
            .any(|m| m.code == "format_image_a_examiner"));
        assert_eq!(etat("rgesn:6.7").statut, CriterionStatus::Fail);
        assert!(etat("rgesn:6.7")
            .motifs
            .iter()
            .any(|m| m.code == "ressources_statiques_multi_domaines"));

        // Chaque identifiant de contrôle déclaré est exécutable sur une capture
        // pertinente. On vérifie seulement les contrôles applicables à la
        // capture de test (ceux qui lisent des données présentes dans la capture).
        let controles_testables = [
            "compression-texte",
            "polices-limitees",
            "formats-images",
            "ressources-statiques",
            "https",
            "ipv6",
            "tls-1-3",
            "cache-nouvel-acces",
            "definition-video",
            "compression-video",
            "mode-ecoute-seule",
            "format-audio",
            "revue-medias",
            "images-responsive",
            "ressources-inutilisees",
            "multi-ecrans",
            "capteurs-terminaux",
            "traitement-arriere-plan",
            "lecture-automatique",
            "pas-defilement-infini",
            "services-tiers",
            "performance-autocompletion",
            "format-saisie",
            "images-fichiers",
            "notifications",
            "profil-materiel",
            "connexion-bas-debit",
            "navigateur-version",
            "responsive",
        ];
        for id in controles_testables {
            assert!(
                checks::run(id, &capture, &[]).is_some(),
                "check {} non exécutable",
                id
            );
        }
    }

    /// La sortie ne contient jamais de libellé d'indicateur de rendu (R14).
    #[test]
    fn aucune_sortie_ne_porte_de_libelle_de_rendu() {
        let rapport = RapportRgesn::auditer(
            Some(&capture(vec![
                req(100, "Document", "text/html", Some(200)),
                req(200, "Image", "image/avif", Some(200)),
            ])),
            None,
        );
        let json = serde_json::to_string(&rapport).expect("sérialisable");
        sans_libelles_de_rendu(&json);
    }

    /// Aucun taux de conformité : la structure du rapport n'en porte pas (voir
    /// la documentation du module). Un seul contrôle ne peut pas fonder un score.
    #[test]
    fn le_rapport_ne_calcule_aucun_taux() {
        let json = serde_json::to_value(RapportRgesn::auditer(None, None)).expect("json");
        assert!(json.get("taux_global").is_none());
        assert!(json.get("taux_conformite").is_none());
        assert!(json.get("score").is_none());
    }

    /// Une déclaration d'équipe transforme les exigences « à revoir » en
    /// propositions, et une confirmation en verdict établi — sans jamais
    /// calculer de score.
    #[test]
    fn la_declaration_propose_puis_etablit_sans_score() {
        use rgaa_core::ReviewSigningKey;
        let cle = ReviewSigningKey::new(b"cle-de-test".to_vec());
        let mut declaration = Declaration::from_yaml(include_str!("../declaration-exemple.yaml"))
            .expect("déclaration valide");
        // L'équipe signe ses confirmations : c'est ce qui établit le verdict.
        for confirmation in &mut declaration.confirmations {
            let reponse = declaration
                .reponses
                .iter()
                .find(|r| r.exigence == confirmation.exigence)
                .expect("réponse confirmée");
            confirmation.empreinte_reponse = Declaration::empreinte_reponse(reponse);
            confirmation.signature =
                Declaration::signer_confirmation(&cle, &confirmation.empreinte_reponse);
        }
        let rapport = RapportRgesn::auditer_avec(
            None,
            None,
            Some(&declaration),
            "2026-12-17",
            None,
            Some(&cle),
        );

        let premiere = rapport
            .criteres
            .iter()
            .find(|c| c.id == "rgesn:1.3")
            .expect("1.3 présent");
        assert_eq!(
            premiere.statut,
            CriterionStatus::Pass,
            "confirmation établie"
        );
        assert_eq!(premiere.exigences.len(), 1);
        assert!(premiere
            .exigences
            .iter()
            .any(|ex| ex.etabli && ex.provenance.as_deref() == Some("declaration")));

        let protocoles = rapport
            .criteres
            .iter()
            .find(|c| c.id == "rgesn:3.3")
            .expect("3.3 présent");
        // Les trois exigences mesurées de 3.3 ne peuvent pas tourner sans
        // capture : le critère est « non évalué », pas « à revoir » encore.
        assert_eq!(protocoles.statut, CriterionStatus::NotTested);
        assert!(protocoles
            .exigences
            .iter()
            .any(|ex| ex.proposition == Some(CriterionStatus::Pass) && !ex.etabli));

        let compression = rapport
            .criteres
            .iter()
            .find(|c| c.id == "rgesn:6.3")
            .expect("6.3 présent");
        assert_eq!(compression.exigences.len(), 1);
        assert_eq!(compression.exigences[0].nature, Some(NaturePreuve::Mesure));
        assert_eq!(compression.statut, CriterionStatus::NotTested);

        sans_libelles_de_rendu(&serde_json::to_string(&rapport).unwrap());
        let json = serde_json::to_value(&rapport).unwrap();
        assert!(json.get("score").is_none());
    }

    /// Les 78 critères portent des exigences citées dans leur fiche (rév. 4) ;
    /// sans déclaration ni contrôle, ils restent « à revoir ».
    #[test]
    fn les_78_criteres_portent_des_exigences_citees() {
        let rapport = RapportRgesn::auditer(None, None);
        assert_eq!(
            rapport
                .criteres
                .iter()
                .filter(|c| !c.exigences.is_empty())
                .count(),
            78,
            "mapping rév. 4 : les 78 critères sont découpés"
        );
    }

    /// Règle du drop (mapping-rules.ts, rule 13) : tout contrôle cité dans le
    /// mapping est enregistré dans `checks.rs` — un identifiant orphelin ne
    /// doit jamais se taire silencieusement.
    #[test]
    fn les_checks_du_mapping_sont_enregistres() {
        let mapping = MappingRgesn::builtin().expect("mapping valide");
        let enregistres: std::collections::HashSet<_> = checks::DEFINITIONS
            .iter()
            .map(|definition| definition.id)
            .collect();
        for (criterion, exigences) in &mapping.exigences {
            for exigence in exigences {
                for check in &exigence.checks {
                    assert!(
                        enregistres.contains(check.as_str()),
                        "{} : check {} non enregistré",
                        exigence.id,
                        check
                    );
                }
            }
            let _ = criterion;
        }
    }

    /// Le référentiel des contrôles est validé : un critère absent du catalogue
    /// est refusé au chargement, pas à l'audit.
    #[test]
    fn les_controles_sont_valides_contre_le_catalogue() {
        let parsed = controles().expect("controles.toml valide");
        assert_eq!(parsed.referentiel, "rgesn");
        // 28 contrôles réseau + 10 contrôles page = 38 contrôles au total
        assert_eq!(
            parsed.controles.len(),
            38,
            "trente-huit contrôles en v1+page"
        );
        assert_eq!(parsed.controles[0].critere.to_string(), "rgesn:6.1");
        assert_eq!(parsed.controles[0].automatisation, Automatisation::Assiste);
        for controle in &parsed.controles {
            if let Some(check) = &controle.check {
                let nom = check.split('@').next().unwrap_or(check);
                let est_page = matches!(
                    nom,
                    "technologies-standards"
                        | "composants-natifs"
                        | "medias-pertinents"
                        | "format-saisie-page"
                        | "fichiers-annonces"
                        | "info-impact"
                        | "pas-dark-patterns"
                        | "controles-usage"
                        | "definition-video-page"
                );
                let ok = if est_page {
                    checks::run_page(check, &NetworkCapture::default(), &[], None).is_some()
                } else {
                    checks::run(check, &NetworkCapture::default(), &[]).is_some()
                };
                assert!(ok, "check inconnu : {check}");
            }
        }
        assert!(parsed
            .controles
            .iter()
            .find(|c| c.critere.to_string() == "rgesn:6.7")
            .is_some_and(|c| !c.etablit_conformite));
    }

    fn capture_documente(url: &str) -> NetworkCapture {
        NetworkCapture {
            content_encoding_collecte: true,
            requests: vec![NetworkRequest {
                id: "doc".into(),
                url: url.into(),
                status: Some(200),
                resource_type: Some("Document".into()),
                transferred_bytes: None,
                decoded_bytes: Some(1_000),
                third_party: false,
                remote_ip: None,
                tls_protocol: None,
                response_headers: std::collections::HashMap::new(),
            }],
            cookies: None,
        }
    }

    /// Une déclaration posée pour un autre service n'établit rien pour
    /// l'audit en cours ; la même déclaration s'applique au service déclaré.
    #[test]
    fn une_declaration_dun_autre_service_nest_pas_appliquee() {
        use rgaa_core::ReviewSigningKey;
        let cle = ReviewSigningKey::new(b"cle-de-test".to_vec());
        let mut declaration = Declaration::from_yaml(include_str!("../declaration-exemple.yaml"))
            .expect("déclaration valide");
        declaration.service = Some("exemple.fr".to_owned());
        for confirmation in &mut declaration.confirmations {
            let reponse = declaration
                .reponses
                .iter()
                .find(|r| r.exigence == confirmation.exigence)
                .expect("réponse confirmée");
            confirmation.empreinte_reponse = Declaration::empreinte_reponse(reponse);
            confirmation.signature =
                Declaration::signer_confirmation(&cle, &confirmation.empreinte_reponse);
        }

        let autre = RapportRgesn::auditer_avec(
            Some(&capture_documente("https://hors-service.test/")),
            None,
            Some(&declaration),
            "2026-12-17",
            None,
            Some(&cle),
        );
        let un_trois = autre
            .criteres
            .iter()
            .find(|c| c.id == "rgesn:1.3")
            .expect("1.3 présent");
        assert_eq!(un_trois.statut, CriterionStatus::NeedsReview);
        assert!(un_trois.exigences.iter().all(|ex| !ex.etabli));
        assert!(un_trois
            .exigences
            .iter()
            .any(|ex| ex.justification.contains("déclaration d'un autre service")));

        let meme = RapportRgesn::auditer_avec(
            Some(&capture_documente("https://app.exemple.fr/")),
            None,
            Some(&declaration),
            "2026-12-17",
            None,
            Some(&cle),
        );
        let un_trois = meme
            .criteres
            .iter()
            .find(|c| c.id == "rgesn:1.3")
            .expect("1.3 présent");
        assert_eq!(un_trois.statut, CriterionStatus::Pass);

        assert_eq!(
            meme.empreinte_declaration.as_deref(),
            Some(declaration.empreinte().as_str())
        );
        assert_eq!(meme.date_evaluation.as_deref(), Some("2026-12-17"));
        let markdown = crate::rapport_markdown::rendre(&meme);
        assert!(markdown.contains("Date d'évaluation"));
        assert!(markdown.contains("Déclaration prise en compte"));
    }
}
