//! Score AEO/GEO (#1052) : deux scores séparés, jamais fusionnés ni mêlés au score RGAA.
//!
//! - `technical_readiness` agrège les observations SEO déjà produites par l'audit (robots IA,
//!   llms.txt, écart brut/rendu, JSON-LD, sitemap), à poids égaux, selon
//!   `aeo-geo-poids.json` dont la version figure dans chaque résultat.
//! - `observed_visibility` lit un [`Snapshot`] figé d'observations importées (prompts et
//!   réponses relevés à la main ou par un outil tiers) : la part des prompts où le site est cité,
//!   la part des mentions à côté.
//!
//! Ce qui n'est pas mesuré vaut `non_evalue` et sort du dénominateur ; chaque score dit sa
//! couverture. Tout est fonction pure de ses entrées : rejouer un snapshot redonne le même score.

use crate::{canonique, sha256};
use rgaa_core::{AuditDomain, DomainObservation, DomainObservationState};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// Version du schéma d'import (JSON et CSV équivalent).
pub const VERSION_SCHEMA_IMPORT: u32 = 1;

const POIDS: &str = include_str!("../aeo-geo-poids.json");

/// Le fichier de poids versionné.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Poids {
    pub version: u32,
    /// Assistants qu'une campagne d'observation devrait couvrir : dénominateur de la couverture.
    pub assistants_attendus: Vec<String>,
    /// Dans l'ordre de priorité : une observation va au premier axe dont une source préfixe la
    /// sienne.
    pub axes: Vec<AxeDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AxeDef {
    pub id: String,
    pub intitule: String,
    pub poids: f64,
    /// Préfixes de `DomainObservation::source`.
    pub sources: Vec<String>,
}

/// Les poids embarqués, lus une seule fois.
///
/// # Panics
/// Si `aeo-geo-poids.json` est invalide : un test de la crate l'empêche d'être livré.
#[must_use]
pub fn poids() -> &'static Poids {
    static P: OnceLock<Poids> = OnceLock::new();
    P.get_or_init(|| serde_json::from_str(POIDS).expect("aeo-geo-poids.json valide"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Etat {
    Evalue,
    NonEvalue,
}

/// Liste fermée des intentions ; `non_classee` reste dans le total.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Intention {
    Informationnelle,
    Navigationnelle,
    Transactionnelle,
    Locale,
    NonClassee,
}

impl Intention {
    fn lire(texte: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(texte.trim().to_lowercase())).ok()
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Informationnelle => "informationnelle",
            Self::Navigationnelle => "navigationnelle",
            Self::Transactionnelle => "transactionnelle",
            Self::Locale => "locale",
            Self::NonClassee => "non_classee",
        }
    }
}

/// Une ligne d'import, telle que lue (JSON ou CSV).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LigneImport {
    #[serde(default)]
    pub assistant: Option<String>,
    #[serde(default)]
    pub modele: Option<String>,
    #[serde(default)]
    pub version_modele: Option<String>,
    #[serde(default)]
    pub langue: Option<String>,
    #[serde(default)]
    pub pays: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub intention: Option<String>,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub reponse: Option<String>,
    /// JSON : liste ; CSV : URLs séparées par des espaces ou `|`.
    #[serde(default)]
    pub urls_citees: Vec<String>,
    /// Rang du site dans la réponse : enregistré, hors score v1.
    #[serde(default)]
    pub position: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FichierImport {
    version_schema: u32,
    /// Lues une à une : une ligne mal typée est rejetée seule.
    observations: Vec<serde_json::Value>,
}

/// Une observation acceptée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObservationIa {
    pub assistant: String,
    pub modele: Option<String>,
    pub version_modele: Option<String>,
    pub langue: Option<String>,
    pub pays: Option<String>,
    pub region: Option<String>,
    pub intention: Option<Intention>,
    pub date: chrono::NaiveDate,
    pub prompt: String,
    /// Réponse brute conservée telle quelle, avec son empreinte.
    pub reponse: String,
    pub reponse_sha256: String,
    pub urls_citees: Vec<String>,
    pub position: Option<u32>,
}

/// Une ligne refusée : numéro de ligne (CSV, en-tête = 1) ou rang (JSON, à partir de 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rejet {
    pub ligne: usize,
    pub motif: String,
}

/// Un import figé : rejouable à l'identique ; une nouvelle observation donne une autre empreinte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub version_schema: u32,
    pub site: String,
    pub observations: Vec<ObservationIa>,
    pub rejets: Vec<Rejet>,
    /// SHA-256 du schéma, du site et des observations (clés triées).
    pub empreinte: String,
}

impl Snapshot {
    fn empreinte_de(version_schema: u32, site: &str, observations: &[ObservationIa]) -> String {
        let v = serde_json::json!({
            "version_schema": version_schema,
            "site": site,
            "observations": observations,
        });
        let mut s = String::new();
        canonique(&v, &mut s);
        sha256(s.as_bytes())
    }

    /// Vrai si les observations n'ont pas changé depuis le calcul de l'empreinte.
    #[must_use]
    pub fn intact(&self) -> bool {
        self.empreinte == Self::empreinte_de(self.version_schema, &self.site, &self.observations)
            && self
                .observations
                .iter()
                .all(|o| o.reponse_sha256 == sha256(o.reponse.as_bytes()))
    }
}

fn champ(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn lire_date(texte: &str) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(texte, "%Y-%m-%d")
        .ok()
        .or_else(|| {
            chrono::DateTime::parse_from_rfc3339(texte)
                .ok()
                .map(|d| d.date_naive())
        })
}

fn accepter(ligne: LigneImport) -> Result<ObservationIa, String> {
    let manque = |nom: &str| format!("champ obligatoire absent : {nom}");
    let assistant = champ(ligne.assistant).ok_or_else(|| manque("assistant"))?;
    let date = champ(ligne.date).ok_or_else(|| manque("date"))?;
    let prompt = champ(ligne.prompt).ok_or_else(|| manque("prompt"))?;
    let reponse = ligne
        .reponse
        .filter(|r| !r.trim().is_empty())
        .ok_or_else(|| manque("reponse"))?;
    let date = lire_date(&date).ok_or_else(|| format!("date illisible : {date}"))?;
    let intention = match champ(ligne.intention) {
        None => None,
        Some(i) => Some(Intention::lire(&i).ok_or_else(|| format!("intention inconnue : {i}"))?),
    };
    Ok(ObservationIa {
        assistant: assistant.to_lowercase(),
        modele: champ(ligne.modele),
        version_modele: champ(ligne.version_modele),
        langue: champ(ligne.langue).map(|l| l.to_lowercase()),
        pays: champ(ligne.pays).map(|p| p.to_uppercase()),
        region: champ(ligne.region),
        intention,
        date,
        prompt,
        reponse_sha256: sha256(reponse.as_bytes()),
        reponse,
        urls_citees: ligne
            .urls_citees
            .into_iter()
            .filter_map(|u| champ(Some(u)))
            .collect(),
        position: ligne.position,
    })
}

fn figer(site: &str, lignes: Vec<(usize, LigneImport)>, mut rejets: Vec<Rejet>) -> Snapshot {
    let mut observations = Vec::new();
    for (n, ligne) in lignes {
        match accepter(ligne) {
            Ok(o) => observations.push(o),
            Err(motif) => rejets.push(Rejet { ligne: n, motif }),
        }
    }
    rejets.sort_by_key(|r| r.ligne);
    Snapshot {
        version_schema: VERSION_SCHEMA_IMPORT,
        site: site.to_owned(),
        empreinte: Snapshot::empreinte_de(VERSION_SCHEMA_IMPORT, site, &observations),
        observations,
        rejets,
    }
}

/// Lit un import JSON `{ "version_schema": 1, "observations": [...] }`.
///
/// # Errors
/// JSON illisible ou version de schéma inconnue. Une ligne invalide ne fait pas échouer
/// l'import : elle est rangée dans [`Snapshot::rejets`].
pub fn importer_json(site: &str, octets: &[u8]) -> Result<Snapshot, String> {
    let f: FichierImport = serde_json::from_slice(octets).map_err(|e| e.to_string())?;
    if f.version_schema != VERSION_SCHEMA_IMPORT {
        return Err(format!(
            "version_schema {} inconnue (attendue : {VERSION_SCHEMA_IMPORT})",
            f.version_schema
        ));
    }
    let mut lignes = Vec::new();
    let mut rejets = Vec::new();
    for (i, v) in f.observations.into_iter().enumerate() {
        match serde_json::from_value(v) {
            Ok(l) => lignes.push((i + 1, l)),
            Err(e) => rejets.push(Rejet {
                ligne: i + 1,
                motif: e.to_string(),
            }),
        }
    }
    Ok(figer(site, lignes, rejets))
}

/// Lit l'équivalent CSV : une ligne d'en-tête aux noms des champs JSON ; `urls_citees`
/// sépare ses URLs par des espaces ou `|`.
///
/// # Errors
/// En-tête illisible. Une ligne invalide est rangée dans [`Snapshot::rejets`].
pub fn importer_csv(site: &str, octets: &[u8]) -> Result<Snapshot, String> {
    let mut lecteur = csv::ReaderBuilder::new()
        .trim(csv::Trim::Headers)
        .from_reader(octets);
    let entetes = lecteur.headers().map_err(|e| e.to_string())?.clone();
    let mut lignes = Vec::new();
    let mut rejets = Vec::new();
    for (i, r) in lecteur.records().enumerate() {
        // Ligne de début de l'enregistrement : une réponse peut tenir sur plusieurs lignes.
        let n = match &r {
            Ok(record) => record.position().map(csv::Position::line),
            Err(e) => e.position().map(csv::Position::line),
        }
        .and_then(|l| usize::try_from(l).ok())
        .unwrap_or(i + 2);
        let record = match r {
            Ok(record) => record,
            Err(e) => {
                rejets.push(Rejet {
                    ligne: n,
                    motif: e.to_string(),
                });
                continue;
            }
        };
        // Les cellules vides sont des champs absents, pas des chaînes vides.
        let mut cellules: serde_json::Map<String, serde_json::Value> = entetes
            .iter()
            .zip(record.iter())
            .filter(|(_, c)| !c.trim().is_empty())
            .map(|(h, c)| (h.to_owned(), c.into()))
            .collect();
        let urls = cellules.remove("urls_citees");
        let position = cellules.remove("position");
        let mut ligne: LigneImport = match serde_json::from_value(cellules.into()) {
            Ok(l) => l,
            Err(e) => {
                rejets.push(Rejet {
                    ligne: n,
                    motif: e.to_string(),
                });
                continue;
            }
        };
        ligne.urls_citees = urls
            .as_ref()
            .and_then(serde_json::Value::as_str)
            .map(|u| u.split(['|', ' ']).map(str::to_owned).collect())
            .unwrap_or_default();
        if let Some(p) = position.as_ref().and_then(serde_json::Value::as_str) {
            match p.trim().parse() {
                Ok(p) => ligne.position = Some(p),
                Err(_) => {
                    rejets.push(Rejet {
                        ligne: n,
                        motif: format!("position illisible : {p}"),
                    });
                    continue;
                }
            }
        }
        lignes.push((n, ligne));
    }
    Ok(figer(site, lignes, rejets))
}

/// Hôte sans `www.`, en minuscules.
fn hote(url: &str) -> Option<String> {
    let u = url::Url::parse(url)
        .or_else(|_| url::Url::parse(&format!("https://{url}")))
        .ok()?;
    let h = u.host_str()?.to_lowercase();
    Some(h.strip_prefix("www.").map(str::to_owned).unwrap_or(h))
}

fn cite_le_site(o: &ObservationIa, site: &str) -> bool {
    o.urls_citees
        .iter()
        .filter_map(|u| hote(u))
        .any(|h| h == site || h.ends_with(&format!(".{site}")))
}

/// `motif` présent comme mot entier : « ex.fr » ne se trouve pas dans « index.fr ».
fn contient_mot(texte: &str, motif: &str) -> bool {
    let mot = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '-');
    texte.match_indices(motif).any(|(i, m)| {
        !mot(texte[..i].chars().next_back()) && !mot(texte[i + m.len()..].chars().next())
    })
}

fn mentionne_le_site(o: &ObservationIa, site: &str, marque: Option<&str>) -> bool {
    let texte = o.reponse.to_lowercase();
    contient_mot(&texte, site)
        || marque
            .is_some_and(|m| !m.trim().is_empty() && contient_mot(&texte, &m.trim().to_lowercase()))
}

/// Comptes d'une tranche de la ventilation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tranche {
    pub prompts: usize,
    pub citations: usize,
    pub mentions: usize,
    /// Part des prompts cités, sur 100.
    pub score: f64,
}

fn arrondi(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn part(n: usize, sur: usize) -> Option<f64> {
    (sur > 0).then(|| arrondi(n as f64 * 100.0 / sur as f64))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreVisibilite {
    pub etat: Etat,
    /// Part des prompts évalués où le site est cité comme source, sur 100.
    pub score: Option<f64>,
    /// Part des prompts évalués où la marque ou le domaine apparaît, sur 100.
    pub part_mentions: Option<f64>,
    pub prompts_evalues: usize,
    pub citations: usize,
    pub mentions: usize,
    pub assistants_evalues: Vec<String>,
    pub assistants_non_evalues: Vec<String>,
    /// « 62/100 sur 4 assistants évalués sur 6 ».
    pub couverture: String,
    /// Par axe (`assistant`, `modele`, `version_modele`, `langue`, `pays`, `region`,
    /// `intention`, `date`) puis par valeur ; un champ absent va sous `non_evalue`.
    pub ventilation: BTreeMap<String, BTreeMap<String, Tranche>>,
    pub lignes_rejetees: usize,
    pub empreinte_snapshot: String,
    pub version_schema: u32,
}

/// Visibilité observée d'un snapshot. `marque` : nom à chercher en plus du domaine.
#[must_use]
pub fn observed_visibility(snapshot: &Snapshot, marque: Option<&str>) -> ScoreVisibilite {
    let site = hote(&snapshot.site).unwrap_or_else(|| snapshot.site.to_lowercase());
    let mut ventilation: BTreeMap<String, BTreeMap<String, Tranche>> = BTreeMap::new();
    let (mut citations, mut mentions) = (0, 0);
    let nv = |v: &Option<String>| v.clone().unwrap_or_else(|| "non_evalue".into());
    for o in &snapshot.observations {
        let c = cite_le_site(o, &site);
        let m = mentionne_le_site(o, &site, marque);
        citations += usize::from(c);
        mentions += usize::from(m);
        let axes = [
            ("assistant", o.assistant.clone()),
            ("modele", nv(&o.modele)),
            ("version_modele", nv(&o.version_modele)),
            ("langue", nv(&o.langue)),
            ("pays", nv(&o.pays)),
            ("region", nv(&o.region)),
            (
                "intention",
                o.intention
                    .map_or("non_evalue".into(), |i| i.as_str().to_owned()),
            ),
            ("date", o.date.to_string()),
        ];
        for (axe, valeur) in axes {
            let t = ventilation
                .entry(axe.into())
                .or_default()
                .entry(valeur)
                .or_default();
            t.prompts += 1;
            t.citations += usize::from(c);
            t.mentions += usize::from(m);
        }
    }
    for t in ventilation.values_mut().flat_map(BTreeMap::values_mut) {
        t.score = part(t.citations, t.prompts).unwrap_or(0.0);
    }
    let evalues: BTreeSet<String> = snapshot
        .observations
        .iter()
        .map(|o| o.assistant.clone())
        .collect();
    let tous: BTreeSet<String> = poids()
        .assistants_attendus
        .iter()
        .cloned()
        .chain(evalues.iter().cloned())
        .collect();
    let non_evalues: Vec<String> = tous.difference(&evalues).cloned().collect();
    let n = snapshot.observations.len();
    let score = part(citations, n);
    ScoreVisibilite {
        etat: if n == 0 {
            Etat::NonEvalue
        } else {
            Etat::Evalue
        },
        couverture: format!(
            "{} sur {} assistants évalués sur {}",
            score.map_or("non_evalue".into(), |s| format!("{s}/100")),
            evalues.len(),
            tous.len()
        ),
        score,
        part_mentions: part(mentions, n),
        prompts_evalues: n,
        citations,
        mentions,
        assistants_evalues: evalues.into_iter().collect(),
        assistants_non_evalues: non_evalues,
        ventilation,
        lignes_rejetees: snapshot.rejets.len(),
        empreinte_snapshot: snapshot.empreinte.clone(),
        version_schema: snapshot.version_schema,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Axe {
    pub id: String,
    pub intitule: String,
    pub poids: f64,
    pub etat: Etat,
    /// Observations `observed` sur observations évaluées, sur 100.
    pub score: Option<f64>,
    pub evaluees: usize,
    pub respectees: usize,
    pub non_evaluees: usize,
    /// Détail : source → état → nombre d'observations.
    pub detail: BTreeMap<String, BTreeMap<String, usize>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreTechnique {
    pub etat: Etat,
    /// Moyenne pondérée des axes évalués, sur 100.
    pub score: Option<f64>,
    pub axes_evalues: usize,
    pub axes_total: usize,
    /// « 75/100 sur 4 axes évalués sur 5 ».
    pub couverture: String,
    pub axes: Vec<Axe>,
    /// Axes sans aucune observation mesurée.
    pub manquants: Vec<String>,
}

/// Préparation technique d'après les observations SEO d'un audit. Les observations d'un autre
/// domaine (RGAA compris) sont ignorées ; `unknown` sort du dénominateur.
#[must_use]
pub fn technical_readiness(observations: &[DomainObservation]) -> ScoreTechnique {
    let p = poids();
    let mut axes: Vec<Axe> = p
        .axes
        .iter()
        .map(|a| Axe {
            id: a.id.clone(),
            intitule: a.intitule.clone(),
            poids: a.poids,
            etat: Etat::NonEvalue,
            score: None,
            evaluees: 0,
            respectees: 0,
            non_evaluees: 0,
            detail: BTreeMap::new(),
        })
        .collect();
    for o in observations.iter().filter(|o| o.domain == AuditDomain::Seo) {
        let Some(i) = p
            .axes
            .iter()
            .position(|a| a.sources.iter().any(|s| o.source.starts_with(s.as_str())))
        else {
            continue;
        };
        let axe = &mut axes[i];
        *axe.detail
            .entry(o.source.clone())
            .or_default()
            .entry(o.state.as_str().to_owned())
            .or_default() += 1;
        match o.state {
            DomainObservationState::Unknown => axe.non_evaluees += 1,
            DomainObservationState::Observed => {
                axe.evaluees += 1;
                axe.respectees += 1;
            }
            DomainObservationState::Issue | DomainObservationState::NeedsReview => {
                axe.evaluees += 1
            }
        }
    }
    for a in &mut axes {
        a.score = part(a.respectees, a.evaluees);
        a.etat = if a.score.is_some() {
            Etat::Evalue
        } else {
            Etat::NonEvalue
        };
    }
    let evalues: Vec<&Axe> = axes.iter().filter(|a| a.score.is_some()).collect();
    let somme_poids: f64 = evalues.iter().map(|a| a.poids).sum();
    let score = (somme_poids > 0.0).then(|| {
        arrondi(
            evalues
                .iter()
                .map(|a| a.poids * a.score.unwrap_or(0.0))
                .sum::<f64>()
                / somme_poids,
        )
    });
    let manquants = axes
        .iter()
        .filter(|a| a.score.is_none())
        .map(|a| a.id.clone())
        .collect();
    ScoreTechnique {
        etat: if score.is_some() {
            Etat::Evalue
        } else {
            Etat::NonEvalue
        },
        couverture: format!(
            "{} sur {} axes évalués sur {}",
            score.map_or("non_evalue".into(), |s| format!("{s}/100")),
            evalues.len(),
            axes.len()
        ),
        score,
        axes_evalues: evalues.len(),
        axes_total: axes.len(),
        axes,
        manquants,
    }
}

/// Le score global d'un site : les deux scores côte à côte, jamais fusionnés.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreAeoGeo {
    pub site: String,
    pub version_poids: u32,
    pub technical_readiness: ScoreTechnique,
    pub observed_visibility: ScoreVisibilite,
    /// Le snapshot lu, pour recalculer à l'identique.
    pub snapshot: Snapshot,
}

#[must_use]
pub fn score_global(
    observations: &[DomainObservation],
    snapshot: Snapshot,
    marque: Option<&str>,
) -> ScoreAeoGeo {
    ScoreAeoGeo {
        site: snapshot.site.clone(),
        version_poids: poids().version,
        technical_readiness: technical_readiness(observations),
        observed_visibility: observed_visibility(&snapshot, marque),
        snapshot,
    }
}

/// Rapport lisible du site : chaque score, sa couverture et son détail.
#[must_use]
pub fn markdown(s: &ScoreAeoGeo) -> String {
    let t = &s.technical_readiness;
    let v = &s.observed_visibility;
    let n = |x: Option<f64>| x.map_or("non_evalue".to_owned(), |x| format!("{x}/100"));
    let mut out = format!(
        "# Score AEO/GEO — {}\n\nDeux scores distincts, sans effet sur le score RGAA. Poids v{}, schéma d'import v{}, snapshot `{}`.\n\n\
         | Score | Valeur | Couverture |\n|---|---|---|\n| technical_readiness | {} | {} |\n| observed_visibility | {} | {} |\n\n\
         ## technical_readiness\n\n| Axe | Poids | Score | Évaluées | Respectées | Non évaluées |\n|---|---|---|---|---|---|\n",
        s.site, s.version_poids, v.version_schema, v.empreinte_snapshot,
        n(t.score), t.couverture, n(v.score), v.couverture,
    );
    for a in &t.axes {
        out.push_str(&format!(
            "| {} ({}) | {} | {} | {} | {} | {} |\n",
            a.intitule,
            a.id,
            a.poids,
            n(a.score),
            a.evaluees,
            a.respectees,
            a.non_evaluees
        ));
    }
    if !t.manquants.is_empty() {
        out.push_str(&format!(
            "\nAxes non évalués : {}.\n",
            t.manquants.join(", ")
        ));
    }
    out.push_str(&format!(
        "\n## observed_visibility\n\n{} prompts évalués : {} citations, {} mentions (part des mentions : {}). Lignes rejetées : {}.\n",
        v.prompts_evalues, v.citations, v.mentions, n(v.part_mentions), v.lignes_rejetees
    ));
    if !v.assistants_non_evalues.is_empty() {
        out.push_str(&format!(
            "Assistants non évalués : {}.\n",
            v.assistants_non_evalues.join(", ")
        ));
    }
    for (axe, tranches) in &v.ventilation {
        out.push_str(&format!("\n### Par {axe}\n\n| Valeur | Prompts | Citations | Mentions | Score |\n|---|---|---|---|---|\n"));
        for (valeur, tr) in tranches {
            out.push_str(&format!(
                "| {valeur} | {} | {} | {} | {}/100 |\n",
                tr.prompts, tr.citations, tr.mentions, tr.score
            ));
        }
    }
    out
}

fn echapper(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Section HTML du rapport client : les deux scores côte à côte, chaque texte importé échappé.
#[must_use]
pub fn html(s: &ScoreAeoGeo) -> String {
    let t = &s.technical_readiness;
    let v = &s.observed_visibility;
    let n = |x: Option<f64>| x.map_or("non_evalue".to_owned(), |x| format!("{x}/100"));
    let e = echapper;
    let mut out = format!(
        "<section><h2>Score AEO/GEO</h2>\n<p>Deux scores distincts, jamais fusionnés et sans effet sur le score RGAA. Poids v{}, schéma d’import v{}, snapshot <code>{}</code>.</p>\n\
         <table><caption>Scores AEO/GEO de {}</caption><thead><tr><th scope=\"col\">Score</th><th scope=\"col\">Valeur</th><th scope=\"col\">Couverture</th></tr></thead><tbody>\n\
         <tr><th scope=\"row\">technical_readiness</th><td>{}</td><td>{}</td></tr>\n\
         <tr><th scope=\"row\">observed_visibility</th><td>{}</td><td>{}</td></tr>\n</tbody></table>\n\
         <h3>technical_readiness</h3>\n<table><caption>Préparation technique par axe</caption><thead><tr><th scope=\"col\">Axe</th><th scope=\"col\">Poids</th><th scope=\"col\">Score</th><th scope=\"col\">Évaluées</th><th scope=\"col\">Respectées</th><th scope=\"col\">Non évaluées</th></tr></thead><tbody>\n",
        s.version_poids,
        v.version_schema,
        e(&v.empreinte_snapshot),
        e(&s.site),
        n(t.score),
        e(&t.couverture),
        n(v.score),
        e(&v.couverture),
    );
    for a in &t.axes {
        out.push_str(&format!(
            "<tr><th scope=\"row\">{} ({})</th><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            e(&a.intitule),
            e(&a.id),
            a.poids,
            n(a.score),
            a.evaluees,
            a.respectees,
            a.non_evaluees
        ));
    }
    out.push_str("</tbody></table>\n");
    if !t.manquants.is_empty() {
        out.push_str(&format!(
            "<p>Axes non évalués : {}.</p>\n",
            e(&t.manquants.join(", "))
        ));
    }
    out.push_str(&format!(
        "<h3>observed_visibility</h3>\n<p>{} prompts évalués : {} citations, {} mentions (part des mentions : {}). Lignes rejetées : {}.</p>\n",
        v.prompts_evalues, v.citations, v.mentions, n(v.part_mentions), v.lignes_rejetees
    ));
    if !v.assistants_non_evalues.is_empty() {
        out.push_str(&format!(
            "<p>Assistants non évalués : {}.</p>\n",
            e(&v.assistants_non_evalues.join(", "))
        ));
    }
    for (axe, tranches) in &v.ventilation {
        out.push_str(&format!(
            "<table><caption>Visibilité par {}</caption><thead><tr><th scope=\"col\">Valeur</th><th scope=\"col\">Prompts</th><th scope=\"col\">Citations</th><th scope=\"col\">Mentions</th><th scope=\"col\">Score</th></tr></thead><tbody>\n",
            e(axe)
        ));
        for (valeur, tr) in tranches {
            out.push_str(&format!(
                "<tr><th scope=\"row\">{}</th><td>{}</td><td>{}</td><td>{}</td><td>{}/100</td></tr>\n",
                e(valeur),
                tr.prompts,
                tr.citations,
                tr.mentions,
                tr.score
            ));
        }
        out.push_str("</tbody></table>\n");
    }
    out.push_str("</section>\n");
    out
}
