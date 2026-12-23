//! P-02 §8.2 — une capture 1280×4000 est traitée en moins de 400 ms en
//! `--release`, simulation pleine page comprise (les quatre simulations).
//!
//! Lancer avec `cargo test -p rgaa-analysis-colorvision --release --test perf`.

use std::time::{Duration, Instant};

use image::{Rgba, RgbaImage};
use rgaa_analysis_colorvision::matrices::CvdKind;
use rgaa_analysis_colorvision::simulate::simulate_image;

const BUDGET: Duration = Duration::from_millis(400);

#[cfg_attr(debug_assertions, ignore = "le budget ne vaut qu'en --release")]
#[test]
fn a_1280x4000_capture_is_simulated_four_ways_within_the_budget() {
    // Capture de page : fond uni, avec une bande de contenu en dégradé (images,
    // texte anticrénelé) toutes les quatre bandes de 20 px, soit 25 % de la surface.
    let capture = RgbaImage::from_fn(1280, 4000, |x, y| {
        if (y / 20) % 4 == 0 {
            Rgba([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8, 255])
        } else {
            Rgba([250, 250, 250, 255])
        }
    });

    // Meilleur de trois passes : l'ordonnanceur peut suspendre le fil de test.
    let mut elapsed = Duration::MAX;
    let mut simulated = Vec::new();
    for _ in 0..3 {
        let start = Instant::now();
        simulated = [
            CvdKind::Deuteranopia,
            CvdKind::Protanopia,
            CvdKind::Tritanopia,
            CvdKind::Achromatopsia,
        ]
        .into_iter()
        .map(|kind| simulate_image(&capture, kind, 1.0))
        .collect::<Vec<RgbaImage>>();
        elapsed = elapsed.min(start.elapsed());
    }

    assert!(simulated
        .iter()
        .all(|image| image.dimensions() == (1280, 4000)));
    assert!(
        elapsed < BUDGET,
        "4 simulations en {elapsed:?}, budget {BUDGET:?}"
    );
}
