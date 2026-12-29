//! Contrôles déterministes SEO, AEO, GEO et données structurées.
//!
//! L'entrée est un [`Instantane`] figé : pages capturées, robots.txt, sitemaps,
//! et exports Search Console, GA4, CrUX, PageSpeed Insights et Trends. Les
//! contrôles sont des fonctions pures de cet instantané : la même entrée donne
//! le même [`Rapport`], octet pour octet. Aucune date n'est lue sur l'horloge ;
//! toutes partent de [`Instantane::date`]. Aucun score agrégé n'est produit.
//!
//! Les requêtes Search Console en clair ne sortent jamais : un résultat ne cite
//! que leur empreinte SHA-256, comme `rgaa-research`.

pub mod aeo_geo;
pub mod comparaison;
pub mod depuis_google;
mod explication;
mod google;
mod html;
pub mod missions;
mod pages;
mod perf;
mod referentiel;
mod schema;
mod site;
mod texte;

mod consultant;
pub use consultant::rapport_consultant;
pub use explication::{
    signer_lot, Affichage, Explication, Statut, EN_COURS_DE_RELECTURE, RELECTURE_MAX_JOURS,
};
pub use google::figer_mesures;
pub use html::contient_citation;
pub use referentiel::{referentiel, Controle, Moteur, Nature, Referentiel};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Taille maximale d'un instantané accepté (pages HTML comprises).
pub const INSTANTANE_OCTETS_MAX: usize = 64 * 1024 * 1024;

/// Pages au plus dans un instantané lu par [`lire`] : borne le travail d'une évaluation, que
/// les octets seuls ne bornent pas (contrôles de comparaison entre pages).
pub const INSTANTANE_PAGES_MAX: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Conforme,
    NonConforme,
    ARevoir,
    RienASignaler,
    NonEvalue,
    NonApplicable,
}

impl Verdict {
    /// Le même nom qu'en JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Conforme => "conforme",
            Self::NonConforme => "non_conforme",
            Self::ARevoir => "a_revoir",
            Self::RienASignaler => "rien_a_signaler",
            Self::NonEvalue => "non_evalue",
            Self::NonApplicable => "non_applicable",
        }
    }

    /// Tout sauf ce qui est respecté (`conforme`, `rien_a_signaler`) ou hors sujet
    /// (`non_applicable`) : `non_conforme`, `a_revoir` et `non_evalue`.
    #[must_use]
    pub const fn demande_attention(self) -> bool {
        matches!(self, Self::NonConforme | Self::ARevoir | Self::NonEvalue)
    }
}

/// Un contrôle appliqué à un sujet (URL, requête hachée, site…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resultat {
    pub controle: String,
    pub verdict: Verdict,
    pub sujet: String,
    /// Les valeurs observées qui justifient le verdict.
    pub valeurs: Value,
    /// SHA-256 de la preuve et du verdict (contrôle, version du contrôle, sujet, valeurs,
    /// verdict) : ni date, ni autres pages. Absente (vide) des anciens rapports.
    #[serde(default)]
    pub empreinte: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rapport {
    pub version_referentiel: u32,
    pub date_instantane: chrono::NaiveDate,
    /// SHA-256 de l'instantané sérialisé : deux rapports au même hash sont rejouables.
    pub empreinte_instantane: String,
    pub resultats: Vec<Resultat>,
    /// Nombre de résultats par famille puis par verdict ; jamais un score.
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

/// Seuils réglables par organisation. Les valeurs par défaut sont celles du référentiel v1.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Seuils {
    pub title_max: usize,
    pub description_max: usize,
    pub profondeur_max: u32,
    pub image_octets_max: u64,
    pub densite_max: f64,
    pub mots_min: usize,
    pub lisibilite_min: f64,
    pub phrase_moyenne_max: f64,
    pub phrase_longue: usize,
    pub paragraphe_max: usize,
    pub passif_max: f64,
    pub lisibilite_mots_min: usize,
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
            title_max: 60,
            description_max: 160,
            profondeur_max: 3,
            image_octets_max: 200 * 1024,
            densite_max: 3.0,
            mots_min: 300,
            lisibilite_min: 50.0,
            phrase_moyenne_max: 25.0,
            phrase_longue: 35,
            paragraphe_max: 150,
            passif_max: 0.20,
            lisibilite_mots_min: 100,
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

/// Tout ce que les contrôles lisent. Rien d'autre.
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
    /// Agrégats des contrôles qui lisent le texte des requêtes, calculés avant leur hachage.
    /// Absent d'un instantané en clair (les contrôles lisent alors les requêtes) et des anciens
    /// instantanés anonymisés (ces contrôles restent « non évalués »).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesures_figees: Option<MesuresFigees>,
}

/// Version du calcul de [`MesuresFigees`] : à changer avec le calcul, pour qu'un rapport rejoué
/// dise avec quelle règle ses valeurs ont été figées.
pub const VERSION_CALCUL_MESURES: u32 = 1;

/// Seuil de k-anonymat des [`MesuresFigees`] : un agrégat n'est figé que s'il porte sur au moins
/// ce nombre de requêtes distinctes. En dessous, un compteur ou une part suffirait à retrouver
/// des propriétés d'une requête précise : le contrôle reste « non évalué ».
pub const SEUIL_K_ANONYMAT: usize = 10;

/// Motif des contrôles laissés non évalués sous [`SEUIL_K_ANONYMAT`].
pub const MOTIF_ECHANTILLON_TROP_PETIT: &str = "échantillon trop petit pour être anonymisé";

/// Pages évaluées et pages qui respectent le contrôle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub evaluees: usize,
    pub respectees: usize,
}

/// Mesures O24–O29, G10 et Q10 figées à la collecte : parts et compteurs seulement, jamais le
/// texte d'une requête ni rien qui permette de le retrouver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MesuresFigees {
    pub version_calcul: u32,
    /// O24–O27, O28 (densité sous le seuil) et O29, par identifiant de contrôle. Un contrôle dont
    /// les requêtes principales sont moins de [`SEUIL_K_ANONYMAT`] est absent.
    pub pages: BTreeMap<String, Part>,
    /// Densité moyenne de la requête principale (O28), en %, sur les pages évaluées.
    #[serde(default)]
    pub densite_moyenne_pct: Option<f64>,
    /// Requêtes distinctes, dont celles de 6 mots ou plus ou en question (G10)… Zéro sous
    /// [`SEUIL_K_ANONYMAT`] : aucun compteur n'est alors figé.
    pub requetes: usize,
    pub conversationnelles: usize,
    /// … et celles d'intention commerciale (Q10).
    pub commerciales: usize,
}

/// Les résultats de toutes les familles, accumulés puis triés.
///
/// Les verdicts ne se posent qu'ici : [`Sortie::si`] les déduit de la nature du contrôle, et
/// les autres méthodes ne peuvent rendre ni `conforme` ni `non_conforme`.
pub(crate) struct Sortie {
    resultats: Vec<Resultat>,
    natures: BTreeMap<&'static str, Nature>,
    versions: BTreeMap<&'static str, u32>,
}

impl Sortie {
    pub(crate) fn new() -> Self {
        Self {
            resultats: Vec::new(),
            natures: referentiel()
                .controles
                .iter()
                .map(|c| (c.id.as_str(), c.nature))
                .collect(),
            versions: referentiel()
                .controles
                .iter()
                .map(|c| (c.id.as_str(), c.version))
                .collect(),
        }
    }

    fn ajouter(&mut self, controle: &str, verdict: Verdict, sujet: &str, valeurs: Value) {
        let version = self.versions.get(controle).copied().unwrap_or(1);
        self.resultats.push(Resultat {
            controle: controle.to_owned(),
            verdict,
            sujet: sujet.to_owned(),
            empreinte: empreinte_preuve(controle, version, verdict, sujet, &valeurs),
            valeurs,
        });
    }

    /// Une mesure faite : respectée si `ok`.
    pub(crate) fn si(&mut self, controle: &str, ok: bool, sujet: &str, valeurs: Value) {
        let nature = self
            .natures
            .get(controle)
            .copied()
            .unwrap_or(Nature::Repere);
        let verdict = match (nature, ok) {
            (Nature::Exigence | Nature::Recommandation, true) => Verdict::Conforme,
            (Nature::Exigence, false) => Verdict::NonConforme,
            (Nature::Repere, true) => Verdict::RienASignaler,
            (Nature::Recommandation | Nature::Repere, false) => Verdict::ARevoir,
        };
        self.ajouter(controle, verdict, sujet, valeurs);
    }

    /// Plusieurs mesures d'une même chose : un seul résultat, respecté si toutes le sont. Les
    /// mesures sont toutes visibles dans `valeurs` ; en désaccord, le verdict n'est jamais
    /// celui d'une seule d'entre elles, et `accord` le dit.
    pub(crate) fn combiner(
        &mut self,
        controle: &str,
        sujet: &str,
        mesures: &[(&str, bool, Value)],
    ) {
        let detail: serde_json::Map<String, Value> = mesures
            .iter()
            .map(|(nom, ok, v)| {
                let mut v = v.clone();
                v["respectee"] = Value::Bool(*ok);
                ((*nom).to_owned(), v)
            })
            .collect();
        let accord = mesures.iter().all(|m| m.1) || mesures.iter().all(|m| !m.1);
        let valeurs = serde_json::json!({ "accord": accord, "mesures": detail });
        if accord {
            self.si(controle, mesures.iter().all(|m| m.1), sujet, valeurs);
        } else {
            self.a_revoir(controle, sujet, valeurs);
        }
    }

    /// Une mesure faite, mais qui ne suffit pas à conclure.
    pub(crate) fn a_revoir(&mut self, controle: &str, sujet: &str, valeurs: Value) {
        self.ajouter(controle, Verdict::ARevoir, sujet, valeurs);
    }

    /// Rien n'a pu être mesuré.
    pub(crate) fn non_evalue(&mut self, controle: &str, sujet: &str, valeurs: Value) {
        self.ajouter(controle, Verdict::NonEvalue, sujet, valeurs);
    }

    pub(crate) fn non_applicable(&mut self, controle: &str, sujet: &str, valeurs: Value) {
        self.ajouter(controle, Verdict::NonApplicable, sujet, valeurs);
    }

    pub(crate) fn contient(&self, controle: &str) -> bool {
        self.resultats.iter().any(|r| r.controle == controle)
    }
}

/// Les contrôles restés muets parce que la donnée qu'ils lisent manque à l'instantané.
/// Un contrôle muet pour une autre raison (aucun `Event` dans la page…) le reste.
fn non_collectes(i: &Instantane, s: &mut Sortie) {
    let aucune = |lue: fn(&Page) -> bool| !i.pages.iter().any(lue);
    let par_source = |source: &str| -> Vec<&'static str> {
        referentiel()
            .controles
            .iter()
            .filter(|c| c.moteur == Moteur::Seo && c.source == source)
            .map(|c| c.id.as_str())
            .collect()
    };
    let absences: Vec<(bool, &str, Vec<&str>)> = vec![
        (
            i.robots_txt.is_none(),
            "robots.txt",
            vec!["T02", "T03", "T04", "A02", "G03", "Q21"],
        ),
        (
            i.sitemaps.is_empty(),
            "sitemaps",
            vec![
                "T02", "T05", "T08", "T09", "T10", "T19", "O14", "Q08", "Q09", "Q13", "Y04",
            ],
        ),
        (i.llms_txt.is_none(), "llms.txt", vec!["A04", "A05"]),
        (
            i.variantes.is_empty(),
            "variantes d'origine",
            vec!["T14", "T15"],
        ),
        (
            aucune(|p| !p.redirections.is_empty()),
            "redirections",
            vec!["T12", "T13"],
        ),
        (
            aucune(|p| !p.en_tetes.is_empty()),
            "en-têtes de réponse",
            vec!["T16", "T28"],
        ),
        (
            aucune(|p| !p.ressources.is_empty()),
            "journal réseau",
            vec!["O21"],
        ),
        (
            aucune(|p| p.profondeur.is_some()),
            "profondeur de clic",
            vec!["T18"],
        ),
        (
            aucune(|p| p.rendu.is_some()),
            "page rendue",
            vec!["O15", "S18"],
        ),
        (i.gsc.is_none(), "Search Console", {
            let mut ids = par_source("gsc");
            ids.extend(["G09", "R03", "Y06"]);
            ids
        }),
        (i.ga4.is_none(), "GA4", par_source("ga4")),
        (
            i.crux.is_empty() && i.crux_absents.is_empty(),
            "CrUX",
            par_source("crux"),
        ),
        (i.psi.is_empty(), "PageSpeed Insights", par_source("psi")),
        (i.trends.is_empty(), "Trends", par_source("tr")),
        (i.pages.is_empty(), "pages", {
            let mut ids = par_source("html");
            ids.extend(par_source("dom"));
            ids
        }),
    ];
    for (absente, donnee, ids) in absences {
        for id in ids.into_iter().filter(|_| absente) {
            if !s.contient(id) {
                s.non_evalue(id, &i.site, serde_json::json!({ "non_collecte": donnee }));
            }
        }
    }
}

/// Empreinte SHA-256 en hexadécimal.
/// Sérialisation JSON aux clés triées : `preserve_order` peut être activé par un autre crate
/// du workspace, l'ordre d'insertion ne doit pas changer l'empreinte.
fn canonique(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut cles: Vec<&String> = m.keys().collect();
            cles.sort();
            out.push('{');
            for (i, k) in cles.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                canonique(&m[k], out);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonique(x, out);
            }
            out.push(']');
        }
        _ => out.push_str(&v.to_string()),
    }
}

/// Empreinte d'un résultat : une nouvelle preuve, un nouveau verdict ou une nouvelle version du
/// contrôle la change. Le verdict compte car des contrôles ne relèvent aucune valeur : sans lui,
/// une décision de revue vaudrait encore après le passage de conforme à non conforme.
#[must_use]
pub fn empreinte_preuve(
    controle: &str,
    version: u32,
    verdict: Verdict,
    sujet: &str,
    valeurs: &Value,
) -> String {
    let mut preuve = format!(
        "{{\"controle\":{},\"sujet\":{},\"verdict\":{},\"version\":{version},\"valeurs\":",
        Value::String(controle.to_owned()),
        Value::String(sujet.to_owned()),
        serde_json::json!(verdict),
    );
    canonique(valeurs, &mut preuve);
    preuve.push('}');
    sha256(preuve.as_bytes())
}

pub(crate) fn sha256(octets: &[u8]) -> String {
    format!("{:x}", Sha256::digest(octets))
}

/// Returns the SHA-256 fingerprint used to identify Search Console queries without exposing them.
#[must_use]
pub fn empreinte_requete(requete: &str) -> String {
    format!("sha256:{}", sha256(requete.as_bytes()))
}

/// Vrai si `requete` est déjà une [`empreinte_requete`] : le texte d'origine n'est plus là.
#[must_use]
pub fn est_empreinte_requete(requete: &str) -> bool {
    requete
        .strip_prefix("sha256:")
        .is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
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

/// Évalue tous les contrôles du moteur `seo` sur l'instantané.
#[must_use]
pub fn evaluer(instantane: &Instantane) -> Rapport {
    let mut sortie = Sortie::new();
    let analyses = pages::analyser(instantane);
    site::evaluer(instantane, &analyses, &mut sortie);
    pages::evaluer(instantane, &analyses, &mut sortie);
    schema::evaluer(instantane, &analyses, &mut sortie);
    google::evaluer(instantane, &analyses, &mut sortie);
    perf::evaluer(instantane, &mut sortie);

    non_collectes(instantane, &mut sortie);

    let mut resultats = sortie.resultats;
    resultats.sort_by(|a, b| {
        (&a.controle, &a.sujet, a.verdict)
            .cmp(&(&b.controle, &b.sujet, b.verdict))
            .then_with(|| a.valeurs.to_string().cmp(&b.valeurs.to_string()))
    });
    resultats.dedup();

    let familles: BTreeMap<&str, &str> = referentiel()
        .controles
        .iter()
        .map(|c| (c.id.as_str(), c.famille.as_str()))
        .collect();
    let mut comptes: BTreeMap<String, BTreeMap<Verdict, usize>> = BTreeMap::new();
    for resultat in &resultats {
        let famille = familles
            .get(resultat.controle.as_str())
            .copied()
            .unwrap_or("?");
        *comptes
            .entry(famille.to_owned())
            .or_default()
            .entry(resultat.verdict)
            .or_default() += 1;
    }

    Rapport {
        version_referentiel: referentiel().version,
        date_instantane: instantane.date,
        empreinte_instantane: sha256(&serde_json::to_vec(instantane).unwrap_or_default()),
        resultats,
        comptes,
    }
}

#[cfg(test)]
mod tests_empreinte {
    use super::*;

    #[test]
    fn la_version_du_controle_et_non_l_ordre_des_cles_change_l_empreinte() {
        let v1 = serde_json::json!({ "a": 1, "b": { "x": 1, "y": 2 } });
        let v2: Value = serde_json::from_str(r#"{ "b": { "y": 2, "x": 1 }, "a": 1 }"#).unwrap();
        let e = empreinte_preuve("T01", 1, Verdict::Conforme, "https://ex.fr/", &v1);
        assert_eq!(
            e,
            empreinte_preuve("T01", 1, Verdict::Conforme, "https://ex.fr/", &v2)
        );
        assert_ne!(
            e,
            empreinte_preuve("T01", 2, Verdict::Conforme, "https://ex.fr/", &v1)
        );
        assert_ne!(
            e,
            empreinte_preuve("T01", 1, Verdict::NonConforme, "https://ex.fr/", &v1)
        );
    }
}
