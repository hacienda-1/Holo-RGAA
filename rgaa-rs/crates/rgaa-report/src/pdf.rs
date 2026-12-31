//! PDF output through the piloted browser engine.
//!
//! The crate produces printable semantic HTML; conversion itself is one
//! headless Chromium call. No PDF library, no frozen WebKit: the browser
//! already driven for audits renders the tagged PDF.

use std::ffi::OsString;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::ReportError;

/// Fixed flags. The sandbox stays on unless the operator opts out explicitly
/// (`RGAA_CHROMIUM_NO_SANDBOX`, for hosts without user namespaces): the HTML
/// embeds audited-site content, so it must not be rendered unsandboxed by default.
fn chromium_flags(no_sandbox: bool) -> Vec<&'static str> {
    let mut flags = vec!["--headless", "--disable-gpu", "--no-pdf-header-footer"];
    if no_sandbox {
        flags.push("--no-sandbox");
    }
    flags
}

/// Échéance d'une impression : un Chromium qui démarre puis se fige ne doit pas bloquer l'appelant
/// (worker MCP, route HTTP, CLI) indéfiniment. Une page de rapport s'imprime en quelques secondes.
pub const PRINT_TIMEOUT: Duration = Duration::from_secs(60);

/// Renders `html` to `pdf` with headless Chromium, within [`PRINT_TIMEOUT`].
///
/// Chromium takes the output path as the value of `--print-to-pdf`; the
/// HTML file stays the sole positional target. The binary path is explicit
/// so tests inject a missing one.
pub fn print_to_pdf_chromium(
    chromium_bin: &str,
    html: &Path,
    pdf: &Path,
) -> Result<(), ReportError> {
    print_to_pdf_with_timeout(chromium_bin, html, pdf, PRINT_TIMEOUT)
}

fn print_to_pdf_with_timeout(
    chromium_bin: &str,
    html: &Path,
    pdf: &Path,
    timeout: Duration,
) -> Result<(), ReportError> {
    let mut print_to_pdf = OsString::from("--print-to-pdf=");
    print_to_pdf.push(pdf);
    let mut child = Command::new(chromium_bin)
        .args(chromium_flags(
            std::env::var_os("RGAA_CHROMIUM_NO_SANDBOX").is_some_and(|v| !v.is_empty()),
        ))
        .arg(print_to_pdf)
        .arg(html)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            ReportError::execution(format!("impossible de lancer {chromium_bin} : {error}"))
        })?;
    // stderr est lu à part : un tube plein bloquerait Chromium avant l'échéance.
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(mut stderr) = child.stderr.take() {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            let _ = tx.send(text);
        });
    }
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ReportError::execution(format!(
                    "{chromium_bin} n'a pas terminé l'impression en {} s : processus arrêté",
                    timeout.as_secs_f32()
                )));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ReportError::execution(format!(
                    "attente de {chromium_bin} impossible : {error}"
                )));
            }
        }
    };
    if !status.success() {
        // Un processus petit-fils peut garder le tube ouvert : on n'attend pas la fin du fil.
        let stderr = rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
        return Err(ReportError::execution(format!(
            "{chromium_bin} a échoué : {stderr}"
        )));
    }
    Ok(())
}

/// Prints `html` to a PDF and returns its bytes, refusing a PDF without a structure tree: the
/// accessible output is the point, an untagged file must never pass for it.
pub fn html_to_tagged_pdf(chromium_bin: &str, html: &str) -> Result<Vec<u8>, ReportError> {
    html_to_tagged_pdf_within(chromium_bin, html, PRINT_TIMEOUT)
}

fn html_to_tagged_pdf_within(
    chromium_bin: &str,
    html: &str,
    timeout: Duration,
) -> Result<Vec<u8>, ReportError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let io = |error: std::io::Error| ReportError::execution(format!("PDF : {error}"));
    // `create_dir` fails on an existing path, so a pre-planted name in /tmp is never reused.
    let dir = std::env::temp_dir().join(format!(
        "rgaa-pdf-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let mut builder = std::fs::DirBuilder::new();
    // Le brief porte des données de compte : dossier réservé au propriétaire.
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&dir).map_err(io)?;
    let result = (|| {
        let (source, output) = (dir.join("source.html"), dir.join("sortie.pdf"));
        std::fs::write(&source, html).map_err(io)?;
        print_to_pdf_with_timeout(chromium_bin, &source, &output, timeout)?;
        std::fs::read(&output).map_err(io)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    let bytes = result?;
    if !bytes.starts_with(b"%PDF-") || !bytes.windows(15).any(|w| w == b"/StructTreeRoot") {
        return Err(ReportError::execution("PDF non balisé refusé"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_bac_a_sable_chromium_n_est_desactive_que_sur_demande() {
        assert!(!chromium_flags(false).contains(&"--no-sandbox"));
        assert!(chromium_flags(true).contains(&"--no-sandbox"));
    }

    #[test]
    fn le_pdf_balise_signale_un_binaire_manquant_sans_laisser_de_fichier() {
        let error = html_to_tagged_pdf("chromium-inexistant-xyz", "<p>x</p>").unwrap_err();
        assert!(error.to_string().contains("chromium-inexistant-xyz"));
    }

    #[test]
    fn binaire_manquant_signale_clairement() {
        let error = print_to_pdf_chromium(
            "chromium-inexistant-xyz",
            Path::new("a.html"),
            Path::new("a.pdf"),
        )
        .unwrap_err();
        assert!(error.to_string().contains("chromium-inexistant-xyz"));
    }

    #[cfg(unix)]
    #[test]
    fn un_chromium_fige_est_arrete_a_l_echeance_et_le_dossier_temporaire_nettoye() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("rgaa-pdf-echeance-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let (fake, trace) = (dir.join("faux-chromium"), dir.join("source.txt"));
        // Le faux binaire note le fichier HTML reçu puis dort : il ne rend jamais la main.
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\n[ \"$1\" = --sonde ] && exit 0\nfor a; do case \"$a\" in *.html) echo \"$a\" > '{}';; esac; done\nexec sleep 30\n",
                trace.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Un fork concurrent d'un autre test peut encore tenir le fichier ouvert en écriture :
        // l'exec échoue alors en ETXTBSY (« Text file busy »). On attend qu'il soit exécutable.
        for essai in 0..100 {
            match std::process::Command::new(&fake).arg("--sonde").status() {
                Err(e) if e.raw_os_error() == Some(26) && essai < 99 => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                resultat => {
                    resultat.unwrap();
                    break;
                }
            }
        }
        let start = Instant::now();
        let error = html_to_tagged_pdf_within(
            fake.to_str().unwrap(),
            "<p>x</p>",
            Duration::from_millis(500),
        )
        .unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(error.to_string().contains("n'a pas terminé"), "{error}");
        let source = std::fs::read_to_string(&trace).expect("le faux binaire a été lancé");
        let work_dir = Path::new(source.trim()).parent().unwrap().to_path_buf();
        assert!(
            !work_dir.exists(),
            "dossier temporaire resté : {work_dir:?}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
