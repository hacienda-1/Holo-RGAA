//! `rgaa audit migrate` — tranche 4 de l'ADR 0009 : copie explicite des audits du Mode Local
//! vers le Mode Instance.
//!
//! Chaque audit garde son identifiant. La base locale n'est jamais modifiée. Un audit déjà
//! présent à l'identique sur l'instance compte comme migré (la route est idempotente) ; un
//! contenu divergent est signalé `conflit`, sans écrasement. Chaque audit envoyé est relu sur
//! l'instance et comparé au contenu local avant d'être déclaré migré.

use rgaa_mcp::server::{AuditStorageService, InstanceAuditStorage, LocalAuditStorage};
use serde::Serialize;

use crate::commands::CommonArgs;
use crate::CliError;
use std::io::Write;
use std::path::Path;

/// Arguments de `rgaa audit migrate`.
///
/// Instance cible : `RGAA_INSTANCE_URL` et `RGAA_INSTANCE_API_KEY` (ou l'entrée de trousseau
/// `rgaa / instance_api_key`). Chaque audit envoyé est un `POST /v1/audits` : il compte comme
/// un audit FullAudit sur le quota de l'instance.
#[derive(Debug, clap::Args)]
pub struct MigrateArgs {
    #[clap(flatten)]
    pub common: CommonArgs,
}

/// Taille des pages lues dans la base locale (borne haute de `list_audits`).
const PAGE: usize = 200;

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Issue {
    Migre,
    Conflit,
    Echec,
}

#[derive(Debug, Serialize)]
pub struct Ligne {
    pub audit_id: String,
    pub issue: Issue,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
}

// Conserver le descripteur vérifié pour ne jamais rouvrir un chemin potentiellement remplacé.
fn open_report(source: &Path, output: &Path) -> Result<same_file::Handle, CliError> {
    let error = |e| CliError::execution(format!("ouverture du rapport de migration : {e}"));
    let database = same_file::Handle::from_path(source)
        .map_err(|e| CliError::execution(format!("lecture de la base locale : {e}")))?;
    let report = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(output)
        .and_then(same_file::Handle::from_file)
        .map_err(error)?;
    if report == database {
        return Err(CliError::invalid_input(
            "le rapport ne peut pas remplacer la base locale",
        ));
    }
    Ok(report)
}

pub async fn run(args: MigrateArgs) -> Result<i32, CliError> {
    let instance = InstanceAuditStorage::from_env().map_err(CliError::invalid_input)?;
    let output = if let Some(path) = args.common.output {
        let source = rgaa_local_store::default_db_path()
            .map_err(|e| CliError::execution(format!("chemin de la base locale : {e}")))?;
        Some(open_report(&source, &path)?)
    } else {
        None
    };
    let lignes = migrer(&LocalAuditStorage::read_only_from_home(), &instance).await?;
    let complet = lignes.iter().all(|l| l.issue == Issue::Migre);
    let rapport = serde_json::to_string_pretty(&lignes)
        .map_err(|e| CliError::execution(format!("rapport de migration : {e}")))?;
    if let Some(mut output) = output {
        let file = output.as_file_mut();
        let error = |e| CliError::execution(format!("écriture du rapport de migration : {e}"));
        if file.metadata().map_err(error)?.is_file() {
            file.set_len(0).map_err(error)?;
        }
        file.write_all(rapport.as_bytes()).map_err(error)?;
    } else {
        println!("{rapport}");
    }
    Ok(if complet { 0 } else { 1 })
}

/// Copie chaque audit de `local` vers `instance` et rend le sort de chacun, dans l'ordre de
/// la liste locale. Seule une base locale illisible arrête la migration.
pub async fn migrer(
    local: &dyn AuditStorageService,
    instance: &dyn AuditStorageService,
) -> Result<Vec<Ligne>, CliError> {
    let mut lignes = Vec::new();
    // Un audit ajouté entre deux pages décale la liste : un même ID peut revenir.
    let mut vus = std::collections::HashSet::new();
    for offset in (0..).step_by(PAGE) {
        let page = local
            .list_audits(PAGE, offset)
            .await
            .map_err(|e| CliError::execution(format!("lecture de la base locale : {e}")))?;
        for resume in page.iter().filter(|r| vus.insert(r.id.clone())) {
            lignes.push(migrer_un(local, instance, &resume.id).await);
        }
        if page.len() < PAGE {
            break;
        }
    }
    Ok(lignes)
}

async fn migrer_un(
    local: &dyn AuditStorageService,
    instance: &dyn AuditStorageService,
    id: &str,
) -> Ligne {
    let ligne = |issue, cause: Option<&str>| Ligne {
        audit_id: id.to_owned(),
        issue,
        cause: cause.map(str::to_owned),
    };
    let audit = match local.get_audit(id).await {
        Ok(Some(audit)) => audit,
        Ok(None) => return ligne(Issue::Echec, Some("absent_de_la_base_locale")),
        Err(e) => return ligne(Issue::Echec, Some(&e)),
    };
    // Deux sérialisations en échec ne prouvent pas un contenu identique.
    let attendu = match serde_json::to_value(&audit) {
        Ok(valeur) => valeur,
        Err(e) => return ligne(Issue::Echec, Some(&e.to_string())),
    };
    let identique = |relu: &rgaa_core::AuditResult| {
        serde_json::to_value(relu).is_ok_and(|relu| relu == attendu)
    };
    // Lire d'abord : chaque POST compte sur le quota, même pour un audit déjà migré.
    match instance.get_audit(id).await {
        Ok(Some(relu)) if identique(&relu) => return ligne(Issue::Migre, None),
        Ok(Some(_)) => return ligne(Issue::Conflit, Some("content_conflict")),
        Ok(None) => {}
        Err(e) => return ligne(Issue::Echec, Some(&e)),
    }
    match instance.save_audit(&audit).await {
        Ok(()) => {}
        Err(e) if e == "content_conflict" => return ligne(Issue::Conflit, Some(&e)),
        Err(e) => return ligne(Issue::Echec, Some(&e)),
    }
    match instance.get_audit(id).await {
        Ok(Some(relu)) if identique(&relu) => ligne(Issue::Migre, None),
        Ok(Some(_)) => ligne(Issue::Conflit, Some("content_conflict")),
        Ok(None) => ligne(Issue::Echec, Some("absent_apres_envoi")),
        Err(e) => ligne(Issue::Echec, Some(&e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgaa_local_store::AuditSummary;
    use std::collections::BTreeMap;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Mutex;

    #[test]
    fn report_refuses_database_and_hard_links_without_truncating() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("audits.db");
        let alias = dir.path().join("report.json");
        std::fs::write(&source, b"sqlite").unwrap();
        std::fs::hard_link(&source, &alias).unwrap();
        assert!(open_report(&source, &source).is_err());
        assert!(open_report(&source, &alias).is_err());
        assert_eq!(std::fs::read(&source).unwrap(), b"sqlite");
        assert!(open_report(&source, &dir.path().join("other.json")).is_ok());
    }

    type Fut<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

    /// Stockage en mémoire qui refuse un contenu divergent sous un même identifiant, comme
    /// `POST /v1/audits`.
    #[derive(Default)]
    struct Memoire(
        Mutex<BTreeMap<String, rgaa_core::AuditResult>>,
        std::sync::atomic::AtomicUsize,
    );

    impl AuditStorageService for Memoire {
        fn save_audit<'a>(&'a self, audit: &'a rgaa_core::AuditResult) -> Fut<'a, ()> {
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async move {
                let mut audits = self.0.lock().unwrap();
                match audits.get(&audit.audit_id) {
                    Some(present)
                        if serde_json::to_value(present).ok()
                            != serde_json::to_value(audit).ok() =>
                    {
                        Err("content_conflict".to_owned())
                    }
                    _ => {
                        audits.insert(audit.audit_id.clone(), audit.clone());
                        Ok(())
                    }
                }
            })
        }
        fn get_audit(&self, id: &str) -> Fut<'_, Option<rgaa_core::AuditResult>> {
            let audit = self.0.lock().unwrap().get(id).cloned();
            Box::pin(async move { Ok(audit) })
        }
        fn list_audits(&self, limit: usize, offset: usize) -> Fut<'_, Vec<AuditSummary>> {
            let page = self
                .0
                .lock()
                .unwrap()
                .values()
                .skip(offset)
                .take(limit)
                .map(|a| AuditSummary {
                    id: a.audit_id.clone(),
                    url: a.url.clone(),
                    taux_global: 0.0,
                    etat_conformite: String::new(),
                    created_at: chrono::Utc::now(),
                })
                .collect();
            Box::pin(async move { Ok(page) })
        }
    }

    fn audit(id: &str, url: &str) -> rgaa_core::AuditResult {
        rgaa_core::AuditResult {
            cost: None,
            audit_run: None,
            audit_id: id.to_owned(),
            navigateur_audit: None,
            url: url.to_owned(),
            pages: Vec::new(),
            site_criteria: Vec::new(),
            total_criteria: 0,
            passed: 0,
            failed: 0,
            na: 0,
            overall_compliance: 0.0,
            taux_global: 0.0,
            coverage_percent: 0.0,
            automatic_verdict_coverage_percent: 0.0,
            test_evidence_coverage_percent: 0.0,
            verified_compliance_percent: 0.0,
            etat_conformite: "partielle".to_owned(),
            duration_ms: 0,
            audit_complete: false,
            audit_type: rgaa_core::AuditType::Complet,
            domain_observations: Vec::new(),
            preuves_plugins: Vec::new(),
            echantillon_propose: Vec::new(),
        }
    }

    #[tokio::test]
    async fn migre_chaque_audit_sous_son_id_et_signale_un_conflit_sans_ecraser() {
        let local = Memoire::default();
        let instance = Memoire::default();
        for i in 0..(PAGE + 2) {
            local
                .save_audit(&audit(&format!("a{i:04}"), "https://exemple.fr/"))
                .await
                .unwrap();
        }
        // Déjà migré à l'identique, puis un homonyme divergent déjà sur l'instance.
        instance
            .save_audit(&audit("a0000", "https://exemple.fr/"))
            .await
            .unwrap();
        instance
            .save_audit(&audit("a0001", "https://autre.fr/"))
            .await
            .unwrap();

        let lignes = migrer(&local, &instance).await.unwrap();
        assert_eq!(lignes.len(), PAGE + 2, "les deux pages locales sont lues");
        let conflits: Vec<_> = lignes
            .iter()
            .filter(|l| l.issue != Issue::Migre)
            .map(|l| (l.audit_id.as_str(), &l.issue))
            .collect();
        assert_eq!(conflits, [("a0001", &Issue::Conflit)]);
        assert_eq!(
            instance.get_audit("a0001").await.unwrap().unwrap().url,
            "https://autre.fr/",
            "un conflit n'écrase pas l'audit de l'instance"
        );
        assert_eq!(
            local.0.lock().unwrap().len(),
            PAGE + 2,
            "base locale intacte"
        );

        // Deux audits déjà présents : seuls les PAGE manquants sont envoyés (quota).
        let posts = |m: &Memoire| m.1.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(posts(&instance), 2 + PAGE);

        // Relancer la migration ne change rien et n'envoie plus rien : idempotente.
        let encore = migrer(&local, &instance).await.unwrap();
        assert_eq!(posts(&instance), 2 + PAGE, "aucun POST à la relance");
        assert_eq!(
            encore.iter().filter(|l| l.issue == Issue::Migre).count(),
            PAGE + 1
        );
    }
}
