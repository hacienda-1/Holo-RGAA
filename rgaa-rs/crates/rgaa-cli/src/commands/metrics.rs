//! Commande `rgaa metrics` : indicateurs internes au pilote, jamais dans le rapport client.

use std::fs;
use std::path::{Path, PathBuf};

use rgaa_core::AuditBundle;

use crate::CliError;

// Count every directory entry, including entries that will not become bundles.
const MAX_DIRECTORY_ENTRIES: usize = 100_000;

/// Arguments de `rgaa metrics reouverture`.
#[derive(Debug, clap::Args)]
pub struct ReouvertureArgs {
    /// Bundle JSON d'un seul audit.
    #[clap(value_name = "AUDIT")]
    pub audit: Option<PathBuf>,
    /// Agrège tous les `*.json` d'un dossier.
    #[clap(long)]
    pub all: bool,
    /// Dossier parcouru avec `--all` (par défaut le dossier courant).
    #[clap(long, value_name = "DIR")]
    pub input: Option<PathBuf>,
    /// Descend dans les sous-dossiers avec `--all`, sans suivre les liens vers des dossiers.
    #[clap(long)]
    pub recursive: bool,
    /// Ne retient que les audits datés de ce mois (`AAAA-MM`) : la liste mensuelle
    /// des priorités. Un audit sans date est écarté avec un avis.
    #[clap(long, value_name = "AAAA-MM")]
    pub mois: Option<String>,
    /// Fichier de l'export JSON (par défaut la sortie standard).
    #[clap(long, value_name = "PATH")]
    pub output: Option<PathBuf>,
}

impl ReouvertureArgs {
    fn validate(&self) -> Result<(), CliError> {
        if self.audit.is_some() && self.all {
            return Err(CliError::invalid_input(
                "fournissez un bundle ou --all, pas les deux",
            ));
        }
        if self.audit.is_none() && !self.all {
            return Err(CliError::invalid_input("fournissez un bundle ou --all"));
        }
        if self.input.is_some() && !self.all {
            return Err(CliError::invalid_input("--input ne sert qu'avec --all"));
        }
        if self.recursive && !self.all {
            return Err(CliError::invalid_input("--recursive ne sert qu'avec --all"));
        }
        if let Some(mois) = &self.mois {
            if !rgaa_report::reouverture::mois_valide(mois) {
                return Err(CliError::invalid_input(format!(
                    "--mois attend AAAA-MM, reçu '{mois}'"
                )));
            }
        }
        Ok(())
    }
}

fn read_bundle(path: &Path) -> Result<AuditBundle, CliError> {
    let raw = fs::read_to_string(path).map_err(|error| {
        CliError::execution(format!(
            "failed to read bundle '{}': {error}",
            path.display()
        ))
    })?;
    let bundle: AuditBundle = serde_json::from_str(&raw).map_err(|error| {
        CliError::invalid_input(format!(
            "invalid audit bundle '{}': {error}",
            path.display()
        ))
    })?;
    bundle
        .validate()
        .map_err(|error| CliError::invalid_input(error.to_string()))?;
    Ok(bundle)
}

/// Liste les `*.json` d'un dossier, triés pour un export reproductible.
fn json_files(dir: &Path, recursive: bool, limit: usize) -> Result<Vec<PathBuf>, CliError> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    let mut remaining = limit;
    while let Some(current) = pending.pop() {
        let entries = fs::read_dir(&current).map_err(|error| {
            CliError::execution(format!(
                "failed to read directory '{}': {error}",
                current.display()
            ))
        })?;
        for entry in entries {
            remaining = remaining.checked_sub(1).ok_or_else(|| {
                CliError::execution(format!(
                    "directory entry limit ({limit}) exceeded while scanning '{}'",
                    dir.display()
                ))
            })?;
            let entry = entry.map_err(|error| {
                CliError::execution(format!(
                    "failed to read an entry of '{}': {error}",
                    current.display()
                ))
            })?;
            let path = entry.path();
            let kind = entry.file_type().map_err(|error| {
                CliError::execution(format!(
                    "failed to determine type of '{}': {error}",
                    path.display()
                ))
            })?;
            if kind.is_dir() {
                if recursive {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|ext| ext == "json")
                && (kind.is_file() || (kind.is_symlink() && path.is_file()))
            {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Calcule et exporte le taux de réouverture.
///
/// # Errors
/// Returns [`CliError::InvalidInput`] for incompatible arguments and
/// [`CliError::Execution`] when collection traversal fails or exceeds its entry
/// limit, a bundle cannot be read, or the export cannot be written.
pub fn run(args: ReouvertureArgs) -> Result<i32, CliError> {
    args.validate()?;

    let bundles = if args.all {
        let dir = args.input.clone().unwrap_or_else(|| PathBuf::from("."));
        let mut loaded = Vec::new();
        for path in json_files(&dir, args.recursive, MAX_DIRECTORY_ENTRIES)? {
            match read_bundle(&path) {
                Ok(bundle) => loaded.push(bundle),
                Err(error) => eprintln!(
                    "avis : '{}' ignoré ({}), ce n'est pas un bundle d'audit",
                    path.display(),
                    error
                ),
            }
        }
        loaded
    } else {
        let path = args
            .audit
            .as_deref()
            .ok_or_else(|| CliError::invalid_input("fournissez un bundle ou --all"))?;
        vec![read_bundle(path)?]
    };

    let references: Vec<&AuditBundle> = match &args.mois {
        Some(mois) => bundles
            .iter()
            .filter(|bundle| {
                let garde = rgaa_report::reouverture::est_du_mois(bundle, mois);
                if !garde && rgaa_report::reouverture::date_audit(bundle).is_none() {
                    eprintln!(
                        "avis : audit '{}' écarté de --mois, il ne porte aucune date",
                        bundle.audit_id
                    );
                }
                garde
            })
            .collect(),
        None => bundles.iter().collect(),
    };
    let json = rgaa_report::reouverture::export_reouverture_json(&references, args.mois.as_deref())
        .map_err(|error| CliError::execution(error.to_string()))?;
    match &args.output {
        Some(path) => fs::write(path, json).map_err(|error| {
            CliError::execution(format!(
                "failed to write export '{}': {error}",
                path.display()
            ))
        })?,
        None => println!("{json}"),
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_entry_limit_counts_non_json_entries_across_subdirectories() {
        let root = tempfile::tempdir().expect("temp dir");
        let nested = root.path().join("nested");
        fs::create_dir(&nested).expect("nested dir");
        fs::write(nested.join("ignored.txt"), "").expect("non-JSON file");
        let audit = nested.join("audit.json");
        fs::write(&audit, "").expect("JSON file");

        assert!(json_files(root.path(), false, 1).unwrap().is_empty());
        assert_eq!(json_files(root.path(), true, 3).unwrap(), vec![audit]);
        let error = json_files(root.path(), true, 2).unwrap_err();
        assert_eq!(error.exit_code(), 3);
        assert!(error.to_string().contains("directory entry limit (2)"));
    }

    #[cfg(unix)]
    #[test]
    fn recursive_scan_skips_directory_links_and_keeps_json_file_links() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().expect("temp dir");
        let nested = root.path().join("nested");
        fs::create_dir(&nested).expect("nested dir");
        let audit = nested.join("audit.json");
        fs::write(&audit, "").expect("JSON file");
        symlink(&nested, root.path().join("alias.json")).expect("directory link");
        let file_link = root.path().join("bundle.json");
        symlink(&audit, &file_link).expect("file link");

        assert_eq!(
            json_files(root.path(), true, 10).unwrap(),
            vec![file_link, audit]
        );
    }
}
