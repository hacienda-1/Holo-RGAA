//! pHash (image_hasher) pour le dédoublonnage et le cache de décision (P-03 §3).

use image::DynamicImage;
use image_hasher::{FilterType, HashAlg, HasherConfig};
use rgaa_analysis::{analysis_error, Result};

pub use rgaa_core::phash::{distance, sont_des_copies, DISTANCE_MAX_REPETITION};

/// Empreinte perceptuelle 8×8 (64 bits), stable pour les copies redimensionnées.
///
/// # Errors
///
/// Renvoie [`rgaa_analysis::RgaaError::Analysis`] si la taille de hash produite
/// n'est pas 64 bits.
pub fn calculer(image: &DynamicImage) -> Result<u64> {
    let hasher = HasherConfig::new()
        .hash_size(8, 8)
        .resize_filter(FilterType::Lanczos3)
        // pHash = DCT + médiane (image_hasher n'a pas de variante `PHash`).
        .hash_alg(HashAlg::Median)
        .preproc_dct()
        .to_hasher();
    let bytes = hasher.hash_image(image).as_bytes().to_vec();
    let tableau: [u8; 8] = bytes.try_into().map_err(|bytes: Vec<u8>| {
        analysis_error(
            "images",
            format!("pHash de taille inattendue : {}", bytes.len()),
        )
    })?;
    Ok(u64::from_be_bytes(tableau))
}
