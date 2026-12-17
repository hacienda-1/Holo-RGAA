//! Le référentiel RGESN (écoconception des services numériques), chargé depuis
//! des données.
//!
//! Source : `data/rgesn-2024/referentiel.json`, copié de la page officielle
//! citée dans l'[ADR 0008](../../../../docs/adr/0008-statut-et-perimetre-du-rgesn.md)
//! (RGESN version 2024, Arcep + Arcom / ADEME, 78 critères, 9 thématiques).
//! Le moteur RGAA n'est pas modifié : ce module est additif (#612).
//!
//! Aucun verdict de conformité n'est calculé ici : le référentiel porte les
//! critères, les contrôles (voir `rgaa-audit-rgesn`) portent les preuves, et
//! rien ne s'affirme sans elles.

use crate::referentiel::{CritereReferentiel, ReferentielCharge, ThemeReferentiel};
use std::collections::HashMap;
use std::sync::OnceLock;

const RGESN_JSON: &str = include_str!("../data/rgesn-2024/referentiel.json");

/// Catalogue chargé une fois par processus (`OnceLock`). Le premier accès
/// initialise le référentiel embarqué : il peut [`panic!`](std::panic) si les données
/// embarquées se corrompent, et [`Self::by_id`] renvoie `None` pour tout
/// identifiant absent du référentiel — notamment les références d'un autre
/// référentiel. Les accès ultérieurs sont sans coût de parsing.
pub struct RgesnCatalog;

static CATALOG: OnceLock<ReferentielCharge> = OnceLock::new();

/// `"rgesn:theme.numero"` → `(index du thème, index du critère)`, construit une
/// fois par processus : une recherche par identifiant est une sonde de table de
/// hachage plutôt qu'un balayage des 9 thèmes.
fn index() -> &'static HashMap<String, (usize, usize)> {
    static INDEX: OnceLock<HashMap<String, (usize, usize)>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut index = HashMap::new();
        for (t, theme) in RgesnCatalog::all().iter().enumerate() {
            for (c, critere) in theme.criteria.iter().enumerate() {
                index.insert(critere.id("rgesn", theme.number), (t, c));
            }
        }
        index
    })
}

impl RgesnCatalog {
    fn charge() -> &'static ReferentielCharge {
        CATALOG.get_or_init(|| {
            ReferentielCharge::from_json(RGESN_JSON).expect("rgesn referentiel must parse")
        })
    }

    /// Version du référentiel chargé (celle citée dans l'ADR).
    #[must_use]
    pub fn version() -> &'static str {
        &Self::charge().fichier.version
    }

    /// Provenance des données : URL de la source officielle + date de
    /// consultation, telles que citées dans l'ADR.
    #[must_use]
    pub fn source() -> Option<&'static str> {
        Self::charge().fichier.source.as_deref()
    }

    /// Les 9 thèmes, dans l'ordre du référentiel officiel.
    #[must_use]
    pub fn all() -> &'static [ThemeReferentiel] {
        &Self::charge().fichier.themes
    }

    /// 78 : le compte confirmé par l'ADR 0008.
    #[must_use]
    pub fn count() -> usize {
        Self::charge().ids.len()
    }

    /// Le critère pour cet identifiant canonique (`rgesn:6.1`). Un identifiant
    /// d'un autre référentiel (`rgaa:1.1`) ne trouve rien : le référentiel
    /// fait partie de la clé.
    #[must_use]
    pub fn by_id(id: &str) -> Option<&'static CritereReferentiel> {
        let (t, c) = index().get(id)?;
        Self::all()[*t].criteria.get(*c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qualified_id::est_syntaxiquement_valide;

    /// L'ADR 0008 (accepté) fixe le référentiel RGESN 2024 à 78 critères en
    /// 9 thématiques. Un écart signale des données qui ne viennent pas de la
    /// source citée.
    #[test]
    fn le_catalogue_correspond_a_la_source_citee_dans_l_adr() {
        assert_eq!(RgesnCatalog::count(), 78, "78 critères, ADR 0008");
        assert_eq!(RgesnCatalog::all().len(), 9, "9 thématiques");
        assert_eq!(RgesnCatalog::version(), "2024");
    }

    #[test]
    fn les_identifiants_sont_canoniques_uniques_et_syntaxiquement_valides() {
        let charge = RgesnCatalog::charge();
        let uniques: std::collections::HashSet<&String> = charge.ids.iter().collect();
        assert_eq!(uniques.len(), charge.ids.len(), "identifiants en double");
        for id in &charge.ids {
            assert!(est_syntaxiquement_valide(id), "{id}");
            assert!(id.starts_with("rgesn:"), "{id}");
        }
        assert!(
            charge.prefix_est_connu(),
            "rgesn est enregistré côté moteur"
        );
    }

    #[test]
    fn les_priorites_sont_celles_du_referentiel_officiel() {
        for theme in RgesnCatalog::all() {
            for critere in &theme.criteria {
                let priorite = critere.priorite.as_deref().expect("priorité présente");
                assert!(
                    matches!(priorite, "Prioritaire" | "Recommandé" | "Modéré"),
                    "{}/{} : priorité inattendue {priorite:?}",
                    theme.number,
                    critere.number
                );
            }
        }
    }

    #[test]
    fn by_id_trouve_par_identifiant_canonical_et_refuse_les_autres_referentiels() {
        let critere = RgesnCatalog::by_id("rgesn:1.1").expect("1.1 existe");
        assert!(critere.title.contains("utilité"), "{}", critere.title);
        assert_eq!(critere.priorite.as_deref(), Some("Prioritaire"));

        // Le référentiel fait partie de la clé.
        assert!(RgesnCatalog::by_id("rgaa:1.1").is_none());
        assert!(RgesnCatalog::by_id("1.1").is_none());
        assert!(RgesnCatalog::by_id("rgesn:99.99").is_none());
    }

    #[test]
    fn la_provenance_est_embarquee() {
        let source = RgesnCatalog::source().expect("source citée");
        assert!(
            source.contains("ecoresponsable.numerique.gouv.fr"),
            "{source}"
        );
    }

    #[test]
    fn chaque_critere_porte_sa_cible_et_ses_metiers() {
        for theme in RgesnCatalog::all() {
            for critere in &theme.criteria {
                assert!(
                    critere.cible.as_deref().is_some_and(|c| !c.is_empty()),
                    "rgesn:{}.{} sans cible",
                    theme.number,
                    critere.number
                );
                assert!(
                    !critere.metiers.is_empty(),
                    "rgesn:{}.{} sans métiers",
                    theme.number,
                    critere.number
                );
            }
        }
    }
}
