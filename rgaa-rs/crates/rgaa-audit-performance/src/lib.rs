//! Audit structurel des ressources observées par Obscura (F-AUD-8).
//! Les mesures ne sont pas des indicateurs de rendu : redirections et échecs réseau sont hors périmètre.
//!
//! Les seuils ne sont jamais inventés par le code (#611) : ils sont lus dans
//! [`Seuils::builtin`] (`seuils.toml`, expédié vide, à remplir par l'agence ou par un
//! référentiel confirmé — voir l'ADR 0008). Tant qu'un seuil n'est pas fixé, le contrôle
//! mesure, expose ses preuves et reste « à revoir » ; un dépassement d'un seuil *configuré*
//! reste un échec prouvé, mais un silence de seuil ne valide rien.

use rgaa_core::CriterionStatus;
use rgaa_obscura::NetworkCapture;
use serde::Serialize;
use std::collections::BTreeSet;

pub const CONTROLE_ID: &str = "perf.structure";

/// Seuils du contrôle, lus dans `seuils.toml`. `None` = seuil non fixé : la
/// dimension n'est pas validée et le contrôle reste « à revoir » (#611).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Seuils {
    /// Poids total maximal décompressé, toutes requêtes réussies confondues.
    pub poids_max_octets: Option<u64>,
    /// Nombre maximal de requêtes réseau réussies.
    pub requetes_max: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
struct SeuilsToml {
    #[serde(default)]
    poids_max_octets: Option<u64>,
    #[serde(default)]
    requetes_max: Option<usize>,
}

impl Seuils {
    /// Fichier de données embarqué. Expédié **sans valeur** : les seuils sont fixés
    /// par l'agence (éditez `seuils.toml`) ou par un référentiel confirmé — jamais
    /// par le code (#611, ADR 0008).
    ///
    /// # Panics
    /// Si `seuils.toml` (fichier du dépôt, relus par les tests) ne parse plus.
    #[must_use]
    pub fn builtin() -> Self {
        Self::from_toml(include_str!("../seuils.toml")).expect("seuils.toml doit parser")
    }

    /// Lit les seuils depuis une chaîne TOML fournie à l'exécution (fichier de
    /// l'agence, configuration d'audit).
    ///
    /// # Errors
    /// Retourne l'erreur de parsing TOML si le fichier est malformé.
    pub fn from_toml(toml_str: &str) -> Result<Self, toml::de::Error> {
        let parsed: SeuilsToml = toml::from_str(toml_str)?;
        Ok(Self {
            poids_max_octets: parsed.poids_max_octets,
            requetes_max: parsed.requetes_max,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RapportPerformance {
    pub controle: &'static str,
    pub statut: CriterionStatus,
    pub poids_decompresse: u64,
    pub nombre_requetes: usize,
    pub formats_images: Vec<String>,
    pub libelle: String,
}

pub struct AuditeurPerformance;

impl AuditeurPerformance {
    /// Audit avec les seuils embarqués (`seuils.toml`). Sans seuils configurés,
    /// le verdict reste « à revoir » — la mesure reste émise (#611).
    #[must_use]
    pub fn auditer(capture: &NetworkCapture) -> RapportPerformance {
        Self::auditer_avec_seuils(capture, &Seuils::builtin())
    }

    /// Audit avec des seuils explicites. Conventions de verdict, dans l'ordre :
    ///
    /// 1. aucune requête `Document` réussie → la capture ne prouve rien sur la
    ///    page : [`CriterionStatus::NotTested`] (un outil absent n'est jamais un succès) ;
    /// 2. un seuil **configuré** est dépassé → [`CriterionStatus::Fail`] (un
    ///    manquement prouvé reste prouvé même si un autre seuil manque) ;
    /// 3. un seuil manque → [`CriterionStatus::NeedsReview`] (« à revoir ») ;
    /// 4. tous les seuils configurés et respectés → [`CriterionStatus::Pass`].
    #[must_use]
    pub fn auditer_avec_seuils(capture: &NetworkCapture, seuils: &Seuils) -> RapportPerformance {
        // Les redirections et les échecs ne font pas partie de la mesure structurelle.
        let requetes_reussies: Vec<_> = capture
            .requests
            .iter()
            .filter(|r| r.status.is_some_and(|status| (200..300).contains(&status)))
            .collect();
        let poids_decompresse = requetes_reussies
            .iter()
            .filter_map(|r| r.decoded_bytes)
            .sum();
        let nombre_requetes = requetes_reussies.len();
        let formats_images: Vec<String> = capture
            .requests
            .iter()
            .filter_map(|r| {
                let image = r.resource_type.as_deref() == Some("Image")
                    && r.status.is_some_and(|status| (200..300).contains(&status));
                let content_type = r
                    .response_headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                    .map(|(_, v)| v.split(';').next().unwrap_or(v).trim().to_owned());
                image.then_some(content_type).flatten()
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        // Sans requête Document réussie, la capture ne dit rien de la page :
        // la mesure n'est pas exploitable, quel que soit le seuil.
        let document_charge = requetes_reussies
            .iter()
            .any(|r| r.resource_type.as_deref() == Some("Document"));

        let (statut, motif) = if !document_charge {
            (
                CriterionStatus::NotTested,
                "aucune requête Document réussie : la mesure n'est pas exploitable".to_string(),
            )
        } else if let Some(depassements) = depassements(poids_decompresse, nombre_requetes, seuils)
        {
            (CriterionStatus::Fail, depassements)
        } else if seuils.poids_max_octets.is_none() || seuils.requetes_max.is_none() {
            (
                CriterionStatus::NeedsReview,
                "à revoir : seuil(s) non configuré(s) — mesure émise, pas de conclusion"
                    .to_string(),
            )
        } else {
            (CriterionStatus::Pass, String::new())
        };

        let seuils_appliques = match (seuils.poids_max_octets, seuils.requetes_max) {
            (Some(poids), Some(requetes)) => {
                format!("seuils appliqués : {poids} octets, {requetes} requêtes")
            }
            (Some(poids), None) => {
                format!("seuil appliqué : {poids} octets ; seuil de requêtes non configuré")
            }
            (None, Some(requetes)) => {
                format!("seuil de poids non configuré ; seuil appliqué : {requetes} requêtes")
            }
            (None, None) => "aucun seuil configuré".to_string(),
        };
        let conclusion = if motif.is_empty() {
            String::new()
        } else {
            format!(" {motif}.")
        };
        let libelle = format!(
            "Mesure structurelle : {poids_decompresse} octets décompressés, {nombre_requetes} \
             requêtes, {} format(s) d'image. {seuils_appliques}.{conclusion} \
             Redirections et échecs réseau hors périmètre.",
            formats_images.len()
        );

        RapportPerformance {
            controle: CONTROLE_ID,
            statut,
            poids_decompresse,
            nombre_requetes,
            formats_images,
            libelle,
        }
    }
}

/// Les dépassements de seuils *configurés*, ou `None` si aucun seuil configuré
/// n'est dépassé. Un dépassement est un manquement prouvé : il ne se dégrade pas
/// en revue parce qu'un autre seuil manque.
fn depassements(poids: u64, requetes: usize, seuils: &Seuils) -> Option<String> {
    let mut motifs = Vec::new();
    if let Some(max) = seuils.poids_max_octets {
        if poids > max {
            motifs.push(format!(
                "{poids} octets décompressés dépassent le seuil de {max}"
            ));
        }
    }
    if let Some(max) = seuils.requetes_max {
        if requetes > max {
            motifs.push(format!("{requetes} requêtes dépassent le seuil de {max}"));
        }
    }
    if motifs.is_empty() {
        None
    } else {
        Some(motifs.join(" ; "))
    }
}
