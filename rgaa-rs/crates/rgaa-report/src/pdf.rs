//! PDF output through the piloted browser engine.
//!
//! The crate produces printable semantic HTML; conversion itself is one
//! headless Chromium call. No PDF library, no frozen WebKit: the browser
//! already driven for audits renders the tagged PDF.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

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

/// Renders `html` to `pdf` with headless Chromium.
///
/// Chromium takes the output path as the value of `--print-to-pdf`; the
/// HTML file stays the sole positional target. The binary path is explicit
/// so tests inject a missing one.
pub fn print_to_pdf_chromium(
    chromium_bin: &str,
    html: &Path,
    pdf: &Path,
) -> Result<(), ReportError> {
    let mut print_to_pdf = OsString::from("--print-to-pdf=");
    print_to_pdf.push(pdf);
    let output = Command::new(chromium_bin)
        .args(chromium_flags(
            std::env::var_os("RGAA_CHROMIUM_NO_SANDBOX").is_some_and(|v| !v.is_empty()),
        ))
        .arg(print_to_pdf)
        .arg(html)
        .output()
        .map_err(|error| {
            ReportError::execution(format!("impossible de lancer {chromium_bin} : {error}"))
        })?;
    if !output.status.success() {
        return Err(ReportError::execution(format!(
            "{} a échoué : {}",
            chromium_bin,
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(())
}

/// Prints `html` to a PDF and returns its bytes, refusing a PDF without a structure tree: the
/// accessible output is the point, an untagged file must never pass for it.
pub fn html_to_tagged_pdf(chromium_bin: &str, html: &str) -> Result<Vec<u8>, ReportError> {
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
        print_to_pdf_chromium(chromium_bin, &source, &output)?;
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
}
