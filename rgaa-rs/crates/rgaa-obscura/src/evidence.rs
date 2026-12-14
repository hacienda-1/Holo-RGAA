use crate::ObscuraError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
#[cfg(unix)]
use std::io;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvidenceArtifact {
    pub kind: String,
    pub bytes: Vec<u8>,
}

impl EvidenceArtifact {
    pub fn new(kind: impl Into<String>, bytes: Vec<u8>) -> Self {
        Self {
            kind: kind.into(),
            bytes,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvidenceRef {
    pub kind: String,
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct EvidenceStore {
    root: PathBuf,
    #[cfg(unix)]
    private_levels: usize,
}

impl EvidenceStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            #[cfg(unix)]
            private_levels: 1,
        }
    }

    pub(crate) fn for_guided_test(id: &str) -> Result<Self, ObscuraError> {
        let mut components = Path::new(id).components();
        if !matches!(components.next(), Some(Component::Normal(name)) if name == id)
            || components.next().is_some()
        {
            return Err(ObscuraError::Evidence(
                "guided test ID must be a single path component".into(),
            ));
        }

        // Separate accounts sharing a temporary directory must not share an evidence store.
        #[cfg(unix)]
        let namespace = format!("rgaa-guided-evidence-{}", effective_uid());
        #[cfg(not(unix))]
        let namespace = "rgaa-guided-evidence";
        Ok(Self {
            root: std::env::temp_dir().join(namespace).join(id),
            #[cfg(unix)]
            private_levels: 2,
        })
    }

    /// Persist evidence and return its content hash and location.
    ///
    /// # Errors
    ///
    /// Returns an evidence error for invalid screenshots or failed filesystem
    /// operations. On Unix, the evidence root and reused files must be owned by
    /// the effective user and grant no group or other access.
    pub fn write(&self, evidence: EvidenceArtifact) -> Result<EvidenceRef, ObscuraError> {
        let digest = Sha256::digest(&evidence.bytes);
        let hash = format!("sha256:{digest:x}");
        if evidence.kind == "screenshot"
            && !evidence
                .bytes
                .starts_with(&[137, 80, 78, 71, 13, 10, 26, 10])
        {
            return Err(ObscuraError::Evidence(
                "screenshot evidence is not a PNG image".into(),
            ));
        }
        let extension = match evidence.kind.as_str() {
            "screenshot" => "png",
            "tree" | "state" => "json",
            _ => "bin",
        };
        let root = self.prepare_root().map_err(|error| {
            ObscuraError::Evidence(format!(
                "could not establish evidence directory {}: {error}",
                self.root.display()
            ))
        })?;
        let destination = root.join(format!("{digest:x}.{extension}"));
        #[cfg(unix)]
        let exists = reusable_file(&destination).map_err(|error| {
            ObscuraError::Evidence(format!("could not reuse evidence file: {error}"))
        })?;
        #[cfg(not(unix))]
        let exists = destination.exists();
        if !exists {
            let temporary = root.join(format!(".{digest:x}.{}.tmp", uuid::Uuid::new_v4()));
            let mut options = OpenOptions::new();
            options.create_new(true).write(true);
            #[cfg(unix)]
            options.mode(0o600);
            let mut file = options.open(&temporary).map_err(|error| {
                ObscuraError::Evidence(format!("failed to create evidence file: {error}"))
            })?;
            if let Err(error) = write_and_sync(&mut file, &evidence.bytes) {
                let _ = fs::remove_file(&temporary);
                return Err(ObscuraError::Evidence(format!(
                    "failed to write evidence: {error}"
                )));
            }
            if let Err(error) = fs::rename(&temporary, &destination) {
                let _ = fs::remove_file(&temporary);
                return Err(ObscuraError::Evidence(format!(
                    "failed to commit evidence: {error}"
                )));
            }
            if let Err(error) = File::open(&root).and_then(|directory| directory.sync_all()) {
                return Err(ObscuraError::Evidence(format!(
                    "failed to sync evidence directory: {error}"
                )));
            }
        }
        Ok(EvidenceRef {
            kind: evidence.kind,
            path: destination.to_string_lossy().into_owned(),
            sha256: hash,
        })
    }

    #[cfg(unix)]
    fn prepare_root(&self) -> io::Result<PathBuf> {
        let path = std::path::absolute(&self.root)?;
        if path.components().any(|part| part == Component::ParentDir) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "evidence directory cannot contain parent components",
            ));
        }
        prepare_directory(&path, self.private_levels, effective_uid())
    }

    #[cfg(not(unix))]
    fn prepare_root(&self) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.root)?;
        Ok(self.root.clone())
    }
}

#[cfg(unix)]
fn effective_uid() -> u32 {
    // SAFETY: geteuid has no arguments or memory safety preconditions.
    unsafe { libc::geteuid() }
}

#[cfg(unix)]
fn prepare_directory(path: &Path, private_levels: usize, uid: u32) -> io::Result<PathBuf> {
    let path = match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => {
            prepare_directory(parent, private_levels.saturating_sub(1), uid)?.join(name)
        }
        _ => path.to_path_buf(),
    };
    let metadata = match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => {}
                // Another writer may have created it; enforce the same checks below.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
            fs::symlink_metadata(&path)?
        }
        result => result?,
    };
    let trusted_owner = metadata.uid() == 0 || metadata.uid() == uid;
    if private_levels == 0 && trusted_owner && metadata.is_symlink() {
        // Resolve system aliases such as macOS /var; check and use the resolved path.
        return prepare_directory(&fs::canonicalize(&path)?, 0, uid);
    }
    // An untrusted account must not be able to replace a checked directory.
    // A sticky shared ancestor (e.g. /tmp) protects entries owned by root or us.
    let mode = metadata.mode();
    let allowed = if private_levels > 0 {
        metadata.uid() == uid && mode & 0o077 == 0
    } else {
        trusted_owner && (mode & 0o022 == 0 || mode & 0o1000 != 0)
    };
    if !metadata.is_dir() || !allowed {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("unsafe evidence directory {}", path.display()),
        ));
    }
    Ok(path)
}

#[cfg(unix)]
fn reusable_file(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata)
            if metadata.is_file()
                && metadata.uid() == effective_uid()
                && metadata.mode() & 0o077 == 0 =>
        {
            Ok(true)
        }
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "existing evidence is not an owner-only regular file",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn write_and_sync(file: &mut File, bytes: &[u8]) -> std::io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}
