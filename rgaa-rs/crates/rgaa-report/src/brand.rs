//! Validated cabinet branding shared by HTML reports and declarations (PRD F-VEI-3).
//!
//! An agency stores it in a `marque.toml` next to its `catalogue.toml`
//! (`RGAA_COMPTE_MARQUE`):
//!
//! ```toml
//! nom = "Agence Exemple"
//! couleur_principale = "#123456"
//! couleur_secondaire = "#234567"
//! logo = "logo.png"                 # optional, relative to this file
//! logo_alt = "Logo Agence Exemple"  # required with `logo`
//! coordonnees = "contact@agence.example"
//! mentions = "SIRET 123 456 789"
//! police = "Avenir Next"
//! introduction = "Rapport réalisé pour le service Exemple."
//! conclusion = "Contactez l’agence pour toute question."
//! mention_preparation = true
//! ```

use std::{
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

use base64::Engine as _;
use serde::{Deserialize, Deserializer, Serialize};

use crate::declaration::echappe;
use crate::ReportError;

const MAX_LOGO_BYTES: usize = 1_048_576;
const MAX_BRAND_FILE_BYTES: u64 = 65_536;
/// RGAA 4.1.2 criterion 3.2, normal-size text.
const MIN_CONTRAST: f64 = 4.5;

/// Cabinet identity applied to generated HTML (and therefore Chromium PDFs).
#[derive(Debug, Clone, Serialize)]
pub struct CabinetBrand {
    pub(crate) name: String,
    pub(crate) logo_data_uri: Option<String>,
    pub(crate) logo_alt: Option<String>,
    pub(crate) primary_color: String,
    pub(crate) secondary_color: String,
    pub(crate) coordonnees: Option<String>,
    pub(crate) mentions: Option<String>,
    pub(crate) police: Option<String>,
    pub(crate) introduction: Option<String>,
    pub(crate) conclusion: Option<String>,
    pub(crate) mention_preparation: bool,
}

/// A logo supplied either as a data URI or as a local file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BrandLogo {
    DataUri(String),
    Path(PathBuf),
}

impl CabinetBrand {
    /// Validates cabinet settings before they reach HTML or CSS. A logo comes
    /// with its text alternative.
    ///
    /// Logo paths are local file access: only pass paths from trusted settings.
    ///
    /// # Errors
    ///
    /// Returns [`ReportError::InvalidInput`] when a name, color, contrast, or logo is invalid,
    /// or [`ReportError::LogoIo`] when the logo file cannot be read.
    #[must_use = "utiliser la configuration validée ou traiter l’erreur"]
    pub fn new(
        name: impl Into<String>,
        logo: Option<(BrandLogo, String)>,
        primary_color: impl Into<String>,
        secondary_color: impl Into<String>,
    ) -> Result<Self, ReportError> {
        let name = name.into();
        let primary_color = primary_color.into();
        let secondary_color = secondary_color.into();
        if name.trim().is_empty() || name.len() > 200 {
            return Err(ReportError::invalid_input(
                "nom du cabinet vide ou trop long",
            ));
        }
        for (role, color) in [
            ("principale", &primary_color),
            ("secondaire", &secondary_color),
        ] {
            if !valid_color(color) {
                return Err(ReportError::invalid_input(format!(
                    "couleur {role} de marque invalide (format #RRGGBB requis)"
                )));
            }
            // The colours only ever sit behind white header text.
            let ratio = contrast_ratio("#FFFFFF", color);
            if ratio < MIN_CONTRAST {
                return Err(ReportError::invalid_input(format!(
                    "couleur {role} {color} refusée : contraste {:.2}:1 avec le texte blanc de \
                     l'en-tête, minimum {MIN_CONTRAST}:1 (RGAA 3.2). Choisissez une teinte plus foncée.",
                    // Truncated, so a refused 4.499 never prints as "4.50".
                    (ratio * 100.0).floor() / 100.0
                )));
            }
        }
        let (logo_data_uri, logo_alt) = match logo {
            Some((logo, alt)) => {
                if alt.trim().is_empty() || alt.len() > 200 {
                    return Err(ReportError::invalid_input(
                        "texte alternatif du logo vide ou trop long (RGAA 1.1)",
                    ));
                }
                (Some(logo_data_uri(logo)?), Some(alt))
            }
            None => (None, None),
        };
        Ok(Self {
            name,
            logo_data_uri,
            logo_alt,
            primary_color,
            secondary_color,
            coordonnees: None,
            mentions: None,
            police: None,
            introduction: None,
            conclusion: None,
            mention_preparation: false,
        })
    }

    /// Loads an agency's `marque.toml` (see the module documentation).
    ///
    /// # Errors
    ///
    /// Returns [`ReportError`] when the file or logo cannot be read or a setting is refused.
    #[must_use = "utiliser la configuration validée ou traiter l’erreur"]
    pub fn charger(path: &Path) -> Result<Self, ReportError> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fichier {
            nom: String,
            couleur_principale: String,
            couleur_secondaire: String,
            logo: Option<PathBuf>,
            logo_alt: Option<String>,
            #[serde(default)]
            coordonnees: Option<String>,
            #[serde(default)]
            mentions: Option<String>,
            #[serde(default)]
            police: Option<String>,
            #[serde(default)]
            introduction: Option<String>,
            #[serde(default)]
            conclusion: Option<String>,
            #[serde(default)]
            mention_preparation: bool,
        }

        let invalid = |error: String| {
            ReportError::invalid_input(format!("marque {} : {error}", path.display()))
        };
        let mut source = String::new();
        std::fs::File::open(path)
            .and_then(|file| {
                file.take(MAX_BRAND_FILE_BYTES + 1)
                    .read_to_string(&mut source)
            })
            .map_err(|error| invalid(error.to_string()))?;
        if source.len() as u64 > MAX_BRAND_FILE_BYTES {
            return Err(invalid("fichier trop volumineux (max. 64 Kio)".into()));
        }
        let fichier: Fichier = toml::from_str(&source).map_err(|e| invalid(e.to_string()))?;
        let logo = match (fichier.logo, fichier.logo_alt) {
            (Some(logo), Some(alt)) => {
                let dossier = path.parent().unwrap_or(Path::new(""));
                Some((BrandLogo::Path(dossier.join(logo)), alt))
            }
            (None, None) => None,
            (Some(_), None) => return Err(invalid("logo sans texte alternatif (logo_alt)".into())),
            (None, Some(_)) => return Err(invalid("logo_alt sans logo".into())),
        };
        let mut brand = Self::new(
            fichier.nom,
            logo,
            fichier.couleur_principale,
            fichier.couleur_secondaire,
        )?;
        for (label, value, max) in [
            ("coordonnées", fichier.coordonnees.as_ref(), 500),
            ("mentions", fichier.mentions.as_ref(), 2_000),
            ("introduction", fichier.introduction.as_ref(), 2_000),
            ("conclusion", fichier.conclusion.as_ref(), 2_000),
        ] {
            if value.is_some_and(|text| text.len() > max) {
                return Err(invalid(format!("{label} trop long (max. {max} octets)")));
            }
        }
        if fichier
            .police
            .as_ref()
            .is_some_and(|font| !valid_font(font))
        {
            return Err(invalid("police invalide (lettres, chiffres, espaces, virgules, tirets et soulignés uniquement)".into()));
        }
        brand.coordonnees = fichier.coordonnees;
        brand.mentions = fichier.mentions;
        brand.introduction = fichier.introduction;
        brand.conclusion = fichier.conclusion;
        brand.police = fichier.police;
        brand.mention_preparation = fichier.mention_preparation;
        Ok(brand)
    }

    /// Header colours; they must survive printing, or white text lands on white paper.
    pub fn style_html(&self) -> String {
        format!(
            "<style>{}header {{ background: linear-gradient(135deg, {}, {}); color: #fff; \
             -webkit-print-color-adjust: exact; print-color-adjust: exact; }} \
             header .meta {{ opacity: 1; }} .brand-logo {{ max-height: 3rem; max-width: 12rem; \
             background: #fff; padding: 0.25rem; vertical-align: middle; }}</style>",
            self.police.as_deref().map_or_else(String::new, |font| {
                format!("body {{ font-family: {font}, sans-serif; }} ")
            }),
            self.primary_color,
            self.secondary_color
        )
    }

    /// Escaped logo and name.
    pub fn identity_html(&self) -> String {
        let logo = match (&self.logo_data_uri, &self.logo_alt) {
            (Some(uri), Some(alt)) => format!(
                "<img class=\"brand-logo\" alt=\"{}\" src=\"{uri}\"> ",
                echappe(alt)
            ),
            _ => String::new(),
        };
        format!("{logo}{}", echappe(&self.name))
    }

    /// Renders optional header details as escaped HTML text.
    pub(crate) fn header_details_html(&self) -> String {
        let mut html = String::new();
        for (class, value) in [
            ("brand-introduction", self.introduction.as_deref()),
            ("brand-coordinates", self.coordonnees.as_deref()),
            ("brand-legal", self.mentions.as_deref()),
        ] {
            if let Some(value) = value.filter(|value| !value.trim().is_empty()) {
                html.push_str(&format!("<p class=\"{class}\">{}</p>", echappe(value)));
            }
        }
        html
    }

    /// Renders optional closing details as escaped HTML text.
    pub(crate) fn closing_details_html(&self) -> String {
        let mut html = self
            .conclusion
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .map_or_else(String::new, |value| {
                format!("<p class=\"brand-conclusion\">{}</p>", echappe(value))
            });
        if self.mention_preparation {
            html.push_str("<p class=\"brand-preparation\">Préparé avec Holo-RGAA</p>");
        }
        html
    }
}

impl<'de> Deserialize<'de> for CabinetBrand {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct SerializedBrand {
            name: String,
            logo_data_uri: Option<String>,
            logo_alt: Option<String>,
            primary_color: String,
            secondary_color: String,
            #[serde(default)]
            coordonnees: Option<String>,
            #[serde(default)]
            mentions: Option<String>,
            #[serde(default)]
            police: Option<String>,
            #[serde(default)]
            introduction: Option<String>,
            #[serde(default)]
            conclusion: Option<String>,
            #[serde(default)]
            mention_preparation: bool,
        }

        let raw = SerializedBrand::deserialize(deserializer)?;
        if raw.logo_data_uri.is_some() && raw.logo_alt.is_none() {
            return Err(serde::de::Error::custom("logo sans texte alternatif"));
        }
        let mut brand = Self::new(
            raw.name,
            raw.logo_data_uri
                .zip(raw.logo_alt)
                .map(|(uri, alt)| (BrandLogo::DataUri(uri), alt)),
            raw.primary_color,
            raw.secondary_color,
        )
        .map_err(serde::de::Error::custom)?;
        if raw.police.as_ref().is_some_and(|font| !valid_font(font)) {
            return Err(serde::de::Error::custom("police invalide"));
        }
        for (label, value, max) in [
            ("coordonnées", raw.coordonnees.as_ref(), 500),
            ("mentions", raw.mentions.as_ref(), 2_000),
            ("introduction", raw.introduction.as_ref(), 2_000),
            ("conclusion", raw.conclusion.as_ref(), 2_000),
        ] {
            if value.is_some_and(|text| text.len() > max) {
                return Err(serde::de::Error::custom(format!("{label} trop long")));
            }
        }
        brand.coordonnees = raw.coordonnees;
        brand.mentions = raw.mentions;
        brand.police = raw.police;
        brand.introduction = raw.introduction;
        brand.conclusion = raw.conclusion;
        brand.mention_preparation = raw.mention_preparation;
        Ok(brand)
    }
}

fn valid_color(value: &str) -> bool {
    value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn valid_font(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b" ,_-".contains(&byte))
}

pub(crate) fn contrast_ratio(foreground: &str, background: &str) -> f64 {
    fn luminance(color: &str) -> f64 {
        let r = u8::from_str_radix(&color[1..3], 16).unwrap_or(0);
        let g = u8::from_str_radix(&color[3..5], 16).unwrap_or(0);
        let b = u8::from_str_radix(&color[5..7], 16).unwrap_or(0);
        let linear = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }
    let (a, b) = (luminance(foreground), luminance(background));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn logo_data_uri(logo: BrandLogo) -> Result<String, ReportError> {
    let (mime, bytes) = match logo {
        BrandLogo::DataUri(uri) => {
            let (mime, encoded) = ["image/png", "image/jpeg", "image/webp"]
                .iter()
                .find_map(|mime| {
                    uri.strip_prefix(&format!("data:{mime};base64,"))
                        .map(|s| (*mime, s))
                })
                .ok_or_else(|| {
                    ReportError::invalid_input(
                        "logo : seuls PNG, JPEG et WebP en base64 sont acceptés",
                    )
                })?;
            if encoded.len() > MAX_LOGO_BYTES.div_ceil(3) * 4 {
                return Err(ReportError::invalid_input(
                    "logo trop volumineux (max. 1 Mio)",
                ));
            }
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|_| ReportError::invalid_input("logo base64 invalide"))?;
            (mime, bytes)
        }
        BrandLogo::Path(path) => read_logo(&path)?,
    };
    if bytes.is_empty() || bytes.len() > MAX_LOGO_BYTES || !matches_logo(mime, &bytes) {
        return Err(ReportError::invalid_input(
            "logo vide, trop volumineux (max. 1 Mio) ou type de fichier incohérent",
        ));
    }
    let format = match mime {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" => image::ImageFormat::Jpeg,
        "image/webp" => image::ImageFormat::WebP,
        _ => {
            return Err(ReportError::invalid_input(
                "type de logo non pris en charge",
            ));
        }
    };
    let mut reader = image::ImageReader::with_format(Cursor::new(&bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|error| ReportError::invalid_input(format!("logo image invalide : {error}")))?;
    Ok(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

fn read_logo(path: &Path) -> Result<(&'static str, Vec<u8>), ReportError> {
    let metadata = std::fs::metadata(path).map_err(|source| ReportError::LogoIo {
        path: path.to_path_buf(),
        source,
    })?;
    if !metadata.is_file() || metadata.len() > MAX_LOGO_BYTES as u64 {
        return Err(ReportError::invalid_input(
            "logo trop volumineux ou chemin non fichier (max. 1 Mio)",
        ));
    }
    let file = std::fs::File::open(path).map_err(|source| ReportError::LogoIo {
        path: path.to_path_buf(),
        source,
    })?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_LOGO_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| ReportError::LogoIo {
            path: path.to_path_buf(),
            source,
        })?;
    if bytes.len() > MAX_LOGO_BYTES {
        return Err(ReportError::invalid_input(
            "logo trop volumineux (max. 1 Mio)",
        ));
    }
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return Err(ReportError::invalid_input(
            "type de logo non pris en charge",
        ));
    };
    Ok((mime, bytes))
}

fn matches_logo(mime: &str, bytes: &[u8]) -> bool {
    match mime {
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => bytes.starts_with(b"\xff\xd8\xff"),
        "image/webp" => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brand(name: &str, primary: &str, secondary: &str) -> Result<CabinetBrand, ReportError> {
        CabinetBrand::new(name, None, primary, secondary)
    }

    #[test]
    fn valide_couleurs_contraste_et_logo() {
        assert!(brand("<script>", "#123456", "#234567").is_ok());
        assert!(brand("Cabinet", "red;}body{", "#234567").is_err());
        assert!(brand("Cabinet", "#FFFFFF", "#234567").is_err());
        assert!(CabinetBrand::new(
            "Cabinet",
            Some((
                BrandLogo::DataUri("data:image/svg+xml;base64,PHN2Zz4=".into()),
                "Logo".into()
            )),
            "#123456",
            "#234567"
        )
        .is_err());
        for (mime, bytes) in [
            ("image/png", b"\x89PNG\r\n\x1a\n".as_slice()),
            ("image/jpeg", b"\xff\xd8\xff".as_slice()),
            ("image/webp", b"RIFF\0\0\0\0WEBPVP8 ".as_slice()),
        ] {
            let uri = format!(
                "data:{mime};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            );
            assert!(CabinetBrand::new(
                "Cabinet",
                Some((BrandLogo::DataUri(uri), "Logo".into())),
                "#123456",
                "#234567"
            )
            .is_err());
        }
        let oversized = format!("data:image/png;base64,{}", "A".repeat(1_500_000));
        assert!(CabinetBrand::new(
            "Cabinet",
            Some((BrandLogo::DataUri(oversized), "Logo".into())),
            "#123456",
            "#234567"
        )
        .is_err());
        assert!(CabinetBrand::new(
            "Cabinet",
            Some((
                BrandLogo::DataUri("data:image/png;base64,Zm9v".into()),
                "Logo".into()
            )),
            "#123456",
            "#234567"
        )
        .is_err());
        let mut png = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(1, 1)
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("PNG test valide");
        let uri = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png.into_inner())
        );
        assert!(CabinetBrand::new(
            "Cabinet",
            Some((BrandLogo::DataUri(uri), "Logo".into())),
            "#123456",
            "#234567"
        )
        .is_ok());
    }

    #[test]
    fn serde_roundtrip_revalidates_brand_fields() {
        let brand = brand("Cabinet", "#123456", "#234567").expect("marque valide");
        let json = serde_json::to_string(&brand).expect("sérialisation");
        let restored: CabinetBrand = serde_json::from_str(&json).expect("désérialisation");
        assert_eq!(restored.name, "Cabinet");
        let unsafe_json = r##"{"name":"Cabinet","logo_data_uri":null,"primary_color":"red;}body{","secondary_color":"#234567"}"##;
        assert!(serde_json::from_str::<CabinetBrand>(unsafe_json).is_err());
    }

    #[test]
    fn logo_file_error_keeps_io_source() {
        let path = std::env::temp_dir().join(format!("missing-logo-{}", std::process::id()));
        let error = CabinetBrand::new(
            "Cabinet",
            Some((BrandLogo::Path(path), "Logo".into())),
            "#123456",
            "#234567",
        )
        .expect_err("fichier absent");
        assert!(matches!(error, ReportError::LogoIo { .. }));
        assert!(std::error::Error::source(&error).is_some());
    }

    #[test]
    fn palette_refusee_nomme_la_couleur_le_ratio_et_le_seuil() {
        let message = brand("Cabinet", "#123456", "#FFCC00")
            .expect_err("jaune sous blanc")
            .to_string();
        for attendu in ["secondaire #FFCC00", "1.51:1", "minimum 4.5:1", "RGAA 3.2"] {
            assert!(message.contains(attendu), "{attendu} absent : {message}");
        }
    }

    #[test]
    fn marque_toml_exige_le_texte_alternatif_du_logo() {
        let dir = std::env::temp_dir().join(format!("marque-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dossier");
        image::DynamicImage::new_rgb8(1, 1)
            .save(dir.join("logo.png"))
            .expect("PNG");
        let base = "nom = \"Agence\"\ncouleur_principale = \"#123456\"\n\
                    couleur_secondaire = \"#234567\"\nlogo = \"logo.png\"\n";
        let fichier = dir.join("marque.toml");
        let charger = |source: String| {
            std::fs::write(&fichier, source).expect("marque.toml");
            CabinetBrand::charger(&fichier)
        };

        for sans_alt in [base.to_string(), format!("{base}logo_alt = \"  \"\n")] {
            let message = charger(sans_alt).expect_err("sans alt").to_string();
            assert!(message.contains("texte alternatif"), "{message}");
        }
        assert!(charger(format!("{base}logo_alt = \"L\"\nslogan = \"Conforme\"\n")).is_err());

        let marque =
            charger(format!("{base}logo_alt = \"Logo \\\"Agence\\\"\"\n")).expect("valide");
        assert!(marque
            .identity_html()
            .contains("alt=\"Logo &quot;Agence&quot;\" src=\"data:image/png;base64,"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn marque_toml_charge_les_details_et_la_mention_de_preparation() {
        let dir = std::env::temp_dir().join(format!("marque-details-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dossier");
        let fichier = dir.join("marque.toml");
        std::fs::write(
            &fichier,
            r##"nom = "Agence"
couleur_principale = "#123456"
couleur_secondaire = "#234567"
coordonnees = "contact@example.test"
mentions = "SIRET 123"
police = "Avenir Next"
introduction = "Introduction <b>"
conclusion = "Conclusion"
mention_preparation = true
"##,
        )
        .expect("marque.toml");

        let brand = CabinetBrand::charger(&fichier).expect("marque valide");
        assert!(brand
            .style_html()
            .contains("font-family: Avenir Next, sans-serif"));
        let details = format!(
            "{}{}",
            brand.header_details_html(),
            brand.closing_details_html()
        );
        for expected in [
            "contact@example.test",
            "SIRET 123",
            "Introduction &lt;b&gt;",
            "Conclusion",
            "Préparé avec Holo-RGAA",
        ] {
            assert!(details.contains(expected), "{expected} absent : {details}");
        }
        assert!(!details.contains("Introduction <b>"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn marque_toml_refuse_une_police_css_injectee() {
        let dir = std::env::temp_dir().join(format!("marque-police-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dossier");
        let fichier = dir.join("marque.toml");
        std::fs::write(
            &fichier,
            "nom = \"Agence\"\ncouleur_principale = \"#123456\"\n\
             couleur_secondaire = \"#234567\"\npolice = \"Avenir; body { color:red }\"\n",
        )
        .expect("marque.toml");
        assert!(CabinetBrand::charger(&fichier).is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
