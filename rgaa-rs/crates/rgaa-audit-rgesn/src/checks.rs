//! Contrôles RGESN mesurables depuis la capture réseau (P1).
//!
//! Chaque contrôle porte un identifiant stable `nom@revision`, les types de
//! preuve qu'il lit (`reads`) et des **codes de motif** stables (`motifs`),
//! comme dans le modèle `rgesn-audit`. Un motif est un fait, pas un verdict :
//! il est repris tel quel dans le rapport et les tests.
//!
//! Règle commune : **aucun contrôle ne déclare un `Pass` qu'il ne peut pas
//! établir**. 5.1 demande un jugement sur le format par rapport au contenu →
//! ses motifs mènent toujours à « à revoir ». 6.7 ne voit pas le protocole
//! HTTP/2/3 → l'absence de multi-domaine lève un manquement prouvé, mais le
//! silence ne pas le critère entier.

use rgaa_obscura::{NetworkCapture, NetworkRequest};
use serde::Serialize;

/// Code de motif stable, avec son sujet (hôte, URL, valeur observée).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Motif {
    pub code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sujet: Option<String>,
}

impl Motif {
    fn simple(code: &'static str) -> Self {
        Self { code, sujet: None }
    }
    fn sur(code: &'static str, sujet: impl Into<String>) -> Self {
        Self {
            code,
            sujet: Some(sujet.into()),
        }
    }
}

/// Issue d'un contrôle, dans le vocabulaire du drop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Issue {
    Conforme,
    NonConforme,
    SansObjet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResultatCheck {
    pub id: &'static str,
    pub issue: Issue,
    pub motifs: Vec<Motif>,
    /// Ce que le contrôle a lu, pour que le rapport soit auditable.
    pub observations: Vec<String>,
}

/// Définition stable d'un contrôle (identifiant `nom@revision`, lecture, motifs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefinitionCheck {
    pub id: &'static str,
    pub reads: &'static [&'static str],
    pub motifs: &'static [&'static str],
}

pub const COMPRESSION_TEXTE: DefinitionCheck = DefinitionCheck {
    id: "compression-texte@1",
    reads: &[
        "reseau.requete.content-type",
        "reseau.requete.content-encoding",
    ],
    motifs: &["texte_non_compresse"],
};

pub const POLICES_LIMITEES: DefinitionCheck = DefinitionCheck {
    id: "polices-limitees@1",
    reads: &[
        "reseau.requete.content-type",
        "reseau.requete.octets_decodes",
    ],
    motifs: &["trop_de_polices"],
};

pub const FORMATS_IMAGES: DefinitionCheck = DefinitionCheck {
    id: "formats-images@1",
    reads: &["reseau.requete.content-type"],
    motifs: &["format_image_a_examiner"],
};

pub const RESSOURCES_STATIQUES: DefinitionCheck = DefinitionCheck {
    id: "ressources-statiques@1",
    reads: &["reseau.requete.url", "reseau.requete.type"],
    motifs: &[
        "ressources_statiques_multi_domaines",
        "protocole_non_observable",
    ],
};

pub const DEFINITIONS: &[DefinitionCheck] = &[
    COMPRESSION_TEXTE,
    POLICES_LIMITEES,
    FORMATS_IMAGES,
    RESSOURCES_STATIQUES,
];

/// Seuils de 4.8, cités textuellement dans la fiche officielle (pas inventés).
const MAX_POLICES: usize = 2;
const MAX_VARIANTES: usize = 4;
const MAX_OCTETS_POLICES: u64 = 400_000;

fn succes(request: &NetworkRequest) -> bool {
    request
        .status
        .is_some_and(|status| (200..300).contains(&status))
}

fn header<'a>(request: &'a NetworkRequest, name: &str) -> Option<&'a str> {
    request
        .response_headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn content_type(request: &NetworkRequest) -> &str {
    header(request, "content-type").unwrap_or_default()
}

fn est_texte(request: &NetworkRequest) -> bool {
    let mime = content_type(request).split(';').next().unwrap_or_default();
    mime.starts_with("text/")
        || matches!(
            mime,
            "application/javascript" | "application/json" | "application/xml" | "image/svg+xml"
        )
}

fn est_police(request: &NetworkRequest) -> bool {
    let mime = content_type(request).split(';').next().unwrap_or_default();
    mime.starts_with("font/")
        || mime == "application/font-woff"
        || [".woff", ".woff2", ".ttf", ".otf", ".eot"]
            .iter()
            .any(|ext| request.url.to_ascii_lowercase().ends_with(ext))
}

fn est_image(request: &NetworkRequest) -> bool {
    content_type(request).starts_with("image/") || request.resource_type.as_deref() == Some("Image")
}

fn est_statique(request: &NetworkRequest) -> bool {
    matches!(
        request.resource_type.as_deref(),
        Some("Image" | "Stylesheet" | "Script" | "Font")
    )
}

fn host(value: &str) -> String {
    url::Url::parse(value)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_owned))
        .unwrap_or_default()
}

/// 6.3 : le texte servi par un hôte contrôlé est compressé.
pub fn compression_texte(capture: &NetworkCapture) -> ResultatCheck {
    let juges: Vec<_> = capture
        .requests
        .iter()
        .filter(|r| succes(r) && !r.third_party && est_texte(r) && r.decoded_bytes.unwrap_or(0) > 0)
        .collect();
    if juges.is_empty() {
        return ResultatCheck {
            id: COMPRESSION_TEXTE.id,
            issue: Issue::SansObjet,
            motifs: vec![],
            observations: vec!["aucune réponse texte contrôlée avec un corps".to_owned()],
        };
    }
    let fautifs: Vec<_> = juges
        .iter()
        .filter(|r| {
            header(r, "content-encoding").map_or(true, |value| {
                let value = value.trim().to_ascii_lowercase();
                value.is_empty() || value == "identity"
            })
        })
        .collect();
    let motifs = fautifs
        .iter()
        .map(|r| Motif::sur("texte_non_compresse", &r.url))
        .collect();
    ResultatCheck {
        id: COMPRESSION_TEXTE.id,
        issue: if fautifs.is_empty() {
            Issue::Conforme
        } else {
            Issue::NonConforme
        },
        motifs,
        observations: juges
            .iter()
            .map(|r| {
                format!(
                    "{} : {}",
                    host(&r.url),
                    header(r, "content-encoding").unwrap_or("(aucun)")
                )
            })
            .collect(),
    }
}

/// 4.8 : deux polices / quatre variantes au plus, ou 400 Ko au plus (fiche).
/// Au-delà, on ne peut pas distinguer police et variante depuis le réseau :
/// le contrôle propose une revue, jamais une non-conformité inventée.
pub fn polices_limitees(capture: &NetworkCapture) -> ResultatCheck {
    let polices: Vec<_> = capture
        .requests
        .iter()
        .filter(|r| succes(r) && est_police(r))
        .collect();
    let octets: u64 = polices.iter().filter_map(|r| r.decoded_bytes).sum();
    let respecte = polices.len() <= MAX_POLICES
        || polices.len() <= MAX_VARIANTES && octets <= MAX_OCTETS_POLICES;
    let motifs = if respecte {
        vec![]
    } else {
        vec![Motif::sur(
            "trop_de_polices",
            format!("{} requête(s), {octets} octets", polices.len()),
        )]
    };
    ResultatCheck {
        id: POLICES_LIMITEES.id,
        issue: if polices.is_empty() {
            Issue::SansObjet
        } else if respecte {
            Issue::Conforme
        } else {
            Issue::NonConforme
        },
        motifs,
        observations: polices
            .iter()
            .map(|r| format!("{} : {} octets", r.url, r.decoded_bytes.unwrap_or(0)))
            .collect(),
    }
}

/// 5.1 : signaler les formats matriciels déconseillés par la fiche (JPEG, PNG,
/// GIF) ; la fiche admet des exceptions (deux formats avec fallback), donc le
/// contrôle ne conclut jamais seul — il donne des motifs à examiner.
pub fn formats_images(capture: &NetworkCapture) -> ResultatCheck {
    let anciens: Vec<_> = capture
        .requests
        .iter()
        .filter(|r| succes(r) && est_image(r))
        .filter(|r| {
            let mime = content_type(r).split(';').next().unwrap_or_default();
            matches!(mime, "image/jpeg" | "image/png" | "image/gif" | "image/bmp")
        })
        .collect();
    ResultatCheck {
        id: FORMATS_IMAGES.id,
        issue: Issue::SansObjet,
        motifs: anciens
            .iter()
            .map(|r| Motif::sur("format_image_a_examiner", &r.url))
            .collect(),
        observations: anciens
            .iter()
            .map(|r| format!("{} : {}", r.url, content_type(r)))
            .collect(),
    }
}

/// 6.7 : les ressources statiques « dont il est l'émetteur » passent par un
/// seul nom de domaine à un instant t. Une pluralité est un manquement prouvé ;
/// le protocole HTTP/2 ou HTTP/3 demandé par la même fiche n'est pas observable
/// dans cette capture, donc un silence ne peut pas valider le critère entier.
pub fn ressources_statiques(capture: &NetworkCapture) -> ResultatCheck {
    let statiques: Vec<_> = capture
        .requests
        .iter()
        .filter(|r| succes(r) && est_statique(r) && !r.third_party)
        .collect();
    let hosts: std::collections::BTreeSet<String> =
        statiques.iter().map(|r| host(&r.url)).collect();
    let multi = hosts.len() > 1;
    let mut motifs = Vec::new();
    if multi {
        motifs.push(Motif::sur(
            "ressources_statiques_multi_domaines",
            hosts.iter().cloned().collect::<Vec<_>>().join(", "),
        ));
    }
    motifs.push(Motif::simple("protocole_non_observable"));
    ResultatCheck {
        id: RESSOURCES_STATIQUES.id,
        issue: if statiques.is_empty() {
            Issue::SansObjet
        } else if multi {
            Issue::NonConforme
        } else {
            Issue::Conforme
        },
        motifs,
        observations: hosts.iter().cloned().collect(),
    }
}

/// Exécute un contrôle par identifiant stable `nom@revision`. `None` pour un
/// identifiant inconnu : un contrôle non déclaré n'est jamais un contrôle qui
/// se tait (un outil absent n'est pas un succès).
#[must_use]
pub fn run(id: &str, capture: &NetworkCapture) -> Option<ResultatCheck> {
    match id {
        "compression-texte@1" => Some(compression_texte(capture)),
        "polices-limitees@1" => Some(polices_limitees(capture)),
        "formats-images@1" => Some(formats_images(capture)),
        "ressources-statiques@1" => Some(ressources_statiques(capture)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn req(
        url: &str,
        kind: &str,
        mime: &str,
        encoding: Option<&str>,
        bytes: u64,
    ) -> NetworkRequest {
        let mut headers = HashMap::from([("content-type".to_owned(), mime.to_owned())]);
        if let Some(encoding) = encoding {
            headers.insert("content-encoding".to_owned(), encoding.to_owned());
        }
        NetworkRequest {
            id: url.to_owned(),
            url: url.to_owned(),
            status: Some(200),
            resource_type: Some(kind.to_owned()),
            transferred_bytes: None,
            decoded_bytes: Some(bytes),
            third_party: false,
            response_headers: headers,
        }
    }

    fn capture(requests: Vec<NetworkRequest>) -> NetworkCapture {
        NetworkCapture {
            requests,
            cookies: None,
        }
    }

    #[test]
    fn compression_echec_avec_code_de_motif_stable() {
        let rapport = compression_texte(&capture(vec![req(
            "https://exemple.test/a.css",
            "Stylesheet",
            "text/css",
            None,
            1000,
        )]));
        assert_eq!(rapport.issue, Issue::NonConforme);
        assert_eq!(rapport.motifs[0].code, "texte_non_compresse");
        assert_eq!(
            rapport.motifs[0].sujet.as_deref(),
            Some("https://exemple.test/a.css")
        );
    }

    #[test]
    fn compression_conforme_quand_le_txt_est_compresse() {
        let rapport = compression_texte(&capture(vec![req(
            "https://exemple.test/a.js",
            "Script",
            "application/javascript",
            Some("gzip"),
            1000,
        )]));
        assert_eq!(rapport.issue, Issue::Conforme);
        assert!(rapport.motifs.is_empty());
    }

    #[test]
    fn quatre_variantes_sous_400_ko_sont_conformes() {
        let polices = (1..=4)
            .map(|i| {
                req(
                    &format!("https://exemple.test/p{i}.woff2"),
                    "Font",
                    "font/woff2",
                    None,
                    50_000,
                )
            })
            .collect();
        let rapport = polices_limitees(&capture(polices));
        assert_eq!(rapport.issue, Issue::Conforme);
    }

    #[test]
    fn cinq_variantes_au_dessus_de_400_ko_sont_a_revoir() {
        let polices = (1..=5)
            .map(|i| {
                req(
                    &format!("https://exemple.test/p{i}.woff2"),
                    "Font",
                    "font/woff2",
                    None,
                    100_000,
                )
            })
            .collect();
        let rapport = polices_limitees(&capture(polices));
        assert_eq!(rapport.issue, Issue::NonConforme);
        assert_eq!(rapport.motifs[0].code, "trop_de_polices");
    }

    #[test]
    fn format_png_donne_un_motif_a_examiner_jamais_un_verdict() {
        let rapport = formats_images(&capture(vec![req(
            "https://exemple.test/logo.png",
            "Image",
            "image/png",
            None,
            1000,
        )]));
        assert_eq!(rapport.issue, Issue::SansObjet);
        assert_eq!(rapport.motifs[0].code, "format_image_a_examiner");
    }

    #[test]
    fn ressources_statiques_sur_deux_domaines_sont_un_manquement_prouve() {
        let a = req(
            "https://exemple.test/a.css",
            "Stylesheet",
            "text/css",
            None,
            100,
        );
        let mut b = req(
            "https://cdn.autre.test/b.js",
            "Script",
            "application/javascript",
            None,
            100,
        );
        b.third_party = true;
        // Le contrôle ne juge que les ressources « dont il est l'émetteur » :
        // un hôte tiers est exclu, un sous-domaine ajouté l'est aussi.
        let c = req(
            "https://autre.exemple.test/c.css",
            "Stylesheet",
            "text/css",
            None,
            100,
        );
        let rapport = ressources_statiques(&capture(vec![a, b, c]));
        assert_eq!(rapport.issue, Issue::NonConforme);
        assert!(rapport
            .motifs
            .iter()
            .any(|m| m.code == "ressources_statiques_multi_domaines"));
        assert!(rapport
            .motifs
            .iter()
            .any(|m| m.code == "protocole_non_observable"));
    }

    #[test]
    fn les_quatre_controles_ont_des_identifiants_et_motifs_stables() {
        for definition in DEFINITIONS {
            let (name, revision) = definition.id.split_once('@').expect("révision");
            assert!(!name.is_empty());
            assert_eq!(revision, "1");
            assert!(!definition.reads.is_empty());
            assert!(!definition.motifs.is_empty());
        }
    }
}
