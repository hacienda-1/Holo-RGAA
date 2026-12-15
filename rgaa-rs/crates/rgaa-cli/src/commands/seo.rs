//! `rgaa seo` : catalogue des règles, évaluation d'un instantané, clé d'API
//! Google et diagnostic d'onboarding (`verifier`).
//!
//! L'évaluation est pure : le même instantané donne le même rapport. Seuls
//! `collecter-perf` et `verifier --url` appellent Google.

use std::io::{Read, Write};
use std::path::PathBuf;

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
    /// List the deterministic rules (ID, family, source, nature, engine).
    Regles {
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

fn lire_instantane(chemin: &PathBuf) -> Result<rgaa_seo::Instantane, CliError> {
    let mut octets = Vec::new();
    std::fs::File::open(chemin)
        .map_err(|e| CliError::invalid_input(format!("{}: {e}", chemin.display())))?
        .take(rgaa_seo::INSTANTANE_OCTETS_MAX as u64 + 1)
        .read_to_end(&mut octets)
        .map_err(|e| CliError::execution(e.to_string()))?;
    rgaa_seo::lire(&octets).map_err(|e| CliError::invalid_input(e.to_string()))
}

fn verdict(v: Verdict) -> &'static str {
    match v {
        Verdict::Conforme => "conforme",
        Verdict::NonConforme => "non_conforme",
        Verdict::NeedsReview => "needs_review",
        Verdict::NonApplicable => "non_applicable",
    }
}

/// Rapport lisible : comptes par famille, puis les écarts.
pub fn texte_rapport(rapport: &Rapport, ecarts: bool) -> String {
    let mut s = format!(
        "Rapport SEO — catalogue v{}, instantané du {} (sha256 {})\n\n",
        rapport.version_catalogue, rapport.date_instantane, rapport.empreinte_instantane
    );
    s.push_str("famille      conforme  non_conforme  needs_review  non_applicable\n");
    for (famille, c) in &rapport.comptes {
        let n = |v| c.get(&v).copied().unwrap_or(0);
        s.push_str(&format!(
            "{famille:<12} {:>8}  {:>12}  {:>12}  {:>14}\n",
            n(Verdict::Conforme),
            n(Verdict::NonConforme),
            n(Verdict::NeedsReview),
            n(Verdict::NonApplicable)
        ));
    }
    s.push('\n');
    for c in &rapport.constats {
        if ecarts && matches!(c.verdict, Verdict::Conforme | Verdict::NonApplicable) {
            continue;
        }
        s.push_str(&format!(
            "{} {:<14} {}  {}\n",
            c.regle,
            verdict(c.verdict),
            c.sujet,
            c.valeurs
        ));
    }
    s
}

pub async fn run(args: SeoArgs) -> Result<i32, CliError> {
    let mut sortie = std::io::stdout().lock();
    let ecrire = |sortie: &mut std::io::StdoutLock<'_>, texte: &str| {
        sortie
            .write_all(texte.as_bytes())
            .map_err(|e| CliError::execution(e.to_string()))
    };
    match args.command {
        SeoCommand::Regles { famille, json } => {
            let regles: Vec<_> = rgaa_seo::catalogue()
                .regles
                .iter()
                .filter(|r| famille.as_ref().is_none_or(|f| &r.famille == f))
                .collect();
            if json {
                let texte = serde_json::to_string_pretty(&regles)
                    .map_err(|e| CliError::execution(e.to_string()))?;
                ecrire(&mut sortie, &format!("{texte}\n"))?;
            } else {
                for r in regles {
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
        } => {
            let rapport = rgaa_seo::evaluer(&lire_instantane(&instantane)?);
            if json {
                let texte = serde_json::to_string_pretty(&rapport)
                    .map_err(|e| CliError::execution(e.to_string()))?;
                ecrire(&mut sortie, &format!("{texte}\n"))?;
            } else {
                ecrire(&mut sortie, &texte_rapport(&rapport, ecarts))?;
            }
            let non_conforme = rapport
                .constats
                .iter()
                .any(|c| c.verdict == Verdict::NonConforme);
            Ok(i32::from(non_conforme))
        }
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
                "catalogue des règles",
                format!(
                    "v{}, {} règles",
                    rgaa_seo::catalogue().version,
                    rgaa_seo::catalogue().regles.len()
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
                                Ok(None) => {
                                    "pas assez de trafic : needs_review, pas un échec".into()
                                }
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
