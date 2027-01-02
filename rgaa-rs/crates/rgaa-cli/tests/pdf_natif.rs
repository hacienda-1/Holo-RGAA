//! #152: `report --pdf --pdf-natif` is opt-in; the default PDF path stays Chromium.

use rgaa_cli::commands::report::{run, ReportArgs};
use rgaa_cli::commands::CommonArgs;
use rgaa_core::{AuditBundle, AuditConfig};

fn args(dir: &std::path::Path) -> (ReportArgs, std::path::PathBuf) {
    let input = dir.join("bundle.json");
    let bundle = AuditBundle::new("audit-1", "https://example.test", AuditConfig::default());
    std::fs::write(&input, serde_json::to_vec(&bundle).expect("bundle")).expect("écriture");
    let pdf = dir.join("rapport.pdf");
    let args = ReportArgs {
        common: CommonArgs {
            config: None,
            output: None,
            format: None,
            log_file: None,
        },
        input,
        marque: None,
        pdf: Some(pdf.clone()),
        pdf_natif: true,
        aeo_observations: None,
        aeo_marque: None,
    };
    (args, pdf)
}

#[cfg(feature = "pdf-native")]
#[test]
fn le_pdf_natif_est_ecrit_balise_sans_chromium() {
    let dir = tempfile::tempdir().expect("dossier");
    let (args, pdf) = args(dir.path());
    assert_eq!(run(args).expect("PDF natif"), 0);
    let bytes = std::fs::read(pdf).expect("PDF écrit");
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(bytes.windows(15).any(|w| w == b"/StructTreeRoot"));
}

#[cfg(not(feature = "pdf-native"))]
#[test]
fn sans_la_feature_le_pdf_natif_est_refuse_clairement() {
    let dir = tempfile::tempdir().expect("dossier");
    let (args, pdf) = args(dir.path());
    let error = run(args).expect_err("feature absente");
    assert!(error.to_string().contains("pdf-native"), "{error}");
    assert!(!pdf.exists());
}
