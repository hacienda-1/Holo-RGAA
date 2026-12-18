//! Import hors ligne et normalisation des preuves Search Console.

use crate::regles::empreinte_requete;
use crate::{
    clusteriser, detecter, Cluster, LigneGsc, Observation, ReglesClustering, Seuils, MECANISME_GAP,
};
use rgaa_connecteurs::{LigneRecherche, RapportRechercheComplet};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const FORMAT_GSC_VERSION: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceGsc {
    /// Données issues du connecteur OAuth Search Console.
    Api,
    /// Fichier JSON exporté puis importé hors ligne.
    Fichier,
}

/// Rapport normalisé; les requêtes sont pseudonymisées avant de quitter l'importeur.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExportGsc {
    source: SourceGsc,
    empreinte_sha256: String,
    nombre_lignes: usize,
    complet: bool,
    lignes: Vec<LigneGsc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "presence", rename_all = "snake_case")]
/// État HTTP observé pour une page candidate issue de Search Console.
pub enum EtatPageCandidate {
    /// La page n'a pas été trouvée pendant la collecte.
    Absente,
    /// Un statut HTTP a été collecté pour la page.
    Http {
        /// Statut HTTP observé.
        statut: u16,
        /// URL finale lorsqu'une redirection a été prouvée.
        url_finale: Option<String>,
    },
}

/// Preuve du crawl pour une URL candidate liée à une requête GSC pseudonymisée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidatSeo {
    /// Empreinte pseudonymisée de la requête Search Console.
    pub requete_sha256: String,
    /// URL de page associée dans Search Console.
    pub url: String,
    /// Source de la preuve SEO.
    pub source_preuve: String,
    /// État HTTP prouvé pour la page.
    pub etat_page: EtatPageCandidate,
    /// Identifiant du robot vérifié.
    pub robot_cible: String,
    /// Décision d'accès au robot; `None` signifie inconnu.
    pub robot_autorise: Option<bool>,
    /// Indique si toutes les preuves requises sont complètes.
    pub complet: bool,
    /// Empreinte SHA-256 des preuves SEO.
    pub preuve_sha256: String,
}

/// Gap de couverture confirmé à partir des preuves Search Console et SEO.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GapConfirme {
    /// Empreinte pseudonymisée de la requête Search Console.
    pub requete_sha256: String,
    /// URL de page associée dans Search Console.
    pub url: String,
    /// Collecte SEO ayant fourni le statut de page.
    pub source_seo: String,
    /// Statut HTTP observé, absent pour une page manquante.
    pub statut_http: Option<u16>,
    /// Destination de la redirection lorsqu'elle est prouvée.
    pub url_finale: Option<String>,
    /// Robot IA dont l'accès est autorisé.
    pub robot_cible: String,
    /// Empreinte du fichier Search Console exact.
    pub preuve_gsc_sha256: String,
    /// Empreinte des preuves SEO combinées.
    pub preuve_seo_sha256: String,
}

impl GapConfirme {
    /// Convertit le gap en constat pseudonymisé pour le moteur d'opportunités.
    pub fn constat(&self) -> rgaa_opportunites::Constat {
        let mut preuve = Sha256::new();
        preuve.update(self.preuve_gsc_sha256.as_bytes());
        preuve.update(self.preuve_seo_sha256.as_bytes());
        let preuve_groupee = format!("{:x}", preuve.finalize());
        crate::regles::constat(MECANISME_GAP, &self.url, &preuve_groupee)
    }
}

/// Confirme seulement les gaps appuyés par GSC complet, une page candidate et robots autorisé.
///
/// # Returns
///
/// Retourne `None` lorsque l'export est incomplet ou que son empreinte est invalide.
#[must_use = "les gaps confirmés doivent être traités"]
pub fn confirmer_gaps(
    export: &ExportGsc,
    candidats: &[CandidatSeo],
    seuils: &Seuils,
) -> Option<Vec<GapConfirme>> {
    if !export.complet {
        return None;
    }
    if !est_sha256(&export.empreinte_sha256) {
        return None;
    }

    let mut candidats_par_cle: std::collections::BTreeMap<(&str, &str), Vec<&CandidatSeo>> =
        std::collections::BTreeMap::new();
    for candidat in candidats.iter().filter(|candidat| {
        candidat.complet
            && candidat.robot_autorise == Some(true)
            && !candidat.url.is_empty()
            && !candidat.robot_cible.is_empty()
            && est_sha256(&candidat.preuve_sha256)
    }) {
        candidats_par_cle
            .entry((candidat.requete_sha256.as_str(), candidat.url.as_str()))
            .or_default()
            .push(candidat);
    }

    let mut gaps = std::collections::BTreeMap::new();
    for ligne in &export.lignes {
        if ligne.impressions < seuils.impressions_min {
            continue;
        }
        let Some(page) = ligne.page.as_deref() else {
            continue;
        };
        let Some(candidats_page) = candidats_par_cle.get(&(ligne.requete_sha256.as_str(), page))
        else {
            continue;
        };
        for candidat in candidats_page {
            let (statut_http, url_finale) = match &candidat.etat_page {
                EtatPageCandidate::Absente => (None, None),
                EtatPageCandidate::Http { statut, .. } if matches!(*statut, 404 | 410) => {
                    (Some(*statut), None)
                }
                EtatPageCandidate::Http {
                    statut,
                    url_finale: Some(url_finale),
                } if est_redirection_http(*statut) && destination_distincte(page, url_finale) => {
                    (Some(*statut), Some(url_finale.clone()))
                }
                EtatPageCandidate::Http { .. } => continue,
            };
            gaps.entry((ligne.requete_sha256.clone(), candidat.url.clone()))
                .or_insert_with(|| GapConfirme {
                    requete_sha256: ligne.requete_sha256.clone(),
                    url: candidat.url.clone(),
                    source_seo: candidat.source_preuve.clone(),
                    statut_http,
                    url_finale,
                    robot_cible: candidat.robot_cible.clone(),
                    preuve_gsc_sha256: export.empreinte_sha256.clone(),
                    preuve_seo_sha256: candidat.preuve_sha256.clone(),
                });
        }
    }
    Some(gaps.into_values().collect())
}

fn est_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn est_redirection_http(statut: u16) -> bool {
    matches!(statut, 300 | 301 | 302 | 303 | 307 | 308)
}

fn destination_distincte(page: &str, destination: &str) -> bool {
    let (Ok(mut source), Ok(mut cible)) = (url::Url::parse(page), url::Url::parse(destination))
    else {
        return false;
    };
    // Un fragment ne change pas la ressource demandée au serveur.
    source.set_fragment(None);
    cible.set_fragment(None);
    matches!(cible.scheme(), "http" | "https") && cible.host().is_some() && source != cible
}

impl ExportGsc {
    /// Retourne la source de l'export.
    pub fn source(&self) -> SourceGsc {
        self.source
    }

    /// Retourne l'empreinte SHA-256 du fichier JSON exact, si importé.
    pub fn empreinte_sha256(&self) -> &str {
        &self.empreinte_sha256
    }

    /// Retourne le nombre de lignes normalisées.
    pub fn nombre_lignes(&self) -> usize {
        self.nombre_lignes
    }

    /// Indique si toutes les lignes de la collecte ont été importées.
    pub fn complet(&self) -> bool {
        self.complet
    }

    /// Emprunte les lignes pseudonymisées.
    pub fn lignes(&self) -> &[LigneGsc] {
        &self.lignes
    }

    /// Consomme l'export et retourne ses lignes pseudonymisées.
    pub fn into_lignes(self) -> Vec<LigneGsc> {
        self.lignes
    }

    /// Une collecte tronquée ne peut produire de constats confirmés.
    pub fn constats(&self, seuils: &Seuils) -> Option<Vec<rgaa_opportunites::Constat>> {
        self.complet.then(|| detecter(&self.lignes, seuils))
    }

    /// Clustering sémantique en mémoire; seuls les identifiants hachés sortent.
    pub fn clusters(&self, regles: &ReglesClustering) -> Option<Vec<Cluster>> {
        if !self.complet {
            return None;
        }
        let mut observations = std::collections::BTreeMap::<String, Observation>::new();
        for ligne in &self.lignes {
            let observation = observations
                .entry(ligne.requete.clone())
                .or_insert_with(|| Observation {
                    requete: ligne.requete.clone(),
                    pages: std::collections::BTreeSet::new(),
                    impressions: 0,
                });
            if let Some(page) = ligne.page.as_deref().filter(|page| !page.is_empty()) {
                observation.pages.insert(page.to_owned());
            }
            observation.impressions = observation.impressions.max(ligne.impressions);
        }

        let mut clusters = clusteriser(&observations.into_values().collect::<Vec<_>>(), regles);
        for cluster in &mut clusters {
            cluster.requete_principale = hacher_requete(&cluster.requete_principale);
            for requete in &mut cluster.requetes {
                *requete = hacher_requete(requete);
            }
        }
        Some(clusters)
    }
}

fn hacher_requete(requete: &str) -> String {
    format!("sha256:{}", empreinte_requete(requete))
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ErreurImportGsc {
    #[error("format d'export Search Console invalide")]
    Format,
    #[error("dimensions Search Console non prises en charge")]
    Dimensions,
    #[error("ligne Search Console invalide")]
    Ligne,
}

#[derive(Deserialize)]
struct FichierGsc {
    version: u8,
    dimensions: Vec<String>,
    rapport: RapportRechercheComplet,
}

/// Importe le rapport déjà collecté par le connecteur OAuth.
///
/// # Errors
///
/// Retourne une erreur si les dimensions, les lignes ou les preuves du rapport sont invalides.
#[must_use = "les erreurs d'import doivent être traitées"]
pub fn depuis_rapport(
    rapport: RapportRechercheComplet,
    dimensions: &[String],
) -> Result<ExportGsc, ErreurImportGsc> {
    normaliser(rapport, dimensions, SourceGsc::Api, None)
}

/// Importe le JSON versionné produit à partir d'un export Search Console.
/// L'empreinte porte sur les octets exacts du fichier fourni.
///
/// # Errors
///
/// Retourne une erreur si le JSON, sa version, ses dimensions ou ses lignes sont invalides.
#[must_use = "les erreurs d'import doivent être traitées"]
pub fn importer_json(bytes: &[u8]) -> Result<ExportGsc, ErreurImportGsc> {
    let fichier: FichierGsc = serde_json::from_slice(bytes).map_err(|_| ErreurImportGsc::Format)?;
    if fichier.version != FORMAT_GSC_VERSION {
        return Err(ErreurImportGsc::Format);
    }

    let empreinte = format!("{:x}", Sha256::digest(bytes));
    normaliser(
        fichier.rapport,
        &fichier.dimensions,
        SourceGsc::Fichier,
        Some(empreinte),
    )
}

fn normaliser(
    rapport: RapportRechercheComplet,
    dimensions: &[String],
    source: SourceGsc,
    empreinte_fichier: Option<String>,
) -> Result<ExportGsc, ErreurImportGsc> {
    let index_requete = dimensions
        .iter()
        .position(|dimension| dimension == "query")
        .ok_or(ErreurImportGsc::Dimensions)?;
    let mut index_page = None;
    for (index, dimension) in dimensions.iter().enumerate() {
        match dimension.as_str() {
            "query" if index == index_requete => {}
            "page" if index_page.replace(index).is_none() => {}
            _ => return Err(ErreurImportGsc::Dimensions),
        }
    }

    if rapport.nombre_lignes != rapport.lignes.len() {
        return Err(ErreurImportGsc::Format);
    }
    let empreinte_sha256 = empreinte_fichier.unwrap_or(rapport.preuve_sha256);
    if !est_sha256(&empreinte_sha256) {
        return Err(ErreurImportGsc::Format);
    }
    let mut lignes = Vec::with_capacity(rapport.lignes.len());
    for ligne in rapport.lignes {
        lignes.push(normaliser_ligne(
            ligne,
            index_requete,
            index_page,
            dimensions.len(),
            &empreinte_sha256,
        )?);
    }

    Ok(ExportGsc {
        source,
        empreinte_sha256,
        nombre_lignes: lignes.len(),
        complet: !rapport.tronque,
        lignes,
    })
}

fn normaliser_ligne(
    ligne: LigneRecherche,
    index_requete: usize,
    index_page: Option<usize>,
    nombre_dimensions: usize,
    empreinte_sha256: &str,
) -> Result<LigneGsc, ErreurImportGsc> {
    if ligne.cles.len() != nombre_dimensions
        || !ligne.impressions.is_finite()
        || ligne.impressions < 0.0
        || ligne.impressions.fract() != 0.0
        || ligne.impressions >= u64::MAX as f64
        || !ligne.position.is_finite()
        || ligne.position < 0.0
    {
        return Err(ErreurImportGsc::Ligne);
    }
    let requete = ligne
        .cles
        .get(index_requete)
        .filter(|requete| !requete.is_empty())
        .ok_or(ErreurImportGsc::Ligne)?;
    let page = index_page
        .map(|index| ligne.cles.get(index).cloned().ok_or(ErreurImportGsc::Ligne))
        .transpose()?
        .filter(|page| !page.is_empty());

    Ok(LigneGsc::new(
        requete,
        page,
        ligne.impressions as u64,
        ligne.position,
        empreinte_sha256,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{detecter, Seuils};

    fn rapport(tronque: bool) -> RapportRechercheComplet {
        RapportRechercheComplet {
            lignes: vec![LigneRecherche {
                cles: vec!["terme confidentiel".into()],
                clicks: 0.0,
                impressions: 120.0,
                ctr: 0.0,
                position: 22.0,
            }],
            preuve_sha256: "a".repeat(64),
            nombre_lignes: 1,
            nombre_appels: 1,
            tronque,
        }
    }

    fn rapport_page() -> RapportRechercheComplet {
        RapportRechercheComplet {
            lignes: vec![LigneRecherche {
                cles: vec![
                    "terme confidentiel".into(),
                    "https://example.test/candidate".into(),
                ],
                clicks: 0.0,
                impressions: 120.0,
                ctr: 0.0,
                position: 22.0,
            }],
            preuve_sha256: "a".repeat(64),
            nombre_lignes: 1,
            nombre_appels: 1,
            tronque: false,
        }
    }

    #[test]
    fn oauth_pseudonymise_la_requete_et_conserve_la_preuve() {
        let export = depuis_rapport(rapport(false), &["query".into()]).unwrap();
        assert_eq!(export.source, SourceGsc::Api);
        assert!(export.complet);
        assert!(detecter(&export.lignes, &Seuils::default()).is_empty());
        let serialized = serde_json::to_string(&export).unwrap();
        assert!(!serialized.contains("terme confidentiel"));
        assert!(!format!("{:?}", export.lignes[0]).contains("terme confidentiel"));
        assert_eq!(export.lignes[0].requete_sha256.len(), 64);
        assert_eq!(export.lignes[0].preuve_sha256, "a".repeat(64));
    }

    #[test]
    fn import_json_hash_le_fichier_et_signale_la_troncature() {
        let bytes = serde_json::to_vec(&serde_json::json!({
            "version": FORMAT_GSC_VERSION,
            "dimensions": ["query"],
            "rapport": rapport(true),
        }))
        .unwrap();
        let export = importer_json(&bytes).unwrap();
        assert_eq!(export.source, SourceGsc::Fichier);
        assert_eq!(
            export.empreinte_sha256,
            format!("{:x}", Sha256::digest(&bytes))
        );
        assert!(!export.complet);
        assert!(export.constats(&Seuils::default()).is_none());
        assert!(confirmer_gaps(&export, &[], &Seuils::default()).is_none());
    }

    #[test]
    fn oauth_et_import_json_produisent_les_memes_lignes_pseudonymisees() {
        let dimensions = ["query".into(), "page".into()];
        let api = depuis_rapport(rapport_page(), &dimensions).unwrap();
        let bytes = serde_json::to_vec(&serde_json::json!({
            "version": FORMAT_GSC_VERSION,
            "dimensions": dimensions,
            "rapport": rapport_page(),
        }))
        .unwrap();
        let fichier = importer_json(&bytes).unwrap();

        let ligne_api = &api.lignes[0];
        let ligne_fichier = &fichier.lignes[0];
        assert_eq!(ligne_api.requete_sha256, ligne_fichier.requete_sha256);
        assert_eq!(ligne_api.page, ligne_fichier.page);
        assert_eq!(ligne_api.impressions, ligne_fichier.impressions);
        assert_eq!(ligne_api.position, ligne_fichier.position);
        assert_ne!(ligne_api.preuve_sha256, ligne_fichier.preuve_sha256);
    }

    #[test]
    fn dimensions_ou_lignes_invalides_sont_refusees() {
        assert_eq!(
            depuis_rapport(rapport(false), &["page".into()]).unwrap_err(),
            ErreurImportGsc::Dimensions
        );
        let mut invalide = rapport(false);
        invalide.lignes[0].impressions = f64::NAN;
        assert_eq!(
            depuis_rapport(invalide, &["query".into()]).unwrap_err(),
            ErreurImportGsc::Ligne
        );

        let mut hors_limite = rapport(false);
        hors_limite.lignes[0].impressions = u64::MAX as f64;
        assert_eq!(
            depuis_rapport(hors_limite, &["query".into()]).unwrap_err(),
            ErreurImportGsc::Ligne
        );
    }

    #[test]
    fn rapport_oauth_refuse_une_preuve_sha256_invalide() {
        for preuve in [String::new(), "not-a-sha256".into()] {
            let mut rapport = rapport(false);
            rapport.preuve_sha256 = preuve;
            assert_eq!(
                depuis_rapport(rapport, &["query".into()]).unwrap_err(),
                ErreurImportGsc::Format
            );
        }
    }

    #[test]
    fn gap_requiert_page_en_echec_et_robot_autorise() {
        let export = depuis_rapport(rapport_page(), &["query".into(), "page".into()]).unwrap();
        let requete_sha256 = export.lignes[0].requete_sha256.clone();
        let candidat = CandidatSeo {
            requete_sha256: requete_sha256.clone(),
            url: "https://example.test/candidate".into(),
            source_preuve: "spider HTTP response".into(),
            etat_page: EtatPageCandidate::Http {
                statut: 404,
                url_finale: None,
            },
            robot_cible: "GPTBot".into(),
            robot_autorise: Some(true),
            complet: true,
            preuve_sha256: "b".repeat(64),
        };
        let gaps =
            confirmer_gaps(&export, std::slice::from_ref(&candidat), &Seuils::default()).unwrap();
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].statut_http, Some(404));
        assert_eq!(gaps[0].robot_cible, "GPTBot");
        assert_eq!(gaps[0].preuve_gsc_sha256, "a".repeat(64));

        let mut supprimee = candidat.clone();
        supprimee.etat_page = EtatPageCandidate::Http {
            statut: 410,
            url_finale: None,
        };
        let gaps = confirmer_gaps(&export, &[supprimee], &Seuils::default()).unwrap();
        assert_eq!(gaps[0].statut_http, Some(410));

        let mut interdit = candidat.clone();
        interdit.robot_autorise = Some(false);
        assert!(confirmer_gaps(&export, &[interdit], &Seuils::default())
            .unwrap()
            .is_empty());
        let mut sain = candidat.clone();
        sain.etat_page = EtatPageCandidate::Http {
            statut: 200,
            url_finale: None,
        };
        assert!(confirmer_gaps(&export, &[sain], &Seuils::default())
            .unwrap()
            .is_empty());

        let mut query_only = export.clone();
        query_only.lignes[0].page = None;
        assert!(confirmer_gaps(
            &query_only,
            std::slice::from_ref(&candidat),
            &Seuils::default()
        )
        .unwrap()
        .is_empty());

        let mut boucle = candidat.clone();
        boucle.etat_page = EtatPageCandidate::Http {
            statut: 301,
            url_finale: Some("https://EXAMPLE.test:443/candidate#section".into()),
        };
        assert!(confirmer_gaps(&export, &[boucle], &Seuils::default())
            .unwrap()
            .is_empty());

        let mut redirection = candidat.clone();
        redirection.etat_page = EtatPageCandidate::Http {
            statut: 301,
            url_finale: Some("https://example.test/new".into()),
        };
        let gaps = confirmer_gaps(&export, &[redirection.clone()], &Seuils::default()).unwrap();
        assert_eq!(gaps[0].statut_http, Some(301));
        assert_eq!(
            gaps[0].url_finale.as_deref(),
            Some("https://example.test/new")
        );

        redirection.etat_page = EtatPageCandidate::Http {
            statut: 301,
            url_finale: None,
        };
        assert!(
            confirmer_gaps(&export, &[redirection.clone()], &Seuils::default())
                .unwrap()
                .is_empty()
        );
        redirection.etat_page = EtatPageCandidate::Http {
            statut: 304,
            url_finale: Some("https://example.test/new".into()),
        };
        assert!(
            confirmer_gaps(&export, &[redirection.clone()], &Seuils::default())
                .unwrap()
                .is_empty()
        );
        redirection.etat_page = EtatPageCandidate::Http {
            statut: 301,
            url_finale: Some("/new".into()),
        };
        assert!(
            confirmer_gaps(&export, &[redirection.clone()], &Seuils::default())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn confirmer_gaps_indexe_les_candidats_en_gardant_la_premiere_preuve() {
        let export = depuis_rapport(rapport_page(), &["query".into(), "page".into()]).unwrap();
        let ligne = &export.lignes[0];
        let mut candidat = CandidatSeo {
            requete_sha256: ligne.requete_sha256.clone(),
            url: "https://example.test/candidate".into(),
            source_preuve: "premiere preuve".into(),
            etat_page: EtatPageCandidate::Http {
                statut: 404,
                url_finale: None,
            },
            robot_cible: "GPTBot".into(),
            robot_autorise: Some(true),
            complet: true,
            preuve_sha256: "b".repeat(64),
        };
        let mut candidats = vec![CandidatSeo {
            requete_sha256: "requete-sans-match".into(),
            url: "https://example.test/unrelated".into(),
            ..candidat.clone()
        }];
        candidats.push(candidat.clone());
        candidat.source_preuve = "seconde preuve".into();
        candidat.preuve_sha256 = "c".repeat(64);
        candidats.push(candidat);

        let gaps = confirmer_gaps(&export, &candidats, &Seuils::default()).unwrap();
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].source_seo, "premiere preuve");
        assert_eq!(gaps[0].preuve_seo_sha256, "b".repeat(64));
    }
}
