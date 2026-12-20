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

/// Issue d'un contrôle, dans le vocabulaire du drop, complété d'une issue
/// « non évaluable » : une capture vide ou échouée n'est PAS une observation
/// d'absence (un outil absent n'est pas un succès, et il n'est pas non plus
/// « sans objet »).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Issue {
    Conforme,
    NonConforme,
    SansObjet,
    /// Aucune observation exploitable : le document n'a pas été chargé, ou la
    /// capture est vide. Se traduit par « non évalué », jamais par `Pass`.
    NonEvalue,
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

/// 3.3 : HTTPS, IPv6 et TLS 1.3. Seul HTTPS est directement observable dans
/// une capture ; IPv6 et TLS ne rendent `Pass` que s'ils sont réellement vus.
pub const HTTPS: DefinitionCheck = DefinitionCheck {
    id: "https@1",
    reads: &["reseau.requete.url"],
    motifs: &["protocole_http_observe"],
};

pub const IPV6: DefinitionCheck = DefinitionCheck {
    id: "ipv6@1",
    reads: &["reseau.requete.ip_distante"],
    motifs: &["ipv6_non_observe"],
};

pub const TLS_1_3: DefinitionCheck = DefinitionCheck {
    id: "tls-1-3@1",
    reads: &["reseau.requete.tls_protocol"],
    motifs: &["tls_1_3_non_observe", "tls_version_anteriorisee"],
};

/// 6.2 : la fiche demande un accès répété (réutilisation effective du cache).
/// Obscura 0.2.4 n'émet pas `Network.requestServedFromCache` : aucun verdict
/// ne peut être établi sur une seule capture.
pub const CACHE_NOUVEL_ACCES: DefinitionCheck = DefinitionCheck {
    id: "cache-nouvel-acces@1",
    reads: &["reseau.requete.reponse_headers.cache-control"],
    motifs: &["cache_reutilisation_non_observable", "cache_control_absent"],
};

/// 5.2 : définition vidéo - poids et requêtes par écran
pub const DEFINITION_VIDEO: DefinitionCheck = DefinitionCheck {
    id: "definition-video@1",
    reads: &[
        "reseau.requete.content-type",
        "reseau.requete.type",
        "reseau.requete.url",
    ],
    motifs: &["definition_video_non_observable", "format_video_a_examiner"],
};

/// 5.4 : compression vidéo - codec performant
pub const COMPRESSION_VIDEO: DefinitionCheck = DefinitionCheck {
    id: "compression-video@1",
    reads: &[
        "reseau.requete.content-type",
        "reseau.requete.type",
        "reseau.requete.url",
    ],
    motifs: &["compression_video_non_observable", "codec_video_a_examiner"],
};

/// 5.5 : mode écoute seule
pub const MODE_ECOUTE_SEULE: DefinitionCheck = DefinitionCheck {
    id: "mode-ecoute-seule@1",
    reads: &["reseau.requete.content-type", "reseau.requete.type"],
    motifs: &["mode_ecoute_seule_non_observable"],
};

/// 5.5 : mode écoute seule - déclaration
pub const MODE_ECOUTE_SEULE_DECL: DefinitionCheck = DefinitionCheck {
    id: "mode-ecoute-seule-decl@1",
    reads: &[],
    motifs: &["mode_ecoute_seule_declaration"],
};

/// 5.6 : format audio
pub const FORMAT_AUDIO: DefinitionCheck = DefinitionCheck {
    id: "format-audio@1",
    reads: &[
        "reseau.requete.content-type",
        "reseau.requete.type",
        "reseau.requete.url",
    ],
    motifs: &["format_audio_non_observable", "format_audio_a_examiner"],
};

/// 5.7 : revue des médias - déclaration
pub const REVUE_MEDIAS: DefinitionCheck = DefinitionCheck {
    id: "revue-medias@1",
    reads: &[],
    motifs: &["revue_medias_declaration"],
};

/// 6.4 : images responsive
pub const IMAGES_RESPONSIVE: DefinitionCheck = DefinitionCheck {
    id: "images-responsive@1",
    reads: &[
        "reseau.requete.content-type",
        "reseau.requete.type",
        "reseau.requete.url",
    ],
    motifs: &[
        "images_responsive_non_observable",
        "image_responsive_a_examiner",
    ],
};

/// 6.5 : ressources inutilisées
pub const RESSOURCES_INUTILISEES: DefinitionCheck = DefinitionCheck {
    id: "ressources-inutilisees@1",
    reads: &["reseau.requete.type", "reseau.requete.url"],
    motifs: &["prefetch_inutile", "preload_inutile"],
};

/// 6.4 : multi-écrans
pub const MULTI_ECRANS: DefinitionCheck = DefinitionCheck {
    id: "multi-ecrans@1",
    reads: &[],
    motifs: &["multi_ecrans_non_observable"],
};

/// 6.6 : capteurs terminaux
pub const CAPTEURS_TERMINAUX: DefinitionCheck = DefinitionCheck {
    id: "capteurs-terminaux@1",
    reads: &[],
    motifs: &["capteurs_terminaux_non_observables"],
};

/// 7.3 : traitement arrière-plan
pub const TRAITEMENT_ARRIERE_PLAN: DefinitionCheck = DefinitionCheck {
    id: "traitement-arriere-plan@1",
    reads: &["reseau.requete.url", "reseau.requete.type"],
    motifs: &["arriere_plan_non_observable"],
};

/// 4.1 : lecture automatique des médias
pub const LECTURE_AUTOMATIQUE: DefinitionCheck = DefinitionCheck {
    id: "lecture-automatique@1",
    reads: &[
        "reseau.requete.content-type",
        "reseau.requete.type",
        "reseau.requete.url",
    ],
    motifs: &["lecture_automatique_non_observable"],
};

/// 4.2 : exigence - pas de défilement infini
pub const PAS_DEFILEMENT_INFINI: DefinitionCheck = DefinitionCheck {
    id: "pas-defilement-infini@1",
    reads: &["reseau.requete.url", "reseau.requete.type"],
    motifs: &["defilement_infini_non_observable"],
};

/// 4.4 : tiers - services tiers
pub const SERVICES_TIERS: DefinitionCheck = DefinitionCheck {
    id: "services-tiers@1",
    reads: &["reseau.requete.url", "reseau.requete.third_party"],
    motifs: &[
        "services_tiers_consentement_non_observable",
        "service_tiers_detecte",
    ],
};

/// 4.9 : performance - autocomplétion
pub const PERFORMANCE_AUTOCOMPLETION: DefinitionCheck = DefinitionCheck {
    id: "performance-autocompletion@1",
    reads: &["reseau.requete.url", "reseau.requete.type"],
    motifs: &["autocompletion_non_observable"],
};

/// 4.10 : format de saisie
pub const FORMAT_SAISIE: DefinitionCheck = DefinitionCheck {
    id: "format-saisie@1",
    reads: &["reseau.requete.url", "reseau.requete.type"],
    motifs: &["format_saisie_non_observable"],
};

/// 4.11 : images - poids et formats fichiers
pub const IMAGES_FICHIERS: DefinitionCheck = DefinitionCheck {
    id: "images-fichiers@1",
    reads: &["reseau.requete.url", "reseau.requete.type"],
    motifs: &["annonce_fichiers_non_observable"],
};

/// 4.13 : notifications
pub const NOTIFICATIONS: DefinitionCheck = DefinitionCheck {
    id: "notifications@1",
    reads: &["reseau.requete.url", "reseau.requete.type"],
    motifs: &["notifications_non_observable"],
};

/// 2.2 : exigence - profil matériel minimum
pub const PROFIL_MATERIEL: DefinitionCheck = DefinitionCheck {
    id: "profil-materiel@1",
    reads: &[],
    motifs: &["profil_materiel_declaration"],
};

/// 2.3 : connexion bas débit
pub const CONNEXION_BAS_DEBIT: DefinitionCheck = DefinitionCheck {
    id: "connexion-bas-debit@1",
    reads: &["reseau.requete.octets_decodes"],
    motifs: &["connexion_bas_debit_non_observable"],
};

/// 2.4 : navigateur - versions obsolètes
pub const NAVIGATEUR_VERSION: DefinitionCheck = DefinitionCheck {
    id: "navigateur-version@1",
    reads: &[],
    motifs: &["navigateur_version_non_observable"],
};

/// 2.5 : exigence - responsive
pub const RESPONSIVE: DefinitionCheck = DefinitionCheck {
    id: "responsive@1",
    reads: &[],
    motifs: &["responsive_non_observable"],
};

/// 1.9 : technologies standard interopérables — pas de technologies propriétaires.
/// La preuve de page détecte les embeds propriétaires (Flash, Java, Silverlight)
/// et les signale comme motif à examiner.
pub const TECHNOLOGIES_STANDARDS: DefinitionCheck = DefinitionCheck {
    id: "technologies-standards@1",
    reads: &["page.embeds"],
    motifs: &[
        "embed_proprietaire_detecte",
        "technologies_standards_a_confirmer",
    ],
};

/// 4.5 : composants fonctionnels natifs majoritairement utilisés.
/// Compare le nombre de composants non-natifs (ARIA roles) aux éléments natifs.
pub const COMPOSANTS_NATIFS: DefinitionCheck = DefinitionCheck {
    id: "composants-natifs@1",
    reads: &["page.composants_non_natifs", "page.elements_natifs"],
    motifs: &[
        "composants_non_natifs_majoritaires",
        "composants_natifs_a_confirmer",
    ],
};

/// 4.6 : médias porteurs d'information uniquement (pas purement décoratifs).
/// La preuve de page ne peut pas juger la pertinence éditoriale ; elle signale
/// les médias sans contrôles, sans captions, ou en autoplay muet comme
/// potentiellement décoratifs.
pub const MEDIAS_PERTINENTS: DefinitionCheck = DefinitionCheck {
    id: "medias-pertinents@1",
    reads: &["page.media"],
    motifs: &[
        "media_sans_controles_ni_captions",
        "media_autoplay_muet",
        "medias_pertinents_a_confirmer",
    ],
};

/// 4.10 : format de saisie attendu indiqué avant soumission.
/// Vérifie que les champs de formulaire ont label, placeholder, pattern,
/// aria-describedby ou title indiquant le format attendu.
pub const FORMAT_SAISIE_PAGE: DefinitionCheck = DefinitionCheck {
    id: "format-saisie-page@1",
    reads: &["page.formulaires.champs"],
    motifs: &["champ_sans_indice_format", "format_saisie_page_a_confirmer"],
};

/// 4.11 : poids et formats de fichiers annoncés avant transfert.
/// Vérifie les liens de téléchargement pour la présence d'indices de poids
/// (Ko, Mo, etc.) et d'extensions de fichier connues.
pub const FICHIERS_ANNONCES: DefinitionCheck = DefinitionCheck {
    id: "fichiers-annonces@1",
    reads: &["page.telechargements"],
    motifs: &[
        "telechargement_sans_indice_poids",
        "fichiers_annonces_a_confirmer",
    ],
};

/// 4.12 : information d'impact environnemental sur fonctionnalités lourdes.
/// Recherche des contrôles d'usage (sobriété, éco, impact, data saver) dans la page.
pub const INFO_IMPACT: DefinitionCheck = DefinitionCheck {
    id: "info-impact@1",
    reads: &["page.controles_usage"],
    motifs: &["controle_usage_absent", "info_impact_a_confirmer"],
};

/// 4.14 : pas de dark patterns (cases pré-cochées, fausse urgence, labyrinthe).
/// Détecte les cases pré-cochées, les comptes à rebours, et signale à examiner.
pub const PAS_DARK_PATTERNS: DefinitionCheck = DefinitionCheck {
    id: "pas-dark-patterns@1",
    reads: &["page.formulaires.champs", "page.preselectionnes"],
    motifs: &["case_precochée_detectee", "dark_patterns_a_confirmer"],
};

/// 4.15 : moyens de contrôle des usages (sobriété, mode sombre, data saver).
/// Vérifie la présence de contrôles d'usage identifiés dans la page.
pub const CONTROLES_USAGE: DefinitionCheck = DefinitionCheck {
    id: "controles-usage@1",
    reads: &["page.controles_usage"],
    motifs: &["controle_usage_absent", "controles_usage_a_confirmer"],
};

/// 5.3 : définition vidéo adaptée — sélecteur de qualité ou mode sobriété.
/// Vérifie la présence de plusieurs sources vidéo ou d'un contrôle de qualité.
pub const DEFINITION_VIDEO_PAGE: DefinitionCheck = DefinitionCheck {
    id: "definition-video-page@1",
    reads: &["page.media"],
    motifs: &[
        "video_sans_selecteur_qualite",
        "definition_video_page_a_confirmer",
    ],
};

pub const DEFINITIONS: &[DefinitionCheck] = &[
    COMPRESSION_TEXTE,
    POLICES_LIMITEES,
    FORMATS_IMAGES,
    RESSOURCES_STATIQUES,
    HTTPS,
    IPV6,
    TLS_1_3,
    CACHE_NOUVEL_ACCES,
    DEFINITION_VIDEO,
    COMPRESSION_VIDEO,
    MODE_ECOUTE_SEULE,
    MODE_ECOUTE_SEULE_DECL,
    FORMAT_AUDIO,
    REVUE_MEDIAS,
    IMAGES_RESPONSIVE,
    RESSOURCES_INUTILISEES,
    MULTI_ECRANS,
    CAPTEURS_TERMINAUX,
    TRAITEMENT_ARRIERE_PLAN,
    LECTURE_AUTOMATIQUE,
    PAS_DEFILEMENT_INFINI,
    SERVICES_TIERS,
    PERFORMANCE_AUTOCOMPLETION,
    FORMAT_SAISIE,
    IMAGES_FICHIERS,
    NOTIFICATIONS,
    PROFIL_MATERIEL,
    CONNEXION_BAS_DEBIT,
    NAVIGATEUR_VERSION,
    RESPONSIVE,
    TECHNOLOGIES_STANDARDS,
    COMPOSANTS_NATIFS,
    MEDIAS_PERTINENTS,
    FORMAT_SAISIE_PAGE,
    FICHIERS_ANNONCES,
    INFO_IMPACT,
    PAS_DARK_PATTERNS,
    CONTROLES_USAGE,
    DEFINITION_VIDEO_PAGE,
];

/// Seuils de 4.8, cités textuellement dans la fiche officielle (pas inventés).
/// Majorant observable des deux polices de la fiche : la capture réseau ne
/// distingue pas les familles ni les graisses, le nombre de fichiers la borne.
const MAX_POLICES: usize = 2;
/// Variante de la fiche : 400 Ko au total par page.
const MAX_OCTETS_POLICES: u64 = 400_000;

fn succes(request: &NetworkRequest) -> bool {
    request
        .status
        .is_some_and(|status| (200..300).contains(&status))
}

/// Une capture où le document a été chargé (200-2xx) permet d'affirmer une
/// observation ; sans lui, tout contrôle est « non évalué ».
fn document_charge(capture: &NetworkCapture) -> bool {
    capture
        .requests
        .iter()
        .any(|r| r.resource_type.as_deref() == Some("Document") && succes(r))
}

/// Domaine enregistrable simplifié (dernier label unique + suffixe) : suffisant
/// pour distinguer « même site » d'un service tiers, avec `controles` comme
/// liste blanche explicite pour les hébergeurs multi-domaines.
pub fn domaine_enregistrable(host: &str) -> &str {
    let labels: Vec<&str> = host.rsplit('.').collect();
    match labels.len() {
        0..=2 => host,
        _ => {
            let debut = host.len() - labels[0].len() - 1 - labels[1].len();
            &host[debut..]
        }
    }
}

/// Les hôtes considérés « contrôlés par le service » : ceux qui partagent
/// le domaine enregistrable du document **plus** ceux déclarés explicitement
/// dans `controles.toml` (`domaines_controles`, p. ex. un CDN sur un autre
/// domaine). Un service tiers hors de cette union ne sert jamais de preuve
/// ni de contre-exemple.
fn hotes_controles(
    capture: &NetworkCapture,
    controles: &[String],
) -> std::collections::HashSet<String> {
    let hotes: std::collections::HashSet<String> = capture
        .requests
        .iter()
        .map(|r| host(&r.url))
        .filter(|h| !h.is_empty())
        .collect();
    let mut gardes = std::collections::HashSet::new();
    if let Some(document) = capture
        .requests
        .iter()
        .find(|r| r.resource_type.as_deref() == Some("Document"))
        .map(|r| host(&r.url))
    {
        let racine = domaine_enregistrable(&document).to_owned();
        gardes.extend(
            hotes
                .iter()
                .filter(|h| domaine_enregistrable(h) == racine)
                .cloned(),
        );
    }
    gardes.extend(
        controles
            .iter()
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty()),
    );
    gardes
}

/// URL présentable sans fuite : aucun identifiant d'URL (query, fragment) ne
/// quitte l'outil dans un motif ou une observation.
pub fn url_publique(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(parsed) => {
            let host = parsed
                .host()
                .map(|host| host.to_string())
                .unwrap_or_default();
            let port = parsed
                .port()
                .map(|port| format!(":{port}"))
                .unwrap_or_default();
            format!("{}://{host}{port}{}", parsed.scheme(), parsed.path())
        }
        Err(_) => url.split(['?', '#']).next().unwrap_or_default().to_owned(),
    }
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
    let mime = content_type(request)
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    mime.starts_with("text/")
        || matches!(
            mime.as_str(),
            "application/javascript"
                | "application/json"
                | "application/xml"
                | "application/xhtml+xml"
                | "image/svg+xml"
        )
}

fn est_police(request: &NetworkRequest) -> bool {
    let mime = content_type(request)
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    mime.starts_with("font/")
        || mime == "application/font-woff"
        || [".woff", ".woff2", ".ttf", ".otf", ".eot"]
            .iter()
            .any(|ext| request.url.to_ascii_lowercase().ends_with(ext))
}

fn est_image(request: &NetworkRequest) -> bool {
    let mime = content_type(request)
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    mime.starts_with("image/") || request.resource_type.as_deref() == Some("Image")
}

fn est_statique(request: &NetworkRequest) -> bool {
    matches!(
        request.resource_type.as_deref(),
        Some("Image" | "Stylesheet" | "Script" | "Font")
    )
}

pub(crate) fn host(value: &str) -> String {
    url::Url::parse(value)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_owned))
        .unwrap_or_default()
}

/// 6.3 : le texte servi par un hôte contrôlé est compressé.
pub fn compression_texte(
    capture: &NetworkCapture,
    hotes_supplementaires: &[String],
) -> ResultatCheck {
    let hotes = hotes_controles(capture, hotes_supplementaires);
    if !document_charge(capture) {
        return ResultatCheck {
            id: COMPRESSION_TEXTE.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["capture échouée ou vide : rien n'a pu être jugé".to_owned()],
        };
    }
    // Une capture antérieure au collecteur `content-encoding` ne peut pas
    // distinguer « pas d'en-tête envoyé » de « en-tête non relevé » : aucune
    // conclusion ne peut être tirée. Le collecteur marque ses captures.
    if !capture.content_encoding_collecte {
        return ResultatCheck {
            id: COMPRESSION_TEXTE.id,
            issue: Issue::NonEvalue,
            motifs: vec![Motif::simple("enregistrement_content_encoding_absent")],
            observations: vec![
                "capture antérieure au collecteur content-encoding : recollecter".to_owned(),
            ],
        };
    }
    let juges: Vec<_> = capture
        .requests
        .iter()
        .filter(|r| succes(r) && hotes.contains(&host(&r.url)) && est_texte(r))
        .collect();
    if juges.is_empty() {
        return ResultatCheck {
            id: COMPRESSION_TEXTE.id,
            issue: Issue::SansObjet,
            motifs: vec![],
            observations: vec!["aucune réponse texte servie par un hôte contrôlé".to_owned()],
        };
    }
    // Une réponse sans octets décodés : sa présence est connue, sa mesure ne
    // l'est pas. Elle ne compte pas comme « compressée », elle bloque la
    // conclusion globale sans inventer un échec.
    let connus: Vec<_> = juges
        .iter()
        .filter(|r| r.decoded_bytes.unwrap_or(0) > 0)
        .collect();
    let mesures_incompletes = connus.len() != juges.len();
    let fautifs: Vec<_> = connus
        .iter()
        .filter(|r| {
            header(r, "content-encoding").map_or(true, |value| {
                let value = value.trim().to_ascii_lowercase();
                value.is_empty() || value == "identity"
            })
        })
        .collect();
    let mut motifs: Vec<Motif> = fautifs
        .iter()
        .map(|r| Motif::sur("texte_non_compresse", url_publique(&r.url)))
        .collect();
    if mesures_incompletes {
        motifs.push(Motif::simple("mesure_incomplete"));
    }
    let issue = if !fautifs.is_empty() {
        Issue::NonConforme
    } else if mesures_incompletes {
        Issue::SansObjet
    } else {
        Issue::Conforme
    };
    ResultatCheck {
        id: COMPRESSION_TEXTE.id,
        issue,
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
/// Au-delà, c'est un manquement mesurable constaté par la mesure : le contrôle
/// le rend (`Fail` via `NonConforme`), la fiche étant citée mot à mot.
pub fn polices_limitees(
    capture: &NetworkCapture,
    hotes_supplementaires: &[String],
) -> ResultatCheck {
    let hotes = hotes_controles(capture, hotes_supplementaires);
    if !document_charge(capture) {
        return ResultatCheck {
            id: POLICES_LIMITEES.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["capture échouée ou vide : rien n'a pu être jugé".to_owned()],
        };
    }
    let polices: Vec<_> = capture
        .requests
        .iter()
        .filter(|r| succes(r) && hotes.contains(&host(&r.url)) && est_police(r))
        .collect();
    let tailles_inconnues = polices.iter().filter(|r| r.decoded_bytes.is_none()).count();
    let octets: u64 = polices.iter().filter_map(|r| r.decoded_bytes).sum();
    // La fiche valide « au moins l'une » des deux conditions :
    // (a) au plus deux polices — la famille n'est pas observable dans la
    //     capture, le nombre de fichiers la borne par le haut ;
    // (b) au plus 400 Ko téléchargés.
    let condition_nombre = polices.len() <= MAX_POLICES;
    let condition_octets = tailles_inconnues == 0 && octets <= MAX_OCTETS_POLICES;
    let (motifs, issue) = if condition_nombre || condition_octets {
        (vec![], Issue::Conforme)
    } else if tailles_inconnues > 0 {
        // Ni le nombre ni les octets ne peuvent trancher : on ne conclut pas.
        (
            vec![Motif::simple("taille_police_inconnue")],
            Issue::SansObjet,
        )
    } else {
        (
            vec![Motif::sur(
                "trop_de_polices",
                format!("{} requête(s), {octets} octets", polices.len()),
            )],
            Issue::NonConforme,
        )
    };
    ResultatCheck {
        id: POLICES_LIMITEES.id,
        issue: if polices.is_empty() {
            Issue::SansObjet
        } else {
            issue
        },
        motifs,
        observations: polices
            .iter()
            .map(|r| {
                format!(
                    "{} : {} octets",
                    url_publique(&r.url),
                    r.decoded_bytes.unwrap_or(0)
                )
            })
            .collect(),
    }
}

/// 5.1 : signaler les formats matriciels déconseillés par la fiche (JPEG, PNG,
/// GIF) ; la fiche admet des exceptions (deux formats avec fallback), donc le
/// contrôle ne conclut jamais seul. Aucune image observée : « sans objet ».
/// Des images observées, toutes modernes : un motif « à confirmer » — la fiche
/// demande une vérification humaine, le silence du contrôle ne vaut pas
/// conformité.
pub fn formats_images(capture: &NetworkCapture, hotes_supplementaires: &[String]) -> ResultatCheck {
    let hotes = hotes_controles(capture, hotes_supplementaires);
    if !document_charge(capture) {
        return ResultatCheck {
            id: FORMATS_IMAGES.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["capture échouée ou vide : rien n'a pu être jugé".to_owned()],
        };
    }
    let images: Vec<_> = capture
        .requests
        .iter()
        .filter(|r| succes(r) && est_image(r) && hotes.contains(&host(&r.url)))
        .collect();
    let anciens: Vec<_> = images
        .iter()
        .filter(|r| {
            let mime = content_type(r)
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            matches!(
                mime.as_str(),
                "image/jpeg" | "image/png" | "image/gif" | "image/bmp"
            )
        })
        .collect();
    let motifs: Vec<Motif> = if anciens.is_empty() {
        images
            .iter()
            .map(|_| Motif::simple("format_conforme_a_confirmer"))
            .take(1)
            .collect()
    } else {
        anciens
            .iter()
            .map(|r| Motif::sur("format_image_a_examiner", url_publique(&r.url)))
            .collect()
    };
    ResultatCheck {
        id: FORMATS_IMAGES.id,
        issue: Issue::SansObjet,
        motifs,
        observations: images
            .iter()
            .map(|r| format!("{} : {}", url_publique(&r.url), content_type(r)))
            .collect(),
    }
}

/// 6.7 : les ressources statiques « dont il est l'émetteur » passent par un
/// seul nom de domaine à un instant t. Une pluralité est un manquement prouvé ;
/// le protocole HTTP/2 ou HTTP/3 demandé par la même fiche n'est pas observable
/// dans cette capture, donc un silence ne peut pas valider le critère entier.
/// Les hôtes contrôlés sont ceux du domaine enregistrable du document, ou ceux
/// déclarés dans `controles.toml` (`domaines_controles`) — un CDN tiers hors
/// liste n'est pas le service.
pub fn ressources_statiques(
    capture: &NetworkCapture,
    hotes_supplementaires: &[String],
) -> ResultatCheck {
    let hotes = hotes_controles(capture, hotes_supplementaires);
    if !document_charge(capture) {
        return ResultatCheck {
            id: RESSOURCES_STATIQUES.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["capture échouée ou vide : rien n'a pu être jugé".to_owned()],
        };
    }
    let statiques: Vec<_> = capture
        .requests
        .iter()
        .filter(|r| succes(r) && est_statique(r) && hotes.contains(&host(&r.url)))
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

/// 3.3 : toutes les requêtes servies par un hôte contrôlé doivent être en
/// HTTPS. Une URL `http://` observée est un manquement prouvé (fiche 3.3 :
/// « En HTTPS et non en HTTP »), même si la page finale est en HTTPS.
pub fn https(capture: &NetworkCapture, hotes_supplementaires: &[String]) -> ResultatCheck {
    let hotes = hotes_controles(capture, hotes_supplementaires);
    if !document_charge(capture) {
        return ResultatCheck {
            id: HTTPS.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["capture échouée ou vide : rien n'a pu être jugé".to_owned()],
        };
    }
    let juges: Vec<_> = capture
        .requests
        .iter()
        .filter(|r| hotes.contains(&host(&r.url)))
        .collect();
    let http: Vec<_> = juges
        .iter()
        .filter(|r| url::Url::parse(&r.url).is_ok_and(|u| u.scheme() == "http"))
        .collect();
    let motifs: Vec<Motif> = http
        .iter()
        .map(|r| Motif::sur("protocole_http_observe", url_publique(&r.url)))
        .collect();
    ResultatCheck {
        id: HTTPS.id,
        issue: if !http.is_empty() {
            Issue::NonConforme
        } else if juges.is_empty() {
            // Aucune requête jugable (hôte du document non analysable) : le
            // silence ne peut pas valider « En HTTPS et non en HTTP ».
            Issue::SansObjet
        } else {
            Issue::Conforme
        },
        motifs,
        observations: vec![format!("{} requête(s) contrôlées en HTTPS", juges.len())],
    }
}

/// 3.3 : une adresse IPv6 littérale sur la requête du document prouve que le
/// service est joignable en IPv6 depuis ce client. Une adresse IPv4, ou une
/// adresse non collectée, ne prouve pas le contraire : l'absence de preuve
/// reste « à revoir » avec un motif explicite.
pub fn ipv6(capture: &NetworkCapture, _hotes_supplementaires: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: IPV6.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["capture échouée ou vide : rien n'a pu être jugé".to_owned()],
        };
    }
    let document = capture
        .requests
        .iter()
        .find(|r| r.resource_type.as_deref() == Some("Document") && succes(r));
    let ip = document
        .and_then(|r| r.remote_ip.as_deref())
        .map(str::trim)
        .filter(|ip| !ip.is_empty());
    // Une adresse IPv4-mappée en IPv6 (`::ffff:203.0.113.5`) est une
    // connexion IPv4 : elle ne prouve pas l'accessibilité IPv6.
    let est_ipv6 = |ip: &str| {
        ip.parse::<std::net::IpAddr>().is_ok_and(
            |adresse| matches!(adresse, std::net::IpAddr::V6(v6) if v6.to_ipv4_mapped().is_none()),
        )
    };
    let (issue, motifs, observation) = match ip {
        // L'adresse elle-même n'est pas publiée dans le rapport.
        Some(ip) if est_ipv6(ip) => (
            Issue::Conforme,
            vec![],
            "document servi depuis une adresse IPv6 (adresse non publiée)".to_owned(),
        ),
        Some(_) => (
            Issue::SansObjet,
            vec![Motif::simple("ipv6_non_observe")],
            "adresse IPv4 observée : la disponibilité IPv6 n'est pas prouvée".to_owned(),
        ),
        None => (
            Issue::SansObjet,
            vec![Motif::simple("ipv6_non_observe")],
            "adresse distante non collectée par la capture".to_owned(),
        ),
    };
    ResultatCheck {
        id: IPV6.id,
        issue,
        motifs,
        observations: vec![observation],
    }
}

/// 3.3 : TLS 1.3 négocié sur toutes les requêtes contrôlées observées prouve
/// la prise en charge. Une version antérieure, ou une absence de donnée, ne
/// démontre pas qu'un serveur ne prend pas en charge TLS 1.3 : « à revoir ».
pub fn tls_1_3(capture: &NetworkCapture, hotes_supplementaires: &[String]) -> ResultatCheck {
    let hotes = hotes_controles(capture, hotes_supplementaires);
    if !document_charge(capture) {
        return ResultatCheck {
            id: TLS_1_3.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["capture échouée ou vide : rien n'a pu être jugé".to_owned()],
        };
    }
    let protocoles: Vec<String> = capture
        .requests
        .iter()
        .filter(|r| succes(r) && hotes.contains(&host(&r.url)))
        .filter_map(|r| r.tls_protocol.as_deref())
        .map(|p| p.trim().to_ascii_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    let mut uniques = protocoles.clone();
    uniques.sort_unstable();
    uniques.dedup();
    let (issue, motifs) = if protocoles.is_empty() {
        (Issue::SansObjet, vec![Motif::simple("tls_1_3_non_observe")])
    } else if protocoles.iter().all(|p| p.contains("1.3")) {
        (Issue::Conforme, vec![])
    } else {
        (
            Issue::SansObjet,
            vec![Motif::simple("tls_version_anteriorisee")],
        )
    };
    ResultatCheck {
        id: TLS_1_3.id,
        issue,
        motifs,
        observations: vec![if uniques.is_empty() {
            "protocole TLS non collecté par la capture".to_owned()
        } else {
            format!("protocoles observés : {}", uniques.join(", "))
        }],
    }
}

/// 6.2 : une seule capture ne peut pas observer une réutilisation du cache.
/// Le motif l'explicite ; l'en-tête `cache-control` est une configuration
/// observable, pas une preuve de réutilisation. Aucun verdict n'est établi.
pub fn cache_nouvel_acces(
    capture: &NetworkCapture,
    hotes_supplementaires: &[String],
) -> ResultatCheck {
    let hotes = hotes_controles(capture, hotes_supplementaires);
    if !document_charge(capture) {
        return ResultatCheck {
            id: CACHE_NOUVEL_ACCES.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["capture échouée ou vide : rien n'a pu être jugé".to_owned()],
        };
    }
    let statiques: Vec<_> = capture
        .requests
        .iter()
        .filter(|r| succes(r) && est_statique(r) && hotes.contains(&host(&r.url)))
        .collect();
    let avec_cache_control = statiques
        .iter()
        .filter(|r| header(r, "cache-control").is_some_and(|v| !v.trim().is_empty()))
        .count();
    let mut motifs = vec![Motif::simple("cache_reutilisation_non_observable")];
    if avec_cache_control == 0 {
        motifs.push(Motif::simple("cache_control_absent"));
    }
    ResultatCheck {
        id: CACHE_NOUVEL_ACCES.id,
        issue: Issue::SansObjet,
        motifs,
        observations: vec![format!(
            "{}/{} ressource(s) statique(s) contrôlée(s) déclarent cache-control",
            avec_cache_control,
            statiques.len()
        )],
    }
}

/// 5.2 : définition vidéo - poids et requêtes par écran
/// La capture ne permet pas de mesurer la résolution réelle ; motif à examiner seulement.
pub fn definition_video(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "definition-video@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let mut motifs = vec![Motif::simple("definition_video_non_observable")];
    let mut observations = Vec::new();
    for request in &capture.requests {
        if !est_video(request) {
            continue;
        }
        observations.push(format!(
            "{} : {}",
            url_publique(&request.url),
            content_type(request)
        ));
        motifs.push(Motif::sur(
            "format_video_a_examiner",
            url_publique(&request.url),
        ));
    }
    ResultatCheck {
        id: "definition-video@1",
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 5.4 : compression vidéo - codec performant
/// La fiche admet un repli H.264 ; le silence ne vaut pas conformité.
pub fn compression_video(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "compression-video@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let mut motifs = vec![Motif::simple("compression_video_non_observable")];
    let mut observations = Vec::new();
    for request in &capture.requests {
        if !est_video(request) {
            continue;
        }
        observations.push(format!(
            "{} : {}",
            url_publique(&request.url),
            content_type(request)
        ));
        let ct = content_type(request).to_ascii_lowercase();
        let codec_performant = ct.contains("av1") || ct.contains("vp9") || ct.contains("hevc");
        if !codec_performant {
            motifs.push(Motif::sur(
                "codec_video_a_examiner",
                url_publique(&request.url),
            ));
        }
    }
    ResultatCheck {
        id: "compression-video@1",
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 5.5 : mode écoute seule - déclaration
/// Exigence de déclaration uniquement.
pub fn mode_ecoute_seule_decl(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "mode-ecoute-seule-decl@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    ResultatCheck {
        id: "mode-ecoute-seule-decl@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("mode_ecoute_seule_declaration")],
        observations: vec!["vérification mode écoute seule (déclaration)".to_owned()],
    }
}

/// 5.5 : mode écoute seule
/// Non observable dans la capture ; déclaration requise.
pub fn mode_ecoute_seule(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "mode-ecoute-seule@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let observations = capture
        .requests
        .iter()
        .filter(|r| est_video(r))
        .map(|r| url_publique(&r.url))
        .collect();
    ResultatCheck {
        id: "mode-ecoute-seule@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("mode_ecoute_seule_non_observable")],
        observations,
    }
}

/// 5.6 : format audio
/// La fiche admet des formats de repli ; motif à examiner seulement.
pub fn format_audio(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "format-audio@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let mut motifs = vec![Motif::simple("format_audio_non_observable")];
    let mut observations = Vec::new();
    for request in &capture.requests {
        if !est_audio(request) {
            continue;
        }
        observations.push(format!(
            "{} : {}",
            url_publique(&request.url),
            content_type(request)
        ));
        let ct = content_type(request).to_ascii_lowercase();
        let format_recommande = ct.contains("opus") || ct.contains("mp3") || ct.contains("aac");
        if !format_recommande {
            motifs.push(Motif::sur(
                "format_audio_a_examiner",
                url_publique(&request.url),
            ));
        }
    }
    ResultatCheck {
        id: "format-audio@1",
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 5.7 : revue des médias - déclaration
/// Exigence de déclaration uniquement.
pub fn revue_medias(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "revue-medias@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    ResultatCheck {
        id: "revue-medias@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("revue_medias_declaration")],
        observations: vec!["vérification revue médias".to_owned()],
    }
}

/// 6.4 : images responsive
/// Non observable dans la capture réseau seule ; nécessite analyse DOM.
pub fn images_responsive(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "images-responsive@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let mut motifs = vec![Motif::simple("images_responsive_non_observable")];
    let mut observations = Vec::new();
    for request in &capture.requests {
        if !est_image(request) {
            continue;
        }
        observations.push(format!(
            "{} : {}",
            url_publique(&request.url),
            content_type(request)
        ));
        motifs.push(Motif::sur(
            "image_responsive_a_examiner",
            url_publique(&request.url),
        ));
    }
    ResultatCheck {
        id: "images-responsive@1",
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 6.5 : ressources inutilisées
/// Un preload/prefetch suivi d'un chargement réel n'est pas un manquement.
pub fn ressources_inutilisees(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "ressources-inutilisees@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let chargements_reels: Vec<&str> = capture
        .requests
        .iter()
        .filter(|r| !matches!(r.resource_type.as_deref(), Some("Preload" | "Prefetch")))
        .map(|r| r.url.as_str())
        .collect();
    let mut motifs = Vec::new();
    for request in &capture.requests {
        let res_type = request.resource_type.as_deref().unwrap_or("");
        if (res_type == "Preload" || res_type == "Prefetch")
            && !chargements_reels.contains(&request.url.as_str())
        {
            motifs.push(Motif::sur(
                if res_type == "Preload" {
                    "preload_inutile"
                } else {
                    "prefetch_inutile"
                },
                url_publique(&request.url),
            ));
        }
    }
    if motifs.is_empty() {
        return ResultatCheck {
            id: "ressources-inutilisees@1",
            issue: Issue::Conforme,
            motifs: vec![],
            observations: vec!["aucun preload/prefetch inutilisé détecté".to_owned()],
        };
    }
    ResultatCheck {
        id: "ressources-inutilisees@1",
        issue: Issue::NonConforme,
        motifs,
        observations: vec!["vérification ressources inutilisées".to_owned()],
    }
}

/// 6.4 : multi-écrans
/// Non observable dans une capture unique ; nécessite rejeu multi-viewport.
pub fn multi_ecrans(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "multi-ecrans@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    ResultatCheck {
        id: "multi-ecrans@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("multi_ecrans_non_observable")],
        observations: vec!["vérification multi-écrans".to_owned()],
    }
}

/// 6.6 : capteurs terminaux
/// Non observable dans la capture réseau ; déclaration requise.
pub fn capteurs_terminaux(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "capteurs-terminaux@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    ResultatCheck {
        id: "capteurs-terminaux@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("capteurs_terminaux_non_observables")],
        observations: vec!["vérification capteurs terminaux".to_owned()],
    }
}

/// 7.3 : traitement arrière-plan
/// Seules les requêtes réseau sont visibles ; la nature du traitement reste opaque.
pub fn traitement_arriere_plan(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "traitement-arriere-plan@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let mut motifs = Vec::new();
    let mut observations = Vec::new();
    for request in &capture.requests {
        let res_type = request.resource_type.as_deref().unwrap_or("");
        if res_type == "XHR" || res_type == "Fetch" {
            let url = url_publique(&request.url);
            observations.push(url.clone());
            motifs.push(Motif::sur("arriere_plan_non_observable", url));
        }
    }
    if motifs.is_empty() {
        motifs.push(Motif::simple("arriere_plan_non_observable"));
        observations.push("aucune requête XHR/Fetch détectée".to_owned());
    }
    ResultatCheck {
        id: "traitement-arriere-plan@1",
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 4.1 : lecture automatique des médias
/// La capture montre les médias chargés, pas le mécanisme de lecture ; motif à examiner.
pub fn lecture_automatique(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "lecture-automatique@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let observations: Vec<String> = capture
        .requests
        .iter()
        .filter(|r| {
            let ct = content_type(r).to_ascii_lowercase();
            ct.starts_with("video/") || ct.starts_with("audio/")
        })
        .map(|r| format!("{} : {}", url_publique(&r.url), content_type(r)))
        .collect();
    ResultatCheck {
        id: "lecture-automatique@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("lecture_automatique_non_observable")],
        observations,
    }
}

/// 4.2 : exigence - pas de défilement infini
/// Non observable dans la capture réseau seule ; nécessite interaction DOM.
pub fn pas_defilement_infini(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "pas-defilement-infini@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    ResultatCheck {
        id: "pas-defilement-infini@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("defilement_infini_non_observable")],
        observations: vec!["vérification défilement infini".to_owned()],
    }
}

/// 4.4 : tiers - services tiers
/// Le consentement n'est pas observable dans la capture ; motif à examiner seulement.
pub fn services_tiers(capture: &NetworkCapture, hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "services-tiers@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let hotes_controles = hotes_controles(capture, hotes);
    let mut motifs = vec![Motif::simple("services_tiers_consentement_non_observable")];
    let mut observations = Vec::new();
    for request in &capture.requests {
        let h = host(&request.url);
        if !h.is_empty() && !hotes_controles.contains(&h) {
            let url = url_publique(&request.url);
            observations.push(url.clone());
            motifs.push(Motif::sur("service_tiers_detecte", url));
        }
    }
    ResultatCheck {
        id: "services-tiers@1",
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 4.9 : performance - autocomplétion
/// Le délai et le seuil ne sont pas mesurables dans une capture unique.
pub fn performance_autocompletion(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "performance-autocompletion@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let observations: Vec<String> = capture
        .requests
        .iter()
        .filter(|request| {
            let url = request.url.to_ascii_lowercase();
            let res_type = request.resource_type.as_deref().unwrap_or("");
            (url.contains("autocomplete") || url.contains("suggest") || url.contains("typeahead"))
                && (res_type == "XHR" || res_type == "Fetch")
        })
        .map(|r| {
            format!(
                "{} : {}",
                url_publique(&r.url),
                r.resource_type.as_deref().unwrap_or("")
            )
        })
        .collect();
    ResultatCheck {
        id: "performance-autocompletion@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("autocompletion_non_observable")],
        observations,
    }
}

/// 4.10 : format de saisie
/// Non observable dans la capture réseau seule ; nécessite interaction formulaire.
pub fn format_saisie(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "format-saisie@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    ResultatCheck {
        id: "format-saisie@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("format_saisie_non_observable")],
        observations: vec!["vérification format saisie".to_owned()],
    }
}

/// 4.11 : images - poids et formats fichiers
/// L'annonce préalable n'est pas observable dans la capture ; motif à examiner.
pub fn images_fichiers(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "images-fichiers@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let observations: Vec<String> = capture
        .requests
        .iter()
        .filter(|request| {
            let url = request.url.to_ascii_lowercase();
            let res_type = request.resource_type.as_deref().unwrap_or("");
            (res_type == "XHR" || res_type == "Fetch")
                && (url.contains("upload")
                    || url.contains("file")
                    || url.contains("import")
                    || url.contains("televers"))
        })
        .map(|r| {
            format!(
                "{} : {}",
                url_publique(&r.url),
                r.resource_type.as_deref().unwrap_or("")
            )
        })
        .collect();
    ResultatCheck {
        id: "images-fichiers@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("annonce_fichiers_non_observable")],
        observations,
    }
}

/// 4.13 : notifications
/// Le consentement et la fréquence ne sont pas observables dans la capture.
pub fn notifications(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "notifications@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let observations: Vec<String> = capture
        .requests
        .iter()
        .filter(|request| {
            let url = request.url.to_ascii_lowercase();
            url.contains("push") || url.contains("notification") || url.contains("fcm")
        })
        .map(|r| format!("{} : {}", url_publique(&r.url), content_type(r)))
        .collect();
    ResultatCheck {
        id: "notifications@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("notifications_non_observable")],
        observations,
    }
}

/// 2.2 : exigence - profil matériel minimum
/// Déclaration requise.
pub fn profil_materiel(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "profil-materiel@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    ResultatCheck {
        id: "profil-materiel@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("profil_materiel_declaration")],
        observations: vec!["vérification profil matériel".to_owned()],
    }
}

/// 2.3 : connexion bas débit
/// Le poids total est mesuré, mais l'utilisabilité réelle en bas débit exige un bridage.
pub fn connexion_bas_debit(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "connexion-bas-debit@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    let total_octets: u64 = capture
        .requests
        .iter()
        .filter_map(|r| r.decoded_bytes)
        .sum();
    ResultatCheck {
        id: "connexion-bas-debit@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("connexion_bas_debit_non_observable")],
        observations: vec![format!("poids total page : {total_octets} octets")],
    }
}

/// 2.4 : navigateur - versions obsolètes
/// Non observable dans la capture réseau.
pub fn navigateur_version(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "navigateur-version@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    ResultatCheck {
        id: "navigateur-version@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("navigateur_version_non_observable")],
        observations: vec!["vérification version navigateur".to_owned()],
    }
}

/// 2.5 : exigence - responsive
/// Non observable dans une capture unique ; nécessite rejeu multi-viewport.
pub fn responsive(capture: &NetworkCapture, _hotes: &[String]) -> ResultatCheck {
    if !document_charge(capture) {
        return ResultatCheck {
            id: "responsive@1",
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["document non chargé".to_owned()],
        };
    }
    ResultatCheck {
        id: "responsive@1",
        issue: Issue::SansObjet,
        motifs: vec![Motif::simple("responsive_non_observable")],
        observations: vec!["vérification responsive".to_owned()],
    }
}

/// --- Contrôles basés sur la preuve de page (PageEvidence) ---
/// 1.9 : technologies standard interopérables.
/// Détecte les embeds propriétaires (Flash, Java applet, Silverlight) comme
/// indices de non-interopérabilité. Ne peut pas prouver l'interopérabilité,
/// seulement signaler des manquements manifestes.
pub fn technologies_standards(
    _capture: &NetworkCapture,
    _hotes: &[String],
    page: Option<&crate::page::PageEvidence>,
) -> ResultatCheck {
    let Some(page) = page else {
        return ResultatCheck {
            id: TECHNOLOGIES_STANDARDS.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page absente".to_owned()],
        };
    };
    if page.est_vide() {
        return ResultatCheck {
            id: TECHNOLOGIES_STANDARDS.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page vide (script non exécuté)".to_owned()],
        };
    }
    let mut motifs = Vec::new();
    let mut observations = Vec::new();
    for embed in &page.embeds {
        if embed.proprietaire() {
            motifs.push(Motif::sur(
                "embed_proprietaire_detecte",
                format!("{}: {}", embed.selecteur, embed.type_embed),
            ));
            observations.push(format!(
                "embed propriétaire : {} ({})",
                embed.selecteur, embed.type_embed
            ));
        }
    }
    if motifs.is_empty() {
        motifs.push(Motif::simple("technologies_standards_a_confirmer"));
        observations.push("aucun embed propriétaire détecté".to_owned());
    }
    ResultatCheck {
        id: TECHNOLOGIES_STANDARDS.id,
        issue: if motifs
            .iter()
            .any(|m| m.code == "embed_proprietaire_detecte")
        {
            Issue::NonConforme
        } else {
            Issue::SansObjet
        },
        motifs,
        observations,
    }
}

/// 4.5 : composants fonctionnels natifs majoritairement utilisés.
/// Ratio composants non-natifs (ARIA roles) / éléments natifs.
/// Seuil heuristique : > 30% de non-natifs = motif à examiner.
pub fn composants_natifs(
    _capture: &NetworkCapture,
    _hotes: &[String],
    page: Option<&crate::page::PageEvidence>,
) -> ResultatCheck {
    let Some(page) = page else {
        return ResultatCheck {
            id: COMPOSANTS_NATIFS.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page absente".to_owned()],
        };
    };
    if page.est_vide() {
        return ResultatCheck {
            id: COMPOSANTS_NATIFS.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page vide (script non exécuté)".to_owned()],
        };
    }
    let non_natifs = page.composants_non_natifs.len();
    let natifs = page.elements_natifs;
    let total = non_natifs + natifs;
    let mut motifs = Vec::new();
    let observations = vec![format!(
        "composants non-natifs: {non_natifs}, éléments natifs: {natifs}"
    )];
    if total > 0 {
        let ratio = non_natifs as f64 / total as f64;
        if ratio > 0.3 {
            motifs.push(Motif::sur(
                "composants_non_natifs_majoritaires",
                format!("{:.0}% de composants non-natifs", ratio * 100.0),
            ));
        }
    }
    if motifs.is_empty() {
        motifs.push(Motif::simple("composants_natifs_a_confirmer"));
    }
    ResultatCheck {
        id: COMPOSANTS_NATIFS.id,
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 4.6 : médias porteurs d'information uniquement.
/// Signale les médias sans contrôles, sans captions, ou en autoplay muet
/// comme potentiellement décoratifs. Ne peut pas juger la pertinence éditoriale.
pub fn medias_pertinents(
    _capture: &NetworkCapture,
    _hotes: &[String],
    page: Option<&crate::page::PageEvidence>,
) -> ResultatCheck {
    let Some(page) = page else {
        return ResultatCheck {
            id: MEDIAS_PERTINENTS.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page absente".to_owned()],
        };
    };
    if page.est_vide() {
        return ResultatCheck {
            id: MEDIAS_PERTINENTS.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page vide (script non exécuté)".to_owned()],
        };
    }
    let mut motifs = Vec::new();
    let mut observations = Vec::new();
    for media in &page.media {
        let suspect = !media.controls && !media.captions;
        let autoplay_muet = media.autoplay && media.muted && media.paused == Some(false);
        if suspect {
            motifs.push(Motif::sur(
                "media_sans_controles_ni_captions",
                media.selecteur.clone(),
            ));
            observations.push(format!(
                "média sans contrôles ni captions : {}",
                media.selecteur
            ));
        }
        if autoplay_muet {
            motifs.push(Motif::sur("media_autoplay_muet", media.selecteur.clone()));
            observations.push(format!("média en autoplay muet : {}", media.selecteur));
        }
    }
    if motifs.is_empty() && !page.media.is_empty() {
        motifs.push(Motif::simple("medias_pertinents_a_confirmer"));
        observations.push("médias présents, pertinence éditoriale à confirmer".to_owned());
    } else if page.media.is_empty() {
        motifs.push(Motif::simple("medias_pertinents_a_confirmer"));
        observations.push("aucun média détecté".to_owned());
    }
    ResultatCheck {
        id: MEDIAS_PERTINENTS.id,
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 4.10 : format de saisie attendu indiqué avant soumission.
/// Vérifie que les champs ont label, placeholder, pattern, aria-describedby,
/// title, autocomplete, min/max/step, minlength/maxlength comme indices de format.
pub fn format_saisie_page(
    _capture: &NetworkCapture,
    _hotes: &[String],
    page: Option<&crate::page::PageEvidence>,
) -> ResultatCheck {
    let Some(page) = page else {
        return ResultatCheck {
            id: FORMAT_SAISIE_PAGE.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page absente".to_owned()],
        };
    };
    if page.est_vide() {
        return ResultatCheck {
            id: FORMAT_SAISIE_PAGE.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page vide (script non exécuté)".to_owned()],
        };
    }
    let mut motifs = Vec::new();
    let mut observations = Vec::new();
    let mut total_champs = 0;
    let mut champs_avec_indice = 0;
    for champ in page.champs() {
        total_champs += 1;
        let a_indice = champ.a_label
            || champ.a_aria_label
            || champ.a_aria_describedby
            || champ.a_title
            || champ.placeholder
            || champ.pattern
            || champ.a_minlength
            || champ.a_maxlength
            || champ.a_min
            || champ.a_max
            || champ.a_step
            || champ.autocomplete.is_some();
        if a_indice {
            champs_avec_indice += 1;
        } else if !champ.desactive && champ.type_champ != "hidden" {
            motifs.push(Motif::sur(
                "champ_sans_indice_format",
                champ.selecteur.clone(),
            ));
            observations.push(format!("champ sans indice de format : {}", champ.selecteur));
        }
    }
    if total_champs > 0 {
        observations.push(format!(
            "champs analysés: {total_champs}, avec indice: {champs_avec_indice}"
        ));
    }
    if motifs.is_empty() && total_champs > 0 {
        motifs.push(Motif::simple("format_saisie_page_a_confirmer"));
        observations.push("tous les champs ont un indice de format".to_owned());
    } else if total_champs == 0 {
        motifs.push(Motif::simple("format_saisie_page_a_confirmer"));
        observations.push("aucun champ de formulaire détecté".to_owned());
    }
    ResultatCheck {
        id: FORMAT_SAISIE_PAGE.id,
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 4.11 : poids et formats de fichiers annoncés avant transfert.
/// Vérifie les liens de téléchargement pour indice_poids et extension connue.
pub fn fichiers_annonces(
    _capture: &NetworkCapture,
    _hotes: &[String],
    page: Option<&crate::page::PageEvidence>,
) -> ResultatCheck {
    let Some(page) = page else {
        return ResultatCheck {
            id: FICHIERS_ANNONCES.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page absente".to_owned()],
        };
    };
    if page.est_vide() {
        return ResultatCheck {
            id: FICHIERS_ANNONCES.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page vide (script non exécuté)".to_owned()],
        };
    }
    let mut motifs = Vec::new();
    let mut observations = Vec::new();
    for dl in &page.telechargements {
        if !dl.indice_poids {
            motifs.push(Motif::sur(
                "telechargement_sans_indice_poids",
                dl.selecteur.clone(),
            ));
            observations.push(format!(
                "téléchargement sans indice de poids : {} ({})",
                dl.selecteur, dl.ext
            ));
        } else {
            observations.push(format!(
                "téléchargement avec indice de poids : {} ({})",
                dl.selecteur, dl.ext
            ));
        }
    }
    if motifs.is_empty() && !page.telechargements.is_empty() {
        motifs.push(Motif::simple("fichiers_annonces_a_confirmer"));
        observations.push("tous les téléchargements ont un indice de poids".to_owned());
    } else if page.telechargements.is_empty() {
        motifs.push(Motif::simple("fichiers_annonces_a_confirmer"));
        observations.push("aucun lien de téléchargement détecté".to_owned());
    }
    ResultatCheck {
        id: FICHIERS_ANNONCES.id,
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 4.12 : information d'impact environnemental sur fonctionnalités lourdes.
/// Recherche des contrôles d'usage (sobriété, éco, impact, data saver).
pub fn info_impact(
    _capture: &NetworkCapture,
    _hotes: &[String],
    page: Option<&crate::page::PageEvidence>,
) -> ResultatCheck {
    let Some(page) = page else {
        return ResultatCheck {
            id: INFO_IMPACT.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page absente".to_owned()],
        };
    };
    if page.est_vide() {
        return ResultatCheck {
            id: INFO_IMPACT.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page vide (script non exécuté)".to_owned()],
        };
    }
    let mut motifs = Vec::new();
    let mut observations = Vec::new();
    if page.controles_usage.is_empty() {
        motifs.push(Motif::simple("controle_usage_absent"));
        observations.push("aucun contrôle d'usage (sobriété/éco) détecté".to_owned());
    } else {
        observations.push(format!(
            "contrôles d'usage détectés: {}",
            page.controles_usage.len()
        ));
        for c in &page.controles_usage {
            observations.push(format!("  - {} ({})", c.selecteur, c.tag));
        }
    }
    if motifs.is_empty() {
        motifs.push(Motif::simple("info_impact_a_confirmer"));
    }
    ResultatCheck {
        id: INFO_IMPACT.id,
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 4.14 : pas de dark patterns (cases pré-cochées, fausse urgence, labyrinthe).
/// Détecte les cases pré-cochées dans la page.
pub fn pas_dark_patterns(
    _capture: &NetworkCapture,
    _hotes: &[String],
    page: Option<&crate::page::PageEvidence>,
) -> ResultatCheck {
    let Some(page) = page else {
        return ResultatCheck {
            id: PAS_DARK_PATTERNS.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page absente".to_owned()],
        };
    };
    if page.est_vide() {
        return ResultatCheck {
            id: PAS_DARK_PATTERNS.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page vide (script non exécuté)".to_owned()],
        };
    }
    let mut motifs = Vec::new();
    let mut observations = Vec::new();
    for sel in &page.preselectionnes {
        motifs.push(Motif::sur("case_precochée_detectee", sel.clone()));
        observations.push(format!("case pré-cochée détectée : {}", sel));
    }
    if motifs.is_empty() {
        motifs.push(Motif::simple("dark_patterns_a_confirmer"));
        observations.push("aucune case pré-cochée détectée".to_owned());
    }
    ResultatCheck {
        id: PAS_DARK_PATTERNS.id,
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 4.15 : moyens de contrôle des usages (sobriété, mode sombre, data saver).
/// Vérifie la présence de contrôles d'usage identifiés dans la page.
pub fn controles_usage(
    _capture: &NetworkCapture,
    _hotes: &[String],
    page: Option<&crate::page::PageEvidence>,
) -> ResultatCheck {
    let Some(page) = page else {
        return ResultatCheck {
            id: CONTROLES_USAGE.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page absente".to_owned()],
        };
    };
    if page.est_vide() {
        return ResultatCheck {
            id: CONTROLES_USAGE.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page vide (script non exécuté)".to_owned()],
        };
    }
    let mut motifs = Vec::new();
    let mut observations = Vec::new();
    if page.controles_usage.is_empty() {
        motifs.push(Motif::simple("controle_usage_absent"));
        observations.push("aucun contrôle d'usage (sobriété/éco) détecté".to_owned());
    } else {
        observations.push(format!(
            "contrôles d'usage détectés: {}",
            page.controles_usage.len()
        ));
        for c in &page.controles_usage {
            observations.push(format!("  - {} ({})", c.selecteur, c.tag));
        }
    }
    if motifs.is_empty() {
        motifs.push(Motif::simple("controles_usage_a_confirmer"));
    }
    ResultatCheck {
        id: CONTROLES_USAGE.id,
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

/// 5.3 : définition vidéo adaptée — sélecteur de qualité ou mode sobriété.
/// Vérifie la présence de plusieurs sources vidéo (source_count > 1) ou
/// d'un contrôle de qualité (pas directement observable, on signale l'absence).
pub fn definition_video_page(
    _capture: &NetworkCapture,
    _hotes: &[String],
    page: Option<&crate::page::PageEvidence>,
) -> ResultatCheck {
    let Some(page) = page else {
        return ResultatCheck {
            id: DEFINITION_VIDEO_PAGE.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page absente".to_owned()],
        };
    };
    if page.est_vide() {
        return ResultatCheck {
            id: DEFINITION_VIDEO_PAGE.id,
            issue: Issue::NonEvalue,
            motifs: vec![],
            observations: vec!["preuve de page vide (script non exécuté)".to_owned()],
        };
    }
    let mut motifs = Vec::new();
    let mut observations = Vec::new();
    let mut videos_avec_sources = 0;
    for media in &page.media {
        if media.tag == "video" {
            if media.source_count > 1 {
                videos_avec_sources += 1;
                observations.push(format!(
                    "vidéo avec {} sources : {}",
                    media.source_count, media.selecteur
                ));
            } else {
                motifs.push(Motif::sur(
                    "video_sans_selecteur_qualite",
                    media.selecteur.clone(),
                ));
                observations.push(format!(
                    "vidéo sans sélecteur de qualité (1 source) : {}",
                    media.selecteur
                ));
            }
        }
    }
    if motifs.is_empty() && videos_avec_sources > 0 {
        motifs.push(Motif::simple("definition_video_page_a_confirmer"));
        observations.push("toutes les vidéos ont plusieurs sources".to_owned());
    } else if videos_avec_sources == 0 && !page.media.iter().any(|m| m.tag == "video") {
        motifs.push(Motif::simple("definition_video_page_a_confirmer"));
        observations.push("aucune vidéo détectée".to_owned());
    }
    ResultatCheck {
        id: DEFINITION_VIDEO_PAGE.id,
        issue: Issue::SansObjet,
        motifs,
        observations,
    }
}

fn est_video(request: &NetworkRequest) -> bool {
    let mime = content_type(request)
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    mime.starts_with("video/") || request.resource_type.as_deref() == Some("Media")
}

fn est_audio(request: &NetworkRequest) -> bool {
    let mime = content_type(request)
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    mime.starts_with("audio/") || request.resource_type.as_deref() == Some("Media")
}

/// Exécute un contrôle par identifiant stable `nom@revision`. `None` pour un
/// identifiant inconnu : un contrôle non déclaré n'est jamais un contrôle qui
/// se tait (un outil absent n'est pas un succès).
///
/// `hotes_controles` restreint le périmètre aux hôtes déclarés dans
/// `controles.toml` ou, à défaut, au domaine enregistrable du document.
#[must_use]
pub fn run(id: &str, capture: &NetworkCapture, hotes: &[String]) -> Option<ResultatCheck> {
    let nom = id.split('@').next().unwrap_or(id);
    match nom {
        "compression-texte" => Some(compression_texte(capture, hotes)),
        "polices-limitees" => Some(polices_limitees(capture, hotes)),
        "formats-images" => Some(formats_images(capture, hotes)),
        "ressources-statiques" => Some(ressources_statiques(capture, hotes)),
        "https" => Some(https(capture, hotes)),
        "ipv6" => Some(ipv6(capture, hotes)),
        "tls-1-3" => Some(tls_1_3(capture, hotes)),
        "cache-nouvel-acces" => Some(cache_nouvel_acces(capture, hotes)),
        "definition-video" => Some(definition_video(capture, hotes)),
        "compression-video" => Some(compression_video(capture, hotes)),
        "mode-ecoute-seule" => Some(mode_ecoute_seule(capture, hotes)),
        "mode-ecoute-seule-decl" => Some(mode_ecoute_seule_decl(capture, hotes)),
        "format-audio" => Some(format_audio(capture, hotes)),
        "revue-medias" => Some(revue_medias(capture, hotes)),
        "images-responsive" => Some(images_responsive(capture, hotes)),
        "ressources-inutilisees" => Some(ressources_inutilisees(capture, hotes)),
        "multi-ecrans" => Some(multi_ecrans(capture, hotes)),
        "capteurs-terminaux" => Some(capteurs_terminaux(capture, hotes)),
        "traitement-arriere-plan" => Some(traitement_arriere_plan(capture, hotes)),
        "lecture-automatique" => Some(lecture_automatique(capture, hotes)),
        "pas-defilement-infini" => Some(pas_defilement_infini(capture, hotes)),
        "services-tiers" => Some(services_tiers(capture, hotes)),
        "performance-autocompletion" => Some(performance_autocompletion(capture, hotes)),
        "format-saisie" => Some(format_saisie(capture, hotes)),
        "images-fichiers" => Some(images_fichiers(capture, hotes)),
        "notifications" => Some(notifications(capture, hotes)),
        "profil-materiel" => Some(profil_materiel(capture, hotes)),
        "connexion-bas-debit" => Some(connexion_bas_debit(capture, hotes)),
        "navigateur-version" => Some(navigateur_version(capture, hotes)),
        "responsive" => Some(responsive(capture, hotes)),
        _ => None,
    }
}

/// Exécute un contrôle basé sur la preuve de page (`PageEvidence`).
/// Retourne `None` pour un identifiant inconnu ou si la preuve de page est requise
/// mais non fournie.
#[must_use]
pub fn run_page(
    id: &str,
    _capture: &NetworkCapture,
    _hotes: &[String],
    page: Option<&crate::page::PageEvidence>,
) -> Option<ResultatCheck> {
    let nom = id.split('@').next().unwrap_or(id);
    match nom {
        "technologies-standards" => Some(technologies_standards(_capture, _hotes, page)),
        "composants-natifs" => Some(composants_natifs(_capture, _hotes, page)),
        "medias-pertinents" => Some(medias_pertinents(_capture, _hotes, page)),
        "format-saisie-page" => Some(format_saisie_page(_capture, _hotes, page)),
        "fichiers-annonces" => Some(fichiers_annonces(_capture, _hotes, page)),
        "info-impact" => Some(info_impact(_capture, _hotes, page)),
        "pas-dark-patterns" => Some(pas_dark_patterns(_capture, _hotes, page)),
        "controles-usage" => Some(controles_usage(_capture, _hotes, page)),
        "definition-video-page" => Some(definition_video_page(_capture, _hotes, page)),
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
            remote_ip: None,
            tls_protocol: None,
            response_headers: headers,
        }
    }

    fn capture(extra: Vec<NetworkRequest>) -> NetworkCapture {
        // Toutes les vérifications exigent un document chargé : sans lui,
        // elles doivent échouer en « non évalué », jamais conclure quoi que ce
        // soit. Les fixtures simulent une page chargée et compressée (le
        // document ne doit pas être le seul texte non compressé).
        let mut document = req(
            "https://exemple.test/",
            "Document",
            "text/html",
            Some("gzip"),
            100,
        );
        document
            .response_headers
            .insert("content-encoding".to_owned(), "gzip".to_owned());
        let mut requests = vec![document];
        requests.extend(extra);
        NetworkCapture {
            content_encoding_collecte: true,

            requests,
            cookies: None,
        }
    }

    #[test]
    fn une_capture_sans_marquage_content_encoding_est_non_evaluee() {
        let mut capture = capture(vec![req(
            "https://exemple.test/a.css",
            "Stylesheet",
            "text/css",
            None,
            1000,
        )]);
        capture.content_encoding_collecte = false;
        let rapport = compression_texte(&capture, &[]);
        assert_eq!(rapport.issue, Issue::NonEvalue);
        assert!(rapport
            .motifs
            .iter()
            .any(|m| m.code == "enregistrement_content_encoding_absent"));
    }

    #[test]
    fn https_sans_requete_jugeable_ne_valide_rien() {
        let mut capture = capture(vec![]);
        // Document chargé mais URL non analysable : hotes_controles l'exclut.
        capture.requests[0].url = String::new();
        let rapport = https(&capture, &[]);
        assert_eq!(rapport.issue, Issue::SansObjet);
        assert!(rapport.motifs.is_empty());
    }

    #[test]
    fn ipv4_mappee_en_ipv6_n_etablit_pas_ipv6() {
        let mut capture = capture(vec![]);
        capture.requests[0].remote_ip = Some("::ffff:203.0.113.5".to_owned());
        let rapport = ipv6(&capture, &[]);
        assert_eq!(rapport.issue, Issue::SansObjet);
        assert_eq!(rapport.motifs[0].code, "ipv6_non_observe");
    }

    #[test]
    fn https_detecte_une_ressource_servie_en_http() {
        let mut capture_http = capture(vec![req(
            "https://exemple.test/",
            "Document",
            "text/html",
            None,
            1000,
        )]);
        capture_http.requests.push(req(
            "http://exemple.test/a.css",
            "Stylesheet",
            "text/css",
            None,
            100,
        ));
        let rapport = https(&capture_http, &[]);
        assert_eq!(rapport.issue, Issue::NonConforme);
        assert_eq!(rapport.motifs[0].code, "protocole_http_observe");
        assert_eq!(
            rapport.motifs[0].sujet.as_deref(),
            Some("http://exemple.test/a.css")
        );

        let tout_https = capture(vec![req(
            "https://exemple.test/",
            "Document",
            "text/html",
            None,
            1000,
        )]);
        assert_eq!(https(&tout_https, &[]).issue, Issue::Conforme);
    }

    #[test]
    fn https_signale_une_requete_http_meme_si_elle_echoue() {
        let mut capture_http = capture(vec![req(
            "https://exemple.test/",
            "Document",
            "text/html",
            None,
            1000,
        )]);
        let mut ressource_http = req(
            "http://exemple.test/introuvable.css",
            "Stylesheet",
            "text/css",
            None,
            0,
        );
        ressource_http.status = Some(404);
        capture_http.requests.push(ressource_http);

        assert_eq!(https(&capture_http, &[]).issue, Issue::NonConforme);
    }

    #[test]
    fn ipv6_ne_conclut_que_sur_une_adresse_v6_observee() {
        // `capture` insère déjà le document : c'est lui qu'il faut détailler.
        let mut capture_v6 = capture(vec![]);
        capture_v6.requests[0].remote_ip = Some("2001:db8::1".to_owned());
        let rapport_v6 = ipv6(&capture_v6, &[]);
        assert_eq!(rapport_v6.issue, Issue::Conforme);
        assert!(!format!("{rapport_v6:?}").contains("2001:db8"));

        let mut capture_v4 = capture(vec![]);
        capture_v4.requests[0].remote_ip = Some("192.0.2.1".to_owned());
        let rapport = ipv6(&capture_v4, &[]);
        assert_eq!(rapport.issue, Issue::SansObjet);
        assert_eq!(rapport.motifs[0].code, "ipv6_non_observe");
    }

    #[test]
    fn tls_1_3_ne_conclut_que_sur_une_version_observee() {
        let mut v13 = capture(vec![]);
        v13.requests[0].tls_protocol = Some("TLS 1.3".to_owned());
        assert_eq!(tls_1_3(&v13, &[]).issue, Issue::Conforme);

        let mut v12 = capture(vec![]);
        v12.requests[0].tls_protocol = Some("TLS 1.2".to_owned());
        let rapport = tls_1_3(&v12, &[]);
        assert_eq!(rapport.issue, Issue::SansObjet);
        assert_eq!(rapport.motifs[0].code, "tls_version_anteriorisee");

        let rapport = tls_1_3(&capture(vec![]), &[]);
        assert_eq!(rapport.issue, Issue::SansObjet);
        assert_eq!(rapport.motifs[0].code, "tls_1_3_non_observe");
    }

    #[test]
    fn cache_sans_reutilisation_observable_reste_a_revoir() {
        let mut css = req(
            "https://exemple.test/a.css",
            "Stylesheet",
            "text/css",
            None,
            100,
        );
        css.response_headers.insert(
            "cache-control".to_owned(),
            "public, max-age=3600".to_owned(),
        );
        let rapport = cache_nouvel_acces(
            &capture(vec![
                req("https://exemple.test/", "Document", "text/html", None, 1000),
                css,
            ]),
            &[],
        );
        assert_eq!(rapport.issue, Issue::SansObjet);
        assert_eq!(rapport.motifs[0].code, "cache_reutilisation_non_observable");
        assert!(rapport
            .motifs
            .iter()
            .all(|m| m.code != "cache_control_absent"));
    }

    #[test]
    fn cache_sans_en_tete_ajoute_un_motif_supplementaire() {
        let rapport = cache_nouvel_acces(
            &capture(vec![req(
                "https://exemple.test/",
                "Document",
                "text/html",
                None,
                1000,
            )]),
            &[],
        );
        assert_eq!(rapport.issue, Issue::SansObjet);
        assert!(rapport
            .motifs
            .iter()
            .any(|m| m.code == "cache_control_absent"));
    }

    #[test]
    fn compression_echec_avec_code_de_motif_stable() {
        let rapport = compression_texte(
            &capture(vec![req(
                "https://exemple.test/a.css",
                "Stylesheet",
                "text/css",
                None,
                1000,
            )]),
            &[],
        );
        assert_eq!(rapport.issue, Issue::NonConforme);
        assert_eq!(rapport.motifs[0].code, "texte_non_compresse");
        assert_eq!(
            rapport.motifs[0].sujet.as_deref(),
            Some("https://exemple.test/a.css")
        );
    }

    #[test]
    fn compression_conforme_quand_le_txt_est_compresse() {
        let rapport = compression_texte(
            &capture(vec![req(
                "https://exemple.test/a.js",
                "Script",
                "application/javascript",
                Some("gzip"),
                1000,
            )]),
            &[],
        );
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
        let rapport = polices_limitees(&capture(polices), &[]);
        assert_eq!(rapport.issue, Issue::Conforme);
    }

    #[test]
    fn cinq_variantes_au_dessus_de_400_ko_sont_non_conformes() {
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
        let rapport = polices_limitees(&capture(polices), &[]);
        assert_eq!(rapport.issue, Issue::NonConforme);
        assert_eq!(rapport.motifs[0].code, "trop_de_polices");
    }

    #[test]
    fn cinq_variantes_sous_400_ko_sont_conformes() {
        // La fiche valide « au moins l'une » des conditions : le seuil de
        // 400 Ko suffit seul, même au-delà de deux polices.
        let polices = (1..=5)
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
        let rapport = polices_limitees(&capture(polices), &[]);
        assert_eq!(rapport.issue, Issue::Conforme);
    }

    #[test]
    fn polices_sans_mesure_restent_a_revoir() {
        let polices: Vec<NetworkRequest> = (1..=3)
            .map(|i| NetworkRequest {
                id: format!("p{i}"),
                url: format!("https://exemple.test/q{i}.woff2"),
                status: Some(200),
                resource_type: Some("Font".to_owned()),
                transferred_bytes: None,
                decoded_bytes: None,
                third_party: false,
                remote_ip: None,
                tls_protocol: None,
                response_headers: std::collections::HashMap::from([(
                    "content-type".to_owned(),
                    "font/woff2".to_owned(),
                )]),
            })
            .collect();
        let rapport = polices_limitees(&capture(polices), &[]);
        assert_eq!(rapport.issue, Issue::SansObjet);
        assert!(rapport
            .motifs
            .iter()
            .any(|m| m.code == "taille_police_inconnue"));
    }

    #[test]
    fn format_png_donne_un_motif_a_examiner_jamais_un_verdict() {
        let rapport = formats_images(
            &capture(vec![req(
                "https://exemple.test/logo.png",
                "Image",
                "image/png",
                None,
                1000,
            )]),
            &[],
        );
        assert_eq!(rapport.issue, Issue::SansObjet);
        assert_eq!(rapport.motifs[0].code, "format_image_a_examiner");
    }

    #[test]
    fn ressources_statiques_sur_deux_hotes_du_meme_site_sont_un_manquement_prouve() {
        let a = req(
            "https://exemple.test/a.css",
            "Stylesheet",
            "text/css",
            None,
            100,
        );
        // Deux hôtes du même domaine enregistrable : le service sert ses
        // ressources statiques depuis deux origines à l'instant t.
        let b = req(
            "https://static.exemple.test/b.js",
            "Script",
            "application/javascript",
            None,
            100,
        );
        // Un service tiers hors domaine enregistrable est exclu.
        let tiers = req(
            "https://analytics.autre.test/c.js",
            "Script",
            "application/javascript",
            None,
            100,
        );
        let rapport = ressources_statiques(&capture(vec![a, b, tiers]), &[]);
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
    fn ressources_statiques_sur_un_seul_domaine_sont_conformes() {
        let a = req(
            "https://exemple.test/a.css",
            "Stylesheet",
            "text/css",
            None,
            100,
        );
        let b = req(
            "https://exemple.test/b.js",
            "Script",
            "application/javascript",
            None,
            100,
        );
        let rapport = ressources_statiques(&capture(vec![a, b]), &[]);
        assert_eq!(rapport.issue, Issue::Conforme);
    }

    #[test]
    fn une_capture_vide_donne_non_evalue_jamais_conforme() {
        let capture_vide = NetworkCapture {
            content_encoding_collecte: true,
            requests: vec![],
            cookies: None,
        };
        for rapport in [
            compression_texte(&capture_vide, &[]),
            polices_limitees(&capture_vide, &[]),
            formats_images(&capture_vide, &[]),
            ressources_statiques(&capture_vide, &[]),
        ] {
            assert_eq!(rapport.issue, Issue::NonEvalue, "{}", rapport.id);
            assert!(rapport.motifs.is_empty(), "{}", rapport.id);
        }
    }

    #[test]
    fn les_images_toutes_modernes_donnent_un_motif_a_confirmer() {
        let rapport = formats_images(
            &capture(vec![req(
                "https://exemple.test/logo.avif",
                "Image",
                "image/avif",
                None,
                1000,
            )]),
            &[],
        );
        assert_eq!(rapport.issue, Issue::SansObjet);
        assert_eq!(rapport.motifs[0].code, "format_conforme_a_confirmer");
    }

    #[test]
    fn les_nouveaux_controles_ne_produisent_que_des_motifs_a_revoir() {
        let mut tierce = req(
            "https://tiers.exemple.test/pixel.js",
            "Script",
            "application/javascript",
            None,
            100,
        );
        tierce.third_party = true;
        let rich = capture(vec![
            req(
                "https://exemple.test/video.mp4",
                "Media",
                "video/mp4",
                None,
                1000,
            ),
            req(
                "https://exemple.test/son.mp3",
                "Media",
                "audio/mpeg",
                None,
                1000,
            ),
            req(
                "https://exemple.test/logo.png",
                "Image",
                "image/png",
                None,
                1000,
            ),
            req(
                "https://exemple.test/api/autocomplete?q=te",
                "XHR",
                "application/json",
                None,
                100,
            ),
            req(
                "https://exemple.test/api/upload",
                "Fetch",
                "application/json",
                None,
                100,
            ),
            req(
                "https://exemple.test/push/register",
                "Fetch",
                "application/json",
                None,
                100,
            ),
            tierce,
        ]);
        let new_checks = [
            "definition-video",
            "compression-video",
            "mode-ecoute-seule",
            "mode-ecoute-seule-decl",
            "format-audio",
            "revue-medias",
            "images-responsive",
            "multi-ecrans",
            "capteurs-terminaux",
            "traitement-arriere-plan",
            "lecture-automatique",
            "pas-defilement-infini",
            "services-tiers",
            "performance-autocompletion",
            "format-saisie",
            "images-fichiers",
            "notifications",
            "profil-materiel",
            "connexion-bas-debit",
            "navigateur-version",
            "responsive",
        ];
        for id in new_checks {
            let resultat = run(id, &rich, &[]).expect("contrôle déclaré");
            assert_eq!(
                resultat.issue,
                Issue::SansObjet,
                "{id} : un contrôle non probant ne tranche pas"
            );
            assert!(!resultat.motifs.is_empty(), "{id} : motif attendu");
        }
    }

    #[test]
    fn ressources_inutilisees_distingue_preload_charge_et_orphelin() {
        let charge = capture(vec![
            req(
                "https://exemple.test/a.js",
                "Preload",
                "application/javascript",
                None,
                100,
            ),
            req(
                "https://exemple.test/a.js",
                "Script",
                "application/javascript",
                None,
                100,
            ),
        ]);
        let resultat = ressources_inutilisees(&charge, &[]);
        assert_eq!(resultat.issue, Issue::Conforme);
        assert!(resultat.motifs.is_empty());

        let orphelin = capture(vec![req(
            "https://exemple.test/b.js",
            "Preload",
            "application/javascript",
            None,
            100,
        )]);
        let resultat = ressources_inutilisees(&orphelin, &[]);
        assert_eq!(resultat.issue, Issue::NonConforme);
        assert_eq!(resultat.motifs[0].code, "preload_inutile");
    }

    #[test]
    fn les_definitions_ont_des_identifiants_et_motifs_stables() {
        // Les contrôles de type "declaration" peuvent avoir reads vide
        let declaration_only = [
            "revue-medias@1",
            "mode-ecoute-seule-decl@1",
            "multi-ecrans@1",
            "capteurs-terminaux@1",
            "profil-materiel@1",
            "navigateur-version@1",
            "responsive@1",
        ];
        for definition in DEFINITIONS {
            let (name, revision) = definition.id.split_once('@').expect("révision");
            assert!(!name.is_empty());
            assert_eq!(revision, "1");
            assert!(!definition.motifs.is_empty(), "{}", definition.id);
            if !declaration_only.contains(&definition.id) {
                assert!(!definition.reads.is_empty(), "{}", definition.id);
            }
        }
    }

    #[test]
    fn url_publique_preserve_le_port_sans_identifiants_ni_requete() {
        assert_eq!(
            url_publique("https://user:secret@example.test:8443/page?token=x#frag"),
            "https://example.test:8443/page"
        );
    }
}
