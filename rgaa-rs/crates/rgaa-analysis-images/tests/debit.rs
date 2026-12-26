//! Critère d'acceptation P-03 §7.2 : plus de 20 images/s en OCR et plus de
//! 50 images/s en CLIP, sur CPU 8 cœurs, en `--release`, images ≤ 768 px.
//! Ignoré par défaut (mesure de débit, modèles requis), à lancer avec
//! `cargo test -p rgaa-analysis-images --release --test debit -- --ignored --nocapture`.

#[allow(dead_code)] // seuls `dossier` et `lire` servent ici
mod support;

use image::{imageops::FilterType, DynamicImage};
use rgaa_analysis::models;
use rgaa_analysis_images::{
    clip::{ClipBackend, ClipEmbeddings},
    models as images_models,
    ocr::{OarOcrBackend, OcrBackend, OcrEngine, OcrsBackend, DEFAULT_OCR_ENGINE},
};
use std::time::Instant;
use support::{dossier, lire};

/// Les 30 images du corpus FR, ramenées à 768 px au plus (§7.2).
fn images() -> Vec<DynamicImage> {
    let dossier = dossier("tests/fixtures/ocr-fr");
    lire(&dossier)
        .iter()
        .map(|entree| {
            image::open(dossier.join(&entree.fichier))
                .expect("image du corpus")
                .resize(768, 768, FilterType::Triangle)
        })
        .collect()
}

/// Images/s d'une passe séquentielle, comme le plugin les traite.
fn debit(images: &[DynamicImage], mut analyser: impl FnMut(&DynamicImage)) -> f64 {
    analyser(&images[0]); // échauffement : initialisation des sessions ONNX
    let debut = Instant::now();
    for image in images {
        analyser(image);
    }
    images.len() as f64 / debut.elapsed().as_secs_f64()
}

#[test]
fn les_images_du_banc_de_debit_font_au_plus_768_px() {
    let images = images();
    assert_eq!(images.len(), 30);
    assert!(images.iter().all(|i| i.width() <= 768 && i.height() <= 768));
}

#[test]
#[ignore = "débit : --release, modèles OCR installés"]
fn l_ocr_par_defaut_depasse_20_images_par_seconde() {
    // Le constructeur du moteur vérifie ses propres modèles (OAR_MODELS ou OCR_MODELS).
    let repertoire = models::models_dir();
    let moteur: Box<dyn OcrBackend> =
        match DEFAULT_OCR_ENGINE {
            OcrEngine::OarOcr => OarOcrBackend::from_models_dir(&repertoire)
                .map(|m| Box::new(m) as Box<dyn OcrBackend>),
            OcrEngine::Ocrs => OcrsBackend::from_models_dir(&repertoire)
                .map(|m| Box::new(m) as Box<dyn OcrBackend>),
        }
        .unwrap_or_else(|e| panic!("{e} : lancez `rgaa models pull images`"));
    let mesure = debit(&images(), |image| {
        moteur.analyze(image).expect("inférence OCR");
    });
    eprintln!("OCR {DEFAULT_OCR_ENGINE:?} : {mesure:.1} images/s");
    assert!(mesure > 20.0, "OCR trop lent : {mesure:.1} images/s");
}

#[test]
#[ignore = "débit : --release, modèles CLIP installés"]
fn clip_depasse_50_images_par_seconde() {
    if !images_models::CLIP_MODELS.iter().all(models::is_present) {
        panic!("modèles CLIP absents : lancez `rgaa models pull images`");
    }
    let moteur = ClipEmbeddings::from_models_dir(&models::models_dir()).expect("CLIP local");
    let alts: Vec<String> = ["Rapport annuel", "Recette", "Métro", "Météo", "Facture"]
        .map(str::to_owned)
        .to_vec();
    let mesure = debit(&images(), |image| {
        moteur
            .analyze(image, "une photo", &alts)
            .expect("inférence CLIP");
    });
    eprintln!("CLIP : {mesure:.1} images/s");
    assert!(mesure > 50.0, "CLIP trop lent : {mesure:.1} images/s");
}
