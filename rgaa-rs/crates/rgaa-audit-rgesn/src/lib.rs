//! Audit RGESN (ticket #612, ADR 0008 accepté) : le référentiel 2024 est chargé
//! en données, les contrôles déclarés dans `controles.toml`, et **rien ne
//! s'affirme sans preuve**.
//!
//! État honnête de la version 1 :
//! - un seul contrôle automatisable existe (`rgesn.perf.structure`, mesure de la
//!   capture réseau, critère 6.1 « poids maximum et limite de requête par
//!   écran ») — assisté : ses mesures sont des preuves, son verdict reste
//!   plafonné « à revoir » tant que les seuils de l'agence ne sont pas fixés
//!   (même mécanique que #611) ;
//! - les 77 autres critères sortent « à revoir » : leur preuve est hors de
//!   portée d'un audit automatisé v1 (déclaration d'écoconception, contrat
//!   d'hébergement, jugement éditorial) ou le contrôle n'existe pas encore ;
//! - **aucun taux de conformité n'est calculé.** Un taux est une affirmation :
//!   comme pour le RGAA (cap « partielle », `coverage_percent`), il n'apparaît
//!   que lorsqu'une couverture réelle le porte. Publier un score RGESN sur un
//!   seul contrôle serait une non-conformité inventée dans 77 branches.

use rgaa_audit_performance::AuditeurPerformance;
use rgaa_core::{CriterionStatus, QualifiedId, RgesnCatalog};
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
    pub source: String,
    pub preuve: String,
    pub limite: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ReferentielControles {
    pub schema_version: u32,
    pub referentiel: String,
    pub version_referentiel: String,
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

/// Le statut d'un critère RGESN pour cette audit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatutCritere {
    /// Identifiant canonique `rgesn:theme.numero`.
    pub id: String,
    pub priorite: Option<String>,
    pub statut: CriterionStatus,
    /// Le contrôle qui a produit le verdict, s'il existe.
    pub controle: Option<String>,
    pub justification: String,
}

/// L'audit RGESN complet d'un service : un statut par critère du référentiel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RapportRgesn {
    pub version_referentiel: String,
    pub criteres: Vec<StatutCritere>,
}

impl RapportRgesn {
    /// Audite tous les critères du référentiel. `capture` est la capture réseau
    /// de la page (aucune requête n'est faite ici : l'audit ne télécharge rien,
    /// comme tout le moteur).
    #[must_use]
    pub fn auditer(capture: Option<&NetworkCapture>) -> Self {
        let controles_ok = controles().ok();
        let mut criteres = Vec::with_capacity(RgesnCatalog::count());
        for theme in RgesnCatalog::all() {
            for critere in &theme.criteria {
                let id = critere.id("rgesn", theme.number);
                let controle = controles_ok.and_then(|c| {
                    c.controles
                        .iter()
                        .find(|controle| controle.critere.to_string() == id)
                });
                let (statut, justification) = match (controle, capture) {
                    // Le contrôle de performance mesure ce que la capture a vu.
                    (Some(controle), Some(capture)) => {
                        let rapport = AuditeurPerformance::auditer(capture);
                        let justification =
                            format!("{} : {}. {}", controle.id, rapport.libelle, controle.limite);
                        (rapport.statut, justification)
                    }
                    // Le contrôle est déclaré mais aucune capture : pas une
                    // observation d'absence, la mesure n'a pas tourné.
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
                };
                criteres.push(StatutCritere {
                    id,
                    priorite: critere.priorite.clone(),
                    statut,
                    controle: controle.map(|c| c.id.clone()),
                    justification,
                });
            }
        }
        Self {
            version_referentiel: RgesnCatalog::version().to_owned(),
            criteres,
        }
    }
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
            response_headers: std::collections::HashMap::from([(
                String::from("Content-Type"),
                content_type.into(),
            )]),
        }
    }

    fn capture(requests: Vec<NetworkRequest>) -> NetworkCapture {
        NetworkCapture {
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
        let rapport = RapportRgesn::auditer(None);
        assert_eq!(rapport.version_referentiel, "2024");
        assert_eq!(rapport.criteres.len(), 78);
        let uniques: HashSet<&String> = rapport.criteres.iter().map(|c| &c.id).collect();
        assert_eq!(uniques.len(), 78);
    }

    /// Sans capture, le critère contrôlé n'est pas exécuté — jamais conclu.
    #[test]
    fn sans_capture_le_critere_controle_n_est_pas_execute() {
        let rapport = RapportRgesn::auditer(None);
        let six_un = rapport
            .criteres
            .iter()
            .find(|c| c.id == "rgesn:6.1")
            .expect("6.1 présent");
        assert_eq!(six_un.statut, CriterionStatus::NotTested);
        assert_eq!(six_un.controle.as_deref(), Some("rgesn.perf.structure"));
        assert!(six_un.justification.contains("aucune capture"));
    }

    /// Les 77 critères sans contrôle v1 sortent « à revoir » : jamais Pass.
    #[test]
    fn les_criteres_sans_controle_sont_a_revoir() {
        let rapport = RapportRgesn::auditer(Some(&capture(vec![req(
            100,
            "Document",
            "text/html",
            Some(200),
        )])));
        let sans_controle: Vec<&StatutCritere> = rapport
            .criteres
            .iter()
            .filter(|c| c.controle.is_none())
            .collect();
        assert_eq!(sans_controle.len(), 77);
        for critere in &sans_controle {
            assert_eq!(
                critere.statut,
                CriterionStatus::NeedsReview,
                "{}",
                critere.id
            );
            assert!(critere.justification.contains("à revoir"), "{}", critere.id);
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
        let rapport = RapportRgesn::auditer(Some(&lourde));
        let six_un = rapport
            .criteres
            .iter()
            .find(|c| c.id == "rgesn:6.1")
            .unwrap();
        assert_eq!(six_un.statut, CriterionStatus::NeedsReview);
        assert!(
            six_un.justification.contains("à revoir"),
            "sans seuil fixé dans la configuration par défaut, la mesure reste à revoir"
        );

        // Avec les seuils de l'agence, la même page échoue franchement.
        let mut avec_seuils = six_un.clone();
        avec_seuils.statut = rgaa_audit_performance::AuditeurPerformance::auditer_avec_seuils(
            &lourde,
            &seuils_agence,
        )
        .statut;
        assert_eq!(avec_seuils.statut, CriterionStatus::Fail);
    }

    /// La sortie ne contient jamais de libellé d'indicateur de rendu (R14).
    #[test]
    fn aucune_sortie_ne_porte_de_libelle_de_rendu() {
        let rapport = RapportRgesn::auditer(Some(&capture(vec![
            req(100, "Document", "text/html", Some(200)),
            req(200, "Image", "image/avif", Some(200)),
        ])));
        let json = serde_json::to_string(&rapport).expect("sérialisable");
        sans_libelles_de_rendu(&json);
    }

    /// Aucun taux de conformité : la structure du rapport n'en porte pas (voir
    /// la documentation du module). Un seul contrôle ne peut pas fonder un score.
    #[test]
    fn le_rapport_ne_calcule_aucun_taux() {
        let json = serde_json::to_value(RapportRgesn::auditer(None)).expect("json");
        assert!(json.get("taux_global").is_none());
        assert!(json.get("taux_conformite").is_none());
        assert!(json.get("score").is_none());
    }

    /// Le référentiel des contrôles est validé : un critère absent du catalogue
    /// est refusé au chargement, pas à l'audit.
    #[test]
    fn les_controles_sont_valides_contre_le_catalogue() {
        let parsed = controles().expect("controles.toml valide");
        assert_eq!(parsed.referentiel, "rgesn");
        assert_eq!(parsed.controles.len(), 1, "un seul contrôle en v1");
        assert_eq!(parsed.controles[0].critere.to_string(), "rgesn:6.1");
        assert_eq!(parsed.controles[0].automatisation, Automatisation::Assiste);
    }
}
