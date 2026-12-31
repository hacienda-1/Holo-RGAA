//! Admission des pièces fournies au dossier d'audit (#564).
//!
//! Noyau pur, sans E/S : à partir du nom et des octets d'un fichier, il calcule l'empreinte,
//! détecte le type réel par signature, applique la limite de taille et fixe un statut de
//! traitement. Le type vient du contenu, jamais du nom seul, et aucun verdict RGAA n'en est
//! dérivé : une pièce non reconnue, malformée ou incohérente reste une référence non analysée,
//! avec sa raison. [`rapprocher`] classe ensuite la pièce face à celles déjà au dossier : un
//! doublon n'est pas ré-enregistré, une révision devient une nouvelle version sans écraser
//! la précédente.

use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Limite par défaut d'une pièce, en octets.
pub const TAILLE_MAX_DEFAUT: u64 = 25 * 1024 * 1024;

/// Fenêtre de recherche de `%%EOF` en queue d'un PDF.
const FENETRE_PDF: usize = 1024;

/// Extensions exécutables ou à macros : jamais stockées comme pièces.
const EXTENSIONS_REFUSEES: &[&str] = &[
    "exe", "dll", "bat", "cmd", "com", "msi", "sh", "ps1", "vbs", "jar", "docm", "xlsm", "pptm",
];

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TypePiece {
    Pdf,
    /// Conteneur zip (OOXML ou OpenDocument) : reconnu, pas encore analysé.
    Office,
    Png,
    Jpeg,
    Inconnu,
}

/// Pourquoi une pièce n'est pas analysée automatiquement.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Error)]
#[serde(rename_all = "snake_case")]
pub enum Raison {
    #[error("format non pris en charge : revue manuelle")]
    FormatNonPrisEnCharge,
    #[error("signature du format absente : fichier malformé ou extension trompeuse")]
    SignatureAbsente,
    #[error("extension .{declaree} incohérente avec le contenu détecté ({detecte:?})")]
    ExtensionIncoherente {
        declaree: String,
        detecte: TypePiece,
    },
    #[error("PDF tronqué ou malformé (marqueur de fin absent)")]
    PdfTronque,
    #[error("format reconnu mais non analysé automatiquement : revue manuelle")]
    RevueManuelle,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatutTraitement {
    /// Conservée comme référence ; aucun contrôle n'a été exécuté.
    ReferenceNonAnalysee,
    /// PDF bien formé : le contrôle de #443 peut être appelé.
    EnAttenteAnalyse,
    /// Un contrôle a produit un résultat (posé par l'appelant, jamais par l'admission).
    Analysee,
}

impl StatutTraitement {
    /// Seule une pièce effectivement analysée peut compter comme vérifiée.
    #[must_use]
    pub fn compte_comme_verifiee(self) -> bool {
        matches!(self, Self::Analysee)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Limites {
    pub taille_max: u64,
}

impl Default for Limites {
    fn default() -> Self {
        Self {
            taille_max: TAILLE_MAX_DEFAUT,
        }
    }
}

/// Pièce refusée : elle n'est pas conservée.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Refus {
    #[error("fichier vide")]
    Vide,
    #[error("fichier de {taille} octets, au-dessus de la limite de {max} octets")]
    TropGrosse { taille: u64, max: u64 },
    #[error("fichier exécutable ou à macros refusé")]
    ExecutableOuMacro,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PieceAdmise {
    /// Nom de fichier sans répertoire.
    pub nom: String,
    pub taille: u64,
    /// Type détecté dans le contenu.
    pub type_piece: TypePiece,
    /// SHA-256 hexadécimal minuscule.
    pub sha256: String,
    pub statut: StatutTraitement,
    pub raison: Option<Raison>,
}

fn extension(nom: &str) -> Option<String> {
    Path::new(nom)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

fn type_attendu(extension: &str) -> Option<TypePiece> {
    match extension {
        "pdf" => Some(TypePiece::Pdf),
        "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" => Some(TypePiece::Office),
        "png" => Some(TypePiece::Png),
        "jpg" | "jpeg" => Some(TypePiece::Jpeg),
        _ => None,
    }
}

fn contient(octets: &[u8], motif: &[u8]) -> bool {
    octets.windows(motif.len()).any(|w| w == motif)
}

fn type_detecte(octets: &[u8]) -> Option<TypePiece> {
    if octets.starts_with(b"%PDF-") {
        Some(TypePiece::Pdf)
    } else if octets.starts_with(b"PK\x03\x04")
        // Les noms d'entrées zip sont en clair : un zip sans structure Office n'est pas une pièce Office.
        && (contient(octets, b"[Content_Types].xml") || contient(octets, b"mimetype"))
    {
        Some(TypePiece::Office)
    } else if octets.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(TypePiece::Png)
    } else if octets.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(TypePiece::Jpeg)
    } else {
        None
    }
}

fn est_executable(octets: &[u8]) -> bool {
    octets.starts_with(b"MZ") || octets.starts_with(b"\x7fELF")
}

/// Valide une pièce et fixe son statut. Le contenu n'est jamais interprété ni exécuté.
pub fn admettre(nom: &str, octets: &[u8], limites: &Limites) -> Result<PieceAdmise, Refus> {
    let taille = octets.len() as u64;
    if taille == 0 {
        return Err(Refus::Vide);
    }
    if taille > limites.taille_max {
        return Err(Refus::TropGrosse {
            taille,
            max: limites.taille_max,
        });
    }
    let nom = Path::new(nom)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(nom)
        .to_owned();
    let declaree = extension(&nom);
    let detecte = type_detecte(octets);
    if est_executable(octets)
        || (detecte == Some(TypePiece::Office) && contient(octets, b"vbaProject.bin"))
        || declaree
            .as_deref()
            .is_some_and(|e| EXTENSIONS_REFUSEES.contains(&e))
    {
        return Err(Refus::ExecutableOuMacro);
    }

    let (type_piece, statut, raison) = match detecte {
        None if declaree.as_deref().and_then(type_attendu).is_some() => (
            TypePiece::Inconnu,
            StatutTraitement::ReferenceNonAnalysee,
            Some(Raison::SignatureAbsente),
        ),
        None => (
            TypePiece::Inconnu,
            StatutTraitement::ReferenceNonAnalysee,
            Some(Raison::FormatNonPrisEnCharge),
        ),
        Some(d) if declaree.as_deref().and_then(type_attendu) != Some(d) => (
            d,
            StatutTraitement::ReferenceNonAnalysee,
            Some(Raison::ExtensionIncoherente {
                declaree: declaree.unwrap_or_default(),
                detecte: d,
            }),
        ),
        Some(TypePiece::Pdf) => {
            let queue = &octets[octets.len().saturating_sub(FENETRE_PDF)..];
            if queue.windows(5).any(|w| w == b"%%EOF") {
                (TypePiece::Pdf, StatutTraitement::EnAttenteAnalyse, None)
            } else {
                (
                    TypePiece::Pdf,
                    StatutTraitement::ReferenceNonAnalysee,
                    Some(Raison::PdfTronque),
                )
            }
        }
        Some(d) => (
            d,
            StatutTraitement::ReferenceNonAnalysee,
            Some(Raison::RevueManuelle),
        ),
    };

    Ok(PieceAdmise {
        nom,
        taille,
        type_piece,
        sha256: format!("{:x}", Sha256::digest(octets)),
        statut,
        raison,
    })
}

/// Pièce déjà au dossier, vue par le rapprochement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceConnue {
    pub id: String,
    pub nom: String,
    pub sha256: String,
    pub version: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rapprochement {
    Nouvelle,
    /// Même empreinte qu'une pièce existante : rien à enregistrer.
    Doublon {
        id: String,
    },
    /// Même nom, contenu différent : nouvelle version, la précédente reste intacte.
    Revision {
        precedente: String,
        version: u32,
    },
}

/// Compare une pièce admise aux pièces du dossier. Aucun cas n'écrase une pièce existante.
#[must_use]
pub fn rapprocher(admise: &PieceAdmise, connues: &[PieceConnue]) -> Rapprochement {
    if let Some(p) = connues.iter().find(|p| p.sha256 == admise.sha256) {
        return Rapprochement::Doublon { id: p.id.clone() };
    }
    connues
        .iter()
        .filter(|p| p.nom.eq_ignore_ascii_case(&admise.nom))
        .max_by_key(|p| p.version)
        .map_or(Rapprochement::Nouvelle, |p| Rapprochement::Revision {
            precedente: p.id.clone(),
            version: p.version + 1,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PDF: &[u8] = b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\ntrailer\n%%EOF\n";

    fn admettre_defaut(nom: &str, octets: &[u8]) -> Result<PieceAdmise, Refus> {
        admettre(nom, octets, &Limites::default())
    }

    #[test]
    fn pdf_bien_forme_attend_l_analyse_avec_son_empreinte() {
        let p = admettre_defaut("declaration.pdf", PDF).unwrap();
        assert_eq!(p.type_piece, TypePiece::Pdf);
        assert_eq!(p.statut, StatutTraitement::EnAttenteAnalyse);
        assert_eq!(p.raison, None);
        assert_eq!(p.sha256.len(), 64);
        assert!(!p.statut.compte_comme_verifiee());
    }

    #[test]
    fn le_nom_ne_garde_pas_de_repertoire() {
        let p = admettre_defaut("../../etc/declaration.pdf", PDF).unwrap();
        assert_eq!(p.nom, "declaration.pdf");
    }

    #[test]
    fn pdf_tronque_reste_reference_non_analysee() {
        let p = admettre_defaut("a.pdf", b"%PDF-1.7\nincomplet").unwrap();
        assert_eq!(p.statut, StatutTraitement::ReferenceNonAnalysee);
        assert_eq!(p.raison, Some(Raison::PdfTronque));
    }

    #[test]
    fn extension_pdf_sur_un_contenu_png_est_incoherente() {
        let png = b"\x89PNG\r\n\x1a\nxxxx";
        let p = admettre_defaut("faux.pdf", png).unwrap();
        assert_eq!(p.type_piece, TypePiece::Png);
        assert_eq!(p.statut, StatutTraitement::ReferenceNonAnalysee);
        assert!(matches!(
            p.raison,
            Some(Raison::ExtensionIncoherente {
                detecte: TypePiece::Png,
                ..
            })
        ));
    }

    #[test]
    fn extension_pdf_sans_signature_est_malformee() {
        let p = admettre_defaut("vide.pdf", b"juste du texte").unwrap();
        assert_eq!(p.type_piece, TypePiece::Inconnu);
        assert_eq!(p.raison, Some(Raison::SignatureAbsente));
    }

    #[test]
    fn format_inconnu_est_une_reference_non_analysee() {
        let p = admettre_defaut("notes.txt", b"bonjour").unwrap();
        assert_eq!(p.statut, StatutTraitement::ReferenceNonAnalysee);
        assert_eq!(p.raison, Some(Raison::FormatNonPrisEnCharge));
        assert!(!p.statut.compte_comme_verifiee());
    }

    #[test]
    fn office_reconnu_va_en_revue_manuelle() {
        let p = admettre_defaut("plan.docx", b"PK\x03\x04[Content_Types].xml").unwrap();
        assert_eq!(p.type_piece, TypePiece::Office);
        assert_eq!(p.raison, Some(Raison::RevueManuelle));
    }

    #[test]
    fn zip_sans_structure_office_et_pdf_a_marqueurs_seuls_restent_non_analyses() {
        let zip = admettre_defaut("plan.docx", b"PK\x03\x04n'importe quoi").unwrap();
        assert_eq!(zip.raison, Some(Raison::SignatureAbsente));
        let faux = admettre_defaut("a.pdf", b"x %PDF-1.7 x %%EOF").unwrap();
        assert_eq!(faux.statut, StatutTraitement::ReferenceNonAnalysee);
        assert_eq!(faux.raison, Some(Raison::SignatureAbsente));
    }

    #[test]
    fn macro_ooxml_renommee_est_refusee() {
        let octets = b"PK\x03\x04[Content_Types].xml word/vbaProject.bin";
        assert_eq!(
            admettre_defaut("innocent.docx", octets),
            Err(Refus::ExecutableOuMacro)
        );
    }

    #[test]
    fn taille_vide_et_depassement_sont_refuses() {
        assert_eq!(admettre_defaut("a.pdf", b""), Err(Refus::Vide));
        let limites = Limites { taille_max: 8 };
        assert_eq!(
            admettre("a.pdf", PDF, &limites),
            Err(Refus::TropGrosse {
                taille: PDF.len() as u64,
                max: 8
            })
        );
    }

    #[test]
    fn executables_et_macros_sont_refuses() {
        assert_eq!(
            admettre_defaut("setup.exe", b"abc"),
            Err(Refus::ExecutableOuMacro)
        );
        assert_eq!(
            admettre_defaut("rapport.pdf", b"MZ\x90\x00"),
            Err(Refus::ExecutableOuMacro)
        );
        assert_eq!(
            admettre_defaut("budget.XLSM", b"PK\x03\x04"),
            Err(Refus::ExecutableOuMacro)
        );
    }

    fn connue(id: &str, nom: &str, octets: &[u8], version: u32) -> PieceConnue {
        PieceConnue {
            id: id.into(),
            nom: nom.into(),
            sha256: admettre_defaut(nom, octets).unwrap().sha256,
            version,
        }
    }

    #[test]
    fn rapprochement_nouvelle_doublon_et_revision() {
        let v1: &[u8] = b"%PDF-1.7\nv1\n%%EOF";
        let v2: &[u8] = b"%PDF-1.7\nv2\n%%EOF";
        let v3: &[u8] = b"%PDF-1.7\nv3\n%%EOF";
        let connues = vec![
            connue("p1", "schema.pdf", v1, 1),
            connue("p2", "Schema.pdf", v2, 2),
        ];

        let autre = admettre_defaut("plan.pdf", v3).unwrap();
        assert_eq!(rapprocher(&autre, &connues), Rapprochement::Nouvelle);

        // Même contenu sous un autre nom : doublon, pas de nouvelle ligne.
        let copie = admettre_defaut("copie.pdf", v1).unwrap();
        assert_eq!(
            rapprocher(&copie, &connues),
            Rapprochement::Doublon { id: "p1".into() }
        );

        // Même nom (casse ignorée), contenu différent : version suivante de la plus récente.
        let revise = admettre_defaut("schema.pdf", v3).unwrap();
        assert_eq!(
            rapprocher(&revise, &connues),
            Rapprochement::Revision {
                precedente: "p2".into(),
                version: 3
            }
        );
    }
}
