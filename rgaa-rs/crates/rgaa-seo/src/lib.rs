//! Règles déterministes SEO, AEO, GEO et données structurées.
//!
//! L'entrée est un [`Instantane`] figé : pages capturées, robots.txt, sitemaps,
//! et exports Search Console, GA4, CrUX, PageSpeed Insights et Trends. Les
//! règles sont des fonctions pures de cet instantané : la même entrée donne
//! le même [`Rapport`], octet pour octet. Aucune date n'est lue sur l'horloge ;
//! toutes partent de [`Instantane::date`]. Aucun score agrégé n'est produit.
//!
//! Les requêtes Search Console en clair ne sortent jamais : un constat ne cite
//! que leur empreinte SHA-256, comme `rgaa-research`.

mod catalogue;
pub mod depuis_google;
mod google;
mod html;
mod pages;
mod perf;
mod schema;
mod site;
mod texte;

pub use catalogue::{catalogue, Moteur, Nature, Regle};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Taille maximale d'un instantané accepté (pages HTML comprises).
pub const INSTANTANE_OCTETS_MAX: usize = 64 * 1024 * 1024;

/// Pages au plus dans un instantané lu par [`lire`] : borne le travail d'une évaluation, que
/// les octets seuls ne bornent pas (règles de comparaison entre pages).
pub const INSTANTANE_PAGES_MAX: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Conforme,
    NonConforme,
    NeedsReview,
    NonApplicable,
}

/// Un résultat de règle pour un sujet (URL, requête hachée, site…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Constat {
    pub regle: String,
    pub verdict: Verdict,
    pub sujet: String,
    /// Les valeurs observées qui justifient le verdict.
    pub valeurs: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rapport {
    pub version_catalogue: u32,
    pub date_instantane: chrono::NaiveDate,
    /// SHA-256 de l'instantané sérialisé : deux rapports au même hash sont rejouables.
    pub empreinte_instantane: String,
    pub constats: Vec<Constat>,
    /// Nombre de constats par famille puis par verdict ; jamais un score.
    pub comptes: BTreeMap<String, BTreeMap<Verdict, usize>>,
}

/// Un saut HTTP observé.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Saut {
    pub url: String,
    pub statut: u16,
}

/// Une ressource chargée par le rendu (journal réseau Obscura).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ressource {
    pub url: String,
    #[serde(default)]
    pub octets: Option<u64>,
    #[serde(default)]
    pub type_mime: Option<String>,
}

/// Une page capturée.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Page {
    pub url: String,
    pub statut: u16,
    /// HTML brut (avant JavaScript).
    pub html: String,
    #[serde(default)]
    pub html_tronque: bool,
    /// DOM rendu sérialisé, s'il a été capturé.
    #[serde(default)]
    pub rendu: Option<String>,
    /// En-têtes de réponse, noms en minuscules.
    #[serde(default)]
    pub en_tetes: BTreeMap<String, String>,
    /// La chaîne de redirections, de l'URL demandée à la réponse finale.
    #[serde(default)]
    pub redirections: Vec<Saut>,
    #[serde(default)]
    pub ressources: Vec<Ressource>,
    /// Profondeur de clic depuis l'accueil dans le crawl.
    #[serde(default)]
    pub profondeur: Option<u32>,
    /// La capture n'a gardé ni en-têtes ni redirections (crawl de l'orchestrateur) : un
    /// `X-Robots-Tag: noindex` ou une redirection ne peuvent pas y être exclus.
    #[serde(default)]
    pub reponse_inconnue: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fichier {
    pub url: String,
    pub statut: u16,
    pub contenu: String,
    /// Taille réelle en octets, si le contenu a été tronqué à la lecture.
    #[serde(default)]
    pub octets: Option<u64>,
}

/// Une sonde sur une variante d'origine (http, www…).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Variante {
    pub depart: String,
    pub sauts: Vec<Saut>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LigneGsc {
    #[serde(default)]
    pub requete: Option<String>,
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub appareil: Option<String>,
    pub clics: f64,
    pub impressions: f64,
    pub position: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Inspection {
    pub url: String,
    #[serde(default)]
    pub verdict: Option<String>,
    #[serde(default)]
    pub coverage_state: Option<String>,
    #[serde(default)]
    pub indexing_state: Option<String>,
    #[serde(default)]
    pub robots_txt_state: Option<String>,
    #[serde(default)]
    pub page_fetch_state: Option<String>,
    #[serde(default)]
    pub google_canonical: Option<String>,
    #[serde(default)]
    pub user_canonical: Option<String>,
    #[serde(default)]
    pub last_crawl_time: Option<String>,
    /// `(type de résultat enrichi, verdict PASS/FAIL/PARTIAL)`.
    #[serde(default)]
    pub resultats_enrichis: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SitemapGsc {
    pub path: String,
    #[serde(default)]
    pub errors: u64,
    #[serde(default)]
    pub warnings: u64,
    #[serde(default)]
    pub is_pending: bool,
    #[serde(default)]
    pub last_downloaded: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Gsc {
    /// Période courante (28 jours), lignes `requete × page` et `page × appareil`.
    #[serde(default)]
    pub courant: Vec<LigneGsc>,
    /// Période de base de même durée, juste avant la période courante.
    #[serde(default)]
    pub base: Vec<LigneGsc>,
    /// Lignes par page sur 90 jours.
    #[serde(default)]
    pub pages_90j: Vec<LigneGsc>,
    #[serde(default)]
    pub inspections: Vec<Inspection>,
    #[serde(default)]
    pub sitemaps: Vec<SitemapGsc>,
    /// `(searchAppearance, impressions)`.
    #[serde(default)]
    pub apparences: Vec<(String, f64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LigneGa4 {
    pub page_entree: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub canal: String,
    pub sessions: f64,
    #[serde(default)]
    pub taux_engagement: Option<f64>,
    #[serde(default)]
    pub evenements_cles: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Ga4 {
    #[serde(default)]
    pub courant: Vec<LigneGa4>,
    #[serde(default)]
    pub base: Vec<LigneGa4>,
    #[serde(default)]
    pub sur_90j: Vec<LigneGa4>,
}

/// p75 CrUX ; `cible` est l'URL ou l'origine interrogée.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Crux {
    pub cible: String,
    /// `url` ou `origin`.
    pub niveau: String,
    #[serde(default)]
    pub lcp_ms: Option<f64>,
    #[serde(default)]
    pub inp_ms: Option<f64>,
    #[serde(default)]
    pub cls: Option<f64>,
    #[serde(default)]
    pub fcp_ms: Option<f64>,
    #[serde(default)]
    pub ttfb_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Psi {
    pub url: String,
    /// `mobile` ou `desktop`.
    pub strategie: String,
    /// Audits Lighthouse par catégorie : `categorie -> (id d'audit -> score)`.
    #[serde(default)]
    pub audits: BTreeMap<String, BTreeMap<String, Option<f64>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SerieTrends {
    pub terme: String,
    /// `(AAAA-MM, intérêt 0–100)`, par mois croissant.
    pub mois: Vec<(String, f64)>,
}

/// Seuils réglables par organisation. Les valeurs par défaut sont celles du catalogue v1.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Seuils {
    pub title_min: usize,
    pub title_max: usize,
    pub description_min: usize,
    pub description_max: usize,
    pub h1_min: usize,
    pub h1_max: usize,
    pub profondeur_max: u32,
    pub image_octets_max: u64,
    pub densite_max: f64,
    pub mots_min: usize,
    pub lisibilite_min: f64,
    pub phrase_moyenne_max: f64,
    pub phrase_longue: usize,
    pub paragraphe_max: usize,
    pub passif_max: f64,
    pub jaccard_doublon: f64,
    pub reponse_min: usize,
    pub reponse_max: usize,
    pub fraicheur_jours: i64,
    pub impressions_min: f64,
    pub declin: f64,
    pub clics_base_min: f64,
    pub perte_position: f64,
    pub hausse: f64,
    pub ecart_ctr_appareil: f64,
    pub sessions_engagement_min: f64,
    pub sessions_conversion_min: f64,
    pub ecart_gsc_ga4: f64,
    pub crawl_jours: i64,
    pub sitemap_jours: i64,
}

impl Default for Seuils {
    fn default() -> Self {
        Self {
            title_min: 30,
            title_max: 60,
            description_min: 70,
            description_max: 160,
            h1_min: 20,
            h1_max: 80,
            profondeur_max: 3,
            image_octets_max: 200 * 1024,
            densite_max: 3.0,
            mots_min: 300,
            lisibilite_min: 50.0,
            phrase_moyenne_max: 25.0,
            phrase_longue: 35,
            paragraphe_max: 150,
            passif_max: 0.20,
            jaccard_doublon: 0.9,
            reponse_min: 40,
            reponse_max: 60,
            fraicheur_jours: 365,
            impressions_min: 100.0,
            declin: 0.30,
            clics_base_min: 50.0,
            perte_position: 3.0,
            hausse: 1.0,
            ecart_ctr_appareil: 0.5,
            sessions_engagement_min: 100.0,
            sessions_conversion_min: 200.0,
            ecart_gsc_ga4: 0.5,
            crawl_jours: 90,
            sitemap_jours: 30,
        }
    }
}

/// Tout ce que les règles lisent. Rien d'autre.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Instantane {
    /// Date de la collecte : origine de toutes les fenêtres de dates.
    pub date: chrono::NaiveDate,
    /// URL de l'accueil du site audité.
    pub site: String,
    #[serde(default)]
    pub pages: Vec<Page>,
    #[serde(default)]
    pub robots_txt: Option<Fichier>,
    #[serde(default)]
    pub sitemaps: Vec<Fichier>,
    #[serde(default)]
    pub llms_txt: Option<Fichier>,
    /// Fichier de clé IndexNow, s'il a été trouvé.
    #[serde(default)]
    pub indexnow: Option<Fichier>,
    #[serde(default)]
    pub variantes: Vec<Variante>,
    #[serde(default)]
    pub gsc: Option<Gsc>,
    #[serde(default)]
    pub ga4: Option<Ga4>,
    #[serde(default)]
    pub crux: Vec<Crux>,
    /// Cibles CrUX interrogées sans donnée (404).
    #[serde(default)]
    pub crux_absents: Vec<String>,
    #[serde(default)]
    pub psi: Vec<Psi>,
    #[serde(default)]
    pub trends: Vec<SerieTrends>,
    #[serde(default)]
    pub seuils: Seuils,
}

/// Les sorties de toutes les familles, accumulées puis triées.
pub(crate) struct Sortie(Vec<Constat>);

impl Sortie {
    pub(crate) fn ajouter(&mut self, regle: &str, verdict: Verdict, sujet: &str, valeurs: Value) {
        self.0.push(Constat {
            regle: regle.to_owned(),
            verdict,
            sujet: sujet.to_owned(),
            valeurs,
        });
    }

    /// Conforme si `ok`, sinon non conforme.
    pub(crate) fn si(&mut self, regle: &str, ok: bool, sujet: &str, valeurs: Value) {
        let verdict = if ok {
            Verdict::Conforme
        } else {
            Verdict::NonConforme
        };
        self.ajouter(regle, verdict, sujet, valeurs);
    }

    /// Pour une heuristique : un écart ne vaut jamais mieux que `needs_review`.
    pub(crate) fn heuristique(&mut self, regle: &str, ok: bool, sujet: &str, valeurs: Value) {
        let verdict = if ok {
            Verdict::Conforme
        } else {
            Verdict::NeedsReview
        };
        self.ajouter(regle, verdict, sujet, valeurs);
    }
}

/// Empreinte SHA-256 en hexadécimal.
pub(crate) fn sha256(octets: &[u8]) -> String {
    format!("{:x}", Sha256::digest(octets))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Erreur {
    TropGros,
    TropDePages(usize),
    Invalide(String),
}

impl std::fmt::Display for Erreur {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TropGros => write!(f, "instantané au-delà de {INSTANTANE_OCTETS_MAX} octets"),
            Self::TropDePages(n) => write!(
                f,
                "instantané de {n} pages, au-delà de {INSTANTANE_PAGES_MAX}"
            ),
            Self::Invalide(raison) => write!(f, "instantané invalide : {raison}"),
        }
    }
}

impl std::error::Error for Erreur {}

/// Lit un instantané JSON borné.
///
/// # Errors
/// Taille au-delà de [`INSTANTANE_OCTETS_MAX`], plus de [`INSTANTANE_PAGES_MAX`] pages, ou
/// JSON qui ne décrit pas un instantané.
pub fn lire(octets: &[u8]) -> Result<Instantane, Erreur> {
    if octets.len() > INSTANTANE_OCTETS_MAX {
        return Err(Erreur::TropGros);
    }
    let instantane: Instantane =
        serde_json::from_slice(octets).map_err(|e| Erreur::Invalide(e.to_string()))?;
    if instantane.pages.len() > INSTANTANE_PAGES_MAX {
        return Err(Erreur::TropDePages(instantane.pages.len()));
    }
    Ok(instantane)
}

/// Évalue toutes les règles du moteur `seo` sur l'instantané.
#[must_use]
pub fn evaluer(instantane: &Instantane) -> Rapport {
    let mut sortie = Sortie(Vec::new());
    let analyses = pages::analyser(instantane);
    site::evaluer(instantane, &analyses, &mut sortie);
    pages::evaluer(instantane, &analyses, &mut sortie);
    schema::evaluer(instantane, &analyses, &mut sortie);
    google::evaluer(instantane, &analyses, &mut sortie);
    perf::evaluer(instantane, &mut sortie);

    let mut constats = sortie.0;
    constats.sort_by(|a, b| {
        (&a.regle, &a.sujet, a.verdict)
            .cmp(&(&b.regle, &b.sujet, b.verdict))
            .then_with(|| a.valeurs.to_string().cmp(&b.valeurs.to_string()))
    });
    constats.dedup();

    let familles: BTreeMap<&str, &str> = catalogue()
        .regles
        .iter()
        .map(|r| (r.id.as_str(), r.famille.as_str()))
        .collect();
    let mut comptes: BTreeMap<String, BTreeMap<Verdict, usize>> = BTreeMap::new();
    for constat in &constats {
        let famille = familles.get(constat.regle.as_str()).copied().unwrap_or("?");
        *comptes
            .entry(famille.to_owned())
            .or_default()
            .entry(constat.verdict)
            .or_default() += 1;
    }

    Rapport {
        version_catalogue: catalogue().version,
        date_instantane: instantane.date,
        empreinte_instantane: sha256(&serde_json::to_vec(instantane).unwrap_or_default()),
        constats,
        comptes,
    }
}
