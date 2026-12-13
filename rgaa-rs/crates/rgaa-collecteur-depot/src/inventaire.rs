use std::{
    collections::BTreeMap,
    ffi::OsStr,
    io::{self, Read},
    path::Path,
};

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
#[cfg(unix)]
use cap_std::fs::OpenOptionsExt;
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};

use rgaa_core::EvidenceRef;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{manifestes, ErreurCollecte};

/// Au-delà, le fichier est déclaré en lacune plutôt que chargé en mémoire.
const MAX_OCTETS: u64 = 20 * 1024 * 1024;

/// Dépendances installées ou produits de build : leurs manifestes ne sont pas ceux du dépôt.
const DOSSIERS_IGNORES: [&str; 7] = [
    ".git",
    ".venv",
    "__pycache__",
    "node_modules",
    "target",
    "vendor",
    "venv",
];

/// Fichiers de dépendances que le collecteur voit mais ne sait pas lire.
const NON_PRIS_EN_CHARGE: [&str; 12] = [
    "Gemfile",
    "Gemfile.lock",
    "Pipfile",
    "Pipfile.lock",
    "build.gradle",
    "build.gradle.kts",
    "go.mod",
    "pnpm-lock.yaml",
    "poetry.lock",
    "setup.py",
    "uv.lock",
    "yarn.lock",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Ecosysteme {
    Cargo,
    Composer,
    Maven,
    Npm,
    Pip,
}

/// Seules les dépendances d'un registre public sont envoyées à une base tierce.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origine {
    Registre,
    Autre,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceVersion {
    /// Version lue dans un lockfile.
    Verrou,
    /// Version exacte écrite dans le manifeste, sans lockfile.
    Epinglage,
}

// L'ordre des champs est l'ordre de tri : il fixe la sérialisation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Dependance {
    pub ecosysteme: Ecosysteme,
    pub nom: String,
    pub version: Option<String>,
    pub manifeste: String,
    /// Section déclarante ; vide pour une dépendance transitive.
    pub portee: String,
    pub directe: bool,
    pub contrainte: Option<String>,
    pub source_version: Option<SourceVersion>,
    pub origine: Origine,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fichier {
    pub chemin: String,
    pub sha256: String,
}

/// Ce que l'inventaire n'a pas pu couvrir : une lacune interdit de conclure « conforme ».
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Lacune {
    pub chemin: String,
    pub motif: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Inventaire {
    pub schema_version: u32,
    pub fichiers: Vec<Fichier>,
    pub dependances: Vec<Dependance>,
    pub lacunes: Vec<Lacune>,
}

pub(crate) fn empreinte(octets: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(octets))
}

impl Inventaire {
    /// Preuve vérifiable : SHA-256 de la sérialisation JSON compacte de l'inventaire.
    #[must_use = "la preuve doit être versée au bundle"]
    pub fn preuve(&self) -> Result<EvidenceRef, ErreurCollecte> {
        Ok(EvidenceRef::new(
            "inventaire_depot",
            empreinte(&serde_json::to_vec(self)?),
        ))
    }
}

pub struct CollecteurDepot;

impl CollecteurDepot {
    /// Inventorie le dépôt local sélectionné par `racine`, sans suivre les liens
    /// symboliques rencontrés dans le dépôt.
    ///
    /// # Errors
    /// Renvoie une erreur si la racine ne peut pas être ouverte ou si une entrée
    /// ne peut pas être énumérée.
    #[must_use = "l'inventaire doit être traité"]
    pub fn inventorier(racine: &Path) -> Result<Inventaire, ErreurCollecte> {
        let mut textes = BTreeMap::new();
        let mut lacunes = Vec::new();
        // Une racine illisible est une erreur ; un sous-dossier illisible est une lacune.
        let racine = Dir::open_ambient_dir(racine, ambient_authority())?;
        let mut dossiers = vec![(String::new(), racine.entries()?, racine)];

        while let Some((prefixe, entrees, dossier)) = dossiers.pop() {
            for entree in entrees {
                let entree = entree?;
                // Le nom brut sert aux ouvertures ; sa forme affichable ne sert qu'au rapport.
                let nom_brut = entree.file_name();
                let nom = nom_brut.to_string_lossy();
                let chemin = format!("{prefixe}{nom}");
                let genre = entree.file_type()?;
                let reconnu = manifestes::est_reconnu(&nom);
                if genre.is_dir() {
                    if !DOSSIERS_IGNORES.contains(&nom.as_ref()) {
                        let sous = dossier.open_dir_nofollow(&nom_brut).and_then(|sous| {
                            #[cfg(windows)]
                            verifier_sans_reparse(&sous.dir_metadata()?)?;
                            Ok((format!("{chemin}/"), sous.entries()?, sous))
                        });
                        match sous {
                            Ok(sous) => dossiers.push(sous),
                            Err(e) => lacunes.push(lacune(&chemin, e.to_string())),
                        }
                    }
                } else if NON_PRIS_EN_CHARGE.contains(&nom.as_ref()) {
                    lacunes.push(lacune(&chemin, "format non pris en charge"));
                } else if genre.is_symlink() && !DOSSIERS_IGNORES.contains(&nom.as_ref()) {
                    lacunes.push(lacune(&chemin, "lien symbolique non suivi"));
                } else if reconnu && genre.is_file() {
                    match lire_manifeste(&dossier, &nom_brut) {
                        Ok(texte) => {
                            textes.insert(chemin, texte);
                        }
                        Err(e) => lacunes.push(lacune(&chemin, e.to_string())),
                    }
                }
            }
        }

        let mut dependances = manifestes::analyser(&textes, &mut lacunes);
        dependances.sort();
        dependances.dedup();
        lacunes.sort();
        lacunes.dedup();
        Ok(Inventaire {
            schema_version: 1,
            fichiers: textes
                .iter()
                .map(|(chemin, texte)| Fichier {
                    chemin: chemin.clone(),
                    sha256: empreinte(texte.as_bytes()),
                })
                .collect(),
            dependances,
            lacunes,
        })
    }
}

// Le type de l'entrée énumérée guide le parcours, mais seul le fichier ouvert
// fait autorité pour le type, la taille et la lecture.
fn lire_manifeste(dossier: &Dir, nom: &OsStr) -> io::Result<String> {
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    // Une entrée peut être remplacée par un FIFO avant l'ouverture.
    #[cfg(unix)]
    options.custom_flags(libc::O_NONBLOCK);
    let fichier = dossier.open_with(nom, &options)?;
    let meta = fichier.metadata()?;
    #[cfg(windows)]
    verifier_sans_reparse(&meta)?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "fichier non régulier",
        ));
    }

    let trop_volumineux = || io::Error::new(io::ErrorKind::InvalidData, "fichier trop volumineux");
    if meta.len() > MAX_OCTETS {
        return Err(trop_volumineux());
    }
    // La taille peut augmenter après la lecture des métadonnées.
    let mut octets = Vec::new();
    fichier.take(MAX_OCTETS + 1).read_to_end(&mut octets)?;
    if octets.len() as u64 > MAX_OCTETS {
        return Err(trop_volumineux());
    }
    String::from_utf8(octets)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.utf8_error()))
}

#[cfg(windows)]
fn verifier_sans_reparse(meta: &cap_std::fs::Metadata) -> io::Result<()> {
    use cap_std::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    // Refuse aussi les jonctions, que le système distingue des liens symboliques.
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "point d'analyse non suivi",
        ));
    }
    Ok(())
}

pub(crate) fn lacune(chemin: &str, motif: impl Into<String>) -> Lacune {
    Lacune {
        chemin: chemin.to_string(),
        motif: motif.into(),
    }
}

impl Dependance {
    /// Clé `<écosystème>:<nom>` de la table des fins de vie.
    pub(crate) fn cle_produit(&self) -> String {
        let ecosysteme = match self.ecosysteme {
            Ecosysteme::Cargo => "cargo",
            Ecosysteme::Composer => "composer",
            Ecosysteme::Maven => "maven",
            Ecosysteme::Npm => "npm",
            Ecosysteme::Pip => "pip",
        };
        format!("{ecosysteme}:{}", self.nom)
    }
}
