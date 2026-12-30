//! Assemblage déterministe d'un brief de compte à partir de passages et d'opportunités prouvées.

use std::collections::{HashMap, HashSet, VecDeque};

use chrono::NaiveDate;
use rgaa_catalogue::Catalogue;
use rgaa_core::AuditBundle;
use rgaa_opportunites::forfait::{BaseCompetences, ErreurForfait, Forfait, Forfaits};
use rgaa_opportunites::Opportunite;
use rgaa_report::declaration::echappe;
pub use rgaa_report::CabinetBrand;

/// Données minimales d'un compte nécessaires à l'assemblage du brief.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compte {
    pub nom: String,
    pub prospect: bool,
    pub mandat: bool,
    pub actifs: Vec<String>,
}

/// Constat tel qu'observé lors d'un passage ; il n'est affiché que s'il porte une empreinte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Constat {
    pub actif: String,
    pub sujet: String,
    pub description: String,
    pub empreinte_preuve: Option<String>,
}

/// Snapshot minimal utilisé pour comparer deux passages d'un même compte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    pub date: NaiveDate,
    pub constats: Vec<Constat>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EtatProuve {
    pub actif: String,
    pub sujet: String,
    pub description: String,
    pub empreinte_preuve: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ecart {
    Ajout(EtatProuve),
    Modification {
        avant: EtatProuve,
        apres: EtatProuve,
    },
    Retrait(EtatProuve),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    Mandat,
    PassageActif(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brief {
    pub compte: String,
    pub date: NaiveDate,
    pub etat_prouve: Vec<EtatProuve>,
    /// `None` au premier passage afin de distinguer l'absence de comparaison d'une liste vide.
    pub ecarts: Option<Vec<Ecart>>,
    pub opportunites: Vec<Opportunite>,
    /// `None` tant que [`Brief::avec_forfaits`] n'a pas été appelé.
    pub forfaits: Option<Vec<Forfait>>,
    pub questions: Vec<Question>,
}

/// Assemble un brief sans réseau ni génération de texte ; l'ordre des opportunités est conservé.
/// Les constats prouvés de même actif et sujet sont appariés un à un dans leur ordre au sein de chaque passage.
#[must_use]
pub fn assemble(
    compte: &Compte,
    passage_courant: &Passage,
    passage_precedent: Option<&Passage>,
    opportunites: &[Opportunite],
    now: NaiveDate,
) -> Brief {
    let etat_prouve = passage_courant
        .constats
        .iter()
        .filter_map(convertir_etat)
        .collect::<Vec<_>>();
    let precedent = passage_precedent.map(|passage| {
        passage
            .constats
            .iter()
            .filter_map(convertir_etat)
            .collect::<Vec<_>>()
    });
    let ecarts = precedent.map(|avant| comparer(&avant, &etat_prouve));
    let questions = questions_fixes(compte, &etat_prouve);
    Brief {
        compte: compte.nom.clone(),
        date: now,
        etat_prouve,
        ecarts,
        opportunites: opportunites
            .iter()
            .filter(|opportunite| {
                opportunite
                    .preuves
                    .iter()
                    .any(|preuve| empreinte_valide(preuve))
            })
            .take(3)
            .cloned()
            .collect(),
        forfaits: None,
        questions,
    }
}

/// Assemble a brief from evidence persisted in the current and previous bundles.
#[must_use]
pub fn assemble_from_bundles(
    compte: &Compte,
    courant: &AuditBundle,
    precedent: Option<&AuditBundle>,
    opportunites: &[Opportunite],
    now: NaiveDate,
) -> Brief {
    let passage_courant = passage_depuis_bundle(courant, now);
    let passage_precedent = precedent.map(|bundle| passage_depuis_bundle(bundle, now));
    assemble(
        compte,
        &passage_courant,
        passage_precedent.as_ref(),
        opportunites,
        now,
    )
}

impl Brief {
    /// Propose un forfait par opportunité retenue ; seul le prix validé du catalogue est repris (R9, DC-5).
    ///
    /// # Errors
    ///
    /// [`ErreurForfait::OffreNonCitable`] si l'offre d'une opportunité est absente du catalogue ou non
    /// validée.
    #[must_use = "le brief complété doit être utilisé"]
    pub fn avec_forfaits(
        mut self,
        catalogue: &Catalogue,
        base: Option<&BaseCompetences>,
    ) -> Result<Self, ErreurForfait> {
        self.forfaits = Some(Forfaits::depuis_opportunites(
            &self.opportunites,
            catalogue,
            base,
        )?);
        Ok(self)
    }

    /// Rendu HTML autonome ; avec une marque, l'en-tête, le pied et les couleurs de l'agence sont
    /// ceux des rapports (même profil validé, contraste 4,5:1 déjà contrôlé par [`CabinetBrand`]).
    ///
    /// `annexes` : lignes de texte brut de traçabilité, une par paragraphe.
    #[must_use]
    pub fn to_html(&self, brand: Option<&CabinetBrand>, annexes: &str) -> String {
        fn liste(out: &mut String, items: &[String], vide: &str) {
            if items.is_empty() {
                out.push_str(&format!("<p>{vide}</p>\n"));
                return;
            }
            out.push_str("<ul>\n");
            for item in items {
                out.push_str(&format!("<li>{item}</li>\n"));
            }
            out.push_str("</ul>\n");
        }
        fn prix(prix: &rgaa_catalogue::FourchettePrix) -> String {
            format!(
                "{}–{} {}",
                prix.minimum,
                prix.maximum,
                echappe(&prix.devise)
            )
        }
        let preuve = |h: &str| format!("<code>{}</code>", echappe(h));
        let etat = |e: &EtatProuve| {
            format!(
                "<strong>{} / {}</strong> : {} (preuve : {})",
                echappe(&e.actif),
                echappe(&e.sujet),
                echappe(&e.description),
                preuve(&e.empreinte_preuve)
            )
        };
        let titre = format!("Brief de compte — {}", echappe(&self.compte));
        let mut out = format!(
            "<!DOCTYPE html>\n<html lang=\"fr\">\n<head><meta charset=\"utf-8\">{}<title>{titre}</title></head>\n<body><main>\n",
            brand.map_or_else(String::new, |b| format!(
                "{}<style>header, footer {{ padding: 1rem; }}</style>",
                b.style_html()
            ))
        );
        if let Some(brand) = brand {
            out.push_str(&format!("<header>{}</header>\n", brand.identity_html()));
            out.push_str(&brand.header_details_html());
        }
        out.push_str(&format!(
            "<h1>{titre}</h1>\n<p>Date : {}</p>\n<p><em>Brouillon rédigé avec un modèle ; l'agence reste éditrice avant envoi.</em></p>\n<h2>État prouvé</h2>\n",
            self.date
        ));
        let items: Vec<_> = self.etat_prouve.iter().map(etat).collect();
        liste(&mut out, &items, "Aucun constat avec empreinte de preuve.");
        if let Some(ecarts) = &self.ecarts {
            out.push_str("<h2>Écarts depuis le passage précédent</h2>\n");
            let items: Vec<_> = ecarts
                .iter()
                .map(|ecart| match ecart {
                    Ecart::Ajout(apres) => format!("Ajout : {}", etat(apres)),
                    Ecart::Retrait(avant) => format!("Retrait : {}", etat(avant)),
                    Ecart::Modification { avant, apres } => format!(
                        "Modification : <strong>{} / {}</strong> — {} → {} (preuves : {}, {})",
                        echappe(&apres.actif),
                        echappe(&apres.sujet),
                        echappe(&avant.description),
                        echappe(&apres.description),
                        preuve(&avant.empreinte_preuve),
                        preuve(&apres.empreinte_preuve)
                    ),
                })
                .collect();
            liste(
                &mut out,
                &items,
                "Aucun écart constaté entre les deux passages.",
            );
        }
        out.push_str("<h2>Opportunités</h2>\n");
        let items: Vec<_> = self
            .opportunites
            .iter()
            .map(|o| {
                format!(
                    "<strong>{}</strong> — {} ({}) ; actif : {} ; levier : {} ; preuves fournies par l’appelant, non vérifiées par le moteur : {}{}",
                    echappe(&o.offre.intitule),
                    echappe(&o.offre.description),
                    echappe(&o.offre.unite),
                    echappe(&o.actif),
                    echappe(&o.levier_id),
                    o.preuves.iter().map(|p| preuve(p)).collect::<Vec<_>>().join(", "),
                    o.prix.as_ref().map_or_else(String::new, |p| format!(" ; prix catalogue : {}", prix(p)))
                )
            })
            .collect();
        liste(
            &mut out,
            &items,
            "Aucune opportunité issue des règles et offres validées.",
        );
        if let Some(forfaits) = &self.forfaits {
            out.push_str("<h2>Forfaits proposés</h2>\n");
            let items: Vec<_> = forfaits
                .iter()
                .map(|f| {
                    let competences = match &f.competences {
                        None => String::new(),
                        Some(c) if c.is_empty() => " ; compétences : aucune disponible".into(),
                        Some(c) => format!(
                            " ; compétences : {}",
                            c.iter().map(|c| echappe(c)).collect::<Vec<_>>().join(", ")
                        ),
                    };
                    format!(
                        "<strong>{}</strong> ({}) ; actif : {} ; prix catalogue : {}{competences}",
                        echappe(&f.intitule),
                        echappe(&f.unite),
                        echappe(&f.actif),
                        f.prix
                            .as_ref()
                            .map_or_else(|| "non renseigné ou non validé".to_owned(), prix)
                    )
                })
                .collect();
            liste(
                &mut out,
                &items,
                "Aucun forfait : aucune opportunité retenue.",
            );
        }
        out.push_str("<h2>Questions à poser</h2>\n");
        let items: Vec<_> = self
            .questions
            .iter()
            .map(|q| match q {
                Question::Mandat => "Prérequis avant toute action active : quel mandat écrit couvre les actifs concernés ?".to_owned(),
                Question::PassageActif(actif) => {
                    format!("Un passage est-il prévu pour l’actif « {} » ?", echappe(actif))
                }
            })
            .collect();
        liste(&mut out, &items, "Aucune question issue des règles fixes.");
        let lignes: Vec<_> = annexes
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if !lignes.is_empty() {
            out.push_str("<h2>Traçabilité</h2>\n");
            for ligne in lignes {
                out.push_str(&format!(
                    "<p>{}</p>\n",
                    echappe(ligne.trim_start_matches("- "))
                ));
            }
        }
        out.push_str("</main>\n");
        // Marque blanche : le nom du produit ne signe jamais un livrable de l'agence.
        if let Some(brand) = brand {
            out.push_str(&format!(
                "<footer>{}</footer>\n",
                brand.closing_details_html()
            ));
        }
        out.push_str("</body></html>\n");
        out
    }

    /// Même rendu que [`Brief::to_html`], imprimé en PDF balisé par Chromium comme les rapports.
    ///
    /// # Errors
    ///
    /// Erreur si Chromium échoue ou si le PDF produit n'est pas balisé.
    pub fn to_pdf(
        &self,
        brand: Option<&CabinetBrand>,
        annexes: &str,
        chromium_bin: &str,
    ) -> Result<Vec<u8>, rgaa_report::ReportError> {
        rgaa_report::pdf::html_to_tagged_pdf(chromium_bin, &self.to_html(brand, annexes))
    }

    /// Produit un rendu Markdown stable pour une même entrée.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "# Brief de compte — {}\n\nDate : {}\n\n## État prouvé\n",
            markdown_text(&self.compte),
            self.date
        );
        out.push_str(
            "\n> Brouillon rédigé avec un modèle ; l'agence reste éditrice avant envoi.\n",
        );
        if self.etat_prouve.is_empty() {
            out.push_str("\nAucun constat avec empreinte de preuve.\n");
        }
        for constat in &self.etat_prouve {
            out.push_str(&format!(
                "\n- **{} / {}** : {} (preuve : `{}`)\n",
                markdown_text(&constat.actif),
                markdown_text(&constat.sujet),
                markdown_text(&constat.description),
                markdown_text(&constat.empreinte_preuve)
            ));
        }
        if let Some(ecarts) = &self.ecarts {
            out.push_str("\n## Écarts depuis le passage précédent\n");
            if ecarts.is_empty() {
                out.push_str("\nAucun écart constaté entre les deux passages.\n");
            }
            for ecart in ecarts {
                match ecart {
                    Ecart::Ajout(apres) => out.push_str(&format!(
                        "\n- Ajout : **{} / {}** — {} (preuve : `{}`)\n",
                        markdown_text(&apres.actif),
                        markdown_text(&apres.sujet),
                        markdown_text(&apres.description),
                        markdown_text(&apres.empreinte_preuve)
                    )),
                    Ecart::Modification { avant, apres } => out.push_str(&format!(
                        "\n- Modification : **{} / {}** — {} → {} (preuves : `{}`, `{}`)\n",
                        markdown_text(&apres.actif),
                        markdown_text(&apres.sujet),
                        markdown_text(&avant.description),
                        markdown_text(&apres.description),
                        markdown_text(&avant.empreinte_preuve),
                        markdown_text(&apres.empreinte_preuve)
                    )),
                    Ecart::Retrait(avant) => out.push_str(&format!(
                        "\n- Retrait : **{} / {}** — {} (preuve précédente : `{}`)\n",
                        markdown_text(&avant.actif),
                        markdown_text(&avant.sujet),
                        markdown_text(&avant.description),
                        markdown_text(&avant.empreinte_preuve)
                    )),
                }
            }
        }
        out.push_str("\n## Opportunités\n");
        if self.opportunites.is_empty() {
            out.push_str("\nAucune opportunité issue des règles et offres validées.\n");
        }
        for opportunite in &self.opportunites {
            out.push_str(&format!(
                "\n- **{}** — {} ({}) ; actif : {}; levier : {}; preuves fournies par l’appelant, non vérifiées par le moteur : {}",
                markdown_text(&opportunite.offre.intitule),
                markdown_text(&opportunite.offre.description),
                markdown_text(&opportunite.offre.unite),
                markdown_text(&opportunite.actif),
                markdown_text(&opportunite.levier_id),
                opportunite
                    .preuves
                    .iter()
                    .map(|preuve| format!("`{}`", markdown_text(preuve)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            if let Some(prix) = &opportunite.prix {
                out.push_str(&format!(
                    " ; prix catalogue : {}–{} {}",
                    prix.minimum,
                    prix.maximum,
                    markdown_text(&prix.devise)
                ));
            }
            out.push('\n');
        }
        if let Some(forfaits) = &self.forfaits {
            out.push_str("\n## Forfaits proposés\n");
            if forfaits.is_empty() {
                out.push_str("\nAucun forfait : aucune opportunité retenue.\n");
            }
            for forfait in forfaits {
                out.push_str(&format!(
                    "\n- **{}** ({}) ; actif : {}",
                    markdown_text(&forfait.intitule),
                    markdown_text(&forfait.unite),
                    markdown_text(&forfait.actif)
                ));
                match &forfait.prix {
                    Some(prix) => out.push_str(&format!(
                        " ; prix catalogue : {}–{} {}",
                        prix.minimum,
                        prix.maximum,
                        markdown_text(&prix.devise)
                    )),
                    None => out.push_str(" ; prix catalogue : non renseigné ou non validé"),
                }
                match &forfait.competences {
                    None => {}
                    Some(competences) if competences.is_empty() => {
                        out.push_str(" ; compétences : aucune disponible")
                    }
                    Some(competences) => out.push_str(&format!(
                        " ; compétences : {}",
                        competences
                            .iter()
                            .map(|c| markdown_text(c))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                }
                out.push('\n');
            }
        }
        out.push_str("\n## Questions à poser\n");
        if !self.questions.is_empty() {
            out.push('\n');
        }
        for question in &self.questions {
            match question {
                Question::Mandat => out.push_str(
                    "- Prérequis avant toute action active : quel mandat écrit couvre les actifs concernés ?\n",
                ),
                Question::PassageActif(actif) => out.push_str(&format!(
                    "- Un passage est-il prévu pour l’actif « {} » ?\n",
                    markdown_text(actif)
                )),
            }
        }
        if self.questions.is_empty() {
            out.push_str("\nAucune question issue des règles fixes.\n");
        }
        out
    }
}

/// Échappe un texte dynamique inséré dans un livrable Markdown.
#[must_use]
pub fn markdown_text(value: &str) -> String {
    value
        .chars()
        .map(|char| match char {
            '\n' | '\r' => " ".to_owned(),
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' => format!("\\{char}"),
            _ => char.to_string(),
        })
        .collect()
}

fn convertir_etat(constat: &Constat) -> Option<EtatProuve> {
    let empreinte = constat.empreinte_preuve.as_deref()?;
    empreinte_valide(empreinte).then(|| EtatProuve {
        actif: constat.actif.clone(),
        sujet: constat.sujet.clone(),
        description: constat.description.clone(),
        empreinte_preuve: empreinte.to_owned(),
    })
}

fn passage_depuis_bundle(bundle: &AuditBundle, date: NaiveDate) -> Passage {
    let constats = bundle
        .findings
        .iter()
        .chain(bundle.pages.iter().flat_map(|page| page.findings.iter()))
        .filter_map(|finding| {
            let evidence = finding
                .evidence
                .iter()
                .find(|evidence| empreinte_valide(&evidence.hash))?;
            Some(Constat {
                actif: finding.url.clone(),
                sujet: finding
                    .criterion_id
                    .as_ref()
                    .map_or_else(|| finding.rule.clone(), |id| id.id().to_owned()),
                description: finding
                    .description
                    .clone()
                    .unwrap_or_else(|| finding.rule.clone()),
                empreinte_preuve: Some(evidence.hash.clone()),
            })
        })
        .collect();
    Passage { date, constats }
}

fn empreinte_valide(empreinte: &str) -> bool {
    empreinte.starts_with("sha256:") && empreinte.len() > "sha256:".len()
}

fn comparer(avant: &[EtatProuve], apres: &[EtatProuve]) -> Vec<Ecart> {
    let mut precedents = HashMap::<_, VecDeque<_>>::new();
    for (index, ancien) in avant.iter().enumerate() {
        precedents
            .entry((ancien.actif.as_str(), ancien.sujet.as_str()))
            .or_default()
            .push_back(index);
    }
    let mut apparies = vec![false; avant.len()];
    let mut ecarts = Vec::new();
    for courant in apres {
        match precedents
            .get_mut(&(courant.actif.as_str(), courant.sujet.as_str()))
            .and_then(VecDeque::pop_front)
        {
            None => ecarts.push(Ecart::Ajout(courant.clone())),
            Some(index) => {
                apparies[index] = true;
                let ancien = &avant[index];
                if ancien.description != courant.description
                    || ancien.empreinte_preuve != courant.empreinte_preuve
                {
                    ecarts.push(Ecart::Modification {
                        avant: ancien.clone(),
                        apres: courant.clone(),
                    });
                }
            }
        }
    }
    for (ancien, apparie) in avant.iter().zip(apparies) {
        if !apparie {
            ecarts.push(Ecart::Retrait(ancien.clone()));
        }
    }
    ecarts
}

fn questions_fixes(compte: &Compte, etat_prouve: &[EtatProuve]) -> Vec<Question> {
    let mut questions = Vec::new();
    if compte.prospect && !compte.mandat {
        questions.push(Question::Mandat);
    }
    if compte.actifs.is_empty() {
        return questions;
    }
    let actifs_prouves: HashSet<&str> =
        etat_prouve.iter().map(|etat| etat.actif.as_str()).collect();
    for actif in &compte.actifs {
        if !actifs_prouves.contains(actif.as_str()) {
            questions.push(Question::PassageActif(actif.clone()));
        }
    }
    questions
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Utc};
    use rgaa_catalogue::{FourchettePrix, Offre, Validation};

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).expect("date fixture")
    }
    fn compte(prospect: bool, mandat: bool) -> Compte {
        Compte {
            nom: "Compte fictif".into(),
            prospect,
            mandat,
            actifs: vec!["site-fixture".into()],
        }
    }
    fn constat(description: &str, empreinte: Option<&str>) -> Constat {
        Constat {
            actif: "site-fixture".into(),
            sujet: "contraste-fixture".into(),
            description: description.into(),
            empreinte_preuve: empreinte.map(str::to_owned),
        }
    }
    fn opportunite(id: &str, minimum: i64) -> Opportunite {
        let validation = Validation {
            relecteur: "relecteur-fixture".into(),
            date: DateTime::<Utc>::from_timestamp(0, 0).expect("date timestamp"),
        };
        let prix = FourchettePrix {
            minimum,
            maximum: minimum + 1,
            devise: "EUR-fixture".into(),
            validation: Some(validation.clone()),
        };
        Opportunite {
            regle_id: id.into(),
            offre: Offre {
                id: id.into(),
                intitule: id.into(),
                description: "offre fixture".into(),
                unite: "unité-fixture".into(),
                validation: Some(validation),
                prix: Some(prix.clone()),
            },
            actif: "site-fixture".into(),
            levier_id: "levier-fixture".into(),
            pourquoi_maintenant: None,
            preuves: vec!["sha256:preuve-fixture".into()],
            impact_relecteur: None,
            proposition_impact_machine: None,
            prix: Some(prix),
            blockers: Vec::new(),
        }
    }
    fn assemble_test(
        compte: &Compte,
        courant: &Passage,
        precedent: Option<&Passage>,
        ops: &[Opportunite],
    ) -> Brief {
        assemble(compte, courant, precedent, ops, date(4))
    }

    #[test]
    fn cas_table_driven_du_brief() {
        let initial = Passage {
            date: date(1),
            constats: vec![constat("preuve initiale", Some("sha256:avant"))],
        };
        let premier = Passage {
            date: date(2),
            constats: vec![constat("preuve initiale", Some("sha256:avant"))],
        };
        let ecart = Passage {
            date: date(3),
            constats: vec![constat("preuve mise à jour", Some("sha256:apres"))],
        };
        let sans_preuve = Passage {
            date: date(2),
            constats: vec![constat("sans preuve", None)],
        };
        let cases = [
            (
                "premier passage sans section écarts",
                assemble_test(&compte(false, true), &premier, None, &[]),
                None,
                1,
                0,
            ),
            (
                "passage avec écart",
                assemble_test(&compte(false, true), &ecart, Some(&initial), &[]),
                Some(1),
                1,
                0,
            ),
            (
                "constat non prouvé exclu",
                assemble_test(&compte(false, true), &sans_preuve, None, &[]),
                None,
                0,
                1,
            ),
            (
                "prospect sans mandat",
                assemble_test(&compte(true, false), &sans_preuve, None, &[]),
                None,
                0,
                2,
            ),
            (
                "aucune opportunité",
                assemble_test(&compte(false, true), &premier, None, &[]),
                None,
                1,
                0,
            ),
        ];
        for (name, brief, nombre_ecarts, preuves, questions) in &cases {
            assert_eq!(
                brief.ecarts.as_ref().map(Vec::len),
                *nombre_ecarts,
                "{name}"
            );
            assert_eq!(brief.etat_prouve.len(), *preuves, "{name}");
            assert_eq!(brief.questions.len(), *questions, "{name}");
            if *name == "aucune opportunité" {
                assert!(brief
                    .to_markdown()
                    .contains("Aucune opportunité issue des règles"));
            }
            assert!(
                brief
                    .etat_prouve
                    .iter()
                    .all(|item| item.empreinte_preuve.starts_with("sha256:")),
                "{name}"
            );
        }
        assert!(matches!(
            cases[3].1.questions.first(),
            Some(Question::Mandat)
        ));
        assert!(!cases[3].1.to_markdown().contains("Opportunités\n\n-"));
    }

    #[test]
    fn les_constats_de_meme_cle_sont_apparies_un_a_un() {
        let preuve = Some("sha256:fixture");
        let premier = constat("premier état précédent", preuve);
        let second = constat("second état précédent", preuve);
        let precedent = Passage {
            date: date(1),
            constats: vec![premier.clone(), second.clone()],
        };
        let modifie = constat("état actualisé", preuve);
        let ajoute = constat("état supplémentaire", preuve);
        let mut courant = Passage {
            date: date(2),
            constats: vec![premier, modifie.clone(), ajoute.clone()],
        };

        let brief = assemble_test(&compte(false, true), &courant, Some(&precedent), &[]);
        assert_eq!(brief.etat_prouve.len(), 3);
        assert!(matches!(
            brief.ecarts.as_deref(),
            Some([Ecart::Modification { avant, apres }, Ecart::Ajout(etat)])
                if avant.description == second.description
                    && apres.description == modifie.description
                    && etat.description == ajoute.description
        ));
        assert_eq!(brief.to_markdown().matches(&second.description).count(), 1);

        courant.constats.truncate(1);
        let brief = assemble_test(&compte(false, true), &courant, Some(&precedent), &[]);
        assert!(matches!(
            brief.ecarts.as_deref(),
            Some([Ecart::Retrait(etat)]) if etat.description == second.description
        ));
    }

    #[test]
    fn limite_trois_et_ordre_et_prix_catalogue_conserves() {
        let ops = vec![
            opportunite("un", 101),
            opportunite("deux", 202),
            opportunite("trois", 303),
            opportunite("quatre", 404),
        ];
        let brief = assemble_test(
            &compte(false, true),
            &Passage {
                date: date(1),
                constats: vec![],
            },
            None,
            &ops,
        );
        assert_eq!(
            brief
                .opportunites
                .iter()
                .map(|op| op.regle_id.as_str())
                .collect::<Vec<_>>(),
            ["un", "deux", "trois"]
        );
        assert_eq!(brief.opportunites[0].prix.as_ref().unwrap().minimum, 101);
        let mut sans_preuve = opportunite("sans-preuve", 505);
        sans_preuve.preuves.clear();
        assert!(assemble_test(
            &compte(false, true),
            &Passage {
                date: date(1),
                constats: vec![],
            },
            None,
            &[sans_preuve]
        )
        .opportunites
        .is_empty());
    }

    #[test]
    fn brief_final_propose_les_forfaits_au_prix_du_catalogue() {
        let mut op = opportunite("audit", 101);
        // Prix porté par l'opportunité : il ne doit jamais apparaître dans le forfait.
        op.prix.as_mut().unwrap().minimum = 999;
        let catalogue = Catalogue {
            offres: vec![opportunite("audit", 101).offre],
        };
        let base = BaseCompetences {
            competences: vec![rgaa_opportunites::forfait::Competence {
                id: "auditeur-rgaa".into(),
                offres: vec!["audit".into()],
                disponibles: 1,
            }],
        };
        let passage = Passage {
            date: date(1),
            constats: vec![],
        };
        let brief = assemble_test(&compte(false, true), &passage, None, &[op]);
        assert!(!brief.to_markdown().contains("Forfaits proposés"));
        let brief = brief
            .avec_forfaits(&catalogue, Some(&base))
            .expect("offre citable");
        let markdown = brief.to_markdown();
        assert!(markdown.contains(
            "## Forfaits proposés\n\n- **audit** (unité-fixture) ; actif : site-fixture ; prix catalogue : 101–102 EUR-fixture ; compétences : auditeur-rgaa\n"
        ));
        let section = markdown
            .split("## Forfaits proposés")
            .nth(1)
            .expect("section forfaits");
        assert!(!section.contains("999"));
        assert_eq!(
            assemble_test(
                &compte(false, true),
                &passage,
                None,
                &[opportunite("hors-catalogue", 1)]
            )
            .avec_forfaits(&catalogue, None),
            Err(ErreurForfait::OffreNonCitable("hors-catalogue".into()))
        );
    }

    #[test]
    fn rendu_deterministe_et_prospect_signale_le_mandat_comme_prerequis() {
        let compte = compte(true, false);
        let passage = Passage {
            date: date(1),
            constats: vec![],
        };
        let brief = assemble_test(&compte, &passage, None, &[]);
        let rendu = brief.to_markdown();
        assert_eq!(
            rendu,
            assemble_test(&compte, &passage, None, &[]).to_markdown()
        );
        assert!(brief
            .to_markdown()
            .contains("Prérequis avant toute action active"));
        assert!(brief.to_markdown().contains("Aucun constat avec empreinte"));
        assert!(brief
            .to_markdown()
            .contains("Brouillon rédigé avec un modèle"));
    }

    #[test]
    fn rendu_ne_laisse_pas_le_texte_dynamique_injecter_du_markdown_ou_du_html() {
        assert_eq!(
            markdown_text("assertion\n# titre <h1>"),
            "assertion \\# titre \\<h1\\>"
        );
    }

    #[test]
    fn brief_depuis_bundles_utilise_les_preuves_et_compare_les_passages() {
        let mut precedent = AuditBundle::new("avant", "site-fixture", Default::default());
        let mut ancien = rgaa_core::Finding::new("ancien");
        ancien.rule = "contraste".into();
        ancien.url = "site-fixture".into();
        ancien.description = Some("avant".into());
        ancien.evidence = vec![rgaa_core::EvidenceRef::new("dom", "sha256:avant")];
        precedent.findings.push(ancien);

        let mut courant = AuditBundle::new("apres", "site-fixture", Default::default());
        let mut nouveau = rgaa_core::Finding::new("nouveau");
        nouveau.rule = "contraste".into();
        nouveau.url = "site-fixture".into();
        nouveau.description = Some("apres".into());
        nouveau.evidence = vec![rgaa_core::EvidenceRef::new("dom", "sha256:apres")];
        courant.findings.push(nouveau);

        let brief = assemble_from_bundles(
            &compte(false, true),
            &courant,
            Some(&precedent),
            &[],
            date(9),
        );
        assert_eq!(brief.etat_prouve.len(), 1);
        assert!(matches!(brief.ecarts, Some(ref ecarts) if ecarts.len() == 1));
        assert!(brief
            .to_markdown()
            .contains("Écarts depuis le passage précédent"));
    }

    #[test]
    fn brief_depuis_bundle_ignore_les_constats_sans_preuve() {
        let mut bundle = AuditBundle::new("audit", "site-fixture", Default::default());
        let mut finding = rgaa_core::Finding::new("sans-preuve");
        finding.url = "site-fixture".into();
        bundle.findings.push(finding);
        let brief = assemble_from_bundles(&compte(false, true), &bundle, None, &[], date(9));
        assert!(brief.etat_prouve.is_empty());
    }

    fn brief_avec_forfaits() -> Brief {
        let catalogue = Catalogue {
            offres: vec![opportunite("audit", 101).offre],
        };
        let passage = Passage {
            date: date(1),
            constats: vec![constat("<b>gras</b>", Some("sha256:abc"))],
        };
        assemble_test(
            &compte(false, true),
            &passage,
            None,
            &[opportunite("audit", 101)],
        )
        .avec_forfaits(&catalogue, None)
        .expect("offre citable")
    }

    #[test]
    fn brief_html_marque_porte_la_marque_et_les_forfaits_du_catalogue() {
        let brand = CabinetBrand::new("Agence <Test>", None, "#123456", "#234567").expect("marque");
        let html =
            brief_avec_forfaits().to_html(Some(&brand), "Compte Compte : c1\n- Empreinte : x");
        assert!(html.contains("<header>Agence &lt;Test&gt;</header>"));
        assert!(html.contains("#123456"));
        assert!(html.contains("<html lang=\"fr\">"));
        assert!(html.contains("<h2>Forfaits proposés</h2>"));
        assert!(html.contains("<strong>audit</strong> (unité-fixture) ; actif : site-fixture ; prix catalogue : 101–102 EUR-fixture"));
        assert!(html.contains("<p>Empreinte : x</p>"));
        // Le texte dynamique est échappé.
        assert!(html.contains("&lt;b&gt;gras&lt;/b&gt;") && !html.contains("<b>gras"));
        // Sans marque : ni en-tête de marque ni couleur.
        let neutre = brief_avec_forfaits().to_html(None, "");
        assert!(!neutre.contains("<header>") && neutre.contains("Forfaits proposés"));
    }

    #[test]
    fn une_couleur_de_marque_sous_4_5_est_refusee_comme_pour_le_rapport() {
        // Gris clair : ~1,6:1 avec le texte blanc de l'en-tête.
        let error = CabinetBrand::new("Agence", None, "#CCCCCC", "#234567").unwrap_err();
        assert!(error.to_string().contains("contraste"));
    }

    /// Needs a Chromium: `RGAA_CHROMIUM=<bin> cargo nextest run -p rgaa-brief --run-ignored all`.
    #[test]
    #[ignore = "needs RGAA_CHROMIUM"]
    fn brief_pdf_marque_est_balise() {
        let chromium = std::env::var("RGAA_CHROMIUM").expect("RGAA_CHROMIUM");
        let brand = CabinetBrand::new("Agence", None, "#123456", "#234567").expect("marque");
        let pdf = brief_avec_forfaits()
            .to_pdf(Some(&brand), "Compte Compte : c1", &chromium)
            .expect("PDF balisé");
        assert!(pdf.starts_with(b"%PDF-"));
    }
}
