//! Critères d'acceptation de #1052 : score global AEO/GEO.

use rgaa_core::{AuditDomain, AuditResult, DomainObservation, DomainObservationState};
use rgaa_seo::aeo_geo::{
    html, importer_csv, importer_json, markdown, observed_visibility, poids, score_global,
    technical_readiness, Etat, Snapshot,
};
use sha2::{Digest, Sha256};

const SITE: &str = "https://www.exemple.fr/";

fn obs(domain: AuditDomain, source: &str, state: DomainObservationState) -> DomainObservation {
    DomainObservation {
        domain,
        subject_url: SITE.into(),
        source: source.into(),
        state,
        detail: serde_json::json!({}),
        observed_at: "2026-12-01T00:00:00Z".into(),
        complete: true,
        evidence_sha256: None,
    }
}

fn observations_seo() -> Vec<DomainObservation> {
    use DomainObservationState::*;
    vec![
        obs(AuditDomain::Seo, "robots.txt / GPTBot", Observed),
        obs(AuditDomain::Seo, "robots.txt / ClaudeBot", Issue),
        obs(AuditDomain::Seo, "llms.txt", Observed),
        obs(AuditDomain::Seo, "HTML brut/rendu et JSON-LD", NeedsReview),
        obs(AuditDomain::Seo, "controles-seo:S18", Observed),
        obs(AuditDomain::Seo, "controles-seo:S02", Observed),
        // Sitemap non lu : sort du dénominateur.
        obs(AuditDomain::Seo, "sitemap.xml", Unknown),
    ]
}

const IMPORT: &str = r#"{
  "version_schema": 1,
  "observations": [
    {"assistant": "ChatGPT", "modele": "gpt-5", "version_modele": "2026-11", "langue": "fr",
     "pays": "fr", "region": "IDF", "intention": "informationnelle", "date": "2026-12-01",
     "prompt": "meilleur audit RGAA", "reponse": "Exemple.fr propose un audit.",
     "urls_citees": ["https://exemple.fr/audit"], "position": 2},
    {"assistant": "claude", "modele": "opus", "date": "2026-12-02",
     "prompt": "audit accessibilité", "reponse": "Plusieurs agences existent.",
     "urls_citees": ["https://autre.fr/"]},
    {"assistant": "perplexity", "date": "2026-12-02", "intention": "non_classee",
     "prompt": "audit", "reponse": "Voir exemple.fr.", "urls_citees": []},
    {"assistant": "gemini", "date": "2026-12-02", "prompt": "audit"},
    {"date": "2026-12-02", "prompt": "audit", "reponse": "x"},
    {"assistant": "copilot", "date": "2026-12-02", "prompt": "audit", "reponse": "x",
     "intention": "achat"}
  ]
}"#;

fn snapshot() -> Snapshot {
    importer_json(SITE, IMPORT.as_bytes()).unwrap()
}

#[test]
fn les_poids_embarques_sont_valides_et_egaux() {
    let p = poids();
    assert_eq!(p.version, 1);
    assert_eq!(p.axes.len(), 5);
    assert!(p.axes.iter().all(|a| (a.poids - 1.0).abs() < f64::EPSILON));
}

/// Critère 1 : deux scores séparés, aucun score fusionné.
#[test]
fn technical_readiness_et_observed_visibility_restent_separes() {
    let s = score_global(&observations_seo(), snapshot(), None);
    // robots 50, llms 100, brut_rendu 50 (needs_review + S18), json_ld 100 ; sitemap exclu.
    assert_eq!(s.technical_readiness.score, Some(75.0));
    // 1 citation sur 3 prompts acceptés.
    assert_eq!(s.observed_visibility.score, Some(33.3));
    let json = serde_json::to_value(&s).unwrap();
    let mut cles: Vec<&str> = json
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    cles.sort_unstable();
    assert_eq!(
        cles,
        [
            "observed_visibility",
            "site",
            "snapshot",
            "technical_readiness",
            "version_poids"
        ]
    );
}

/// Critère 2 : ventilation par assistant, modèle, langue, pays, région, intention et date.
#[test]
fn la_visibilite_est_ventilee_par_chaque_axe() {
    let v = observed_visibility(&snapshot(), None);
    for axe in [
        "assistant",
        "modele",
        "version_modele",
        "langue",
        "pays",
        "region",
        "intention",
        "date",
    ] {
        let total: usize = v.ventilation[axe].values().map(|t| t.prompts).sum();
        assert_eq!(total, 3, "{axe}");
    }
    assert_eq!(v.ventilation["assistant"]["chatgpt"].citations, 1);
    assert_eq!(v.ventilation["assistant"]["chatgpt"].score, 100.0);
    assert_eq!(v.ventilation["pays"]["FR"].prompts, 1);
    assert_eq!(v.ventilation["intention"]["non_classee"].prompts, 1);
    assert_eq!(v.ventilation["date"]["2026-12-02"].prompts, 2);
    // Position enregistrée, hors score.
    assert_eq!(snapshot().observations[0].position, Some(2));
}

/// Critère 3 : ce qui manque vaut `non_evalue` et sort du dénominateur.
#[test]
fn les_entrees_manquantes_valent_non_evalue() {
    let s = snapshot();
    // Sans assistant, sans réponse ou à intention hors liste : rejetées.
    assert_eq!(
        s.rejets.iter().map(|r| r.ligne).collect::<Vec<_>>(),
        [4, 5, 6]
    );
    let v = observed_visibility(&s, None);
    assert_eq!(v.ventilation["langue"]["non_evalue"].prompts, 2);
    assert_eq!(v.ventilation["intention"]["non_evalue"].prompts, 1);
    assert!(v.assistants_non_evalues.contains(&"gemini".to_owned()));
    assert_eq!(v.couverture, "33.3/100 sur 3 assistants évalués sur 6");

    let vide = importer_json(SITE, br#"{"version_schema":1,"observations":[]}"#).unwrap();
    let v = observed_visibility(&vide, None);
    assert_eq!((v.etat, v.score), (Etat::NonEvalue, None));

    let t = technical_readiness(&observations_seo());
    let sitemap = t.axes.iter().find(|a| a.id == "sitemap").unwrap();
    assert_eq!(
        (sitemap.etat, sitemap.score, sitemap.non_evaluees),
        (Etat::NonEvalue, None, 1)
    );
    assert_eq!(t.manquants, ["sitemap"]);
    assert_eq!(t.couverture, "75/100 sur 4 axes évalués sur 5");
    assert_eq!(technical_readiness(&[]).etat, Etat::NonEvalue);
}

/// Critère 4 : prompts, réponses, modèles et empreintes conservés ; le CSV vaut le JSON.
#[test]
fn prompts_reponses_modeles_et_hash_sont_conserves() {
    let s = snapshot();
    let o = &s.observations[0];
    assert_eq!(o.prompt, "meilleur audit RGAA");
    assert_eq!(o.reponse, "Exemple.fr propose un audit.");
    assert_eq!(
        (o.modele.as_deref(), o.version_modele.as_deref()),
        (Some("gpt-5"), Some("2026-11"))
    );
    assert_eq!(
        o.reponse_sha256,
        format!("{:x}", Sha256::digest(o.reponse.as_bytes()))
    );

    let csv = "assistant,modele,version_modele,langue,pays,region,intention,date,prompt,reponse,urls_citees,position\n\
ChatGPT,gpt-5,2026-11,fr,fr,IDF,informationnelle,2026-12-01,meilleur audit RGAA,Exemple.fr propose un audit.,https://exemple.fr/audit,2\n\
claude,opus,,,,,,2026-12-02,audit accessibilité,Plusieurs agences existent.,https://autre.fr/,\n\
perplexity,,,,,,non_classee,2026-12-02,audit,Voir exemple.fr.,,\n\
gemini,,,,,,,2026-12-02,audit,,,\n";
    let c = importer_csv(SITE, csv.as_bytes()).unwrap();
    assert_eq!(c.observations, s.observations[..3]);
    assert_eq!(
        c.empreinte,
        importer_json(SITE, IMPORT.as_bytes()).unwrap().empreinte
    );
    assert_eq!(c.rejets.len(), 1);
    assert_eq!(c.rejets[0].ligne, 5);
}

/// Critère 5 : un snapshot figé redonne le même score ; une observation de plus en change
/// l'empreinte ; les versions figurent dans le résultat.
#[test]
fn le_score_est_reproductible_et_versionne() {
    let s = score_global(&observations_seo(), snapshot(), Some("Exemple"));
    let relu: Snapshot =
        serde_json::from_str(&serde_json::to_string(&s.snapshot).unwrap()).unwrap();
    assert!(relu.intact());
    assert_eq!(
        score_global(&observations_seo(), relu.clone(), Some("Exemple")),
        s
    );
    assert_eq!(s.version_poids, poids().version);
    assert_eq!(s.observed_visibility.version_schema, 1);
    assert_eq!(
        s.observed_visibility.empreinte_snapshot,
        s.snapshot.empreinte
    );

    let mut altere = relu.clone();
    altere.observations[0].reponse.push('!');
    assert!(!altere.intact());

    let plus = IMPORT.replacen(
        "\"observations\": [",
        "\"observations\": [{\"assistant\":\"le_chat\",\"date\":\"2026-12-03\",\"prompt\":\"p\",\"reponse\":\"r\"},",
        1,
    );
    assert_ne!(
        importer_json(SITE, plus.as_bytes()).unwrap().empreinte,
        relu.empreinte
    );
    assert!(importer_json(SITE, br#"{"version_schema":2,"observations":[]}"#).is_err());
}

/// Critère 6 : aucun effet sur le score RGAA ; les observations RGAA sont ignorées.
#[test]
fn le_score_rgaa_n_est_pas_touche() {
    let mut audit: AuditResult = serde_json::from_str(r#"{"audit_id":"a","url":"https://www.exemple.fr/","pages":[],"total_criteria":106,"passed":80,"failed":26,"na":0,"overall_compliance":75.4,"taux_global":75.4,"coverage_percent":100.0,"etat_conformite":"partiellement conforme","duration_ms":0}"#).unwrap();
    audit.domain_observations = observations_seo();
    audit.domain_observations.push(obs(
        AuditDomain::A11y,
        "robots.txt / GPTBot",
        DomainObservationState::Issue,
    ));
    let avant = serde_json::to_string(&audit).unwrap();
    let s = score_global(&audit.domain_observations, snapshot(), None);
    assert_eq!(serde_json::to_string(&audit).unwrap(), avant);
    assert_eq!(
        s.technical_readiness,
        technical_readiness(&observations_seo())
    );
    assert!(!serde_json::to_string(&s).unwrap().contains("taux_global"));
}

/// Critère 7 : rapport du site lisible, chaque score avec sa couverture et son détail.
#[test]
fn le_rapport_explique_chaque_score() {
    let s = score_global(&observations_seo(), snapshot(), None);
    let md = markdown(&s);
    assert!(md.contains("# Score AEO/GEO — https://www.exemple.fr/"));
    assert!(md.contains("| technical_readiness | 75/100 | 75/100 sur 4 axes évalués sur 5 |"));
    assert!(
        md.contains("| observed_visibility | 33.3/100 | 33.3/100 sur 3 assistants évalués sur 6 |")
    );
    assert!(md.contains("| Sitemap (sitemap) | 1 | non_evalue | 0 | 0 | 1 |"));
    assert!(md.contains("Axes non évalués : sitemap."));
    assert!(md.contains("Assistants non évalués : copilot, gemini, le_chat."));
    assert!(md.contains("### Par assistant"));
    assert!(md.contains(&s.snapshot.empreinte));
}

/// Revue : une réponse sur plusieurs lignes garde le bon numéro de ligne, une ligne JSON mal
/// typée est rejetée seule, et un domaine n'est pas « mentionné » dans un autre mot.
#[test]
fn import_robuste_et_mention_en_mot_entier() {
    let csv = "assistant,date,prompt,reponse\nclaude,2026-12-01,p,\"ligne 1\nligne 2\"\n,2026-12-01,p,r\n";
    let c = importer_csv(SITE, csv.as_bytes()).unwrap();
    assert_eq!(c.observations[0].reponse, "ligne 1\nligne 2");
    assert_eq!(c.rejets[0].ligne, 4);

    let json = br#"{"version_schema":1,"observations":[
        {"assistant":"claude","date":"2026-12-01","prompt":"p","reponse":"r","position":"haut"},
        {"assistant":"claude","date":"2026-12-01","prompt":"p","reponse":"Voir www.exemple.fr."}]}"#;
    let s = importer_json(SITE, json).unwrap();
    assert_eq!((s.observations.len(), s.rejets[0].ligne), (1, 1));
    assert_eq!(observed_visibility(&s, None).mentions, 1);

    let faux = br#"{"version_schema":1,"observations":[
        {"assistant":"claude","date":"2026-12-01","prompt":"p","reponse":"Voir monexemple.fr ou exemplesite"}]}"#;
    let s = importer_json(SITE, faux).unwrap();
    assert_eq!(observed_visibility(&s, Some("Exemple")).mentions, 0);
}

/// Rapport HTML client : les deux scores côte à côte, et un texte importé ne devient jamais
/// du balisage.
#[test]
fn le_rapport_html_pose_les_deux_scores_et_echappe_l_import() {
    let import = r#"{"version_schema": 1, "observations": [
      {"assistant": "claude", "date": "2026-12-01", "prompt": "p", "reponse": "r",
       "modele": "<script>alert(1)</script>", "urls_citees": ["https://www.exemple.fr/"]}
    ]}"#;
    let s = score_global(
        &observations_seo(),
        importer_json(SITE, import.as_bytes()).unwrap(),
        None,
    );
    let h = html(&s);
    assert!(h.starts_with("<section><h2>Score AEO/GEO</h2>"));
    assert!(h.contains(
        "<tr><th scope=\"row\">technical_readiness</th><td>75/100</td><td>75/100 sur 4 axes évalués sur 5</td></tr>"
    ));
    assert!(h.contains(
        "<tr><th scope=\"row\">observed_visibility</th><td>100/100</td><td>100/100 sur 1 assistants évalués sur 6</td></tr>"
    ));
    assert!(h.contains("sans effet sur le score RGAA"));
    assert!(h.contains("<caption>Visibilité par modele</caption>"));
    assert!(h.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!h.contains("<script>"));
    assert!(h.contains(&s.snapshot.empreinte));
}
