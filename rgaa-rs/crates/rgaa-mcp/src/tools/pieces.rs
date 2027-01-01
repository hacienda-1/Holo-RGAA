//! Import d'une pièce dans le dossier de mission (#564, tranche 2).
//!
//! Le fichier est lu sous le répertoire d'import configuré (`import_dir`), admis par le noyau
//! `rgaa_core::piece` (type réel, taille, refus des exécutables et macros), puis conservé par
//! `rgaa-local-store` avec son empreinte. Aucun verdict RGAA n'en découle : une pièce reste une
//! référence non analysée tant qu'aucun contrôle n'a tourné.

use rgaa_core::piece::{admettre, Limites};
use rgaa_local_store::{AjoutPiece, Storage, StorageError};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::server::McpFailure;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImporterPieceInput {
    /// Identifiant du dossier de mission qui reçoit la pièce.
    pub dossier_id: String,
    /// Chemin du fichier, sous le répertoire d'import configuré.
    pub chemin: String,
    /// Description donnée par l'auditeur (facultative).
    #[serde(default)]
    pub description: Option<String>,
}

/// Lecture, empreinte et écriture SQLite sont bloquantes : hors des workers asynchrones.
pub(crate) async fn importer_piece(input: ImporterPieceInput) -> Result<Value, McpFailure> {
    tokio::task::spawn_blocking(move || importer_piece_bloquant(input))
        .await
        .map_err(|e| McpFailure::execution(format!("import interrompu : {e}")))?
}

fn importer_piece_bloquant(input: ImporterPieceInput) -> Result<Value, McpFailure> {
    let (resolu, octets) =
        super::path_guard::read_piece(&input.chemin, Limites::default().taille_max)?;
    let nom = resolu
        .file_name()
        .and_then(|nom| nom.to_str())
        .ok_or_else(|| McpFailure::invalid("le nom du fichier n'est pas exploitable"))?;
    let chemin_base = rgaa_local_store::default_db_path()
        .map_err(|e| McpFailure::execution(format!("stockage local : {e}")))?;
    let stockage = Storage::new(&chemin_base)
        .map_err(|e| McpFailure::execution(format!("stockage local : {e}")))?;
    enregistrer(
        &stockage,
        &input.dossier_id,
        nom,
        &octets,
        &format!("import_dir:{}", resolu.display()),
        input.description.as_deref(),
    )
}

fn enregistrer(
    stockage: &Storage,
    dossier_id: &str,
    nom: &str,
    octets: &[u8],
    provenance: &str,
    description: Option<&str>,
) -> Result<Value, McpFailure> {
    let admise = admettre(nom, octets, &Limites::default())
        .map_err(|refus| McpFailure::invalid(format!("pièce refusée : {refus}")))?;
    match stockage.ajouter_piece(dossier_id, &admise, octets, provenance, description) {
        Ok(AjoutPiece::Ajoutee(piece)) => Ok(json!({
            "resultat": "ajoutee",
            // Seule une pièce effectivement analysée compte comme vérifiée.
            "compte_comme_verifiee": piece.statut.compte_comme_verifiee(),
            "piece": piece,
        })),
        Ok(AjoutPiece::Doublon { id }) => Ok(json!({
            "resultat": "doublon",
            "piece_existante": id,
        })),
        Err(StorageError::NotFound(id)) => {
            Err(McpFailure::invalid(format!("dossier inconnu : {id}")))
        }
        Err(erreur) => Err(McpFailure::execution(format!("stockage local : {erreur}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_local_store::NewDossier;

    const V1: &[u8] = b"%PDF-1.7\nv1\n%%EOF\n";
    const V2: &[u8] = b"%PDF-1.7\nv2\n%%EOF\n";

    fn magasin() -> (tempfile::TempDir, Storage, String) {
        let dossier_tmp = tempfile::tempdir().expect("tempdir");
        let stockage = Storage::new(&dossier_tmp.path().join("audits.db")).expect("open");
        let dossier = stockage
            .create_dossier(&NewDossier {
                client: "Mairie de Test".into(),
                site: "https://e.test/".into(),
                perimetre: "Pages publiques".into(),
                referentiel_version: "RGAA 4.1.2".into(),
                moteur_version: "0.1.0".into(),
                declared_actor: None,
            })
            .expect("dossier");
        (dossier_tmp, stockage, dossier.id)
    }

    fn importer(s: &Storage, dossier: &str, nom: &str, octets: &[u8]) -> Result<Value, McpFailure> {
        enregistrer(s, dossier, nom, octets, "import_dir:test", None)
    }

    #[test]
    fn un_pdf_est_ajoute_puis_un_doublon_est_signale_puis_une_revision_versionnee() {
        let (_tmp, s, dossier) = magasin();
        let premiere = importer(&s, &dossier, "declaration.pdf", V1).unwrap();
        assert_eq!(premiere["resultat"], "ajoutee");
        assert_eq!(premiere["piece"]["version"], 1);
        assert_eq!(premiere["compte_comme_verifiee"], false);

        let doublon = importer(&s, &dossier, "copie.pdf", V1).unwrap();
        assert_eq!(doublon["resultat"], "doublon");
        assert_eq!(doublon["piece_existante"], premiere["piece"]["id"]);

        let revision = importer(&s, &dossier, "declaration.pdf", V2).unwrap();
        assert_eq!(revision["piece"]["version"], 2);
        assert_eq!(revision["piece"]["remplace"], premiere["piece"]["id"]);
        assert_eq!(s.list_pieces(&dossier).unwrap().len(), 2);
    }

    #[test]
    fn executables_et_macros_sont_refuses_et_rien_n_est_stocke() {
        let (_tmp, s, dossier) = magasin();
        for (nom, octets) in [
            ("outil.exe", b"MZ\x90\x00".as_slice()),
            ("macro.docm", b"PK\x03\x04 [Content_Types].xml".as_slice()),
            (
                "macro.docx",
                b"PK\x03\x04 [Content_Types].xml vbaProject.bin".as_slice(),
            ),
        ] {
            let erreur = importer(&s, &dossier, nom, octets).unwrap_err();
            assert!(
                format!("{erreur:?}").contains("refusée"),
                "{nom}: {erreur:?}"
            );
        }
        assert!(s.list_pieces(&dossier).unwrap().is_empty());
    }

    #[test]
    fn un_format_inconnu_reste_une_reference_non_analysee() {
        let (_tmp, s, dossier) = magasin();
        let resultat = importer(&s, &dossier, "notes.txt", b"bonjour").unwrap();
        assert_eq!(resultat["piece"]["statut"], "reference_non_analysee");
        assert_eq!(resultat["compte_comme_verifiee"], false);
    }

    #[test]
    fn un_dossier_inconnu_est_une_entree_invalide() {
        let (_tmp, s, _dossier) = magasin();
        let erreur = importer(&s, "inconnu", "declaration.pdf", V1).unwrap_err();
        assert!(format!("{erreur:?}").contains("dossier inconnu"));
    }
}
