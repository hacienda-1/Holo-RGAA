//! Règles déterministes et signaux estimés de la spec §3.

mod contenus;
pub mod formulaires;
mod liens;

use crate::mesures::Mesure;
use crate::snapshot::TextSnapshot;
use rgaa_analysis::{Rect, Subject};

/// Produit toutes les mesures d'une entrée, dans un ordre stable.
pub fn mesurer(snapshot: &TextSnapshot) -> Vec<Mesure> {
    let mut mesures = Vec::new();
    mesures.extend(liens::liens(snapshot));
    mesures.extend(liens::titres(snapshot));
    mesures.extend(liens::cadres(snapshot));
    mesures.extend(formulaires::champs(snapshot));
    mesures.extend(formulaires::legendes(snapshot));
    mesures.extend(formulaires::boutons(snapshot));
    mesures.extend(formulaires::formulaires(snapshot));
    mesures.extend(contenus::tableaux(snapshot));
    mesures.extend(contenus::plan_du_site(snapshot));
    mesures.extend(contenus::versions_alternatives(snapshot));
    mesures.extend(contenus::alternatives(snapshot));
    mesures
}

/// Sujet d'une mesure attachée à un élément identifié.
pub(crate) fn sujet_element(id: &str) -> Subject {
    sujet_localise(id, "", "")
}

/// Comme [`sujet_element`], avec la localisation DOM capturée quand elle existe :
/// `id` peut être un identifiant interne (formulaire sans attribut `id`).
pub(crate) fn sujet_localise(id: &str, selecteur: &str, xpath: &str) -> Subject {
    let ou = |capture: &str, repli: String| {
        if capture.is_empty() {
            repli
        } else {
            capture.to_owned()
        }
    };
    Subject::Element {
        selecteur: ou(selecteur, format!("#{id}")),
        xpath: ou(xpath, format!("//*[@id='{id}']")),
        bbox: Rect::default(),
    }
}

/// Sujet d'une mesure de page : l'URL est portée par le sélecteur, le contrat
/// P-00 n'ayant pas de variante `Page` paramétrée.
pub(crate) fn sujet_page(url: &str) -> Subject {
    Subject::Element {
        selecteur: format!("html[url={url}]"),
        xpath: "/html".to_owned(),
        bbox: Rect::default(),
    }
}
