//! Pièces du dossier de mission (#564, tranche 2) : le stockage durable des pièces admises par
//! `rgaa_core::piece`, dans le même fichier SQLite que le dossier.
//!
//! Une pièce est conservée telle quelle (octets originaux), avec son empreinte SHA-256, son
//! statut de traitement, sa provenance et le lien au dossier. Une nouvelle version d'un même nom
//! est une nouvelle ligne qui cite la précédente : aucune ligne n'est modifiée ni supprimée
//! (des déclencheurs SQLite l'interdisent). Un doublon d'empreinte n'est pas ré-enregistré.
//! Aucune purge automatique : la durée de conservation n'est pas décidée.

use crate::dossier::{insert_event, now, required, touch};
use crate::{Storage, StorageError};
use rgaa_core::piece::{
    admettre, rapprocher, Limites, PieceAdmise, PieceConnue, Raison, Rapprochement,
    StatutTraitement, TypePiece,
};
use rusqlite::types::Type;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PieceStockee {
    pub id: String,
    pub dossier_id: String,
    pub nom: String,
    /// 1 pour la première pièce de ce nom, puis +1 à chaque révision.
    pub version: u32,
    pub sha256: String,
    pub taille: u64,
    pub type_piece: TypePiece,
    pub statut: StatutTraitement,
    pub raison: Option<Raison>,
    /// D'où vient la pièce (chemin d'import, étiquette donnée par l'appelant).
    pub provenance: String,
    /// Description donnée par l'auditeur.
    pub description: Option<String>,
    /// Pièce que celle-ci remplace, jamais effacée.
    pub remplace: Option<String>,
    /// RFC 3339, UTC.
    pub ajoutee_le: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AjoutPiece {
    Ajoutee(Box<PieceStockee>),
    /// Même empreinte qu'une pièce du dossier : rien n'a été enregistré.
    Doublon {
        id: String,
    },
}

pub(crate) fn create_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS dossier_pieces (
            id TEXT PRIMARY KEY,
            dossier_id TEXT NOT NULL REFERENCES dossiers(id),
            nom TEXT NOT NULL,
            version INTEGER NOT NULL,
            sha256 TEXT NOT NULL,
            taille INTEGER NOT NULL,
            type_piece TEXT NOT NULL,
            statut TEXT NOT NULL,
            raison TEXT,
            provenance TEXT NOT NULL,
            description TEXT,
            remplace TEXT,
            contenu BLOB NOT NULL,
            ajoutee_le TEXT NOT NULL,
            UNIQUE (dossier_id, sha256),
            UNIQUE (dossier_id, nom COLLATE NOCASE, version)
        );
        CREATE TRIGGER IF NOT EXISTS dossier_pieces_no_update BEFORE UPDATE ON dossier_pieces
            BEGIN SELECT RAISE(ABORT, 'dossier_pieces is append-only'); END;
        CREATE TRIGGER IF NOT EXISTS dossier_pieces_no_delete BEFORE DELETE ON dossier_pieces
            BEGIN SELECT RAISE(ABORT, 'dossier_pieces is append-only'); END;",
    )
}

/// Colonnes lues par [`piece_from_row`] ; le contenu n'en fait jamais partie.
const COLONNES: &str = "id, dossier_id, nom, version, sha256, taille, type_piece, statut, raison, provenance, description, remplace, ajoutee_le";

fn texte_enum<T: Serialize>(valeur: &T) -> Result<String, StorageError> {
    Ok(serde_json::to_value(valeur)?
        .as_str()
        .unwrap_or_default()
        .to_owned())
}

fn enum_depuis_texte<T: serde::de::DeserializeOwned>(
    colonne: usize,
    texte: String,
) -> rusqlite::Result<T> {
    serde_json::from_value(Value::String(texte))
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(colonne, Type::Text, Box::new(e)))
}

fn piece_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PieceStockee> {
    let version: i64 = row.get(3)?;
    let taille: i64 = row.get(5)?;
    let raison: Option<String> = row.get(8)?;
    Ok(PieceStockee {
        id: row.get(0)?,
        dossier_id: row.get(1)?,
        nom: row.get(2)?,
        version: u32::try_from(version).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(3, Type::Integer, Box::new(e))
        })?,
        sha256: row.get(4)?,
        taille: taille.unsigned_abs(),
        type_piece: enum_depuis_texte(6, row.get(6)?)?,
        statut: enum_depuis_texte(7, row.get(7)?)?,
        raison: raison
            .map(|texte| serde_json::from_str(&texte))
            .transpose()
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(8, Type::Text, Box::new(e)))?,
        provenance: row.get(9)?,
        description: row.get(10)?,
        remplace: row.get(11)?,
        ajoutee_le: row.get(12)?,
    })
}

impl Storage {
    /// Enregistre une pièce déjà admise par `rgaa_core::piece::admettre`, avec ses octets.
    ///
    /// Même empreinte qu'une pièce du dossier : `Doublon`, rien n'est écrit. Même nom, contenu
    /// différent : nouvelle version qui cite la précédente. Dans tous les cas, une pièce
    /// existante reste intacte. Un dossier inconnu est `NotFound`.
    pub fn ajouter_piece(
        &self,
        dossier_id: &str,
        admise: &PieceAdmise,
        octets: &[u8],
        provenance: &str,
        description: Option<&str>,
    ) -> Result<AjoutPiece, StorageError> {
        required("provenance", provenance)?;
        // L'admission est recalculée sur les octets : un `PieceAdmise` périmé ou modifié ne
        // peut pas faire stocker une empreinte, un type ou un statut qui ne décrit pas le contenu.
        let limites = Limites {
            taille_max: admise.taille.max(1),
        };
        if admettre(&admise.nom, octets, &limites).as_ref() != Ok(admise) {
            return Err(StorageError::InvalidDossier(
                "piece metadata does not match its content".into(),
            ));
        }
        let tx = self.immediate()?;
        let known: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM dossiers WHERE id = ?1)",
            params![dossier_id],
            |row| row.get(0),
        )?;
        if !known {
            return Err(StorageError::NotFound(dossier_id.to_string()));
        }
        let connues = pieces_connues(&tx, dossier_id)?;
        let (version, remplace) = match rapprocher(admise, &connues) {
            Rapprochement::Doublon { id } => return Ok(AjoutPiece::Doublon { id }),
            Rapprochement::Nouvelle => (1, None),
            Rapprochement::Revision {
                precedente,
                version,
            } => (version, Some(precedente)),
        };
        let piece = PieceStockee {
            id: uuid::Uuid::new_v4().to_string(),
            dossier_id: dossier_id.to_string(),
            nom: admise.nom.clone(),
            version,
            sha256: admise.sha256.clone(),
            taille: admise.taille,
            type_piece: admise.type_piece,
            statut: admise.statut,
            raison: admise.raison.clone(),
            provenance: provenance.to_string(),
            description: description.map(str::to_owned),
            remplace,
            ajoutee_le: now(),
        };
        tx.execute(
            &format!("INSERT INTO dossier_pieces ({COLONNES}, contenu) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)"),
            params![
                piece.id,
                piece.dossier_id,
                piece.nom,
                i64::from(piece.version),
                piece.sha256,
                i64::try_from(piece.taille)
                    .map_err(|e| StorageError::InvalidDossier(e.to_string()))?,
                texte_enum(&piece.type_piece)?,
                texte_enum(&piece.statut)?,
                piece.raison.as_ref().map(serde_json::to_string).transpose()?,
                piece.provenance,
                piece.description,
                piece.remplace,
                piece.ajoutee_le,
                octets,
            ],
        )?;
        touch(&tx, dossier_id)?;
        insert_event(
            &tx,
            dossier_id,
            crate::EvenementKind::PieceAjoutee,
            None,
            None,
            None,
            &json!({
                "piece_id": piece.id,
                "nom": piece.nom,
                "version": piece.version,
                "sha256": piece.sha256,
                "statut": piece.statut,
                "remplace": piece.remplace,
            }),
        )?;
        tx.commit()?;
        Ok(AjoutPiece::Ajoutee(Box::new(piece)))
    }

    /// Les pièces du dossier, dans l'ordre d'ajout (toutes les versions). Sans les octets.
    pub fn list_pieces(&self, dossier_id: &str) -> Result<Vec<PieceStockee>, StorageError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLONNES} FROM dossier_pieces WHERE dossier_id = ?1 ORDER BY rowid"
        ))?;
        let rows = statement.query_map(params![dossier_id], piece_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Les octets originaux d'une pièce, tels qu'ils ont été importés.
    pub fn contenu_piece(&self, piece_id: &str) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(self
            .conn
            .query_row(
                "SELECT contenu FROM dossier_pieces WHERE id = ?1",
                params![piece_id],
                |row| row.get(0),
            )
            .optional()?)
    }
}

fn pieces_connues(conn: &Connection, dossier_id: &str) -> Result<Vec<PieceConnue>, StorageError> {
    let mut statement =
        conn.prepare("SELECT id, nom, sha256, version FROM dossier_pieces WHERE dossier_id = ?1")?;
    let rows = statement.query_map(params![dossier_id], |row| {
        let version: i64 = row.get(3)?;
        Ok(PieceConnue {
            id: row.get(0)?,
            nom: row.get(1)?,
            sha256: row.get(2)?,
            version: u32::try_from(version).unwrap_or(u32::MAX),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EvenementKind, NewDossier};

    const V1: &[u8] = b"%PDF-1.7\nv1\n%%EOF\n";
    const V2: &[u8] = b"%PDF-1.7\nv2\n%%EOF\n";

    fn magasin() -> (tempfile::TempDir, std::path::PathBuf, Storage, String) {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("audits.db");
        let storage = Storage::new(&path).expect("open");
        let dossier = storage
            .create_dossier(&NewDossier {
                client: "Mairie de Test".into(),
                site: "https://e.test/".into(),
                perimetre: "Pages publiques".into(),
                referentiel_version: "RGAA 4.1.2".into(),
                moteur_version: "0.1.0".into(),
                declared_actor: None,
            })
            .expect("dossier");
        (directory, path, storage, dossier.id)
    }

    fn ajouter(storage: &Storage, dossier: &str, nom: &str, octets: &[u8]) -> AjoutPiece {
        let admise = admettre(nom, octets, &Limites::default()).expect("admise");
        storage
            .ajouter_piece(
                dossier,
                &admise,
                octets,
                "import_dir/test",
                Some("déclaration"),
            )
            .expect("ajout")
    }

    fn ajoutee(resultat: AjoutPiece) -> PieceStockee {
        match resultat {
            AjoutPiece::Ajoutee(piece) => *piece,
            AjoutPiece::Doublon { id } => panic!("doublon inattendu de {id}"),
        }
    }

    #[test]
    fn une_piece_survit_a_la_reouverture_avec_son_empreinte_et_sa_provenance() {
        let (_directory, path, storage, dossier) = magasin();
        let piece = ajoutee(ajouter(&storage, &dossier, "declaration.pdf", V1));
        assert_eq!(piece.version, 1);
        assert_eq!(piece.statut, StatutTraitement::EnAttenteAnalyse);
        drop(storage);

        let storage = Storage::new(&path).expect("reopen");
        assert_eq!(storage.list_pieces(&dossier).unwrap(), vec![piece.clone()]);
        assert_eq!(
            storage.contenu_piece(&piece.id).unwrap().as_deref(),
            Some(V1)
        );
        let kinds: Vec<_> = storage
            .list_events(&dossier)
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .collect();
        assert_eq!(kinds.last(), Some(&EvenementKind::PieceAjoutee));
    }

    #[test]
    fn un_doublon_n_est_pas_reenregistre() {
        let (_directory, _path, storage, dossier) = magasin();
        let premiere = ajoutee(ajouter(&storage, &dossier, "declaration.pdf", V1));
        let doublon = ajouter(&storage, &dossier, "copie.pdf", V1);
        assert_eq!(doublon, AjoutPiece::Doublon { id: premiere.id });
        assert_eq!(storage.list_pieces(&dossier).unwrap().len(), 1);
    }

    #[test]
    fn une_revision_est_une_nouvelle_version_sans_ecraser_la_precedente() {
        let (_directory, _path, storage, dossier) = magasin();
        let v1 = ajoutee(ajouter(&storage, &dossier, "declaration.pdf", V1));
        let v2 = ajoutee(ajouter(&storage, &dossier, "Declaration.PDF", V2));
        assert_eq!(v2.version, 2);
        assert_eq!(v2.remplace.as_deref(), Some(v1.id.as_str()));
        assert_eq!(storage.list_pieces(&dossier).unwrap().len(), 2);
        assert_eq!(storage.contenu_piece(&v1.id).unwrap().as_deref(), Some(V1));
        assert_eq!(storage.contenu_piece(&v2.id).unwrap().as_deref(), Some(V2));
    }

    #[test]
    fn les_pieces_sont_en_ajout_seul_et_le_dossier_doit_exister() {
        let (_directory, _path, storage, dossier) = magasin();
        let piece = ajoutee(ajouter(&storage, &dossier, "declaration.pdf", V1));
        assert!(storage
            .conn
            .execute(
                "DELETE FROM dossier_pieces WHERE id = ?1",
                params![piece.id]
            )
            .is_err());
        assert!(storage
            .conn
            .execute(
                "UPDATE dossier_pieces SET nom = 'x' WHERE id = ?1",
                params![piece.id]
            )
            .is_err());
        let admise = admettre("a.pdf", V1, &Limites::default()).unwrap();
        assert!(matches!(
            storage.ajouter_piece("inconnu", &admise, V1, "test", None),
            Err(StorageError::NotFound(_))
        ));
        // Des métadonnées qui ne décrivent pas les octets sont refusées.
        let autres = b"%PDF-1.7\nv9\n%%EOF\n";
        assert_eq!(autres.len(), V1.len());
        assert!(matches!(
            storage.ajouter_piece(&dossier, &admise, autres, "test", None),
            Err(StorageError::InvalidDossier(_))
        ));
    }

    #[test]
    fn une_reference_non_analysee_garde_sa_raison() {
        let (_directory, path, storage, dossier) = magasin();
        let piece = ajoutee(ajouter(&storage, &dossier, "notes.txt", b"bonjour"));
        assert_eq!(piece.statut, StatutTraitement::ReferenceNonAnalysee);
        drop(storage);
        let relu = Storage::new(&path).unwrap().list_pieces(&dossier).unwrap();
        assert_eq!(relu[0].raison, Some(Raison::FormatNonPrisEnCharge));
        assert!(!relu[0].statut.compte_comme_verifiee());
    }
}
