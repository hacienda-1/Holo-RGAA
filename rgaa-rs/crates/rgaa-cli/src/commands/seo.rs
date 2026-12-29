//! `rgaa seo` : référentiel des contrôles, évaluation d'un instantané, clé d'API
//! Google et diagnostic d'onboarding (`verifier`).
//!
//! Seule la vérification des sources lit les citations publiques du registre.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rgaa_connecteurs::{Catalogue, CibleCrux, CleApi, ClientCle, Strategie, CATALOGUE, CLE_ENV};
use rgaa_seo::{Rapport, Verdict};

use crate::CliError;

#[derive(Debug, clap::Args)]
pub struct SeoArgs {
    #[command(subcommand)]
    pub command: SeoCommand,
}

#[derive(Debug, clap::Subcommand)]
pub enum SeoCommand {
    /// Compare public snapshots. Open the HTML output to confirm page matches in bulk.
    Comparer {
        #[clap(required = true, num_args = 2..)]
        instantanes: Vec<PathBuf>,
    },
    /// List the deterministic controls (ID, family, source, nature, engine).
    Controles {
        #[clap(long)]
        famille: Option<String>,
        #[clap(long)]
        json: bool,
    },
    /// Evaluate a frozen snapshot (JSON) and print the report.
    Evaluer {
        instantane: PathBuf,
        #[clap(long)]
        json: bool,
        /// Only list findings that are not `conforme`.
        #[clap(long)]
        ecarts: bool,
        /// Print the standalone HTML consultant report.
        #[clap(long, conflicts_with_all = ["json", "ecarts"])]
        html: bool,
    },
    /// AEO/GEO score of one site: technical readiness from an audit result and observed
    /// visibility from imported assistant answers (JSON or CSV), side by side, never merged
    /// and without effect on the RGAA score.
    ScoreIa {
        /// Audit result JSON (`AuditResult`) whose SEO observations feed technical readiness.
        #[clap(long)]
        audit: PathBuf,
        /// Imported observations: `.csv`, otherwise JSON (`version_schema` 1).
        #[clap(long)]
        observations: PathBuf,
        /// Brand name searched in answers besides the domain.
        #[clap(long)]
        marque: Option<String>,
        #[clap(long)]
        json: bool,
    },
    /// Sign a batch of explanatory texts with the reviewer's personal key.
    /// Without ids: every text that is unsigned, altered or expired.
    Signer {
        /// The `controles.toml` to update.
        #[clap(long)]
        fichier: PathBuf,
        /// Your personal reviewer account.
        #[clap(long)]
        reviewer: String,
        ids: Vec<String>,
    },
    /// Check public citations and report reviews expiring within 30 days.
    VerifierSources {
        #[clap(long, env = "RGAA_COMPTE_LEVIERS")]
        registre: Option<PathBuf>,
        /// Report review deadlines without any network request.
        #[clap(long)]
        echeances: bool,
    },
    /// Manage the agency Google API key (PageSpeed Insights + CrUX).
    Cle {
        #[command(subcommand)]
        action: CleAction,
    },
    /// Collect PSI (mobile, desktop) and CrUX (URL, origin) for one URL as snapshot sections.
    CollecterPerf {
        url: String,
        #[clap(long)]
        sortie: Option<PathBuf>,
    },
    /// Onboarding check: catalogue, key, OAuth client and, with --url, live PSI/CrUX calls.
    Verifier {
        #[clap(long)]
        url: Option<String>,
    },
}

#[derive(Debug, clap::Subcommand)]
pub enum CleAction {
    /// Read the key on stdin and store it in the system keyring.
    Definir,
    /// Say where the key was found, without printing it.
    Etat,
}

/// Lit au plus un octet de plus que [`rgaa_seo::INSTANTANE_OCTETS_MAX`].
fn lire_borne(chemin: &PathBuf) -> Result<Vec<u8>, CliError> {
    let mut octets = Vec::new();
    std::fs::File::open(chemin)
        .map_err(|e| CliError::invalid_input(format!("{}: {e}", chemin.display())))?
        .take(rgaa_seo::INSTANTANE_OCTETS_MAX as u64 + 1)
        .read_to_end(&mut octets)
        .map_err(|e| CliError::execution(e.to_string()))?;
    Ok(octets)
}

fn lire_instantane(chemin: &PathBuf) -> Result<rgaa_seo::Instantane, CliError> {
    rgaa_seo::lire(&lire_borne(chemin)?).map_err(|e| CliError::invalid_input(e.to_string()))
}

fn trop_gros(chemin: &Path) -> CliError {
    CliError::invalid_input(format!(
        "{}: au-delà de {} octets",
        chemin.display(),
        rgaa_seo::INSTANTANE_OCTETS_MAX
    ))
}

/// Fige les observations IA importées (`.csv`, sinon JSON) du site `site`.
pub(crate) fn snapshot_ia(
    site: &str,
    observations: &PathBuf,
) -> Result<rgaa_seo::aeo_geo::Snapshot, CliError> {
    let octets = lire_borne(observations)?;
    if octets.len() > rgaa_seo::INSTANTANE_OCTETS_MAX {
        return Err(trop_gros(observations));
    }
    let csv = observations
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("csv"));
    if csv {
        rgaa_seo::aeo_geo::importer_csv(site, &octets)
    } else {
        rgaa_seo::aeo_geo::importer_json(site, &octets)
    }
    .map_err(|e| CliError::invalid_input(format!("observations : {e}")))
}

fn score_ia(
    audit: &PathBuf,
    observations: &PathBuf,
    marque: Option<&str>,
    json: bool,
) -> Result<String, CliError> {
    let octets = lire_borne(audit)?;
    if octets.len() > rgaa_seo::INSTANTANE_OCTETS_MAX {
        return Err(trop_gros(audit));
    }
    let audit: rgaa_core::AuditResult = serde_json::from_slice(&octets)
        .map_err(|e| CliError::invalid_input(format!("résultat d'audit : {e}")))?;
    let snapshot = snapshot_ia(&audit.url, observations)?;
    let score = rgaa_seo::aeo_geo::score_global(&audit.domain_observations, snapshot, marque);
    if json {
        serde_json::to_string_pretty(&score)
            .map(|t| format!("{t}\n"))
            .map_err(|e| CliError::execution(e.to_string()))
    } else {
        Ok(rgaa_seo::aeo_geo::markdown(&score))
    }
}

/// Rapport lisible : comptes par famille, puis les écarts.
pub fn texte_rapport(rapport: &Rapport, ecarts: bool) -> String {
    let mut s = format!(
        "Rapport SEO — référentiel v{}, instantané du {} (sha256 {})\n\n",
        rapport.version_referentiel, rapport.date_instantane, rapport.empreinte_instantane
    );
    s.push_str("famille      conforme  non_conforme  a_revoir  rien_a_signaler  non_evalue  non_applicable\n");
    for (famille, c) in &rapport.comptes {
        let n = |v| c.get(&v).copied().unwrap_or(0);
        s.push_str(&format!(
            "{famille:<12} {:>8}  {:>12}  {:>8}  {:>15}  {:>10}  {:>14}\n",
            n(Verdict::Conforme),
            n(Verdict::NonConforme),
            n(Verdict::ARevoir),
            n(Verdict::RienASignaler),
            n(Verdict::NonEvalue),
            n(Verdict::NonApplicable)
        ));
    }
    s.push('\n');
    for c in &rapport.resultats {
        if ecarts && !c.verdict.demande_attention() {
            continue;
        }
        s.push_str(&format!(
            "{} {:<14} {}  {}\n",
            c.controle,
            c.verdict.as_str(),
            c.sujet,
            c.valeurs
        ));
    }
    s
}

/// `key_file` is resolved before any project `.env` is loaded, as for `leviers`.
pub async fn run(args: SeoArgs, key_file: Option<PathBuf>) -> Result<i32, CliError> {
    let mut sortie = std::io::stdout().lock();
    let ecrire = |sortie: &mut std::io::StdoutLock<'_>, texte: &str| {
        sortie
            .write_all(texte.as_bytes())
            .map_err(|e| CliError::execution(e.to_string()))
    };
    match args.command {
        SeoCommand::Comparer { instantanes } => {
            let mut sites = Vec::new();
            let mut origines = std::collections::BTreeSet::new();
            let mut date = None;
            for chemin in instantanes {
                let i = lire_instantane(&chemin)?;
                if date.replace(i.date).is_some_and(|d| d != i.date) {
                    return Err(CliError::invalid_input(
                        "Comparer des captures du même jour",
                    ));
                }
                let site = rgaa_seo::comparaison::preparer(i).map_err(CliError::invalid_input)?;
                if !origines.insert(site["site"].to_string()) {
                    return Err(CliError::invalid_input(
                        "Chaque origine doit être distincte",
                    ));
                }
                sites.push(site);
            }
            ecrire(&mut sortie, &rgaa_seo::comparaison::tableau(&sites))?;
            Ok(0)
        }
        SeoCommand::Controles { famille, json } => {
            let controles: Vec<_> = rgaa_seo::referentiel()
                .controles
                .iter()
                .filter(|r| famille.as_ref().is_none_or(|f| &r.famille == f))
                .collect();
            if json {
                let texte = serde_json::to_string_pretty(&controles)
                    .map_err(|e| CliError::execution(e.to_string()))?;
                ecrire(&mut sortie, &format!("{texte}\n"))?;
            } else {
                for r in controles {
                    ecrire(
                        &mut sortie,
                        &format!(
                            "{} [{}] {:?}/{:?} {}\n",
                            r.id, r.source, r.nature, r.moteur, r.intitule
                        ),
                    )?;
                }
            }
            Ok(0)
        }
        SeoCommand::Evaluer {
            instantane,
            json,
            ecarts,
            html,
        } => {
            let rapport = rgaa_seo::evaluer(&lire_instantane(&instantane)?);
            if html {
                let cle = key_file
                    .as_deref()
                    .filter(|p| p.exists())
                    .map(crate::commands::approve::load_key)
                    .transpose()?;
                ecrire(
                    &mut sortie,
                    &rgaa_seo::rapport_consultant(&rapport, cle.as_ref()),
                )?;
            } else if json {
                let texte = serde_json::to_string_pretty(&rapport)
                    .map_err(|e| CliError::execution(e.to_string()))?;
                ecrire(&mut sortie, &format!("{texte}\n"))?;
            } else {
                ecrire(&mut sortie, &texte_rapport(&rapport, ecarts))?;
            }
            let non_conforme = rapport
                .resultats
                .iter()
                .any(|c| c.verdict == Verdict::NonConforme);
            Ok(i32::from(non_conforme))
        }
        SeoCommand::ScoreIa {
            audit,
            observations,
            marque,
            json,
        } => {
            ecrire(
                &mut sortie,
                &score_ia(&audit, &observations, marque.as_deref(), json)?,
            )?;
            Ok(0)
        }
        SeoCommand::VerifierSources {
            registre,
            echeances,
        } => verifier_sources(registre, echeances).await,
        SeoCommand::Cle {
            action: CleAction::Definir,
        } => {
            let mut valeur = String::new();
            std::io::stdin()
                .take(4096)
                .read_to_string(&mut valeur)
                .map_err(|e| CliError::execution(e.to_string()))?;
            let cle = CleApi::new(valeur).map_err(|e| CliError::invalid_input(e.to_string()))?;
            let ou = cle
                .enregistrer()
                .map_err(|e| CliError::execution(e.to_string()))?;
            ecrire(&mut sortie, &format!("Clé d'API Google rangée : {ou}.\n"))?;
            Ok(0)
        }
        SeoCommand::Cle {
            action: CleAction::Etat,
        } => match CleApi::charger() {
            Some((_, source)) => {
                ecrire(
                    &mut sortie,
                    &format!("Clé d'API Google trouvée : {source}.\n"),
                )?;
                Ok(0)
            }
            None => {
                ecrire(&mut sortie, &format!("Aucune clé d'API Google : credential systemd google_api_key, variable {CLE_ENV} ou `rgaa seo cle definir`.\n"))?;
                Ok(1)
            }
        },
        SeoCommand::CollecterPerf {
            url,
            sortie: fichier,
        } => {
            let url =
                url::Url::parse(&url).map_err(|_| CliError::invalid_input("url illisible"))?;
            let client = client()?;
            let section = rgaa_mcp::collecter_performance(&client, &url)
                .await
                .map_err(|e| CliError::execution(format!("PSI/CrUX : {e}")))?;
            let texte = serde_json::to_string_pretty(&section)
                .map_err(|e| CliError::execution(e.to_string()))?;
            match fichier {
                Some(f) => std::fs::write(&f, texte)
                    .map_err(|e| CliError::execution(format!("{}: {e}", f.display())))?,
                None => ecrire(&mut sortie, &format!("{texte}\n"))?,
            }
            Ok(0)
        }
        SeoCommand::Signer {
            fichier,
            reviewer,
            ids,
        } => {
            let key_file = key_file.ok_or_else(|| {
                CliError::execution(
                    "no config directory: set RGAA_APPROVAL_KEY_FILE to a private file",
                )
            })?;
            let cle = crate::commands::approve::load_or_create_key(&key_file)?;
            let _verrou = crate::commands::leviers::Verrou::prendre(&fichier)?;
            let source = crate::commands::leviers::lire_borne(&fichier, 4 << 20)?;
            let source = String::from_utf8(source)
                .map_err(|e| crate::commands::leviers::erreur(&fichier, e))?;
            let (nouveau, signes) = rgaa_seo::signer_lot(
                &source,
                &ids,
                &reviewer,
                &cle,
                chrono::Utc::now().date_naive(),
            )
            .map_err(CliError::invalid_input)?;
            crate::commands::leviers::publier(&fichier, &nouveau)
                .map_err(|e| crate::commands::leviers::erreur(&fichier, e))?;
            ecrire(&mut sortie, &format!("signés : {}\n", signes.join(" ")))?;
            Ok(0)
        }
        SeoCommand::Verifier { url } => {
            let mut ko = 0;
            let mut ligne = |ok: bool, etape: &str, detail: String| {
                if !ok {
                    ko += 1;
                }
                format!("[{}] {etape} : {detail}\n", if ok { "OK" } else { "KO" })
            };
            let mut rapport = String::new();
            let catalogue = Catalogue::charger(CATALOGUE);
            rapport += &ligne(
                catalogue.is_ok(),
                "catalogue des connecteurs",
                catalogue.as_ref().map_or_else(
                    |e| e.to_string(),
                    |_| "lu et vérifié (scopes en lecture seule)".into(),
                ),
            );
            rapport += &ligne(
                true,
                "référentiel des contrôles",
                format!(
                    "v{}, {} contrôles",
                    rgaa_seo::referentiel().version,
                    rgaa_seo::referentiel().controles.len()
                ),
            );
            let oauth =
                std::env::var("RGAA_GOOGLE_OAUTH_CLIENT_ID").is_ok_and(|v| !v.trim().is_empty());
            rapport += &ligne(
                oauth,
                "client OAuth Google configuré (Search Console, GA4)",
                if oauth {
                    "RGAA_GOOGLE_OAUTH_CLIENT_ID présent ; l'accès aux données d'un client n'est vérifié qu'à son consentement".into()
                } else {
                    "RGAA_GOOGLE_OAUTH_CLIENT_ID absent : créer un client Web dans la console Google Cloud".into()
                },
            );
            let cle = CleApi::charger();
            rapport += &ligne(
                cle.is_some(),
                "clé d'API (PSI, CrUX)",
                cle.as_ref().map_or_else(
                    || format!("absente : `rgaa seo cle definir` ou {CLE_ENV}"),
                    |(_, s)| format!("trouvée : {s}"),
                ),
            );
            if let (Some(url), Some((cle, _)), Ok(catalogue)) = (url, cle, catalogue) {
                let url =
                    url::Url::parse(&url).map_err(|_| CliError::invalid_input("url illisible"))?;
                if !rgaa_spider::public_http_url(url.as_str()) {
                    return Err(CliError::invalid_input(
                        "url : http(s) publique, sans identifiants ni adresse privée",
                    ));
                }
                match ClientCle::new(&catalogue, cle) {
                    Ok(client) => {
                        let psi = client.pagespeed(&url, Strategie::Mobile).await;
                        rapport += &ligne(
                            psi.is_ok(),
                            "PageSpeed Insights (mobile)",
                            psi.map_or_else(|e| e.to_string(), |_| "réponse lue".into()),
                        );
                        let crux = client.crux(&CibleCrux::Origine(url.clone())).await;
                        rapport += &ligne(
                            crux.is_ok(),
                            "CrUX (origine)",
                            match crux {
                                Ok(Some(_)) => "données terrain disponibles".into(),
                                Ok(None) => "pas assez de trafic : non évalué, pas un échec".into(),
                                Err(e) => e.to_string(),
                            },
                        );
                    }
                    Err(e) => rapport += &ligne(false, "client PSI/CrUX", e.to_string()),
                }
            }
            ecrire(&mut sortie, &rapport)?;
            Ok(i32::from(ko > 0))
        }
    }
}

fn client() -> Result<ClientCle, CliError> {
    let (cle, _) = CleApi::charger().ok_or_else(|| {
        CliError::invalid_input(format!(
            "aucune clé d'API Google : `rgaa seo cle definir` ou {CLE_ENV}"
        ))
    })?;
    let catalogue =
        Catalogue::charger(CATALOGUE).map_err(|e| CliError::execution(e.to_string()))?;
    ClientCle::new(&catalogue, cle).map_err(|e| CliError::execution(e.to_string()))
}

async fn verifier_sources(registre: Option<PathBuf>, echeances: bool) -> Result<i32, CliError> {
    let leviers = if let Some(path) = registre {
        let data = super::leviers::lire_borne(&path, rgaa_leviers::MAX_REGISTRE_BYTES)?;
        rgaa_leviers::charger(
            std::str::from_utf8(&data).map_err(|e| CliError::invalid_input(e.to_string()))?,
        )
    } else {
        rgaa_leviers::registre_du_depot()
    }
    .map_err(|e| CliError::invalid_input(e.to_string()))?;
    let mut sources = std::collections::BTreeMap::<&str, Vec<(&str, &str)>>::new();
    let today = chrono::Utc::now().date_naive();
    let mut alertes = 0;
    let mut inscrire = |id: &str, date: Option<&str>, validite: i64| {
        if let Some(date) = date.and_then(|d| d.parse::<chrono::NaiveDate>().ok()) {
            let reste = validite - (today - date).num_days();
            if reste <= 30 {
                eprintln!("{id:?} — relecture à renouveler, jours restants : {reste}");
                alertes += 1;
            }
        }
    };
    for l in &leviers.leviers {
        inscrire(
            &l.id,
            l.date_revue_humaine.as_deref(),
            rgaa_leviers::FRAICHEUR_MAX_REVUE_JOURS,
        );
        sources
            .entry(&l.source)
            .or_default()
            .push((&l.id, l.source_phrase.as_deref().unwrap_or_default()));
    }
    for c in &rgaa_seo::referentiel().controles {
        if let Some(e) = &c.explication {
            inscrire(
                &c.id,
                e.date_relecture.as_deref(),
                rgaa_seo::RELECTURE_MAX_JOURS,
            );
            sources
                .entry(e.source_adresse.as_deref().unwrap_or_default())
                .or_default()
                .push((&c.id, e.source_phrase.as_deref().unwrap_or_default()));
        }
    }
    if echeances {
        return Ok(i32::from(alertes > 0));
    }
    for (url, entries) in sources {
        let page = if entries.iter().any(|(_, p)| !p.trim().is_empty()) {
            rgaa_spider::download_public_source(url).await.ok()
        } else {
            None
        };
        for (id, phrase) in entries {
            let motif = match page.as_deref() {
                _ if phrase.trim().is_empty() => "phrase à renseigner",
                None => "source indisponible",
                Some(html) if !rgaa_seo::contient_citation(html, phrase) => "phrase introuvable",
                _ => continue,
            };
            eprintln!("{id:?} — {motif}");
            alertes += 1;
        }
    }
    Ok(i32::from(alertes > 0))
}
