//! Comparaison locale d’instantanés publics, sans transfert des exports privés.
use crate::{pages, schema, Instantane, Sortie, Verdict};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use url::Url;

fn publique(s: &str) -> Option<Url> {
    let mut url = Url::parse(s).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
    {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}

/// Prépare uniquement les preuves nécessaires au classement dans le navigateur.
///
/// # Errors
/// Refuse les origines invalides et les lots dépassant 50 pages.
pub fn preparer(mut i: Instantane) -> Result<Value, &'static str> {
    let site =
        publique(&i.site).ok_or("Origine HTTP(S) sans identifiants ni paramètres requise")?;
    let total = i.pages.len();
    if total > 50 {
        return Err("Sélectionner au maximum 50 pages par site");
    }
    let mut vues = BTreeSet::new();
    i.pages.retain_mut(|p| {
        let destination = p
            .redirections
            .last()
            .filter(|s| s.statut == 200)
            .map_or(p.url.as_str(), |s| s.url.as_str());
        let Some(url) = publique(destination) else {
            return false;
        };
        if url.origin() != site.origin()
            || p.statut != 200
            || p.html_tronque
            || p.html.trim().is_empty()
            || !vues.insert(url.clone())
        {
            return false;
        }
        p.url = url.into();
        true
    });
    // Appliquer les mêmes seuils aux sites, indépendamment des réglages de chaque agence.
    i.seuils = crate::Seuils::default();
    let ctx = pages::analyser(&i);
    let mut sortie = Sortie::new();
    pages::evaluer(&i, &ctx, &mut sortie);
    schema::evaluer(&i, &ctx, &mut sortie);
    let mut pages = Vec::new();
    for p in ctx.pages {
        let url = &p.page.url;
        let mut preuves = json!({});
        for id in ["O01", "O02", "A06", "G04"] {
            let mut lignes = sortie.resultats.iter().filter(|r| {
                r.controle == id
                    && (r.sujet == *url
                        || (id == "G04"
                            && r.sujet
                                .strip_prefix(url)
                                .is_some_and(|s| s.starts_with('#'))))
            });
            let Some(r) = lignes.next() else { continue };
            if lignes.next().is_some()
                || (id == "G04" && p.brut.jsonld.iter().any(Result::is_err))
                || (id == "A06" && r.valeurs["accord"] != true)
            {
                continue;
            }
            let present = match r.verdict {
                Verdict::Conforme | Verdict::RienASignaler => true,
                Verdict::NonConforme | Verdict::ARevoir => false,
                _ => continue,
            };
            preuves[id] = json!({"present":present,"valeurs":r.valeurs,"sujet":r.sujet});
        }
        pages.push(json!({"url":url,"titre":p.brut.titles.first(),"h1":p.brut.titres.iter().find(|t|t.0==1).map(|t|&t.1),"lang":p.brut.langue,"preuves":preuves}));
    }
    Ok(
        json!({"site":site.origin().ascii_serialization(),"date":i.date,"exclues":total-pages.len(),"pages":pages}),
    )
}

/// Génère un fichier autonome. Les données sont du JSON inerte, jamais du balisage.
#[must_use]
pub fn tableau(sites: &[Value]) -> String {
    let donnees = json!(sites).to_string().replace('<', "\\u003c");
    include_str!("comparaison.html").replacen("DONNEES_ICI", &donnees, 1)
}

#[test]
fn limite_la_comparaison_aux_pages_completes_et_uniques() {
    let pages = ["https://a.test/", "https://a.test/#ancre", "https://b.test/", "https://a.test/?secret=1", "https://a.test/prive"].map(|url|json!({"url":url,"statut":if url.ends_with("prive"){403}else{200},"html":"<title>&lt;/script&gt;</title>"}));
    let i = crate::lire(
        json!({"site":"https://a.test","date":"2026-12-17","pages":pages})
            .to_string()
            .as_bytes(),
    )
    .unwrap();
    let site = preparer(i).unwrap();
    assert_eq!(site["exclues"], 4);
    assert_eq!(site["pages"][0]["preuves"]["O01"]["present"], true);
    assert!(!tableau(&[site]).contains("\"</script>"));
}
