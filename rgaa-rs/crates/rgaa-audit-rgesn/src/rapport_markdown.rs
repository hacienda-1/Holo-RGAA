//! Rapport Markdown de l'audit RGESN (P2), par exigence, avec remédiation.
//!
//! Aucun score n'est rendu : l'ADR 0008 interdit d'affirmer une conformité
//! RGESN que l'outil n'a pas prouvée. Chaque ligne dit ce qui fonde le verdict
//! (`mesure`, `déclaration`) et les motifs stables qui l'expliquent.

use crate::{CriterionStatus, RapportRgesn};

/// Libellé d'un état, dans le vocabulaire du référentiel.
fn etat(statut: &CriterionStatus) -> &'static str {
    match statut {
        CriterionStatus::Pass => "conforme",
        CriterionStatus::Fail => "non conforme",
        CriterionStatus::NotApplicable => "sans objet (N/A)",
        CriterionStatus::NeedsReview => "à revoir",
        CriterionStatus::NotTested => "non évalué",
        CriterionStatus::Error => "erreur de collecte",
    }
}

/// Remédiation associée à un code de motif stable. Un code sans remédiation
/// connue renvoie vers la fiche officielle, sans inventer de correction.
fn remediation(code: &str) -> &'static str {
    match code {
        "texte_non_compresse" => {
            "activer la compression (gzip ou brotli) sur les réponses texte servies par le service"
        }
        "trop_de_polices" => {
            "limiter à deux polices (quatre variantes au plus) ou à 400 Ko de polices par page, \
             comme le demande la fiche 4.8"
        }
        "format_image_a_examiner" => {
            "vérifier le format de l'image par rapport à son contenu ; privilégier WebP, AVIF ou \
             JPEG XL (la fiche 5.1 admet un format de repli)"
        }
        "ressources_statiques_multi_domaines" => {
            "servir les ressources statiques du service depuis un seul nom de domaine (fiche 6.7)"
        }
        "protocole_non_observable" => {
            "vérifier manuellement que le service prend en charge HTTP/2 ou HTTP/3 (fiche 6.7)"
        }
        "protocole_http_observe" => {
            "servir la ressource en HTTPS : la fiche 3.3 demande HTTPS et non HTTP"
        }
        "ipv6_non_observe" => {
            "vérifier l'accessibilité IPv6 depuis un équipement IPv4 désactivé : la capture ne la prouve pas (fiche 3.3)"
        }
        "tls_1_3_non_observe" => {
            "vérifier la prise en charge de TLS 1.3 côté serveur : la capture ne la montre pas (fiche 3.3)"
        }
        "tls_version_anteriorisee" => {
            "activer TLS 1.3 et désactiver TLS 1.0/1.1 côté serveur (fiche 3.3)"
        }
        "cache_reutilisation_non_observable" => {
            "accéder plusieurs fois au service et vérifier la réutilisation effective du cache (fiche 6.2)"
        }
        "cache_control_absent" => {
            "déclarer une stratégie de cache frontend et documenter les en-têtes cache-control (fiche 6.2)"
        }
        _ => "consulter la fiche du critère et documenter la preuve manquante",
    }
}

/// Rend le rapport en Markdown.
#[must_use]
pub fn rendre(rapport: &RapportRgesn) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "# Audit RGESN — version {}\n\n",
        rapport.version_referentiel
    ));
    out.push_str(
        "Aucun score de conformité n'est calculé : l'outil ne s'affirme que sur les preuves \\
         qu'il a observées ou les déclarations confirmées par l'équipe.\n\n",
    );
    if let Some(empreinte) = &rapport.empreinte_capture {
        out.push_str(&format!("Empreinte de la capture : `{empreinte}`\n\n"));
    }
    if let Some(date) = &rapport.date_evaluation {
        out.push_str(&format!("Date d'évaluation : `{date}`\n\n"));
    }
    if let Some(empreinte) = &rapport.empreinte_declaration {
        out.push_str(&format!("Déclaration prise en compte : `{empreinte}`\n\n"));
    }

    out.push_str("| Critère | État | Contrôle | Motifs |\n");
    out.push_str("|---|---|---|---|\n");
    for critere in &rapport.criteres {
        let motifs = critere
            .motifs
            .iter()
            .map(|motif| motif.code)
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!(
            "| `{}` | {} | {} | {} |\n",
            critere.id,
            etat(&critere.statut),
            critere.controle.as_deref().unwrap_or("—"),
            if motifs.is_empty() { "—" } else { &motifs }
        ));
    }

    out.push_str("\n## Détail\n");
    for critere in &rapport.criteres {
        if critere.statut == CriterionStatus::Pass
            && critere.motifs.is_empty()
            && critere.exigences.is_empty()
        {
            continue;
        }
        out.push_str(&format!(
            "\n### `{}` — {}\n\n{}\n",
            critere.id,
            etat(&critere.statut),
            critere.justification
        ));
        for exigence in &critere.exigences {
            out.push_str(&format!(
                "- Exigence `{}` ({}) : {} — {}\n",
                exigence.id,
                exigence
                    .nature
                    .map(|nature| format!("{nature:?}").to_ascii_lowercase())
                    .unwrap_or_else(|| "non typée".to_owned()),
                etat(&exigence.statut),
                exigence.justification
            ));
            if let Some(proposition) = &exigence.proposition {
                out.push_str(&format!(
                    "  - Proposition à confirmer : {}.\n",
                    etat(proposition)
                ));
            }
        }
        for motif in &critere.motifs {
            out.push_str(&format!(
                "- Motif `{}`{} — remédiation : {}.\n",
                motif.code,
                motif
                    .sujet
                    .as_deref()
                    .map(|sujet| format!(" ({sujet})"))
                    .unwrap_or_default(),
                remediation(motif.code)
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RapportRgesn;

    #[test]
    fn le_rapport_contient_les_78_criteres_sans_score() {
        let markdown = rendre(&RapportRgesn::auditer(None, None));
        assert_eq!(markdown.matches("| `rgesn:").count(), 78);
        assert!(markdown.contains("Aucun score de conformité"));
        assert!(!markdown.contains("Score :"));
        for interdit in ["Core Web Vitals", "LCP", "INP", "CLS"] {
            assert!(!markdown.contains(interdit), "{interdit}");
        }
    }

    #[test]
    fn les_motifs_portent_leur_remédiation() {
        use rgaa_obscura::{NetworkCapture, NetworkRequest};
        let mut document_headers = std::collections::HashMap::new();
        document_headers.insert("content-type".to_owned(), "text/html".to_owned());
        document_headers.insert("content-encoding".to_owned(), "gzip".to_owned());
        let capture = NetworkCapture {
            content_encoding_collecte: true,
            requests: vec![
                NetworkRequest {
                    id: "doc".to_owned(),
                    url: "https://exemple.test/".to_owned(),
                    status: Some(200),
                    resource_type: Some("Document".to_owned()),
                    transferred_bytes: None,
                    decoded_bytes: Some(2000),
                    third_party: false,
                    remote_ip: None,
                    tls_protocol: None,
                    response_headers: document_headers,
                },
                NetworkRequest {
                    id: "css".to_owned(),
                    url: "https://exemple.test/a.css".to_owned(),
                    status: Some(200),
                    resource_type: Some("Stylesheet".to_owned()),
                    transferred_bytes: None,
                    decoded_bytes: Some(1000),
                    third_party: false,
                    remote_ip: None,
                    tls_protocol: None,
                    response_headers: std::collections::HashMap::from([(
                        "content-type".to_owned(),
                        "text/css".to_owned(),
                    )]),
                },
            ],
            cookies: None,
        };
        let markdown = rendre(&RapportRgesn::auditer(Some(&capture), None));
        assert!(markdown.contains("`texte_non_compresse`"));
        assert!(markdown.contains("activer la compression"));
        assert!(markdown.contains("Empreinte de la capture : `sha256:"));
    }
}
