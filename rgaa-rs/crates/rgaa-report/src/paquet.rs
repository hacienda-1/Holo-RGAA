//! Paquet de livraison téléchargeable (#565) : assemble, depuis un seul `AuditBundle`,
//! les livrables déjà rendus par cette crate, un index à empreintes et la checklist de
//! dépôt manuel.
//!
//! Rien n'est publié ici. L'état du paquet est toujours « à publier » : seul le
//! responsable de l'organisme, après sa propre validation, dépose les fichiers, puis
//! compare le contenu en ligne aux empreintes de l'index. Aucune déclaration de
//! conformité n'est produite quand les gardes de [`gates_declaration_rgaa`] ou de
//! [`validate_export`] refusent : le motif est écrit dans l'index et dans la checklist,
//! et un statut non vérifié n'est jamais présenté comme conforme.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use rgaa_core::{sha256_hex, AuditBundle, CriterionResult};
use rgaa_linter::{lint_sources, LintConfig, LintOptions, Profile, Source};
use serde_json::{json, Value};

use crate::declaration::{echappe, gates_declaration_rgaa, DeclarationFrInput};
use crate::{
    environnements_du_bundle, lignes_methode, render_declaration_fr_with_brand,
    render_export_pack_json, render_with_brand, validate_export, verified_status_for, CabinetBrand,
    ExportPack, ReportError, ReportFormat, RGAA_41,
};

/// État du paquet tant qu'un humain n'a pas déposé et vérifié les fichiers.
pub const ETAT_A_PUBLIER: &str = "a_publier";

/// Ce que le paquet ne peut pas affirmer ; repris dans l'index et la checklist.
const AVERTISSEMENT: &str = "Ce paquet est un dossier de travail de l'organisme : il ne vaut pas \
certification ni validation externe, et rien n'y est publié.";

/// Tout ce qu'il faut pour assembler le paquet d'un audit.
pub struct EntreePaquet<'a> {
    pub bundle: &'a AuditBundle,
    pub pack: &'a ExportPack,
    pub service: &'a str,
    pub organisme: &'a str,
    pub technologies: &'a [String],
    pub schema_pluriannuel_url: Option<&'a str>,
    pub plan_action_url: Option<&'a str>,
    pub brand: Option<&'a CabinetBrand>,
    /// Instant RFC 3339 de génération, fourni par l'appelant pour un paquet reproductible.
    pub genere_le: &'a str,
}

/// Un fichier du paquet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fichier {
    pub nom: String,
    pub contenu: String,
}

/// Le paquet : livrables, `checklist-publication.md` et `index.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paquet {
    pub fichiers: Vec<Fichier>,
    /// `false` si le contrôle d'accessibilité des HTML du paquet a relevé une erreur ou n'a
    /// pas pu s'exécuter : le paquet est écrit (pour être inspecté) mais ne doit pas être déposé.
    pub accessibilite_ok: bool,
}

/// Paquet enrichi du rapport PDF natif et balisé.
#[cfg(feature = "pdf-native")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaquetAvecPdf {
    pub paquet: Paquet,
    pub rapport_pdf: Vec<u8>,
}

impl Paquet {
    /// Contenu du fichier `nom`, s'il fait partie du paquet.
    #[must_use]
    pub fn fichier(&self, nom: &str) -> Option<&str> {
        self.fichiers
            .iter()
            .find(|fichier| fichier.nom == nom)
            .map(|fichier| fichier.contenu.as_str())
    }
}

/// Critères sans décision vérifiée (par page, puis transverses) et pages en erreur :
/// ils ne sont ni conformes ni non conformes.
fn non_verifies(bundle: &AuditBundle) -> Vec<Value> {
    let ligne = |page: Option<&str>, critere: &CriterionResult| json!({ "page": page, "critere": critere.criterion_id, "statut": critere.status });
    let attendus = bundle.config.audit_type.criterion_ids();
    let mut lignes = Vec::new();
    for page in &bundle.pages {
        if !page.completed || !page.errors.is_empty() {
            lignes.push(json!({ "page": page.url, "critere": null, "statut": "page_en_erreur" }));
        }
        lignes.extend(
            page.criteria
                .iter()
                .filter(|c| verified_status_for(c).is_none())
                .map(|c| ligne(Some(&page.url), c)),
        );
        // Un critère attendu et absent n'a pas été évalué : même règle que la garde de la déclaration.
        lignes.extend(
            attendus
                .iter()
                .filter(|id| {
                    !page
                        .criteria
                        .iter()
                        .chain(&bundle.site_criteria)
                        .any(|c| &c.criterion_id == *id)
                })
                .map(|id| json!({ "page": page.url, "critere": id, "statut": "non_evalue" })),
        );
    }
    lignes.extend(
        bundle
            .site_criteria
            .iter()
            .filter(|c| verified_status_for(c).is_none())
            .map(|c| ligne(None, c)),
    );
    lignes
}

/// Résultat du contrôle statique d'accessibilité des HTML du paquet.
struct Controle {
    effectue: bool,
    erreurs: usize,
    avertissements: usize,
    constats: Vec<Value>,
    motif: Option<String>,
}

impl Controle {
    fn ok(&self) -> bool {
        self.effectue && self.erreurs == 0
    }
}

/// Contrôle d'accessibilité des HTML livrés, avec le linter statique du workspace (profil RGAA
/// par défaut, sans lire de configuration utilisateur : le résultat ne dépend pas de la machine).
/// Un contrôle impossible n'est jamais un succès.
fn controle_accessibilite(livrables: &[Fichier]) -> Controle {
    let sources: Vec<Source> = livrables
        .iter()
        .filter(|f| f.nom.ends_with(".html"))
        .map(|f| Source {
            path: f.nom.clone(),
            content: f.contenu.clone(),
        })
        .collect();
    let options = LintOptions {
        profile: Profile::default(),
        config: LintConfig::default(),
        config_source: "défauts intégrés".into(),
    };
    match lint_sources(&sources, &options) {
        Ok(rapport) => Controle {
            effectue: true,
            erreurs: rapport.error_count,
            avertissements: rapport.warning_count,
            constats: rapport
                .findings
                .iter()
                .map(|c| json!({ "fichier": c.file, "regle": c.rule, "severite": c.severity, "ligne": c.line, "message": c.message }))
                .collect(),
            motif: None,
        },
        Err(erreur) => Controle {
            effectue: false,
            erreurs: 0,
            avertissements: 0,
            constats: Vec::new(),
            motif: Some(erreur.to_string()),
        },
    }
}

/// Déclaration du paquet : mêmes gardes et même rendu que la déclaration signée.
fn declaration(entree: &EntreePaquet) -> Result<String, ReportError> {
    let (metrics, non_conformites) = gates_declaration_rgaa(entree.bundle)?;
    // L'échantillon déclaré est celui des pages auditées, sans doublon (même règle que la signature).
    let auditees: BTreeSet<&str> = entree.bundle.pages.iter().map(|p| p.url.as_str()).collect();
    let declarees: BTreeSet<&str> = entree.pack.pages.iter().map(|p| p.url.as_str()).collect();
    if auditees != declarees || declarees.len() != entree.pack.pages.len() {
        return Err(ReportError::invalid_input(
            "l'échantillon déclaré doit être celui des pages auditées, sans doublon".to_string(),
        ));
    }
    validate_export(entree.bundle, entree.pack)?;
    let contact = entree.pack.contact.as_ref().ok_or_else(|| {
        ReportError::invalid_input("contact de retour d'information manquant".to_string())
    })?;
    let date = entree.genere_le.get(..10).unwrap_or(entree.genere_le);
    render_declaration_fr_with_brand(
        &DeclarationFrInput {
            audit_type: entree.bundle.config.audit_type,
            service: entree.service,
            organisme: entree.organisme,
            metrics: &metrics,
            non_conformites: &non_conformites,
            derogations: &entree.pack.derogations,
            non_soumis: &entree.pack.non_soumis,
            contact,
            date_declaration: date,
            technologies: entree.technologies,
            pages: &entree.pack.pages,
            etat_echantillon: None,
            environnements: &environnements_du_bundle(entree.bundle),
            navigateur_audit: entree.bundle.navigateur_audit.as_deref(),
            preuves: &[],
            methode: &lignes_methode(entree.bundle),
            schema_pluriannuel_url: entree.schema_pluriannuel_url,
            plan_action_url: entree.plan_action_url,
        },
        entree.brand,
    )
}

fn methode_markdown(bundle: &AuditBundle) -> String {
    let mut out = String::from("# Méthode et usage de l'IA\n\n");
    for ligne in lignes_methode(bundle) {
        let _ = writeln!(out, "- {ligne}");
    }
    out
}

/// Assemble le paquet. Le rapport, la méthode et le pack sont toujours livrés ; la
/// déclaration seulement si les gardes l'autorisent.
///
/// # Errors
///
/// [`ReportError::Execution`] si un rendu échoue.
pub fn assembler(entree: &EntreePaquet) -> Result<Paquet, ReportError> {
    let bundle = entree.bundle;
    let mut livrables = vec![
        Fichier {
            nom: "rapport.html".into(),
            contenu: render_with_brand(bundle, ReportFormat::Html, entree.brand)?,
        },
        Fichier {
            nom: "rapport.json".into(),
            contenu: render_with_brand(bundle, ReportFormat::Json, None)?,
        },
        Fichier {
            nom: "methode.md".into(),
            contenu: methode_markdown(bundle),
        },
        Fichier {
            nom: "export-pack.json".into(),
            contenu: render_export_pack_json(entree.pack)?,
        },
    ];
    let refus_declaration = match declaration(entree) {
        Ok(html) => {
            livrables.push(Fichier {
                nom: "declaration.html".into(),
                contenu: html,
            });
            None
        }
        Err(erreur) => Some(erreur.to_string()),
    };

    let controle = controle_accessibilite(&livrables);
    let empreintes: Vec<(String, String)> = livrables
        .iter()
        .map(|f| (f.nom.clone(), sha256_hex(f.contenu.as_bytes())))
        .collect();
    let checklist = Fichier {
        nom: "checklist-publication.md".into(),
        contenu: checklist(entree, &empreintes, refus_declaration.as_deref(), &controle),
    };
    let mut tous = empreintes;
    tous.push((
        checklist.nom.clone(),
        sha256_hex(checklist.contenu.as_bytes()),
    ));
    livrables.push(checklist);

    let source = serde_json::to_value(bundle)
        .map_err(|erreur| ReportError::execution(erreur.to_string()))?;
    let non_verifies = non_verifies(bundle);
    let index = json!({
        "dossier_id": bundle.audit_id,
        "referentiel": RGAA_41.id,
        "genere_le": entree.genere_le,
        "empreinte_source": format!("sha256:{}", rgaa_core::domain_observation_detail_sha256(&source)),
        "etat_publication": ETAT_A_PUBLIER,
        "avertissement": AVERTISSEMENT,
        "declaration": match &refus_declaration {
            None => json!({ "produite": true }),
            Some(motif) => json!({ "produite": false, "motif": motif }),
        },
        "livrables": tous
            .iter()
            .map(|(nom, sha)| json!({ "nom": nom, "sha256": sha }))
            .collect::<Vec<_>>(),
        "pages_auditees": bundle.pages.len(),
        "non_verifies": non_verifies,
        "controle_accessibilite": {
            "outil": "rgaa-linter (analyse statique : alt, étiquettes de champs, boutons et liens sans nom)",
            "effectue": controle.effectue,
            "erreurs": controle.erreurs,
            "avertissements": controle.avertissements,
            "constats": controle.constats,
            "motif": controle.motif,
            "limite": "Contrôle partiel du HTML du paquet : il ne vaut pas verdict de conformité.",
        },
    });
    livrables.push(Fichier {
        nom: "index.json".into(),
        contenu: serde_json::to_string_pretty(&index)
            .map_err(|erreur| ReportError::execution(erreur.to_string()))?,
    });
    Ok(Paquet {
        fichiers: livrables,
        accessibilite_ok: controle.ok(),
    })
}

/// Assemble le paquet et ajoute un rapport PDF/UA natif dont l'empreinte figure dans l'index.
///
/// # Errors
///
/// Retourne une erreur si le rendu PDF ou l'index JSON échoue.
#[cfg(feature = "pdf-native")]
pub fn assembler_avec_pdf(entree: &EntreePaquet) -> Result<PaquetAvecPdf, ReportError> {
    let rapport_pdf = crate::render_report_pdf(entree.bundle, None)?;
    let empreinte_pdf = sha256_hex(&rapport_pdf);
    let mut paquet = assembler(entree)?;
    let checklist = paquet
        .fichiers
        .iter_mut()
        .find(|fichier| fichier.nom == "checklist-publication.md")
        .expect("la checklist fait partie du paquet");
    let insertion = "\n## Avant dépôt\n";
    let ligne_pdf = format!("| rapport.pdf | `{empreinte_pdf}` |\n");
    let Some(position) = checklist.contenu.find(insertion) else {
        return Err(ReportError::execution(
            "section Avant dépôt absente de la checklist".to_string(),
        ));
    };
    checklist.contenu.insert_str(position, &ligne_pdf);

    let empreinte_checklist = sha256_hex(checklist.contenu.as_bytes());
    let index = paquet
        .fichiers
        .iter_mut()
        .find(|fichier| fichier.nom == "index.json")
        .expect("l'index fait partie du paquet");
    let mut document: Value = serde_json::from_str(&index.contenu)
        .map_err(|erreur| ReportError::execution(erreur.to_string()))?;
    let livrables = document["livrables"]
        .as_array_mut()
        .ok_or_else(|| ReportError::execution("index sans liste de livrables".to_string()))?;
    if let Some(livrable) = livrables
        .iter_mut()
        .find(|livrable| livrable["nom"] == "checklist-publication.md")
    {
        livrable["sha256"] = json!(empreinte_checklist);
    }
    livrables.push(json!({ "nom": "rapport.pdf", "sha256": empreinte_pdf }));
    index.contenu = serde_json::to_string_pretty(&document)
        .map_err(|erreur| ReportError::execution(erreur.to_string()))?;

    Ok(PaquetAvecPdf {
        paquet,
        rapport_pdf,
    })
}

/// Checklist de dépôt manuel : cases à cocher par l'humain, jamais cochées ici.
fn checklist(
    entree: &EntreePaquet,
    empreintes: &[(String, String)],
    refus_declaration: Option<&str>,
    controle: &Controle,
) -> String {
    let mut out = format!(
        "# Checklist de publication — dossier {}\n\nÉtat : **{}** (jamais « publié » tant qu'une \
         personne n'a pas déposé les fichiers et vérifié le résultat).\n\n{AVERTISSEMENT}\n\n\
         ## Fichiers du paquet\n\n| Fichier | SHA-256 |\n|---|---|\n",
        echappe(&entree.bundle.audit_id),
        ETAT_A_PUBLIER
    );
    for (nom, sha) in empreintes {
        let _ = writeln!(out, "| {nom} | `{sha}` |");
    }
    out.push_str("\n## Avant dépôt\n\n");
    if controle.ok() {
        let _ = writeln!(
            out,
            "- [ ] Contrôle statique d'accessibilité du HTML du paquet : 0 erreur, {} avertissement(s) \
             (règles limitées : il ne remplace pas un audit navigateur).",
            controle.avertissements
        );
    } else {
        let _ = writeln!(
            out,
            "- [ ] **Contrôle d'accessibilité du HTML en échec** : {}. Ne rien déposer avant \
             correction (détail dans `controle_accessibilite` de `index.json`).",
            controle
                .motif
                .clone()
                .unwrap_or_else(|| format!("{} erreur(s)", controle.erreurs))
        );
    }
    out.push_str("- [ ] Le responsable de l'organisme a relu `rapport.html` et `methode.md`.\n");
    match refus_declaration {
        None => out.push_str(
            "- [ ] Le responsable valide `declaration.html` (déclaration de l'organisme, fondée \
             sur l'évaluation décrite dans le rapport).\n",
        ),
        Some(motif) => {
            let _ = writeln!(
                out,
                "- [ ] **Aucune déclaration de conformité n'a été produite** : {}. Ne pas en \
                 publier ; publier au plus le rapport, en le disant partiel.",
                motif.replace('\n', " ")
            );
        }
    }
    out.push_str(
        "- [ ] Les critères listés dans `non_verifies` de `index.json` sont traités ou \
         assumés comme non vérifiés.\n",
    );
    out.push_str("\n## Dépôt (manuel)\n\n");
    if refus_declaration.is_none() {
        out.push_str(
            "- [ ] Déclaration déposée sur la page d'accessibilité du service, accessible depuis \
             chaque page (mention « Accessibilité : … » en pied de page).\n",
        );
    }
    out.push_str(if refus_declaration.is_none() {
        "- [ ] Rapport détaillé accessible depuis la déclaration.\n"
    } else {
        "- [ ] Rapport seul : le présenter comme audit partiel ou incomplet, qui ne vaut pas \
         déclaration de conformité.\n"
    });
    match entree.schema_pluriannuel_url {
        Some(url) => {
            let _ = writeln!(out, "- [ ] Schéma pluriannuel en ligne : {}", echappe(url));
        }
        None => out.push_str("- [ ] Schéma pluriannuel : URL non renseignée.\n"),
    }
    match entree.plan_action_url {
        Some(url) => {
            let _ = writeln!(
                out,
                "- [ ] Plan d'action annuel en ligne : {}",
                echappe(url)
            );
        }
        None => out.push_str("- [ ] Plan d'action annuel : URL non renseignée.\n"),
    }
    out.push_str(
        "\n## Après dépôt\n\n- [ ] Revisiter chaque page déposée et comparer son contenu au fichier \
         du paquet (SHA-256 ci-dessus). Un écart ou un doute laisse l'état à « à publier ».\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Contact, PageEchantillon};
    use rgaa_core::{AuditType, Classification, CriterionStatus, EvidenceRef};

    fn pack() -> ExportPack {
        ExportPack {
            pages: (1..=5)
                .map(|i| PageEchantillon {
                    id: format!("P{i:02}"),
                    page_type: "Page".into(),
                    url: format!("https://example.test/{i}"),
                    justification: None,
                })
                .collect(),
            contact: Some(Contact {
                canal: "email".into(),
                email: Some("aide@example.test".into()),
                telephone: None,
                formulaire: None,
                delai_reponse: None,
            }),
            derogations: Vec::new(),
            non_soumis: Vec::new(),
            site_petit_justification: None,
            conservation: None,
            presomption: None,
            extensions: json!({}),
            recherche_auto: None,
        }
    }

    fn bundle_complet() -> AuditBundle {
        let criteres: Vec<Value> = AuditType::Complet
            .criterion_ids()
            .into_iter()
            .map(|id| {
                json!({
                    "criterion_id": id, "title": "t", "classification": Classification::Deterministe,
                    "status": CriterionStatus::Pass, "violations": [], "confidence": null,
                    "justification": null, "source": "axe-core",
                    "evidence": [EvidenceRef::new("dom", "abc123")],
                })
            })
            .collect();
        let mut bundle = AuditBundle::new("dossier-1", "https://example.test/", Default::default());
        bundle.audit_complete = Some(true);
        let criteres: Vec<rgaa_core::CriterionResult> =
            serde_json::from_value(Value::Array(criteres)).expect("critères");
        bundle.pages = (1..=5)
            .map(|i| rgaa_core::PageAudit {
                page_id: format!("P{i:02}"),
                url: format!("https://example.test/{i}"),
                title: None,
                criteria: criteres.clone(),
                findings: Vec::new(),
                errors: Vec::new(),
                completed: true,
                duration_ms: 1,
            })
            .collect();
        bundle
    }

    fn assembler_de(bundle: &AuditBundle, pack: &ExportPack) -> Paquet {
        assembler(&EntreePaquet {
            bundle,
            pack,
            service: "Service test",
            organisme: "Organisme test",
            technologies: &["HTML5".to_owned()],
            schema_pluriannuel_url: Some("https://example.test/schema"),
            plan_action_url: None,
            brand: None,
            genere_le: "2026-12-31T10:00:00Z",
        })
        .expect("paquet")
    }

    fn index(paquet: &Paquet) -> Value {
        serde_json::from_str(paquet.fichier("index.json").expect("index")).expect("JSON")
    }

    #[test]
    fn un_audit_incomplet_donne_un_paquet_sans_declaration_et_a_publier() {
        let bundle = AuditBundle::new("dossier-0", "https://example.test/", Default::default());
        let paquet = assembler_de(&bundle, &pack());
        let index = index(&paquet);
        assert_eq!(index["etat_publication"], ETAT_A_PUBLIER);
        assert_eq!(index["declaration"]["produite"], false);
        assert!(index["declaration"]["motif"]
            .as_str()
            .is_some_and(|motif| motif.contains("incomplet")));
        assert!(paquet.fichier("declaration.html").is_none());
        let checklist = paquet
            .fichier("checklist-publication.md")
            .expect("checklist");
        assert!(checklist.contains("Aucune déclaration de conformité n'a été produite"));
        assert!(!checklist.contains("[x]"));
    }

    #[test]
    fn un_audit_complet_livre_la_declaration_et_des_empreintes_exactes() {
        let bundle = bundle_complet();
        let paquet = assembler_de(&bundle, &pack());
        let index = index(&paquet);
        assert_eq!(index["declaration"]["produite"], true);
        assert_eq!(index["dossier_id"], "dossier-1");
        assert_eq!(index["referentiel"], "rgaa-4.1.2");
        assert_eq!(index["non_verifies"], json!([]));
        // Lisible sans JavaScript : aucun script dans les HTML livrés.
        for nom in ["rapport.html", "declaration.html"] {
            assert!(
                !paquet.fichier(nom).expect(nom).contains("<script"),
                "{nom}"
            );
        }
        let livrables = index["livrables"].as_array().expect("livrables");
        assert!(livrables.iter().any(|l| l["nom"] == "declaration.html"));
        for livrable in livrables {
            let nom = livrable["nom"].as_str().expect("nom");
            let contenu = paquet.fichier(nom).expect("fichier du paquet");
            assert_eq!(livrable["sha256"], sha256_hex(contenu.as_bytes()), "{nom}");
        }
    }

    #[test]
    fn le_html_du_paquet_passe_le_controle_d_accessibilite() {
        let paquet = assembler_de(&bundle_complet(), &pack());
        let controle = &index(&paquet)["controle_accessibilite"];
        assert_eq!(controle["effectue"], true);
        assert_eq!(controle["erreurs"], 0, "{controle}");
        assert!(paquet.accessibilite_ok);
    }

    #[test]
    fn une_image_sans_alt_bloque_le_paquet() {
        let html = Fichier {
            nom: "rapport.html".into(),
            contenu: "<html><body><img src=\"a.png\"></body></html>".into(),
        };
        let controle = controle_accessibilite(&[html]);
        assert!(controle.effectue);
        assert!(controle.erreurs >= 1);
        assert!(!controle.ok());
        let checklist = checklist(
            &EntreePaquet {
                bundle: &bundle_complet(),
                pack: &pack(),
                service: "s",
                organisme: "o",
                technologies: &[],
                schema_pluriannuel_url: None,
                plan_action_url: None,
                brand: None,
                genere_le: "2026-12-31T10:00:00Z",
            },
            &[],
            None,
            &controle,
        );
        assert!(checklist.contains("Contrôle d'accessibilité du HTML en échec"));
    }

    #[test]
    fn un_echantillon_different_des_pages_auditees_refuse_la_declaration() {
        let bundle = bundle_complet();
        let mut pack = pack();
        pack.pages[0].url = "https://example.test/autre".into();
        let index = index(&assembler_de(&bundle, &pack));
        assert_eq!(index["declaration"]["produite"], false);
        assert!(index["declaration"]["motif"]
            .as_str()
            .is_some_and(|motif| motif.contains("pages auditées")));
    }

    #[test]
    fn un_critere_attendu_et_absent_est_non_evalue() {
        let mut bundle = bundle_complet();
        let retire = bundle.pages[0]
            .criteria
            .pop()
            .expect("critère")
            .criterion_id;
        let index = index(&assembler_de(&bundle, &pack()));
        assert_eq!(index["non_verifies"][0]["critere"], retire.as_str());
        assert_eq!(index["non_verifies"][0]["statut"], "non_evalue");
    }

    #[test]
    fn un_critere_sans_decision_verifiee_reste_non_verifie() {
        let mut bundle = bundle_complet();
        bundle.pages[0].criteria[0].status = CriterionStatus::NeedsReview;
        let index = index(&assembler_de(&bundle, &pack()));
        assert_eq!(index["declaration"]["produite"], false);
        assert_eq!(index["non_verifies"].as_array().map(Vec::len), Some(1));
        assert_eq!(index["non_verifies"][0]["statut"], "needs_review");
    }

    #[cfg(feature = "pdf-native")]
    #[test]
    fn le_pdf_natif_est_livre_et_empreinte_dans_index_et_checklist() {
        let export = assembler_avec_pdf(&EntreePaquet {
            bundle: &bundle_complet(),
            pack: &pack(),
            service: "Service test",
            organisme: "Organisme test",
            technologies: &[],
            schema_pluriannuel_url: None,
            plan_action_url: None,
            brand: None,
            genere_le: "2026-12-31T10:00:00Z",
        })
        .expect("PDF/UA valide");
        let empreinte = sha256_hex(&export.rapport_pdf);
        assert!(export.rapport_pdf.starts_with(b"%PDF-"));
        let livrables = index(&export.paquet)["livrables"].clone();
        assert!(livrables
            .as_array()
            .expect("livrables")
            .iter()
            .any(|fichier| fichier["nom"] == "rapport.pdf" && fichier["sha256"] == empreinte));
        let checklist = export
            .paquet
            .fichier("checklist-publication.md")
            .expect("checklist");
        assert!(livrables
            .as_array()
            .expect("livrables")
            .iter()
            .any(|fichier| fichier["nom"] == "checklist-publication.md"
                && fichier["sha256"] == sha256_hex(checklist.as_bytes())));
        assert!(export
            .paquet
            .fichier("checklist-publication.md")
            .expect("checklist")
            .contains(&format!("| rapport.pdf | `{empreinte}` |")));
    }
}
