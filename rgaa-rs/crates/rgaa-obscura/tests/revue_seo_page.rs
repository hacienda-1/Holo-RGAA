//! #958 — « La page passe l'audit RGAA de l'outil sans non-conformité détectée. »
//!
//! La page de revue est servie par `rgaa-api` ; la file SEO n'existe qu'après le chargement
//! d'un audit. Le test reconstruit donc la page depuis ses sources réelles (`review.rs`,
//! `review_seo.js`, `review_reouverture.js`), remplace l'API par une réponse simulée qui
//! couvre les cas de la file (non conforme, « à revoir » non relu, décision reprise) et
//! les preuves des plugins contrast et images (`review_preuves.js`, #426), puis
//! passe la page rendue aux moteurs déterministes de l'outil : axe-core (via `AxeMapper`) et
//! toutes les sondes gap-fix. Aucun critère ne doit sortir en `Fail`. Les plugins `contrast`
//! et `images` (les commandes `/rgaa:contraste` et `/rgaa:images`, P-09 §3) passent aussi sur
//! la page rendue : aucune de leurs preuves ne doit porter l'indice `Suspect` (#426, critère 3).
//!
//! Câblé dans le job CI `E2E (navigateur)`, qui pose `RUN_E2E=1`. En local, lancer
//! à la main avec `RUN_E2E=1` (nécessite le binaire Obscura épinglé sur le PATH).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;

use rgaa_analysis::{
    AnalysisPlugin, DomSnapshot, Indice, NoopResourceFetcher, PageCapture, PluginOptions, Preuve,
};
use rgaa_analysis_contrast::ContrastPlugin;
use rgaa_analysis_images::ImagesPlugin;
use rgaa_core::CriterionStatus;
use rgaa_obscura::ObscuraBridge;
use rgaa_rules::{AxeMapper, GapFixRules};

/// File simulée : deux contrôles, trois pages, une décision reprise.
const FILE: &str = r#"{
 "e1":{"controle":"T04","titre":"Balise title présente et unique","page":"https://exemple.fr/","version":"1","verdict":"non_conforme","valeurs":{"titres":0},"reprise":null},
 "e2":{"controle":"T04","titre":"Balise title présente et unique","page":"https://exemple.fr/contact","version":"1","verdict":"a_revoir","valeurs":{"titres":2},"reprise":["retenir","relectrice@agence.fr","2026-12-20T10:00:00Z"]},
 "e3":{"controle":"S16","titre":"Date d’événement valide","page":"https://exemple.fr/agenda","version":"1","verdict":"a_revoir","valeurs":{"startDate":"bientôt"},"reprise":null}}"#;

/// Preuves simulées au format `rgaa_analysis::Preuve` : un contraste suspect avec sa vignette,
/// les preuves « règles » et OCR (modèle absent) d'une même image, rattachées par leur empreinte.
const PREUVES: &str = r##"[
 {"plugin":"contrast","version_plugin":"0.1.0","version_modele":null,"tests":["3.2.1"],
  "sujet":{"Element":{"selecteur":"a.plus","xpath":"/html/body/a","bbox":{"x":0,"y":0,"width":120,"height":20}}},
  "portee":"Mesuree","mesures":{"etape":"A","etat":"repos","ratio":3.1,"seuil":4.5,"texte_grand":false,
  "couleur_avant":"#888888","couleur_fond":"#ffffff","fond_p5":null,"fond_p95":null,"taille_px":16.0,"graisse":400},
  "indice":{"Suspect":{"raison":"ratio sous le seuil"}},
  "artefacts":[{"nom":"crop.png","media_type":"image/png","chemin_bundle":"analysis/contrast/ab.png","sha256":"ab",
  "contenu_base64":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="}],
  "empreinte_entree":"e1"},
 {"plugin":"images","version_plugin":"0.1.0","version_modele":null,"tests":["1.2.1","1.3.1","1.7.1"],
  "sujet":{"Media":{"url":"https://exemple.fr/soldes.png"}},"portee":"Mesuree",
  "mesures":{"type_noeud":"img","nom_accessible":"soldes.png","dans_lien":true,"occurrences_site":3,
  "regles":["alt_nom_fichier"]},
  "indice":{"Suspect":{"raison":"alt_nom_fichier"}},"artefacts":[],"empreinte_entree":"e2"},
 {"plugin":"images","version_plugin":"0.1.0","version_modele":null,"tests":["1.3.1","1.8.1"],
  "sujet":{"Media":{"url":"https://exemple.fr/soldes.png"}},"portee":"Estimee",
  "mesures":{"type_noeud":"","dans_lien":false,"occurrences_site":0,"ocr":{"moteur":"absent","preuve_manquante":"modèle absent"}},
  "indice":"Neutre","artefacts":[],"empreinte_entree":"e2"},
 {"plugin":"lang","tests":["8.4.1"],"sujet":"Page","portee":"Mesuree","mesures":{},"indice":null,"artefacts":[],"empreinte_entree":"e3"}]"##;

const REOUVERTURE: &str = r#"{"global":{"taux_reouverture_percent":12.5,"rouvertes":1,"signalees":8,"indeterminables":0},"top_10_criteres":[{"critere_id":"3.2","taux_reouverture_percent":50.0,"rouvertes":1,"signalees":2}]}"#;

/// La page telle que `review::page` la sert, file SEO chargée et dépliée.
fn page() -> String {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rgaa-api/src");
    let read = |name: &str| std::fs::read_to_string(src.join(name)).expect(name);
    let rust = read("review.rs");
    let html = rust
        .split_once("pub(crate) async fn page")
        .and_then(|(_, rest)| rest.split_once("r##\""))
        .and_then(|(_, rest)| rest.split_once("\"##"))
        .expect("gabarit HTML de review::page")
        .0;
    let mock = format!(
        "window.fetch=async u=>{{const json=b=>new Response(b,{{headers:{{'Content-Type':'application/json'}}}});\
         if(String(u).startsWith('/review/seo/'))return json({FILE:?});\
         if(String(u).startsWith('/review/reouverture'))return json({REOUVERTURE:?});\
         if(String(u).startsWith('/review/preuves/'))return json({PREUVES:?});\
         return new Response('',{{status:404}})}};"
    );
    // Les `<details>` fermés masquent leurs pages aux moteurs : on les ouvre à l'insertion.
    let go = "new MutationObserver(()=>document.querySelectorAll('#queue details').forEach(d=>d.open=true))\
              .observe(document.querySelector('#queue'),{childList:true});\
              new MutationObserver(()=>document.querySelectorAll('#preuves details').forEach(d=>d.open=true))\
              .observe(document.querySelector('#preuves'),{childList:true});\
              document.querySelector('#audit-id').value='audit-1';\
              document.querySelector('#audit').requestSubmit();";
    html.replace(
        "<!--MODE-->",
        "Mode : Souverain · Envoi externe : désactivé",
    )
    .replace(
        "</body>",
        &format!(
            "<script>{mock}</script><script>{}{}{}</script><script>{go}</script></body>",
            read("review_seo.js"),
            read("review_reouverture.js"),
            read("review_preuves.js")
        ),
    )
}

fn serve(body: String) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream
                .write_all(head.as_bytes())
                .and_then(|()| stream.write_all(body.as_bytes()));
        }
    });
    Ok(port)
}

#[tokio::test]
async fn revue_seo_page_has_no_detected_non_conformity() {
    if !rgaa_test_corpus::e2e::enabled("revue_seo_page") {
        return;
    }
    rgaa_test_corpus::e2e::allow_private_network();
    let port = serve(page()).expect("serveur de la page");
    let url = format!("http://127.0.0.1:{port}/review");

    let mut server = ObscuraBridge::new()
        .with_ephemeral_port()
        .expect("port CDP libre");
    server
        .start_server()
        .await
        .expect("démarrage du serveur CDP d'Obscura");

    // Témoin : sans file rendue, un audit propre ne prouverait rien.
    let rendu = server
        .observe_with_init_script(
            &url,
            "",
            std::time::Duration::from_secs(2),
            "JSON.stringify([document.querySelectorAll('#queue fieldset').length,\
             document.querySelector('#pending').textContent,\
             document.querySelector('#queue').textContent.includes('Retenu par relectrice@agence.fr'),\
             document.querySelectorAll('#preuves article').length,\
             document.querySelector('#preuves img')?.getAttribute('alt') ?? '',\
             (document.querySelector('#preuves').textContent.match(/« soldes\\.png » \\(dans un lien\\)/g)||[]).length])",
        )
        .await
        .expect("lecture de la file rendue");
    eprintln!("file rendue : {rendu}");
    let rendu = rendu["result"]["value"].as_str().unwrap_or_default();
    assert!(
        rendu.starts_with("[3,") && rendu.contains("non relus : 1") && rendu.contains("true,3,"),
        "la file SEO simulée doit être rendue (3 pages, 1 « à revoir » non relu, décision reprise) : {rendu}"
    );
    assert!(
        rendu.contains("Capture de l’élément mesuré a.plus") && rendu.ends_with(",2]"),
        "les preuves contrast et images doivent être rendues, la vignette avec son alternative, \
         et la preuve OCR doit reprendre le nom accessible de la preuve des règles : {rendu}"
    );

    let bridge = Arc::new(server);
    let binary = bridge.binary_path().to_string();
    let mut axe = bridge
        .run_axe_batch(vec![url.clone()], 1)
        .await
        .expect("run_axe_batch");
    let violations = axe.remove(&url).expect("résultat axe");
    let mut echecs: Vec<String> = AxeMapper::map(&violations)
        .expect("mapping axe")
        .into_iter()
        .filter(|(_, r)| r.status == CriterionStatus::Fail)
        .map(|(id, r)| format!("axe {id} : {:?}", r.violations))
        .collect();

    let snippets: HashMap<String, String> = GapFixRules::snippets()
        .iter()
        .map(|(id, s)| (id.clone(), (*s).to_string()))
        .collect();
    let mut probes = ObscuraBridge::run_gap_fix_batch(binary, vec![url.clone()], snippets, 1)
        .await
        .expect("run_gap_fix_batch");
    let raw = probes.remove(&url).expect("résultat des sondes");
    echecs.extend(
        GapFixRules::parse_results(&raw)
            .into_iter()
            .filter(|(_, r)| r.status == CriterionStatus::Fail)
            .map(|(id, r)| format!("sonde {id} : {:?}", r.violations)),
    );
    assert!(echecs.is_empty(), "non-conformités détectées : {echecs:#?}");
}

/// `/rgaa:contraste` et `/rgaa:images` sur la page de revue chargée avec les preuves de fixture :
/// ni l'un ni l'autre ne doit marquer un de ses éléments `Suspect`. Le plugin `images` tourne sans
/// modèle (règles seules, OCR et CLIP en « preuve manquante » neutre) : rien n'est téléchargé.
#[tokio::test]
async fn revue_page_has_no_suspect_contrast_or_image_proof() {
    if !rgaa_test_corpus::e2e::enabled("revue_seo_page") {
        return;
    }
    rgaa_test_corpus::e2e::allow_private_network();
    let port = serve(page()).expect("serveur de la page");
    let url = format!("http://127.0.0.1:{port}/review");

    let mut server = ObscuraBridge::new()
        .with_ephemeral_port()
        .expect("port CDP libre");
    server
        .start_server()
        .await
        .expect("démarrage du serveur CDP d'Obscura");
    let capture = server
        .capture_analysis_page(&url)
        .await
        .expect("capture de la page de revue");
    // Comme `run_analysis_plugin` : le plugin images lit la liste d'images que la capture lui prépare.
    let mut dom: serde_json::Value =
        serde_json::from_str(&capture.dom_snapshot.json).expect("DOM de la capture");
    dom["images"] = dom["images_for_plugins"].clone();
    let dom_images = DomSnapshot::new(dom.to_string());
    // La page n'a qu'une vignette `data:` et l'URL locale est refusée par le récupérateur de même
    // origine (la production retombe alors sur celui-ci) : rien à télécharger.
    let resources = NoopResourceFetcher;
    let page = PageCapture {
        url: &url,
        dom_snapshot: &capture.dom_snapshot,
        ax_tree: Some(&capture.ax_tree),
        screenshot: Some(&capture.screenshot),
        dpr: capture.dpr,
        resources: &resources,
        lang_declared: capture.lang_declared.as_deref(),
        frames: &[],
    };
    let page_images = PageCapture {
        dom_snapshot: &dom_images,
        ..page
    };
    let options = PluginOptions::default();
    let contraste = ContrastPlugin
        .analyze(&page, &options)
        .await
        .expect("plugin contrast sur la page de revue");
    let images = ImagesPlugin::new()
        .analyze(&page_images, &options)
        .await
        .expect("plugin images sur la page de revue");

    // Témoins : sans eux, un plugin muet ou une page sans preuve rendue passerait à vide.
    assert!(
        !contraste.is_empty(),
        "le plugin contrast doit mesurer le texte de la page de revue"
    );
    assert!(
        images
            .iter()
            .any(|p| p.mesures["nom_accessible"] == "Capture de l’élément mesuré a.plus"),
        "la vignette d'une preuve de fixture doit être rendue et vue par le plugin images : {images:#?}"
    );

    let suspectes: Vec<String> = contraste
        .iter()
        .chain(&images)
        .filter(|p: &&Preuve| matches!(p.indice, Some(Indice::Suspect { .. })))
        .map(|p| format!("{} {:?} : {:?}", p.plugin, p.sujet, p.indice))
        .collect();
    assert!(
        suspectes.is_empty(),
        "preuves Suspect sur la page de revue : {suspectes:#?}"
    );
}
