//! Textes explicatifs des contrôles, signés par le relecteur (#926).
//!
//! Un texte n'est affiché que s'il est relu : la signature couvre le texte et sa
//! source, donc un mot changé le rend « non relu ». Une relecture de plus de
//! 365 jours expire. Aucun outil MCP ne signe : seule la commande `rgaa seo signer`
//! appelle [`signer_lot`], avec la clé personnelle du relecteur.

use chrono::NaiveDate;
use rgaa_remediation::{deliverable_hash, ApprovalKey, DeliverableApproval, DeliverableDecision};
use serde::Deserialize;

use crate::{referentiel::Controle, Referentiel};

/// Durée de validité d'une relecture, comme pour les leviers.
pub const RELECTURE_MAX_JOURS: i64 = 365;

/// Affiché à la place d'un texte absent, non relu ou expiré (jamais le brouillon).
pub const EN_COURS_DE_RELECTURE: &str = "explication en cours de relecture";

/// Tous les champs sont facultatifs tant qu'aucun texte n'est écrit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Explication {
    pub mesure: Option<String>,
    pub utilite: Option<String>,
    pub correction: Option<String>,
    pub reserves: Option<String>,
    pub source_adresse: Option<String>,
    pub source_date: Option<String>,
    /// La phrase exacte de la source, vérifiée chaque mois sur la page.
    pub source_phrase: Option<String>,
    pub relecteur: Option<String>,
    pub date_relecture: Option<String>,
    pub signature: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Statut {
    /// Aucun texte écrit.
    Absent,
    /// Texte jamais signé, modifié depuis la signature, ou signature invalide.
    NonRelu,
    /// Signé, mais depuis plus de 365 jours.
    Expire,
    Relu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Affichage<'a> {
    EnCoursDeRelecture,
    Texte(&'a Explication),
}

fn date(valeur: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(valeur, "%Y-%m-%d").ok()
}

impl Explication {
    fn a_du_texte(&self) -> bool {
        [
            &self.mesure,
            &self.utilite,
            &self.correction,
            &self.reserves,
        ]
        .iter()
        .any(|t| t.as_deref().is_some_and(|t| !t.trim().is_empty()))
    }

    /// Empreinte du texte et de sa source (pas de la trace de relecture).
    fn empreinte(&self, id: &str) -> String {
        let champs = (
            id,
            &self.mesure,
            &self.utilite,
            &self.correction,
            &self.reserves,
            &self.source_adresse,
            &self.source_date,
            &self.source_phrase,
        );
        // Sérialiser un tuple de chaînes ne peut pas échouer.
        deliverable_hash(&serde_json::to_vec(&champs).unwrap_or_default())
    }

    /// La date relue fait partie de ce qui est signé : la repousser invaliderait la signature.
    fn identifiant(id: &str, date_relecture: &str) -> String {
        format!("seo-explication:{id}:{date_relecture}")
    }

    fn signature(
        &self,
        id: &str,
        relecteur: &str,
        date_relecture: &str,
        cle: &ApprovalKey,
    ) -> Option<DeliverableApproval> {
        DeliverableApproval::sign(
            &Self::identifiant(id, date_relecture),
            &self.empreinte(id),
            relecteur,
            DeliverableDecision::Approved,
            cle,
        )
        .ok()
    }

    #[must_use]
    pub fn statut(&self, id: &str, cle: &ApprovalKey, aujourd_hui: NaiveDate) -> Statut {
        if !self.a_du_texte() {
            return Statut::Absent;
        }
        let (Some(relecteur), Some(jour), Some(signature)) = (
            self.relecteur.as_deref(),
            self.date_relecture.as_deref(),
            self.signature.as_deref(),
        ) else {
            return Statut::NonRelu;
        };
        let valide = self
            .signature(id, relecteur, jour, cle)
            .is_some_and(|attendue| attendue.signature == signature);
        match date(jour) {
            Some(d) if valide && d <= aujourd_hui => {
                if (aujourd_hui - d).num_days() > RELECTURE_MAX_JOURS {
                    Statut::Expire
                } else {
                    Statut::Relu
                }
            }
            _ => Statut::NonRelu,
        }
    }
}

impl Controle {
    /// Le texte à afficher : seulement s'il est relu et à jour.
    #[must_use]
    pub fn affichage(&self, cle: &ApprovalKey, aujourd_hui: NaiveDate) -> Affichage<'_> {
        match &self.explication {
            Some(e) if e.statut(&self.id, cle, aujourd_hui) == Statut::Relu => Affichage::Texte(e),
            _ => Affichage::EnCoursDeRelecture,
        }
    }
}

/// Signe un lot dans le texte de `controles.toml` et rend le nouveau texte et les
/// identifiants signés. `ids` vide : tous les textes qui ne sont pas à jour.
///
/// # Errors
/// Sans rien écrire, si un identifiant est inconnu ou sans texte, ou si un texte
/// n'a pas de mesure et d'utilité, ou une source incomplète.
pub fn signer_lot(
    source: &str,
    ids: &[String],
    relecteur: &str,
    cle: &ApprovalKey,
    aujourd_hui: NaiveDate,
) -> Result<(String, Vec<String>), String> {
    let referentiel: Referentiel = toml::from_str(source).map_err(|e| e.to_string())?;
    let mut doc: toml_edit::DocumentMut = source
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    let jour = aujourd_hui.to_string();
    let mut signes = Vec::new();
    for id in ids {
        if !referentiel.controles.iter().any(|c| &c.id == id) {
            return Err(format!("contrôle inconnu : {id}"));
        }
    }
    for (rang, c) in referentiel.controles.iter().enumerate() {
        let voulu = if ids.is_empty() {
            c.explication.as_ref().is_some_and(|e| {
                !matches!(
                    e.statut(&c.id, cle, aujourd_hui),
                    Statut::Absent | Statut::Relu
                )
            })
        } else {
            ids.contains(&c.id)
        };
        if !voulu {
            continue;
        }
        let e = c
            .explication
            .as_ref()
            .filter(|e| e.a_du_texte())
            .ok_or_else(|| format!("{} : aucun texte à signer", c.id))?;
        let rempli = |t: &Option<String>| t.as_deref().is_some_and(|t| !t.trim().is_empty());
        if !rempli(&e.mesure) || !rempli(&e.utilite) {
            return Err(format!(
                "{} : la mesure et l'utilité sont obligatoires",
                c.id
            ));
        }
        let source_ok = [&e.source_adresse, &e.source_date, &e.source_phrase];
        if source_ok.iter().any(|s| rempli(s)) && !source_ok.iter().all(|s| rempli(s)) {
            return Err(format!(
                "{} : source incomplète (adresse, date et phrase)",
                c.id
            ));
        }
        let approbation = e
            .signature(&c.id, relecteur, &jour, cle)
            .ok_or_else(|| "relecteur vide".to_string())?;
        let table = doc["controle"][rang]["explication"]
            .as_table_mut()
            .ok_or_else(|| format!("{} : table explication illisible", c.id))?;
        table["relecteur"] = toml_edit::value(relecteur);
        table["date_relecture"] = toml_edit::value(&jour);
        table["signature"] = toml_edit::value(approbation.signature);
        signes.push(c.id.clone());
    }
    Ok((doc.to_string(), signes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOT: &str = r#"version = 1
[[controle]]
id = "X01"
famille = "tech"
intitule = "fictif un"
source = "html"
nature = "exigence"
moteur = "seo"
[controle.explication]
mesure = "Texte fictif de mesure."
utilite = "Texte fictif d'utilité."
source_adresse = "https://example.invalid/doc"
source_date = "2026-01-01"
source_phrase = "Phrase fictive de la source."

[[controle]]
id = "X02"
famille = "tech"
intitule = "fictif deux"
source = "html"
nature = "repere"
moteur = "seo"
"#;

    fn cle(octet: u8) -> ApprovalKey {
        ApprovalKey::new(vec![octet; 32])
    }

    fn jour(texte: &str) -> NaiveDate {
        date(texte).unwrap()
    }

    fn lire(source: &str) -> Referentiel {
        toml::from_str(source).unwrap()
    }

    fn statut(source: &str, k: &ApprovalKey, le: &str) -> Statut {
        let r = lire(source);
        r.controles[0]
            .explication
            .as_ref()
            .unwrap()
            .statut("X01", k, jour(le))
    }

    #[test]
    fn un_controle_sans_texte_se_charge_et_ne_montre_rien() {
        let r = lire(LOT);
        assert!(r.controles[1].explication.is_none());
        assert_eq!(
            r.controles[1].affichage(&cle(1), jour("2026-12-16")),
            Affichage::EnCoursDeRelecture
        );
    }

    #[test]
    fn un_texte_non_signe_n_est_pas_affiche() {
        let r = lire(LOT);
        assert_eq!(statut(LOT, &cle(1), "2026-12-16"), Statut::NonRelu);
        assert_eq!(
            r.controles[0].affichage(&cle(1), jour("2026-12-16")),
            Affichage::EnCoursDeRelecture
        );
    }

    #[test]
    fn un_lot_signe_est_affiche_puis_un_mot_change_le_rend_non_relu() {
        let k = cle(1);
        let (signe, ids) = signer_lot(LOT, &[], "relecteur", &k, jour("2026-12-16")).unwrap();
        assert_eq!(ids, ["X01"]);
        assert_eq!(statut(&signe, &k, "2026-12-17"), Statut::Relu);
        assert!(matches!(
            lire(&signe).controles[0].affichage(&k, jour("2026-12-17")),
            Affichage::Texte(_)
        ));
        // Le texte, la phrase de la source, la date ou le relecteur : tout invalide.
        for (avant, apres) in [
            ("de mesure", "de mesures"),
            ("Phrase fictive", "Phrase fictives"),
            ("2026-12-16", "2027-06-01"),
            ("relecteur\"", "autre\""),
        ] {
            let altere = signe.replace(avant, apres);
            assert_ne!(altere, signe, "{avant}");
            assert_eq!(
                statut(&altere, &k, "2027-07-01"),
                Statut::NonRelu,
                "{avant}"
            );
        }
        // Une autre clé ne valide rien.
        assert_eq!(statut(&signe, &cle(2), "2026-12-17"), Statut::NonRelu);
    }

    #[test]
    fn une_relecture_expire_apres_365_jours() {
        let k = cle(1);
        let (signe, _) = signer_lot(LOT, &[], "relecteur", &k, jour("2026-01-01")).unwrap();
        assert_eq!(statut(&signe, &k, "2027-01-01"), Statut::Relu);
        assert_eq!(statut(&signe, &k, "2027-01-02"), Statut::Expire);
        assert_eq!(
            lire(&signe).controles[0].affichage(&k, jour("2027-01-02")),
            Affichage::EnCoursDeRelecture
        );
        // Une relecture datée du futur ne vaut rien.
        assert_eq!(statut(&signe, &k, "2025-12-31"), Statut::NonRelu);
        // Resigner un texte expiré le remet à jour, sans toucher aux autres.
        let (resigne, ids) = signer_lot(&signe, &[], "relecteur", &k, jour("2027-02-01")).unwrap();
        assert_eq!(ids, ["X01"]);
        assert_eq!(statut(&resigne, &k, "2027-02-02"), Statut::Relu);
    }

    #[test]
    fn la_signature_refuse_ce_qui_est_incomplet_sans_rien_ecrire() {
        let k = cle(1);
        let d = jour("2026-12-16");
        assert!(signer_lot(LOT, &["Z99".into()], "r", &k, d).is_err());
        assert!(signer_lot(LOT, &["X02".into()], "r", &k, d).is_err());
        assert!(signer_lot(LOT, &["X01".into()], " ", &k, d).is_err());
        let sans_utilite = LOT.replace("utilite = \"Texte fictif d'utilité.\"\n", "");
        assert!(signer_lot(&sans_utilite, &[], "r", &k, d).is_err());
        let sans_phrase = LOT.replace("source_phrase = \"Phrase fictive de la source.\"\n", "");
        assert!(signer_lot(&sans_phrase, &[], "r", &k, d).is_err());
    }

    #[test]
    fn les_textes_livres_citent_leur_source_et_les_brouillons_ne_sont_pas_serialises() {
        assert!(crate::referentiel()
            .controles
            .iter()
            .filter_map(|c| c.explication.as_ref())
            .all(|e| e.source_adresse.is_some() && e.source_phrase.is_some()));
        let r = lire(LOT);
        let json = serde_json::to_string(&r.controles[0]).unwrap();
        assert!(!json.contains("fictif de mesure") && !json.contains("explication"));
    }
}
