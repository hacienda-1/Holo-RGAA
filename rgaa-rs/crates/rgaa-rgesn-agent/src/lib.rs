//! Évaluateur agentique RGESN (Rig) avec outils : référentiel, capture, contrôles.
//!
//! L'agent **propose** un verdict par exigence : il ne signe jamais rien et ne
//! peut pas établir un verdict. Seule une `ReviewSigningKey` peut transformer
//! une proposition en verdict établi (ADR 0008). Aucun score n'est calculé.

pub use rgaa_agent::AgentConfig;
use rgaa_audit_rgesn::checks::{self, url_publique};
use rgaa_audit_rgesn::page::PageEvidence;
use rgaa_core::{BlocFiche, CriterionStatus, Exigence, LlmMode, ReferentielOfficiel};
use rgaa_obscura::NetworkCapture;
use rig_agent::agent::Agent;
use rig_agent::client::AgentClientExt;
use rig_agent::completion::Prompt;
use rig_core::providers::openai;
use rig_core::tool::{Tool, ToolContext};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Erreurs de l'évaluateur agentique RGESN.
#[derive(Debug, thiserror::Error)]
pub enum RgesnAgentError {
    #[error("mode LLM désactivé : aucune proposition agentique")]
    Disabled,
    #[error("agent indisponible : {0}")]
    Agent(String),
    #[error("proposition invalide : {0}")]
    Invalid(String),
}

/// Outil : lit la fiche officielle d'un critère et ses exigences citées.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReferentielArgs {
    /// Identifiant du critère, par exemple `4.1` (ou `rgesn:4.1`).
    pub critere: String,
}

/// Sortie de la lecture du référentiel, sans texte inventé.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReferentielOutput {
    pub intitule: String,
    pub blocs: Vec<String>,
    pub exigences: Vec<String>,
}

/// Outil Rig de lecture du référentiel.
#[derive(Debug, Clone, Default)]
pub struct ReferentielTool;

impl Tool for ReferentielTool {
    const NAME: &'static str = "read_rgesn_fiche";
    type Error = RgesnAgentError;
    type Args = ReferentielArgs;
    type Output = ReferentielOutput;

    fn description(&self) -> String {
        "Read the official RGESN fiche of one criterion and its cited requirements. \
         Use exact excerpts in citations; never paraphrase a citation."
            .to_owned()
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(ReferentielArgs)).expect("schéma valide")
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let id = args.critere.strip_prefix("rgesn:").unwrap_or(&args.critere);
        let fiche = ReferentielOfficiel::fiche(&format!("rgesn:{id}"))
            .ok_or_else(|| RgesnAgentError::Invalid(format!("critère inconnu : {id}")))?;
        let mut blocs = Vec::new();
        for (section, liste) in &fiche.sections {
            for bloc in liste {
                match bloc {
                    BlocFiche::Paragraphe { texte } => blocs.push(format!("{section}: {texte}")),
                    BlocFiche::Liste { elements } => {
                        for element in elements {
                            blocs.push(format!("{section}: {element}"));
                        }
                    }
                    BlocFiche::Tableau { lignes } => {
                        for ligne in lignes {
                            blocs.push(format!("{section}: {ligne}"));
                        }
                    }
                }
            }
        }
        let exigences = rgaa_core::MappingRgesn::pour_criterion(id)
            .iter()
            .map(|exigence| {
                format!(
                    "{} [{:?}] — {}",
                    exigence.id,
                    exigence.nature,
                    exigence
                        .citations
                        .iter()
                        .map(|citation| citation.texte.as_str())
                        .collect::<Vec<_>>()
                        .join(" | ")
                )
            })
            .collect();
        Ok(ReferentielOutput {
            intitule: fiche.intitule.clone(),
            blocs,
            exigences,
        })
    }
}

/// Outil : résumé sanitisé de la capture réseau (aucune query/fragment).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CaptureArgs {}

/// Ligne de capture sans secret.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureLine {
    pub url: String,
    pub statut: Option<u16>,
    pub type_ressource: Option<String>,
    pub type_contenu: Option<String>,
    pub octets: Option<u64>,
}

/// Sortie de l'outil capture.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptureOutput {
    pub requetes: Vec<CaptureLine>,
}

/// Outil Rig de lecture de la capture.
#[derive(Debug, Clone)]
pub struct CaptureTool {
    capture: Arc<NetworkCapture>,
}

impl CaptureTool {
    pub fn new(capture: Arc<NetworkCapture>) -> Self {
        Self { capture }
    }
}

impl Tool for CaptureTool {
    const NAME: &'static str = "read_capture";
    type Error = RgesnAgentError;
    type Args = CaptureArgs;
    type Output = CaptureOutput;

    fn description(&self) -> String {
        "Read the sanitized network capture of the audited page: URLs without \
         query/fragment, status, resource type, content type and decoded bytes."
            .to_owned()
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(CaptureArgs)).expect("schéma valide")
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        _args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        Ok(CaptureOutput {
            requetes: self
                .capture
                .requests
                .iter()
                .map(|requete| CaptureLine {
                    url: url_publique(&requete.url),
                    statut: requete.status,
                    type_ressource: requete.resource_type.clone(),
                    type_contenu: requete
                        .response_headers
                        .iter()
                        .find(|(nom, _)| nom.eq_ignore_ascii_case("content-type"))
                        .map(|(_, valeur)| valeur.clone()),
                    octets: requete.decoded_bytes,
                })
                .collect(),
        })
    }
}

/// Outil : exécute un contrôle déterministe enregistré.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CheckArgs {
    /// Identifiant versionné, par exemple `compression-texte@1`.
    pub id: String,
}

/// Résultat d'un contrôle déterministe.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckOutput {
    pub id: String,
    pub issue: String,
    pub motifs: Vec<String>,
    pub observations: Vec<String>,
}

/// Outil Rig d'exécution des contrôles déterministes.
#[derive(Debug, Clone)]
pub struct CheckTool {
    capture: Arc<NetworkCapture>,
}

impl CheckTool {
    pub fn new(capture: Arc<NetworkCapture>) -> Self {
        Self { capture }
    }
}

impl Tool for CheckTool {
    const NAME: &'static str = "run_check";
    type Error = RgesnAgentError;
    type Args = CheckArgs;
    type Output = CheckOutput;

    fn description(&self) -> String {
        "Run a registered deterministic RGESN check (name@revision) on the \
         captured page. Return its issue, stable motif codes and observations."
            .to_owned()
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(CheckArgs)).expect("schéma valide")
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let resultat = checks::run(&args.id, &self.capture, &[]).ok_or_else(|| {
            RgesnAgentError::Invalid(format!("contrôle non enregistré : {}", args.id))
        })?;
        Ok(CheckOutput {
            id: resultat.id.to_owned(),
            issue: format!("{:?}", resultat.issue),
            motifs: resultat
                .motifs
                .iter()
                .map(|motif| motif.code.to_owned())
                .collect(),
            observations: resultat.observations,
        })
    }
}

/// Outil : preuve de page structurée (DOM, médias, formulaires, embeds, etc.).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PageEvidenceArgs {}

/// Sortie de l'outil preuve de page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageEvidenceOutput {
    pub url: Option<String>,
    pub lang: Option<String>,
    pub media: Vec<MediaSummary>,
    pub formulaires: Vec<FormulaireSummary>,
    pub images: Vec<ImageSummary>,
    pub embeds: Vec<EmbedSummary>,
    pub composants_non_natifs: Vec<ComposantSummary>,
    pub elements_natifs: usize,
    pub preselectionnes: Vec<String>,
    pub telechargements: Vec<TelechargementSummary>,
    pub controles_usage: Vec<ControleUsageSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaSummary {
    pub selecteur: String,
    pub tag: String,
    pub src: Option<String>,
    pub autoplay: bool,
    pub muted: bool,
    pub controls: bool,
    pub captions: bool,
    pub video_width: u32,
    pub video_height: u32,
    pub source_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormulaireSummary {
    pub selecteur: String,
    pub has_submit: bool,
    pub nb_champs: usize,
    pub champs_sans_indice_format: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageSummary {
    pub selecteur: String,
    pub src: Option<String>,
    pub svg: bool,
    pub largeur_naturelle: u32,
    pub hauteur_naturelle: u32,
    pub visible: bool,
    pub variantes: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbedSummary {
    pub selecteur: String,
    pub tag: String,
    pub type_embed: String,
    pub url: Option<String>,
    pub proprietaire: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposantSummary {
    pub selecteur: String,
    pub tag: String,
    pub role: String,
    pub onclick: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelechargementSummary {
    pub selecteur: String,
    pub url: Option<String>,
    pub ext: String,
    pub indice_poids: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControleUsageSummary {
    pub selecteur: String,
    pub tag: String,
}

/// Outil Rig de lecture de la preuve de page.
#[derive(Debug, Clone)]
pub struct PageEvidenceTool {
    page_evidence: Arc<Option<PageEvidence>>,
}

impl PageEvidenceTool {
    pub fn new(page_evidence: Arc<Option<PageEvidence>>) -> Self {
        Self { page_evidence }
    }
}

impl Tool for PageEvidenceTool {
    const NAME: &'static str = "read_page_evidence";
    type Error = RgesnAgentError;
    type Args = PageEvidenceArgs;
    type Output = PageEvidenceOutput;

    fn description(&self) -> String {
        "Read the sanitized page evidence (DOM observations): media, forms, images, \
         embeds, non-native components, downloads, and usage controls. No secrets or \
         user content. Use this to check criteria like 1.9, 4.5, 4.6, 4.10, 4.11, \
         4.12, 4.14, 4.15, 5.3."
            .to_owned()
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(PageEvidenceArgs)).expect("schéma valide")
    }

    async fn call(
        &self,
        _context: &mut ToolContext,
        _args: Self::Args,
    ) -> Result<Self::Output, Self::Error> {
        let Some(page) = self.page_evidence.as_ref() else {
            return Ok(PageEvidenceOutput {
                url: None,
                lang: None,
                media: Vec::new(),
                formulaires: Vec::new(),
                images: Vec::new(),
                embeds: Vec::new(),
                composants_non_natifs: Vec::new(),
                elements_natifs: 0,
                preselectionnes: Vec::new(),
                telechargements: Vec::new(),
                controles_usage: Vec::new(),
            });
        };
        if page.est_vide() {
            return Ok(PageEvidenceOutput {
                url: page.url.clone(),
                lang: page.lang.clone(),
                media: Vec::new(),
                formulaires: Vec::new(),
                images: Vec::new(),
                embeds: Vec::new(),
                composants_non_natifs: Vec::new(),
                elements_natifs: page.elements_natifs,
                preselectionnes: page.preselectionnes.clone(),
                telechargements: Vec::new(),
                controles_usage: Vec::new(),
            });
        }
        Ok(PageEvidenceOutput {
            url: page.url.clone(),
            lang: page.lang.clone(),
            media: page
                .media
                .iter()
                .map(|m| MediaSummary {
                    selecteur: m.selecteur.clone(),
                    tag: m.tag.clone(),
                    src: m.src.clone(),
                    autoplay: m.autoplay,
                    muted: m.muted,
                    controls: m.controls,
                    captions: m.captions,
                    video_width: m.video_width,
                    video_height: m.video_height,
                    source_count: m.source_count,
                })
                .collect(),
            formulaires: page
                .formulaires
                .iter()
                .map(|f| {
                    let champs_sans_indice = f
                        .champs
                        .iter()
                        .filter(|c| {
                            !c.a_label
                                && !c.a_aria_label
                                && !c.a_aria_describedby
                                && !c.a_title
                                && !c.placeholder
                                && !c.pattern
                                && !c.a_minlength
                                && !c.a_maxlength
                                && !c.a_min
                                && !c.a_max
                                && !c.a_step
                                && c.autocomplete.is_none()
                                && !c.desactive
                                && c.type_champ != "hidden"
                        })
                        .count();
                    FormulaireSummary {
                        selecteur: f.selecteur.clone(),
                        has_submit: f.has_submit,
                        nb_champs: f.champs.len(),
                        champs_sans_indice_format: champs_sans_indice,
                    }
                })
                .collect(),
            images: page
                .images
                .iter()
                .map(|i| ImageSummary {
                    selecteur: i.selecteur.clone(),
                    src: i.src.clone(),
                    svg: i.svg,
                    largeur_naturelle: i.largeur_naturelle,
                    hauteur_naturelle: i.hauteur_naturelle,
                    visible: i.visible,
                    variantes: i.variantes,
                })
                .collect(),
            embeds: page
                .embeds
                .iter()
                .map(|e| EmbedSummary {
                    selecteur: e.selecteur.clone(),
                    tag: e.tag.clone(),
                    type_embed: e.type_embed.clone(),
                    url: e.url.clone(),
                    proprietaire: e.proprietaire(),
                })
                .collect(),
            composants_non_natifs: page
                .composants_non_natifs
                .iter()
                .map(|c| ComposantSummary {
                    selecteur: c.selecteur.clone(),
                    tag: c.tag.clone(),
                    role: c.role.clone(),
                    onclick: c.onclick,
                })
                .collect(),
            elements_natifs: page.elements_natifs,
            preselectionnes: page.preselectionnes.clone(),
            telechargements: page
                .telechargements
                .iter()
                .map(|t| TelechargementSummary {
                    selecteur: t.selecteur.clone(),
                    url: t.url.clone(),
                    ext: t.ext.clone(),
                    indice_poids: t.indice_poids,
                })
                .collect(),
            controles_usage: page
                .controles_usage
                .iter()
                .map(|c| ControleUsageSummary {
                    selecteur: c.selecteur.clone(),
                    tag: c.tag.clone(),
                })
                .collect(),
        })
    }
}

/// Décision proposée par l'agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionIa {
    Conforme,
    NonConforme,
    Na,
}

impl From<DecisionIa> for CriterionStatus {
    fn from(decision: DecisionIa) -> Self {
        match decision {
            DecisionIa::Conforme => CriterionStatus::Pass,
            DecisionIa::NonConforme => CriterionStatus::Fail,
            DecisionIa::Na => CriterionStatus::NotApplicable,
        }
    }
}

/// Proposition agentique : elle doit toujours rester « à confirmer ».
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropositionIa {
    pub exigence: String,
    pub decision: DecisionIa,
    pub justification: String,
    /// Extraits exacts de la fiche ; tout extrait non trouvé est rejeté.
    pub citations: Vec<String>,
}

/// Agent RGESN outillé.
pub struct RgesnAgent {
    agent: Agent,
    capture: Arc<NetworkCapture>,
    page_evidence: Arc<Option<PageEvidence>>,
}

/// Applique des propositions agentiques au rapport : elles restent
/// `proposition` et ne deviennent jamais `etabli`. Le statut du critère est
/// recalculé en gardant le plus prudent des exigences.
pub fn appliquer_propositions(
    rapport: &mut rgaa_audit_rgesn::RapportRgesn,
    propositions: &[PropositionIa],
) {
    for critere in &mut rapport.criteres {
        for exigence in &mut critere.exigences {
            let Some(proposition) = propositions.iter().find(|p| p.exigence == exigence.id) else {
                continue;
            };
            exigence.proposition = Some(proposition.decision.into());
            exigence.etabli = false;
            exigence.justification = format!(
                "à confirmer — proposition de l'agent (non signée) : {} [{}]",
                proposition.justification,
                proposition.citations.len()
            );
        }
    }
}

/// Extrait le premier objet JSON d'une réponse modèle.
pub fn extraire_json(text: &str) -> Option<&str> {
    let debut = text.find('{')?;
    let fin = text.rfind('}')?;
    (fin > debut).then_some(&text[debut..=fin])
}

/// Vérifie que chaque citation est un extrait exact d'une section de la fiche.
pub fn citations_valides(critere: &str, citations: &[String]) -> bool {
    let Some(id) = critere
        .strip_prefix("rgesn:")
        .map(str::to_owned)
        .or_else(|| {
            rgaa_core::MappingRgesn::pour_criterion(critere)
                .first()
                .map(|_| critere.to_owned())
        })
    else {
        return false;
    };
    let Some(fiche) = ReferentielOfficiel::fiche(&format!("rgesn:{id}")) else {
        return false;
    };
    let mut textes: Vec<String> = vec![fiche.intitule.clone()];
    for blocs in fiche.sections.values() {
        for bloc in blocs {
            match bloc {
                BlocFiche::Paragraphe { texte } => textes.push(texte.clone()),
                BlocFiche::Liste { elements } => textes.extend(elements.iter().cloned()),
                BlocFiche::Tableau { lignes } => textes.extend(lignes.iter().cloned()),
            }
        }
    }
    citations
        .iter()
        .all(|citation| textes.iter().any(|texte| texte.contains(citation)))
}

impl RgesnAgent {
    /// Construit l'agent avec ses outils (référentiel, capture, contrôles, preuve de page).
    /// Refuse un mode sans appel LLM.
    pub async fn new(
        config: &AgentConfig,
        capture: NetworkCapture,
        page_evidence: Option<PageEvidence>,
    ) -> Result<Self, RgesnAgentError> {
        if matches!(config.mode, LlmMode::Off) {
            return Err(RgesnAgentError::Disabled);
        }
        let client = openai::Client::builder()
            .base_url(&config.base_url)
            .api_key(&config.api_key)
            .http_client(
                config
                    .http_client()
                    .map_err(|error| RgesnAgentError::Agent(format!("client HTTP : {error}")))?,
            )
            .build()
            .map_err(|error| RgesnAgentError::Agent(format!("client LLM : {error}")))?
            .completions_api();
        let capture = Arc::new(capture);
        let page_evidence = Arc::new(page_evidence);
        let agent = client
            .agent(&config.model_tactical)
            .preamble(
                "You are an RGESN éco-conception auditor. Use read_rgesn_fiche, \
                 read_capture, read_page_evidence and run_check to gather evidence. \
                 Return only JSON with exigence, decision (conforme|non_conforme|na), \
                 justification and citations copied word for word from the fiche. \
                 Never claim conformity without evidence. You are not allowed to sign anything.",
            )
            .tool(ReferentielTool)
            .tool(CaptureTool::new(Arc::clone(&capture)))
            .tool(PageEvidenceTool::new(Arc::clone(&page_evidence)))
            .tool(CheckTool::new(Arc::clone(&capture)))
            .default_max_turns(config.max_turns)
            .build();
        Ok(Self {
            agent,
            capture,
            page_evidence,
        })
    }

    /// La capture utilisée par les outils.
    pub fn capture(&self) -> &NetworkCapture {
        &self.capture
    }

    /// La preuve de page utilisée par les outils.
    pub fn page_evidence(&self) -> &Option<PageEvidence> {
        &self.page_evidence
    }

    /// Demande une proposition pour une exigence. La proposition n'est jamais
    /// établie : le moteur la place dans `StatutExigence::proposition`.
    pub async fn evaluer(
        &self,
        critere: &str,
        exigence: &Exigence,
    ) -> Result<PropositionIa, RgesnAgentError> {
        let prompt = format!(
            "Critère RGESN {critere}, exigence {} (nature {:?}). \
             Consulte la fiche, la capture et exécute les contrôles utiles, puis \
             réponds uniquement par un objet JSON : {{\"exigence\":\"{}\",\
             \"decision\":\"conforme|non_conforme|na\",\"justification\":\"...\",\
             \"citations\":[\"extrait exact de la fiche\"]}}. \
             Ne conclus conforme que sur une preuve observée.",
            exigence.id, exigence.nature, exigence.id
        );
        let reponse = self
            .agent
            .prompt(&prompt)
            .await
            .map_err(|error| RgesnAgentError::Agent(format!("appel LLM : {error}")))?;
        let json = extraire_json(&reponse)
            .ok_or_else(|| RgesnAgentError::Invalid("réponse sans objet JSON".to_owned()))?;
        let proposition: PropositionIa = serde_json::from_str(json)
            .map_err(|error| RgesnAgentError::Invalid(format!("JSON invalide : {error}")))?;
        if proposition.exigence != exigence.id {
            return Err(RgesnAgentError::Invalid(format!(
                "exigence {} attendue, reçu {}",
                exigence.id, proposition.exigence
            )));
        }
        if !citations_valides(critere, &proposition.citations) {
            return Err(RgesnAgentError::Invalid(
                "citation absente de la fiche officielle".to_owned(),
            ));
        }
        Ok(proposition)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrait_le_premier_objet_json() {
        assert_eq!(extraire_json("texte {\"a\":1} fin"), Some("{\"a\":1}"));
        assert_eq!(extraire_json("aucun objet"), None);
    }

    #[test]
    fn citations_doivent_etre_exactes() {
        let fiche = ReferentielOfficiel::fiche("rgesn:1.3").expect("fiche 1.3");
        let extrait = match &fiche.sections["moyen_de_test"][0] {
            BlocFiche::Paragraphe { texte } => texte.clone(),
            BlocFiche::Liste { elements } => elements[0].clone(),
            BlocFiche::Tableau { lignes } => lignes[0].clone(),
        };
        assert!(citations_valides("1.3", std::slice::from_ref(&extrait)));
        assert!(!citations_valides("1.3", &[format!("{extrait} inventé")]));
        assert!(!citations_valides("9.9", &[extrait]));
    }

    #[tokio::test]
    async fn outils_ne_revelent_pas_de_secrets() {
        let capture = NetworkCapture::default();
        let out = CaptureTool::new(Arc::new(capture))
            .call(&mut ToolContext::new(), CaptureArgs {})
            .await
            .expect("outil capture");
        assert!(out.requetes.is_empty());
        let out = ReferentielTool
            .call(
                &mut ToolContext::new(),
                ReferentielArgs {
                    critere: "rgesn:4.8".to_owned(),
                },
            )
            .await
            .expect("outil référentiel");
        assert!(out.intitule.contains("polices"));
        assert!(!out.exigences.is_empty());

        let page = PageEvidence {
            titre: Some("contenu utilisateur sensible".into()),
            ..Default::default()
        };
        let out = PageEvidenceTool::new(Arc::new(Some(page)))
            .call(&mut ToolContext::new(), PageEvidenceArgs {})
            .await
            .expect("outil preuve de page");
        let serialized = serde_json::to_string(&out).expect("preuve sérialisable");
        assert!(!serialized.contains("contenu utilisateur sensible"));
    }
}
