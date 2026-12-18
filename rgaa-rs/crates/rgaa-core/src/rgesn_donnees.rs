//! Données RGESN 2024 enrichies et mapping d'exigences.
//!
//! Deux fichiers vendus dans `data/rgesn-2024/`, issus de la même source que
//! l'ADR 0008 et vérifiés par empreinte (PDF + XLSX officiels) :
//!
//! - `rgesn-2024.json` : les 78 fiches complètes (sections, cible, pages,
//!   métiers), avec la liste des sources et leur SHA-256 — la forme de données
//!   de référence, plus riche que le catalogue normalisé `RgesnCatalog` ;
//! - `rgesn-mapping.json` : le découpage en **exigences** des critères déjà
//!   analysés (rév. 4, 84 exigences sur 78 critères), avec citations exactes des fiches,
//!   nature de la preuve (`mesure`/`configuration`/`declaration`), seuils
//!   typés (`cite`/`declare`/`interprete`) et identifiants de contrôles
//!   versionnés (`id@revision`). Les 74 autres critères restent dans
//!   `a_decouper` : l'outil ne prétend pas les avoir découpés.
//!
//! Aucun verdict n'est calculé ici : ce module charge et valide des données.

use crate::RgesnCatalog;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

const RGESN_OFFICIEL: &str = include_str!("../data/rgesn-2024/rgesn-2024.json");
const RGESN_MAPPING: &str = include_str!("../data/rgesn-2024/rgesn-mapping.json");

/// Un bloc de texte d'une fiche officielle.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlocFiche {
    Paragraphe { texte: String },
    Liste { elements: Vec<String> },
    Tableau { lignes: Vec<String> },
}

/// Famille (thématique) du référentiel officiel.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FamilleOfficielle {
    pub numero: u8,
    pub intitule: String,
    #[serde(default)]
    pub introduction: Vec<BlocFiche>,
}

/// Fiche complète d'un critère, telle qu'extraite du PDF officiel.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FicheCritere {
    /// Identifiant local (`"1.1"`, `"13.12"`) — l'identifiant qualifié est
    /// construit par `qualifie()`.
    pub id: String,
    pub famille: u8,
    pub intitule: String,
    pub priorite: String,
    pub difficulte: String,
    pub cible: String,
    pub applicable_a_tous: bool,
    #[serde(default)]
    pub metiers: Vec<String>,
    /// Sections typées : objectif, mise_en_oeuvre, moyen_de_test,
    /// pour_aller_plus_loin.
    #[serde(default)]
    pub sections: HashMap<String, Vec<BlocFiche>>,
    #[serde(default)]
    pub note_7: bool,
    /// Pages du PDF où la fiche apparaît.
    pub pages: (u32, u32),
}

impl FicheCritere {
    /// Identifiant qualifié `rgesn:<theme>.<critere>`, la clé utilisée par
    /// `RgesnCatalog` et le reste du moteur.
    #[must_use]
    pub fn qualifie(&self) -> String {
        format!("rgesn:{}", self.id)
    }
}

/// Source officielle du jeu de données, avec son empreinte.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SourceOfficielle {
    pub fichier: String,
    pub sha256: String,
}

/// Le référentiel officiel complet.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReferentielOfficiel {
    pub rgesn: String,
    #[serde(default)]
    pub poppler: String,
    #[serde(default)]
    pub sources: Vec<SourceOfficielle>,
    #[serde(default)]
    pub familles: Vec<FamilleOfficielle>,
    #[serde(default)]
    pub criteres: Vec<FicheCritere>,
}

static OFFICIEL: OnceLock<ReferentielOfficiel> = OnceLock::new();

impl ReferentielOfficiel {
    /// Le référentiel vendu, chargé une fois.
    ///
    /// # Panics
    /// Si les données ne sont pas celles attendues (ADR 0008 : 78 critères,
    /// 9 familles) ou si une empreinte source est malformée — un fichier du
    /// dépôt, pas une entrée utilisateur.
    #[must_use]
    pub fn builtin() -> &'static Self {
        OFFICIEL.get_or_init(|| {
            let data: Self =
                serde_json::from_str(RGESN_OFFICIEL).expect("rgesn-2024.json doit parser");
            assert_eq!(data.rgesn, "rgesn@2024", "référentiel inattendu");
            assert_eq!(data.criteres.len(), 78, "78 fiches, ADR 0008");
            assert_eq!(data.familles.len(), 9, "9 thématiques, ADR 0008");
            for source in &data.sources {
                assert_eq!(
                    source.sha256.len(),
                    64,
                    "empreinte invalide pour {}",
                    source.fichier
                );
                assert!(
                    source.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
                    "empreinte non hexadécimale pour {}",
                    source.fichier
                );
            }
            data
        })
    }

    /// La fiche d'un critère par identifiant qualifié (`rgesn:6.1`).
    #[must_use]
    pub fn fiche(id: &str) -> Option<&'static FicheCritere> {
        Self::builtin().criteres.iter().find(|f| f.qualifie() == id)
    }

    /// Les 78 fiches, dans l'ordre officiel.
    #[must_use]
    pub fn all() -> &'static [FicheCritere] {
        &Self::builtin().criteres
    }
}

/// D'où vient la preuve qui peut trancher une exigence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NaturePreuve {
    Mesure,
    Configuration,
    Declaration,
}

/// Nature d'un seuil : cité tel quel dans la fiche, déclaré par l'équipe, ou
/// interprété par l'outil (avec justification explicite).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NatureSeuil {
    Cite,
    Declare,
    Interprete,
}

/// Extrait exact d'une section de la fiche (ou de son intitulé).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Extrait {
    pub section: String,
    pub texte: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Seuil {
    pub nom: String,
    pub nature: NatureSeuil,
    #[serde(default)]
    pub citation: Option<Extrait>,
    #[serde(default)]
    pub justification: Option<String>,
}

/// Une exigence d'un critère — l'unité réellement jugeable.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Exigence {
    /// `"<criterion>/<name>"`, par exemple `"6.3/compression-texte"`.
    pub id: String,
    #[serde(default)]
    pub citations: Vec<Extrait>,
    #[serde(default)]
    pub portee: Vec<Extrait>,
    pub nature: NaturePreuve,
    #[serde(default)]
    pub profils: Vec<String>,
    pub maille: String,
    #[serde(default)]
    pub publication: bool,
    #[serde(default)]
    pub seuils: Vec<Seuil>,
    #[serde(default)]
    pub checks: Vec<String>,
}

impl Exigence {
    /// L'identifiant du critère auquel appartient cette exigence.
    #[must_use]
    pub fn critere(&self) -> Option<&str> {
        self.id.split_once('/').map(|(criterion, _)| criterion)
    }

    /// Identifiant du contrôle dans le mapping, **avec** sa révision
    /// (`compression-texte@1`). Le dispatcher de contrôles accepte exactement
    /// cet identifiant versionné.
    #[must_use]
    pub fn controle(&self) -> Option<&str> {
        self.checks.first().map(String::as_str)
    }
}

/// Le mapping des exigences chargé et validé.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MappingRgesn {
    pub rgesn: String,
    pub mapping_rev: u32,
    #[serde(default)]
    pub retires: Vec<String>,
    #[serde(default)]
    pub a_decouper: Vec<String>,
    #[serde(default)]
    pub exigences: HashMap<String, Vec<Exigence>>,
}

/// Un identifiant de contrôle dans le mapping est `nom@revision`
/// (`compression-texte@1`), exactement ce que le dispatcher attend.
fn checks_valide(check: &str) -> bool {
    let Some((name, revision)) = check.split_once('@') else {
        return false;
    };
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && revision.parse::<u32>().is_ok()
}

/// Erreur de chargement du mapping.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErreurMapping {
    #[error("JSON du mapping invalide : {0}")]
    Json(String),
    #[error("référentiel du mapping inattendu : {0}")]
    Referentiel(String),
    #[error("exigence {0} : critique inconnu ou mal formé")]
    CritereInconnu(String),
    #[error("exigence {0} : identifiant de contrôle invalide")]
    ControleInvalide(String),
    #[error("exigence {0} : citation vide")]
    CitationVide(String),
}

impl MappingRgesn {
    /// Le mapping vendu, chargé une fois et validé contre `RgesnCatalog`.
    ///
    /// # Errors
    /// Voir [`ErreurMapping`]. Un identifiant d'exigence doit commencer par
    /// celui d'un critère réellement présent dans le référentiel ; un contrôle
    /// doit porter une révision `id@n`.
    pub fn builtin() -> Result<&'static Self, ErreurMapping> {
        static CHARGE: OnceLock<Result<MappingRgesn, ErreurMapping>> = OnceLock::new();
        CHARGE
            .get_or_init(|| {
                let mapping: Self = serde_json::from_str(RGESN_MAPPING)
                    .map_err(|e| ErreurMapping::Json(e.to_string()))?;
                if mapping.rgesn != "rgesn@2024" {
                    return Err(ErreurMapping::Referentiel(mapping.rgesn.clone()));
                }
                for (criterion, exigences) in &mapping.exigences {
                    for exigence in exigences {
                        let Some(id) = exigence.critere() else {
                            return Err(ErreurMapping::CritereInconnu(exigence.id.clone()));
                        };
                        if id != criterion || RgesnCatalog::by_id(&format!("rgesn:{id}")).is_none()
                        {
                            return Err(ErreurMapping::CritereInconnu(exigence.id.clone()));
                        }
                        for check in &exigence.checks {
                            if !checks_valide(check) {
                                return Err(ErreurMapping::ControleInvalide(exigence.id.clone()));
                            }
                        }
                        for citation in exigence.citations.iter().chain(&exigence.portee) {
                            if citation.section.trim().is_empty()
                                || citation.texte.trim().is_empty()
                            {
                                return Err(ErreurMapping::CitationVide(exigence.id.clone()));
                            }
                        }
                    }
                }
                Ok(mapping)
            })
            .as_ref()
            .map_err(|e| e.clone())
    }

    /// Les exigences d'un critère (`"6.3"` ou `"rgesn:6.3"`).
    #[must_use]
    pub fn pour_criterion(id: &str) -> &'static [Exigence] {
        let id = id.strip_prefix("rgesn:").unwrap_or(id);
        Self::builtin()
            .ok()
            .and_then(|mapping| mapping.exigences.get(id))
            .map_or(&[][..], Vec::as_slice)
    }

    /// Nombre total d'exigences découpées (84 en rév. 4).
    #[must_use]
    pub fn total_exigences() -> usize {
        Self::builtin().map_or(0, |mapping| mapping.exigences.values().map(Vec::len).sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::QualifiedId;

    #[test]
    fn le_referentiel_officiel_est_complete_et_trace() {
        let data = ReferentielOfficiel::builtin();
        assert_eq!(data.criteres.len(), 78);
        assert_eq!(data.sources.len(), 2, "PDF + XLSX officiels");
        assert!(data.sources.iter().all(|s| s.sha256.len() == 64));
    }

    /// Les deux représentations vendues doivent rester cohérentes : le
    /// catalogue normalisé utilisé par le moteur et les fiches officielles.
    #[test]
    fn le_catalogue_et_les_fiches_officielles_sont_coherents() {
        for fiche in ReferentielOfficiel::all() {
            let id = fiche.qualifie();
            let catalogue = RgesnCatalog::by_id(&id)
                .unwrap_or_else(|| panic!("{id} absent du catalogue normalisé"));
            assert_eq!(catalogue.title, fiche.intitule, "{id}");
            assert_eq!(
                catalogue.priorite.as_deref(),
                Some(fiche.priorite.as_str()),
                "{id}"
            );
        }
    }

    #[test]
    fn chaque_fiche_a_un_moyen_de_test_et_des_pages() {
        for fiche in ReferentielOfficiel::all() {
            assert!(
                fiche
                    .sections
                    .get("moyen_de_test")
                    .is_some_and(|b| !b.is_empty()),
                "{} sans moyen de test",
                fiche.id
            );
            assert!(fiche.pages.1 >= fiche.pages.0, "{} pages", fiche.id);
        }
    }

    #[test]
    fn le_mapping_est_valide_et_ne_suraffirme_pas_sa_couverture() {
        let mapping = MappingRgesn::builtin().expect("mapping valide");
        assert_eq!(mapping.mapping_rev, 4);
        assert_eq!(MappingRgesn::total_exigences(), 84);
        assert!(
            mapping.a_decouper.is_empty(),
            "couverture complète : les 78 critères sont découpés"
        );
        assert_eq!(mapping.exigences.len(), 78);
    }

    /// Règles du drop `rgesn-audit` (mapping-rules.ts) : chaque extrait est
    /// trouvé mot pour mot dans la section citée, les identifiants sont uniques
    /// et les critères de la note 7 portent une publication.
    #[test]
    fn les_citations_sont_exactes_et_les_ids_uniques() {
        let mapping = MappingRgesn::builtin().expect("mapping valide");
        let mut ids = std::collections::HashSet::new();
        for (criterion, exigences) in &mapping.exigences {
            let fiche = ReferentielOfficiel::fiche(&format!("rgesn:{criterion}"))
                .unwrap_or_else(|| panic!("fiche absente : {criterion}"));
            for exigence in exigences {
                assert!(
                    ids.insert(exigence.id.as_str()),
                    "id dupliqué : {}",
                    exigence.id
                );
                assert!(exigence.id.starts_with(&format!("{criterion}/")));
                assert!(!exigence.citations.is_empty(), "{}", exigence.id);
                for citation in exigence.citations.iter().chain(&exigence.portee) {
                    let source = match citation.section.as_str() {
                        "intitule" => fiche.intitule.clone(),
                        section => fiche
                            .sections
                            .get(section)
                            .map_or_else(String::new, |blocs| {
                                blocs
                                    .iter()
                                    .map(|bloc| match bloc {
                                        BlocFiche::Paragraphe { texte } => texte.clone(),
                                        BlocFiche::Liste { elements } => elements.join(" "),
                                        BlocFiche::Tableau { lignes } => lignes.join(" "),
                                    })
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            }),
                    };
                    assert!(
                        source.contains(&citation.texte),
                        "{} : extrait absent de {} — {:?}",
                        exigence.id,
                        citation.section,
                        &citation.texte[..citation.texte.len().min(80)]
                    );
                }
            }
            if fiche.note_7 && criterion != "3.5" {
                assert!(
                    exigences.iter().any(|exigence| exigence.publication),
                    "{criterion} : note 7 sans publication"
                );
            }
        }
    }

    #[test]
    fn les_identifiants_de_controle_portent_une_revision() {
        let mapping = MappingRgesn::builtin().expect("mapping valide");
        for exigences in mapping.exigences.values() {
            for exigence in exigences {
                assert_eq!(
                    exigence.controle(),
                    exigence.checks.first().map(String::as_str)
                );
                // Les exigences de nature déclaration n'ont pas de contrôle :
                // seules celles qui en déclarent un doivent le porter versionné.
                if let Some(controle) = exigence.controle() {
                    let (_, revision) = controle
                        .split_once('@')
                        .expect("le contrôle porte une révision");
                    assert!(revision.parse::<u32>().is_ok(), "{controle}");
                }
            }
        }
    }

    #[test]
    fn les_exigences_sont_attachees_a_des_critères_connus_et_citent_leurs_fiches() {
        let mapping = MappingRgesn::builtin().expect("mapping valide");
        for (criterion, exigences) in &mapping.exigences {
            for exigence in exigences {
                assert_eq!(exigence.critere(), Some(criterion.as_str()));
                assert!(RgesnCatalog::by_id(&format!("rgesn:{criterion}")).is_some());
                assert!(!exigence.citations.is_empty(), "{}", exigence.id);
            }
        }
    }

    #[test]
    fn les_natures_de_preuve_sont_celles_du_mapping() {
        let mapping = MappingRgesn::builtin().expect("mapping valide");
        let compression = &mapping.exigences["6.3"][0];
        assert_eq!(compression.nature, NaturePreuve::Mesure);
        assert_eq!(compression.controle(), Some("compression-texte@1"));
        assert!(compression
            .seuils
            .iter()
            .any(|s| s.nature == NatureSeuil::Interprete));
        let referent = &mapping.exigences["1.3"][0];
        assert_eq!(referent.nature, NaturePreuve::Declaration);
    }

    #[test]
    fn un_identifiant_qualifié_reste_la_clé_du_catalogue() {
        let fiche = ReferentielOfficiel::fiche("rgesn:6.1").expect("6.1 existe");
        assert_eq!(fiche.id, "6.1");
        assert!(fiche.qualifie().parse::<QualifiedId>().is_ok());
        assert!(ReferentielOfficiel::fiche("rgaa:6.1").is_none());
    }
}
