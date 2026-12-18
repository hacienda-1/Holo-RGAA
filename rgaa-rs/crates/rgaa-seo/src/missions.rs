//! Regroupement des résultats retenus par mission, d'après une configuration privée.
//!
//! Ce qui rattache un contrôle à une mission, et ce qui suffit à proposer son offre, est
//! commercial : rien n'est écrit ici et il n'y a aucun rattachement par défaut. La fonction est pure : ni les
//! résultats SEO ni les décisions de revue ne sont enregistrés aujourd'hui, l'appelant les
//! fournit. Les signatures des décisions ne sont pas vérifiées ici : ne passer que des
//! décisions déjà authentifiées.

use crate::{Nature, Referentiel, Resultat, Verdict};
use chrono::DateTime;
use rgaa_core::{Geste, ReviewDecision, ReviewTarget};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::Path;

/// Variable d'environnement qui donne le chemin de la configuration des missions.
pub const VARIABLE_MISSIONS: &str = "RGAA_SEO_MISSIONS";

/// Les missions, lues et validées par [`Missions::charger`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Missions {
    #[serde(rename = "mission")]
    missions: Vec<Mission>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mission {
    id: String,
    intitule: String,
    #[serde(default)]
    familles: Vec<String>,
    /// Priment sur `familles`.
    #[serde(default)]
    controles: Vec<String>,
    declencheurs: Vec<Declencheur>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Declencheur {
    nature: Nature,
    verdict: Verdict,
}

#[derive(Debug)]
pub enum ErreurMissions {
    Absente,
    Illisible(std::io::Error),
    Invalide(String),
    /// Une décision applicable à ce résultat ne peut pas être datée.
    DateIllisible(String),
}

impl std::fmt::Display for ErreurMissions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("rapport client refusé : ")?;
        match self {
            Self::Absente => write!(
                f,
                "aucune configuration des missions ({VARIABLE_MISSIONS} non définie)"
            ),
            Self::Illisible(e) => write!(f, "configuration des missions illisible : {e}"),
            Self::Invalide(raison) => {
                write!(f, "configuration des missions invalide : {raison}")
            }
            Self::DateIllisible(resultat) => {
                write!(f, "décision de revue à la date illisible sur {resultat}")
            }
        }
    }
}

impl std::error::Error for ErreurMissions {}

/// Une mission et ses résultats retenus.
#[derive(Debug)]
pub struct Groupe<'a> {
    pub id: String,
    pub intitule: String,
    /// Un déclencheur est atteint. Ne décide que de l'offre : la mission et ses résultats
    /// sont montrés dans les deux cas.
    pub offre_proposee: bool,
    pub resultats: Vec<&'a Resultat>,
}

/// Chaque résultat retenu est dans une et une seule des deux listes.
#[derive(Debug)]
pub struct Regroupement<'a> {
    /// Toutes les missions qui ont un résultat retenu, dans l'ordre de la configuration.
    pub missions: Vec<Groupe<'a>>,
    /// Résultats retenus qu'aucune mission ne réclame.
    pub non_rattaches: Vec<&'a Resultat>,
}

impl Missions {
    /// Lit la configuration, d'ordinaire depuis le chemin que donne [`VARIABLE_MISSIONS`], et
    /// la confronte au référentiel.
    ///
    /// # Errors
    /// Chemin absent ou vide, fichier illisible, TOML invalide, aucune mission, mission sans
    /// contrôle ou sans déclencheur, identifiant, famille ou contrôle cité deux fois, famille
    /// ou contrôle absent du référentiel.
    pub fn charger(
        chemin: Option<&Path>,
        referentiel: &Referentiel,
    ) -> Result<Self, ErreurMissions> {
        let chemin = chemin
            .filter(|c| !c.as_os_str().is_empty())
            .ok_or(ErreurMissions::Absente)?;
        let source = std::fs::read_to_string(chemin).map_err(ErreurMissions::Illisible)?;
        let lues: Self =
            toml::from_str(&source).map_err(|e| ErreurMissions::Invalide(e.to_string()))?;
        lues.valider(referentiel)
            .map_err(ErreurMissions::Invalide)?;
        Ok(lues)
    }

    fn valider(&self, referentiel: &Referentiel) -> Result<(), String> {
        if self.missions.is_empty() {
            return Err("aucune mission".to_owned());
        }
        let (mut ids, mut familles, mut controles) =
            (HashSet::new(), HashSet::new(), HashSet::new());
        for m in &self.missions {
            if m.familles.is_empty() && m.controles.is_empty() {
                return Err(format!("mission « {} » sans famille ni contrôle", m.id));
            }
            if m.declencheurs.is_empty() {
                return Err(format!("mission « {} » sans déclencheur", m.id));
            }
            if !ids.insert(&m.id) {
                return Err(format!("mission « {} » définie deux fois", m.id));
            }
            if let Some(f) = m.familles.iter().find(|f| !familles.insert(*f)) {
                return Err(format!("famille « {f} » citée deux fois"));
            }
            if let Some(c) = m.controles.iter().find(|c| !controles.insert(*c)) {
                return Err(format!("contrôle « {c} » cité deux fois"));
            }
            let connus = &referentiel.controles;
            if let Some(f) = m
                .familles
                .iter()
                .find(|f| !connus.iter().any(|c| c.famille == **f))
            {
                return Err(format!("famille « {f} » absente du référentiel"));
            }
            if let Some(id) = m
                .controles
                .iter()
                .find(|id| !connus.iter().any(|c| c.id == **id))
            {
                return Err(format!("contrôle « {id} » absent du référentiel"));
            }
        }
        Ok(())
    }

    /// Range par mission les résultats retenus. Un résultat écarté, non relu, ou dont la
    /// preuve ou la version du contrôle a changé depuis la décision n'apparaît nulle part.
    ///
    /// # Errors
    /// Une décision applicable dont la date n'est pas au format RFC 3339 : sans ordre sûr entre
    /// « retenir » et « écarter », rien n'est regroupé.
    pub fn regrouper<'a>(
        &self,
        referentiel: &Referentiel,
        resultats: &'a [Resultat],
        decisions: &[ReviewDecision],
    ) -> Result<Regroupement<'a>, ErreurMissions> {
        let mut retenus: Vec<Vec<(&Resultat, Nature)>> = vec![Vec::new(); self.missions.len()];
        let mut non_rattaches = Vec::new();
        for r in resultats {
            let Some(controle) = referentiel.controles.iter().find(|c| c.id == r.controle) else {
                continue;
            };
            if !retenu(r, &controle.version.to_string(), decisions)? {
                continue;
            }
            let mission = self
                .missions
                .iter()
                .position(|m| m.controles.contains(&controle.id))
                .or_else(|| {
                    self.missions
                        .iter()
                        .position(|m| m.familles.contains(&controle.famille))
                });
            match mission {
                Some(i) => retenus[i].push((r, controle.nature)),
                None => non_rattaches.push(r),
            }
        }

        let mut regroupement = Regroupement {
            missions: Vec::new(),
            non_rattaches,
        };
        for (mission, resultats) in self.missions.iter().zip(retenus) {
            if resultats.is_empty() {
                continue;
            }
            let offre_proposee = resultats.iter().any(|(r, nature)| {
                mission
                    .declencheurs
                    .iter()
                    .any(|d| d.nature == *nature && d.verdict == r.verdict)
            });
            regroupement.missions.push(Groupe {
                id: mission.id.clone(),
                intitule: mission.intitule.clone(),
                offre_proposee,
                resultats: resultats.into_iter().map(|(r, _)| r).collect(),
            });
        }
        Ok(regroupement)
    }
}

/// La dernière décision qui vaut encore pour ce résultat le retient. À date égale, écarter
/// l'emporte.
fn retenu(
    resultat: &Resultat,
    version: &str,
    decisions: &[ReviewDecision],
) -> Result<bool, ErreurMissions> {
    if resultat.empreinte.is_empty() {
        return Ok(false);
    }
    let mut derniere = None;
    for d in decisions.iter().filter(|d| {
        matches!(
            &d.target,
            ReviewTarget::Control { control_id, page: Some(page) }
                if *control_id == resultat.controle && *page == resultat.sujet
        ) && d.geste.is_some()
            && d.carry_forward(&resultat.empreinte, version).is_some()
    }) {
        let date = DateTime::parse_from_rfc3339(&d.event.reviewed_at).map_err(|_| {
            ErreurMissions::DateIllisible(format!("{} ({})", resultat.controle, resultat.sujet))
        })?;
        derniere = derniere.max(Some((date, d.geste == Some(Geste::Ecarter))));
    }
    Ok(derniere.is_some_and(|(_, ecarte)| !ecarte))
}
