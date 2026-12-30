//! Distance entre pHash d'images, partagée par le plugin images (dédoublonnage)
//! et le réaudit (appariement des findings, #451).

/// Deux images dont la distance de Hamming est ≤ 6 comptent comme des copies.
pub const DISTANCE_MAX_REPETITION: u32 = 6;

/// Distance de Hamming entre deux pHash.
#[must_use]
pub fn distance(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

/// Vrai quand deux images sont des copies au sens de la spec.
#[must_use]
pub fn sont_des_copies(a: u64, b: u64) -> bool {
    distance(a, b) <= DISTANCE_MAX_REPETITION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_of_known_bit_patterns() {
        // Valeurs arithmétiques indépendantes de image_hasher.
        assert_eq!(distance(0b0000, 0b0000), 0);
        assert_eq!(distance(0b0000, 0b1111), 4);
        assert_eq!(distance(0b1010, 0b0110), 2);
    }
}
