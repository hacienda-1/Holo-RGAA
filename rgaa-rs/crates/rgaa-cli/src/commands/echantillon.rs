//! `rgaa audit echantillon` : l'auditeur accepte l'échantillon proposé par le
//! pipeline, ou le remplace par ses URL avec une justification (#452).
//!
//! Le fichier d'audit n'est jamais réécrit (ADR 0009) : la décision est ajoutée
//! au journal `<audit>.decisions.jsonl`, comme `a11y.valider_echantillon` l'ajoute
//! au journal du stockage local. Les deux passent par `rgaa_core::decider_echantillon`.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use fs2::FileExt;

use chrono::{SecondsFormat, Utc};
use rgaa_core::{AuditResult, DecisionEchantillon, ReviewDecision};

use crate::commands::CommonArgs;
use crate::CliError;

/// Arguments to accept or replace the page sample of a saved audit JSON file.
#[derive(Debug, clap::Args)]
pub struct EchantillonArgs {
    /// Shared CLI options; --output receives the sample now in force (JSON).
    #[clap(flatten)]
    pub common: CommonArgs,
    /// Path to the audit JSON file whose sample is decided. It is not modified.
    #[clap(long, value_name = "PATH")]
    pub input: PathBuf,
    /// Append-only decision log (defaults to `<input>.decisions.jsonl`).
    #[clap(long, value_name = "PATH")]
    pub decisions: Option<PathBuf>,
    /// Accept the proposed sample as is.
    #[clap(long, conflicts_with_all = ["remplacer", "justification"], required_unless_present = "remplacer")]
    pub accepter: bool,
    /// Replace the sample with these URLs (repeat the option or separate with commas).
    #[clap(long, value_name = "URL", value_delimiter = ',', num_args = 1.., requires = "justification")]
    pub remplacer: Vec<String>,
    /// Why the proposed sample is replaced (required with --remplacer).
    #[clap(long)]
    pub justification: Option<String>,
    /// Auditor name.
    #[clap(long)]
    pub author: String,
}

/// Default decision log of an audit file: `audit.json` → `audit.json.decisions.jsonl`.
#[must_use]
pub fn journal_par_defaut(input: &Path) -> PathBuf {
    let mut name = input.as_os_str().to_owned();
    name.push(".decisions.jsonl");
    PathBuf::from(name)
}

/// Decisions of a log, in the order they were appended; a missing log is empty.
pub fn lire_journal(path: &Path) -> Result<Vec<ReviewDecision>, CliError> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(CliError::execution(format!(
                "failed to read decisions '{}': {error}",
                path.display()
            )))
        }
    };
    lire_journal_contenu(&raw, path)
}

fn lire_journal_contenu(raw: &str, path: &Path) -> Result<Vec<ReviewDecision>, CliError> {
    raw.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            serde_json::from_str(line).map_err(|error| {
                CliError::invalid_input(format!(
                    "invalid decision in '{}': {error}",
                    path.display()
                ))
            })
        })
        .collect()
}

fn chemin_resolu(path: &Path) -> Result<PathBuf, CliError> {
    if let Ok(path) = path.canonicalize() {
        return Ok(path);
    }
    // A dangling link would be created through on first write, so its target cannot be compared yet.
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(CliError::invalid_input(format!(
            "path '{}' is a symbolic link to a missing file",
            path.display()
        )));
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = parent.canonicalize().map_err(|error| {
        CliError::invalid_input(format!("cannot resolve path '{}': {error}", path.display()))
    })?;
    let name = path.file_name().ok_or_else(|| {
        CliError::invalid_input(format!("path '{}' has no file name", path.display()))
    })?;
    Ok(parent.join(name))
}

fn verifier_chemins_distincts(
    input: &Path,
    journal: &Path,
    output: Option<&Path>,
) -> Result<(), CliError> {
    let input = chemin_resolu(input)?;
    let journal = chemin_resolu(journal)?;
    let output = output.map(chemin_resolu).transpose()?;
    let meme_fichier = |a: &Path, b: &Path| {
        if a == b {
            return Ok(true);
        }
        match same_file::is_same_file(a, b) {
            Ok(same) => Ok(same),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(CliError::invalid_input(format!(
                "cannot compare '{}' and '{}': {error}",
                a.display(),
                b.display()
            ))),
        }
    };
    let conflit_sortie = match output {
        Some(path) => meme_fichier(&input, &path)? || meme_fichier(&journal, &path)?,
        None => false,
    };
    if conflit_sortie || meme_fichier(&input, &journal)? {
        return Err(CliError::invalid_input(
            "audit, decision journal, and output must use distinct files".to_owned(),
        ));
    }
    Ok(())
}

fn erreur_append_journal(
    file: &std::fs::File,
    prior_len: u64,
    journal: &Path,
    error: io::Error,
) -> CliError {
    match file.set_len(prior_len) {
        Ok(()) => CliError::execution(format!(
            "failed to append decision to '{}': {error}",
            journal.display()
        )),
        Err(truncate) => CliError::execution(format!(
            "failed to append decision to '{}': {error}; failed to restore its length: {truncate}",
            journal.display()
        )),
    }
}

/// Reads an audit, appends the auditor's sample decision to its log, and prints
/// the sample now in force.
pub fn run(args: EchantillonArgs) -> Result<i32, CliError> {
    let raw = fs::read_to_string(&args.input).map_err(|error| {
        CliError::execution(format!(
            "failed to read audit '{}': {error}",
            args.input.display()
        ))
    })?;
    let audit: AuditResult = serde_json::from_str(&raw)
        .map_err(|error| CliError::invalid_input(format!("invalid audit JSON: {error}")))?;
    let journal = args
        .decisions
        .unwrap_or_else(|| journal_par_defaut(&args.input));
    verifier_chemins_distincts(&args.input, &journal, args.common.output.as_deref())?;

    let decision = if args.accepter {
        DecisionEchantillon::Accepter
    } else {
        DecisionEchantillon::Remplacer {
            urls: args.remplacer,
            justification: args.justification.unwrap_or_default(),
        }
    };
    let decision = rgaa_core::decider_echantillon(
        &audit,
        &decision,
        &args.author,
        &Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
    )
    .map_err(|error| CliError::invalid_input(error.to_string()))?;

    let mut line = serde_json::to_string(&decision)
        .map_err(|error| CliError::execution(format!("failed to serialize decision: {error}")))?;
    line.push('\n');
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&journal)
        .map_err(|error| {
            CliError::execution(format!(
                "failed to append decision to '{}': {error}",
                journal.display()
            ))
        })?;
    file.lock_exclusive().map_err(|error| {
        CliError::execution(format!(
            "failed to lock decisions '{}': {error}",
            journal.display()
        ))
    })?;
    let mut existing = String::new();
    file.read_to_string(&mut existing).map_err(|error| {
        CliError::execution(format!(
            "failed to read decisions '{}': {error}",
            journal.display()
        ))
    })?;
    let prior_len = existing.len() as u64;
    let mut decisions = lire_journal_contenu(&existing, &journal)?;
    if !existing.is_empty() && !existing.ends_with('\n') {
        if let Err(error) = file.write_all(b"\n") {
            return Err(erreur_append_journal(&file, prior_len, &journal, error));
        }
    }
    if let Err(error) = file.write_all(line.as_bytes()) {
        return Err(erreur_append_journal(&file, prior_len, &journal, error));
    }
    decisions.push(decision);
    drop(file);

    let retenu = rgaa_core::echantillon_retenu(&audit, &decisions);
    let non_auditees = retenu.non_auditees(&audit);
    let rendu = serde_json::to_string_pretty(&retenu)
        .map_err(|error| CliError::execution(format!("failed to serialize sample: {error}")))?;
    crate::commands::write_output(&args.common.output, &rendu)?;
    if !non_auditees.is_empty() {
        eprintln!(
            "Pages de l'échantillon que cet audit n'a pas couvertes, à auditer avant de déclarer : {}",
            non_auditees.join(", ")
        );
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echec_append_restaure_la_taille_du_journal() {
        let directory = tempfile::tempdir().expect("tempdir");
        let journal = directory.path().join("decisions.jsonl");
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(true)
            .open(&journal)
            .expect("journal");
        file.write_all(b"recorde").expect("record");

        let error = erreur_append_journal(
            &file,
            0,
            &journal,
            io::Error::other("simulated append failure"),
        );

        assert!(error.to_string().contains("simulated append failure"));
        assert!(std::fs::read(&journal).expect("journal lisible").is_empty());
    }
}
