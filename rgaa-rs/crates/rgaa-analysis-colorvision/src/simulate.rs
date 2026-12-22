//! Applying the simulations to pixels, and perceptual hashes for chart series (P-02 §4).

use image::{GrayImage, RgbaImage};
use image_hasher::{HashAlg, HasherConfig};

use crate::matrices::{simulator, CvdKind};
use crate::Rgb8;
use rgaa_analysis::color::{encode_channel, linearize_channel};

/// Simulates one 8-bit colour. Thin wrapper kept next to the image code so
/// callers only need one module for pixel work.
pub fn simulate_rgb(colour: Rgb8, kind: CvdKind, severity: f64) -> Rgb8 {
    crate::matrices::simulate_rgb(colour, kind, severity)
}

/// `encode_channel` sans `powf` : 15 millions d'appels par simulation pleine
/// page l'en faisaient dominer le temps. Un tableau donne le code de départ de
/// chaque tranche de valeurs linéaires, et les seuils exacts (milieux entre
/// deux codes) corrigent le dernier pas. Le résultat est celui de
/// `encode_channel`.
struct Encoder {
    buckets: Vec<u8>,
    thresholds: [f64; 255],
}

impl Encoder {
    const BUCKETS: usize = 16384;

    fn new() -> Self {
        Self {
            buckets: (0..=Self::BUCKETS)
                .map(|i| encode_channel(i as f64 / Self::BUCKETS as f64))
                .collect(),
            // Valeur linéaire où le code passe de k à k+1 (sRGB encodé (k+0,5)/255).
            thresholds: std::array::from_fn(|k| {
                let encoded = (k as f64 + 0.5) / 255.0;
                if encoded <= 0.04045 {
                    encoded / 12.92
                } else {
                    ((encoded + 0.055) / 1.055).powf(2.4)
                }
            }),
        }
    }

    fn encode(&self, linear: f64) -> u8 {
        let linear = linear.clamp(0.0, 1.0);
        let mut code = usize::from(self.buckets[(linear * Self::BUCKETS as f64) as usize]);
        while code < 255 && linear >= self.thresholds[code] {
            code += 1;
        }
        code as u8
    }
}

/// Simulates a full RGBA image in linear sRGB, preserving alpha.
///
/// Channel linearisation is tabulated once per call: a 1280×4000 capture needs
/// 5 million pixels, and a `powf` per channel per pixel would dominate the
/// runtime. The matrix multiplication itself stays in `simulator`, so
/// there is still a single definition of each CVD model.
pub fn simulate_image(image: &RgbaImage, kind: CvdKind, severity: f64) -> RgbaImage {
    let linear_lut: Vec<f64> = (0..=255).map(linearize_channel).collect();
    let encoder = Encoder::new();
    let simulate = simulator(kind, severity);
    let mut out = image.clone();
    // Une capture est surtout faite d'aplats : un pixel identique au précédent
    // reprend son résultat.
    let mut previous: Option<([u8; 3], [u8; 3])> = None;
    for (source, target) in image.pixels().zip(out.pixels_mut()) {
        let rgb = [source[0], source[1], source[2]];
        let encoded = match previous {
            Some((last, encoded)) if last == rgb => encoded,
            _ => {
                let simulated = simulate([
                    linear_lut[rgb[0] as usize],
                    linear_lut[rgb[1] as usize],
                    linear_lut[rgb[2] as usize],
                ]);
                let encoded = [
                    encoder.encode(simulated[0]),
                    encoder.encode(simulated[1]),
                    encoder.encode(simulated[2]),
                ];
                previous = Some((rgb, encoded));
                encoded
            }
        };
        target.0[..3].copy_from_slice(&encoded);
    }
    out
}

/// Difference hash (dHash, 8×8 → 64 bits) of one image.
pub fn dhash(image: &GrayImage) -> u64 {
    let hasher = HasherConfig::new()
        .hash_alg(HashAlg::Gradient)
        .hash_size(8, 8)
        .to_hasher();
    let hash = hasher.hash_image(image);
    let bytes = hash.as_bytes();
    let mut out = [0u8; 8];
    if let Some(first_eight) = bytes.get(..8) {
        out.copy_from_slice(first_eight);
    }
    u64::from_le_bytes(out)
}

/// Hamming distance between two dHashes. `<= 4` means "confounded" in P-02 §4.
pub fn dhash_distance(a: &GrayImage, b: &GrayImage) -> u32 {
    (dhash(a) ^ dhash(b)).count_ones()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_encoder_agrees_with_encode_channel() {
        let encoder = Encoder::new();
        for i in 0..=200_000 {
            let linear = i as f64 / 200_000.0;
            assert_eq!(encoder.encode(linear), encode_channel(linear), "{linear}");
        }
    }

    #[test]
    fn simulation_preserves_alpha_and_dimensions() {
        let image = RgbaImage::from_pixel(3, 2, image::Rgba([255, 0, 0, 128]));
        let simulated = simulate_image(&image, CvdKind::Deuteranopia, 1.0);
        assert_eq!(simulated.dimensions(), (3, 2));
        assert_eq!(simulated.get_pixel(1, 1)[3], 128);
        let expected = crate::matrices::simulate_rgb([255, 0, 0], CvdKind::Deuteranopia, 1.0);
        let actual = simulated.get_pixel(0, 0).0;
        assert_eq!(&actual[..3], &expected);
    }

    #[test]
    fn identical_images_have_zero_hamming_distance() {
        let image = GrayImage::from_pixel(16, 16, image::Luma([42]));
        assert_eq!(dhash_distance(&image, &image), 0);
    }
}
