//! Mesures de texte déterministes : normalisation, mots, phrases, lisibilité.

use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;

/// NFC, suites d'espaces réduites à une espace, bords nettoyés (spec du domaine `seo`).
pub(crate) fn normaliser(texte: &str) -> String {
    texte
        .nfc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Mots en minuscules, sans ponctuation de bord.
pub(crate) fn mots(texte: &str) -> Vec<String> {
    // NFC d'abord : un accent combinant (`Cafe` + U+0301) n'est pas alphanumérique et
    // couperait le mot ; la requête importée de GSC doit égaler le titre normalisé.
    let texte: String = texte.nfc().collect();
    texte
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’' || c == '-'))
        .map(|m| {
            m.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|m| !m.is_empty())
        .collect()
}

/// Phrases découpées sur `.`, `!`, `?` et `…` suivis d'une espace ou de la fin.
pub(crate) fn phrases(texte: &str) -> Vec<String> {
    let mut sortie = Vec::new();
    let mut courante = String::new();
    let mut chars = texte.chars().peekable();
    while let Some(c) = chars.next() {
        courante.push(c);
        if matches!(c, '.' | '!' | '?' | '…') && chars.peek().map_or(true, |s| s.is_whitespace())
        {
            if !mots(&courante).is_empty() {
                sortie.push(courante.trim().to_owned());
            }
            courante.clear();
        }
    }
    if !mots(&courante).is_empty() {
        sortie.push(courante.trim().to_owned());
    }
    sortie
}

/// Syllabes par groupes de voyelles ; `e` muet final retiré en français et en anglais.
pub(crate) fn syllabes(mot: &str) -> usize {
    let voyelles = "aeiouyàâäéèêëîïôöùûüœæ";
    let mut compte = 0;
    let mut precedente = false;
    for c in mot.chars() {
        let v = voyelles.contains(c);
        if v && !precedente {
            compte += 1;
        }
        precedente = v;
    }
    if compte > 1 && mot.ends_with('e') && !mot.ends_with("le") {
        compte -= 1;
    }
    compte.max(1)
}

/// Flesch (en) ou Kandel-Moles (fr) ; `None` sans phrase.
pub(crate) fn lisibilite(texte: &str, langue: &str) -> Option<f64> {
    let liste = phrases(texte);
    let tous = mots(texte);
    if liste.is_empty() || tous.is_empty() {
        return None;
    }
    let mpp = tous.len() as f64 / liste.len() as f64;
    let spm = tous.iter().map(|m| syllabes(m)).sum::<usize>() as f64 / tous.len() as f64;
    Some(if langue.starts_with("fr") {
        207.0 - 1.015 * mpp - 73.6 * spm
    } else {
        206.835 - 1.015 * mpp - 84.6 * spm
    })
}

/// Part des phrases anglaises au passif (`be` + participe en -ed/-en).
pub(crate) fn part_passif_en(texte: &str) -> Option<f64> {
    let liste = phrases(texte);
    if liste.is_empty() {
        return None;
    }
    let etre = ["is", "are", "was", "were", "be", "been", "being"];
    let passives = liste
        .iter()
        .filter(|p| {
            let m = mots(p);
            m.windows(2).any(|w| {
                etre.contains(&w[0].as_str()) && (w[1].ends_with("ed") || w[1].ends_with("en"))
            })
        })
        .count();
    Some(passives as f64 / liste.len() as f64)
}

/// Vrai si tous les mots de `terme` apparaissent, dans l'ordre et contigus, dans `texte`.
pub(crate) fn contient(texte: &str, terme: &str) -> bool {
    let t = mots(terme);
    if t.is_empty() {
        return false;
    }
    mots(texte).windows(t.len()).any(|w| w == t.as_slice())
}

/// Nombre d'occurrences exactes du terme (séquence de mots).
pub(crate) fn occurrences(texte: &str, terme: &str) -> usize {
    let t = mots(terme);
    if t.is_empty() {
        return 0;
    }
    mots(texte)
        .windows(t.len())
        .filter(|w| *w == t.as_slice())
        .count()
}

/// 5-grammes de mots d'un texte, à calculer une fois par page avant les comparaisons.
pub(crate) fn cinq_grammes(t: &str) -> BTreeSet<Vec<String>> {
    mots(t).windows(5).map(<[String]>::to_vec).collect()
}

/// Jaccard de deux ensembles de 5-grammes.
pub(crate) fn jaccard_grammes(ga: &BTreeSet<Vec<String>>, gb: &BTreeSet<Vec<String>>) -> f64 {
    let inter = ga.intersection(gb).count();
    let union = ga.len() + gb.len() - inter;
    if union == 0 {
        return 0.0;
    }
    inter as f64 / union as f64
}

/// Jaccard des 5-grammes de mots.
#[cfg(test)]
pub(crate) fn jaccard(a: &str, b: &str) -> f64 {
    jaccard_grammes(&cinq_grammes(a), &cinq_grammes(b))
}

/// Titre formulé comme une question (point d'interrogation ou mot interrogatif initial).
pub(crate) fn est_question(titre: &str) -> bool {
    let interrogatifs = [
        "qu'est-ce",
        "qu’est-ce",
        "comment",
        "pourquoi",
        "quand",
        "où",
        "quel",
        "quelle",
        "quels",
        "quelles",
        "combien",
        "qui",
        "what",
        "how",
        "why",
        "when",
        "where",
        "which",
        "who",
        "is",
        "are",
        "can",
        "does",
        "do",
        "should",
    ];
    let t = titre.trim().to_lowercase();
    t.ends_with('?')
        || interrogatifs
            .iter()
            .any(|i| t.starts_with(&format!("{i} ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesures_de_base() {
        assert_eq!(normaliser("  a \n\t b  "), "a b");
        assert_eq!(mots("Cafe\u{301} noir"), mots("Café noir"));
        assert_eq!(phrases("Un. Deux ! Trois").len(), 3);
        assert_eq!(syllabes("table"), 2);
        assert_eq!(syllabes("chat"), 1);
        assert!(contient("Le meilleur logiciel CRM", "logiciel crm"));
        assert_eq!(occurrences("crm crm et crm", "crm"), 3);
        assert!(est_question("Comment choisir un CRM"));
        assert!((jaccard("a b c d e f", "a b c d e f") - 1.0).abs() < f64::EPSILON);
        assert_eq!(
            part_passif_en("The page was updated. We wrote it."),
            Some(0.5)
        );
        assert!(lisibilite("Le chat dort. Il fait beau.", "fr").is_some_and(|v| v > 60.0));
    }
}
