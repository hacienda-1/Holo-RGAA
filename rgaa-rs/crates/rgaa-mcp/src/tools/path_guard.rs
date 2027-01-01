use std::io::Write;
use std::path::{Path, PathBuf};

const MAX_DOCUMENT_BYTES: u64 = 2 * 1024 * 1024;
const DOCUMENT_EXTENSIONS: &[&str] = &["html", "htm", "jsx", "tsx", "js", "ts", "mjs", "vue"];

pub(crate) fn validate_inline_document(
    path: &str,
    content: &str,
) -> Result<(), crate::server::McpFailure> {
    if path.len() > rgaa_linter::MAX_INLINE_LABEL_BYTES {
        return Err(crate::server::McpFailure::invalid(
            rgaa_linter::LintError::InlineLabelTooLong.to_string(),
        ));
    }
    let supported = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            DOCUMENT_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
        });
    if !supported || content.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err(crate::server::McpFailure::invalid(format!(
            "inline source {path:?} must be a supported document under {MAX_DOCUMENT_BYTES} bytes"
        )));
    }
    Ok(())
}

/// Reads a source document beneath the import roots. Returns its resolved path and text.
pub(crate) fn read_document(path: &str) -> Result<(PathBuf, String), crate::server::McpFailure> {
    read_document_within(path, &allowed_roots(super::source_map::ALLOWED_ROOTS_ENV))
}

fn read_document_within(
    path: &str,
    allowed: &[PathBuf],
) -> Result<(PathBuf, String), crate::server::McpFailure> {
    let (resolved, text) = read_within(path, allowed, || {})?;
    if !resolved
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            DOCUMENT_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
        })
    {
        return Err(crate::server::McpFailure::invalid(format!(
            "source file {path:?} has an unsupported document type"
        )));
    }
    Ok((resolved, text))
}

/// Reads a file (a lint config) beneath the import roots. Returns its resolved path and text.
pub(crate) fn read_file(path: &str) -> Result<(PathBuf, String), crate::server::McpFailure> {
    let allowed = allowed_roots(super::source_map::ALLOWED_ROOTS_ENV);
    read_within(path, &allowed, || {})
}

// shortcut: checked by path only, so a same-user process can swap a component before
// agent-browser writes there (#603); the path goes to an external process, so no descriptor
// can confine it. Accepted for this dev-explore-only tool, absent from default builds and MCPB.
#[cfg(feature = "dev-explore")]
pub(crate) fn directory_path(path: &str) -> Result<PathBuf, crate::server::McpFailure> {
    let allowed = match std::env::var_os("RGAA_OUTPUT_DIR") {
        Some(raw) => std::env::split_paths(&raw)
            .filter_map(|root| root.canonicalize().ok())
            .collect::<Vec<_>>(),
        None => std::env::current_dir()
            .ok()
            .and_then(|root| root.canonicalize().ok())
            .into_iter()
            .collect(),
    };
    let supplied = Path::new(path);
    let unresolved = if supplied.is_absolute() {
        supplied.to_path_buf()
    } else {
        allowed
            .first()
            .map(|root| root.join(supplied))
            .ok_or_else(|| crate::server::McpFailure::invalid("no output directory is allowed"))?
    };
    let mut ancestor = unresolved.as_path();
    let mut missing = Vec::new();
    while !ancestor.exists() {
        missing.push(
            ancestor
                .file_name()
                .ok_or_else(|| crate::server::McpFailure::invalid("invalid output directory"))?
                .to_os_string(),
        );
        ancestor = ancestor
            .parent()
            .ok_or_else(|| crate::server::McpFailure::invalid("invalid output directory"))?;
    }
    let mut candidate = ancestor.canonicalize().map_err(|error| {
        crate::server::McpFailure::invalid(format!("output directory {path:?}: {error}"))
    })?;
    for part in missing.into_iter().rev() {
        candidate.push(part);
    }
    if !allowed.iter().any(|root| candidate.starts_with(root))
        || (unresolved.exists() && !candidate.is_dir())
    {
        return Err(crate::server::McpFailure::invalid(format!(
            "output directory {path:?} resolves outside the configured output directory"
        )));
    }
    Ok(candidate)
}

pub(crate) struct ConfinedOutput {
    root: cap_std::fs::Dir,
    relative: PathBuf,
}

impl ConfinedOutput {
    pub(crate) fn write(&self, bytes: &[u8]) -> Result<(), String> {
        use cap_std::fs::OpenOptions;
        let mut options = OpenOptions::new();
        options.write(true).create(true);
        let mut file = self
            .root
            .open_with(&self.relative, &options)
            .map_err(|e| e.to_string())?;
        let metadata = file.metadata().map_err(|e| e.to_string())?;
        if !metadata.is_file() || has_multiple_links_open(&file, &metadata) {
            return Err("output target must be a regular file with one link".into());
        }
        file.set_len(0).map_err(|e| e.to_string())?;
        file.write_all(bytes).map_err(|e| e.to_string())
    }
}

pub(crate) fn output_file_path(
    path: &str,
) -> Result<(PathBuf, ConfinedOutput), crate::server::McpFailure> {
    let roots = std::env::var_os("RGAA_OUTPUT_DIR")
        .map(|raw| {
            std::env::split_paths(&raw)
                .filter_map(|root| root.canonicalize().ok())
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|| {
            std::env::current_dir()
                .ok()
                .and_then(|root| root.canonicalize().ok())
                .into_iter()
                .collect()
        });
    let root = roots
        .first()
        .ok_or_else(|| crate::server::McpFailure::invalid("no output directory is allowed"))?;
    output_file_within(path, root)
}

fn output_file_within(
    path: &str,
    root: &Path,
) -> Result<(PathBuf, ConfinedOutput), crate::server::McpFailure> {
    let root_dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority())
        .map_err(|e| crate::server::McpFailure::invalid(format!("output directory: {e}")))?;
    let resolved = output_file_path_within(path, root)?;
    let relative = resolved
        .strip_prefix(root)
        .map_err(|_| crate::server::McpFailure::invalid("output file is outside output directory"))?
        .to_path_buf();
    Ok((
        resolved,
        ConfinedOutput {
            root: root_dir,
            relative,
        },
    ))
}

fn output_file_path_within(path: &str, root: &Path) -> Result<PathBuf, crate::server::McpFailure> {
    let supplied = Path::new(path);
    let candidate = if supplied.is_absolute() {
        supplied.to_path_buf()
    } else {
        root.join(supplied)
    };
    let parent = candidate
        .parent()
        .and_then(|parent| parent.canonicalize().ok())
        .ok_or_else(|| crate::server::McpFailure::invalid("output file parent must exist"))?;
    let resolved = parent.join(
        candidate
            .file_name()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| crate::server::McpFailure::invalid("output file name is required"))?,
    );
    let existing_target_is_outside = match std::fs::symlink_metadata(&resolved) {
        Ok(metadata) => {
            metadata.file_type().is_symlink()
                || !metadata.is_file()
                || has_multiple_links(&resolved, &metadata)
                || !resolved
                    .canonicalize()
                    .is_ok_and(|file| file.starts_with(root))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    };
    if !parent.starts_with(root) || existing_target_is_outside {
        return Err(crate::server::McpFailure::invalid(format!(
            "output file {path:?} resolves outside the configured output directory"
        )));
    }
    Ok(resolved)
}

#[cfg(unix)]
fn has_multiple_links(_: &Path, metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    metadata.nlink() > 1
}

#[cfg(windows)]
fn has_multiple_links(path: &Path, _: &std::fs::Metadata) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };

    let Ok(file) = std::fs::File::open(path) else {
        return true;
    };
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file owns a valid open handle and information is a writable output struct.
    unsafe {
        GetFileInformationByHandle(file.as_raw_handle() as _, &mut information) == 0
            || information.nNumberOfLinks > 1
    }
}

#[cfg(not(any(unix, windows)))]
fn has_multiple_links(_: &Path, _: &std::fs::Metadata) -> bool {
    true
}

#[cfg(unix)]
fn has_multiple_links_open(_: &cap_std::fs::File, metadata: &cap_std::fs::Metadata) -> bool {
    use cap_std::fs::MetadataExt;
    metadata.nlink() > 1
}

#[cfg(windows)]
fn has_multiple_links_open(file: &cap_std::fs::File, _: &cap_std::fs::Metadata) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };

    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file owns a valid open handle and information is a writable output struct.
    unsafe {
        GetFileInformationByHandle(file.as_raw_handle() as _, &mut information) == 0
            || information.nNumberOfLinks > 1
    }
}

#[cfg(not(any(unix, windows)))]
fn has_multiple_links_open(_: &cap_std::fs::File, _: &cap_std::fs::Metadata) -> bool {
    true
}

fn allowed_roots(variable: &str) -> Vec<PathBuf> {
    match std::env::var_os(variable) {
        Some(raw) => std::env::split_paths(&raw)
            .filter_map(|root| root.canonicalize().ok())
            .collect::<Vec<_>>(),
        None => std::env::current_dir()
            .ok()
            .and_then(|root| root.canonicalize().ok())
            .into_iter()
            .collect(),
    }
}

/// Validates `path`, then reads it through a handle opened beneath its root (#603).
///
/// The path checks alone are not atomic: a process of the same user can swap a component for a
/// symlink between the check and an access by path. Every component is therefore re-resolved
/// relative to the root's descriptor (`cap-std`), which refuses any escape, and the type, link
/// count and size are checked again on the open handle. `between` runs between the check and
/// the open: tests use it to swap a component in that window.
fn read_within(
    path: &str,
    allowed: &[PathBuf],
    between: impl FnOnce(),
) -> Result<(PathBuf, String), crate::server::McpFailure> {
    let (resolved, bytes) = read_bytes_within(path, allowed, MAX_DOCUMENT_BYTES, between)?;
    let text = String::from_utf8(bytes).map_err(|_| {
        crate::server::McpFailure::invalid(format!("file {path:?} is not valid UTF-8"))
    })?;
    Ok((resolved, text))
}

/// Reads a piece (#564) beneath the import roots, up to `max` bytes. Returns its resolved path and bytes.
pub(crate) fn read_piece(
    path: &str,
    max: u64,
) -> Result<(PathBuf, Vec<u8>), crate::server::McpFailure> {
    read_bytes_within(
        path,
        &allowed_roots(super::source_map::ALLOWED_ROOTS_ENV),
        max,
        || {},
    )
}

fn read_bytes_within(
    path: &str,
    allowed: &[PathBuf],
    max: u64,
    between: impl FnOnce(),
) -> Result<(PathBuf, Vec<u8>), crate::server::McpFailure> {
    use std::io::Read;
    let resolved = file_path_within_max(path, allowed, max)?;
    // Only the root that holds the file is opened: a stray entry elsewhere in the list (a file,
    // an unreadable directory) must not refuse reads under the other roots.
    let root = allowed
        .iter()
        .find(|root| resolved.starts_with(root))
        .ok_or_else(|| {
            crate::server::McpFailure::invalid("file is outside the import directory")
        })?;
    let dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority())
        .map_err(|e| crate::server::McpFailure::invalid(format!("import directory: {e}")))?;
    let relative = resolved
        .strip_prefix(root)
        .map_err(|_| crate::server::McpFailure::invalid("file is outside the import directory"))?;
    between();
    let refused = || {
        crate::server::McpFailure::invalid(format!(
            "file {path:?} is not a regular file under {max} bytes inside the \
             import directory"
        ))
    };
    let file = dir.open(relative).map_err(|_| refused())?;
    let metadata = file.metadata().map_err(|_| refused())?;
    if !metadata.is_file() || has_multiple_links_open(&file, &metadata) || metadata.len() > max {
        return Err(refused());
    }
    let mut bytes = Vec::new();
    file.into_std()
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| crate::server::McpFailure::invalid(error.to_string()))?;
    if bytes.len() as u64 > max {
        return Err(refused());
    }
    Ok((resolved, bytes))
}

#[cfg(test)]
fn file_path_within(path: &str, allowed: &[PathBuf]) -> Result<PathBuf, crate::server::McpFailure> {
    file_path_within_max(path, allowed, MAX_DOCUMENT_BYTES)
}

fn file_path_within_max(
    path: &str,
    allowed: &[PathBuf],
    max: u64,
) -> Result<PathBuf, crate::server::McpFailure> {
    if allowed.is_empty() {
        return Err(crate::server::McpFailure::invalid(
            "no import directory is allowed",
        ));
    }
    let supplied = Path::new(path);
    let candidate = if supplied.is_absolute() {
        supplied.to_path_buf()
    } else {
        allowed[0].join(supplied)
    };
    let resolved = candidate.canonicalize().map_err(|error| {
        crate::server::McpFailure::invalid(format!("source file {path:?}: {error}"))
    })?;
    if !allowed.iter().any(|root| resolved.starts_with(root)) {
        return Err(crate::server::McpFailure::invalid(format!(
            "source file {path:?} resolves outside the import directory"
        )));
    }
    let metadata = std::fs::metadata(&resolved)
        .map_err(|error| crate::server::McpFailure::invalid(error.to_string()))?;
    if !metadata.is_file() || has_multiple_links(&resolved, &metadata) || metadata.len() > max {
        return Err(crate::server::McpFailure::invalid(format!(
            "file {path:?} is not a regular file under {max} bytes"
        )));
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_binary_pieces_within_their_own_limit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("a.pdf"), [0xFF_u8, 0x00, 0x80]).unwrap();
        let allowed = vec![root];
        let (_, bytes) = read_bytes_within("a.pdf", &allowed, 3, || {}).unwrap();
        assert_eq!(bytes, [0xFF, 0x00, 0x80]);
        assert!(read_bytes_within("a.pdf", &allowed, 2, || {}).is_err());
        assert!(read_bytes_within("../a.pdf", &allowed, 3, || {}).is_err());
    }

    #[test]
    fn refuses_traversal_and_oversized_documents() {
        let _cwd_lock = crate::secrets::TEST_CWD_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let root = std::env::temp_dir().join(format!("rgaa-path-guard-{}", std::process::id()));
        let outside = root.with_extension("outside");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("outside.html"), "ok").unwrap();
        let huge = root.join("large.html");
        std::fs::write(&huge, vec![b'x'; MAX_DOCUMENT_BYTES as usize + 1]).unwrap();
        let allowed = vec![root.canonicalize().unwrap()];
        let traversal = format!(
            "../{}/outside.html",
            outside.file_name().unwrap().to_string_lossy()
        );
        assert!(file_path_within(&traversal, &allowed).is_err());
        assert!(read_document_within("large.html", &allowed).is_err());
        std::fs::write(root.join("unsupported.pdf"), b"x").unwrap();
        assert!(read_document_within("unsupported.pdf", &allowed).is_err());
        assert!(validate_inline_document("notes.pdf", "text").is_err());
        assert!(validate_inline_document(
            "large.html",
            &"x".repeat(MAX_DOCUMENT_BYTES as usize + 1)
        )
        .is_err());
        let traversal = format!(
            "../{}/result.png",
            outside.file_name().unwrap().to_string_lossy()
        );
        assert!(output_file_path_within(&traversal, &allowed[0]).is_err());
        let (normal_path, normal_output) = output_file_within("normal.png", &allowed[0]).unwrap();
        normal_output.write(b"png").unwrap();
        assert_eq!(std::fs::read(normal_path).unwrap(), b"png");
        assert!(output_file_within(&traversal, &allowed[0]).is_err());
        assert!(
            output_file_within(outside.join("absolute.png").to_str().unwrap(), &allowed[0])
                .is_err()
        );
        std::fs::create_dir_all(root.join("race/sub")).unwrap();
        std::fs::create_dir_all(outside.join("sub")).unwrap();
        let race = output_file_within("race/sub/escape.png", &allowed[0])
            .unwrap()
            .1;
        std::fs::rename(root.join("race"), root.join("moved-race")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.join("outside.html"), root.join("linked.html"))
                .unwrap();
            assert!(file_path_within("linked.html", &allowed).is_err());
            std::fs::hard_link(outside.join("outside.html"), root.join("hard-linked.html"))
                .unwrap();
            assert!(file_path_within("hard-linked.html", &allowed).is_err());
            std::fs::hard_link(
                outside.join("outside.html"),
                root.join("hard-linked-output.png"),
            )
            .unwrap();
            assert!(output_file_path_within("hard-linked-output.png", &allowed[0]).is_err());
            std::os::unix::fs::symlink(&outside, root.join("output-link")).unwrap();
            assert!(output_file_path_within("output-link/result.png", &allowed[0]).is_err());
            std::os::unix::fs::symlink(&outside, root.join("race")).unwrap();
            assert!(race.write(b"escape").is_err());
            assert!(!outside.join("sub/escape.png").exists());
            std::os::unix::fs::symlink(
                outside.join("not-created.png"),
                root.join("broken-output-link.png"),
            )
            .unwrap();
            assert!(output_file_path_within("broken-output-link.png", &allowed[0]).is_err());
        }
        #[cfg(not(unix))]
        assert!(race.write(b"escape").is_err());
        let prior_output = std::env::var_os("RGAA_OUTPUT_DIR");
        std::env::remove_var("RGAA_OUTPUT_DIR");
        let cwd = std::env::current_dir().unwrap().canonicalize().unwrap();
        assert!(output_file_path("Cargo.toml").unwrap().0.starts_with(&cwd));
        assert!(output_file_path("../Cargo.toml").is_err());
        #[cfg(feature = "dev-explore")]
        {
            assert_eq!(directory_path(".").unwrap(), cwd);
            assert!(directory_path("..").is_err());
            std::env::set_var("RGAA_OUTPUT_DIR", &root);
            assert_eq!(
                directory_path(&root.join("new/nested").to_string_lossy()).unwrap(),
                root.join("new/nested")
            );
        }
        if let Some(value) = prior_output {
            std::env::set_var("RGAA_OUTPUT_DIR", value);
        }
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(outside);
    }

    /// #603: the confined read returns the file's text, and only the root holding the file is
    /// opened, so a non-directory entry elsewhere in the allowed list does not refuse the read.
    #[test]
    fn reads_through_the_root_that_holds_the_file() {
        let base = std::env::temp_dir().join(format!("rgaa-confined-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("root");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("page.html"), "<p>inside</p>").unwrap();
        std::fs::write(base.join("stray"), "not a directory").unwrap();
        let allowed = vec![
            base.join("stray").canonicalize().unwrap(),
            root.canonicalize().unwrap(),
        ];

        let read = read_document_within(&root.join("page.html").to_string_lossy(), &allowed);

        let _ = std::fs::remove_dir_all(&base);
        let (resolved, text) = read.expect("the file under the second root is read");
        assert_eq!(text, "<p>inside</p>");
        assert!(resolved.ends_with("root/page.html"));
    }

    /// #603: a component swapped for a symlink between the check and the read must not let
    /// the read escape the import directory.
    #[cfg(unix)]
    #[test]
    fn a_component_swapped_after_the_check_cannot_escape() {
        let base = std::env::temp_dir().join(format!("rgaa-toctou-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (root, outside) = (base.join("root"), base.join("outside"));
        std::fs::create_dir_all(root.join("race")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(root.join("race/page.html"), "inside").unwrap();
        std::fs::write(outside.join("page.html"), "secret").unwrap();
        let allowed = vec![root.canonicalize().unwrap()];

        let read = read_within("race/page.html", &allowed, || {
            std::fs::rename(root.join("race"), root.join("moved")).unwrap();
            std::os::unix::fs::symlink(&outside, root.join("race")).unwrap();
        });

        let _ = std::fs::remove_dir_all(&base);
        assert!(
            !read.as_ref().is_ok_and(|(_, text)| text == "secret"),
            "the read followed the swapped symlink out of the import directory"
        );
        assert!(read.is_err());
    }
}
