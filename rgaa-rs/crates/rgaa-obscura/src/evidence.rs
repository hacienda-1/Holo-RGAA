use crate::ObscuraError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

const MAX_EVIDENCE_BYTES: u64 = 32 * 1024 * 1024;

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
        if evidence.bytes.len() as u64 > MAX_EVIDENCE_BYTES {
            return Err(ObscuraError::Evidence(
                "evidence artifact exceeds the 32 MiB storage limit".into(),
            ));
        }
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
            "tree" | "state" | "page-url" => "json",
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
        let reusable = exists
            && read_evidence_bytes(destination.clone()).is_ok_and(|bytes| bytes == evidence.bytes);
        if !reusable {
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

    /// Reads an artifact from this store and verifies its content digest.
    pub fn read_verified(&self, reference: &EvidenceRef) -> Result<Vec<u8>, ObscuraError> {
        let digest = reference
            .sha256
            .strip_prefix("sha256:")
            .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or_else(|| ObscuraError::Evidence("invalid SHA-256 evidence reference".into()))?;
        let extension = match reference.kind.as_str() {
            "screenshot" => "png",
            "tree" | "state" | "page-url" => "json",
            _ => "bin",
        };

        let root = self.root.canonicalize().map_err(|error| {
            ObscuraError::Evidence(format!("failed to resolve evidence directory: {error}"))
        })?;
        let path = PathBuf::from(&reference.path)
            .canonicalize()
            .map_err(|error| {
                ObscuraError::Evidence(format!("failed to resolve evidence: {error}"))
            })?;
        let expected_filename = format!("{digest}.{extension}");
        if !path.starts_with(&root)
            || path.file_name().and_then(|name| name.to_str()) != Some(expected_filename.as_str())
        {
            return Err(ObscuraError::Evidence(
                "evidence reference does not identify an artifact in this store".into(),
            ));
        }

        let bytes = read_evidence_bytes(path)?;
        if format!("{:x}", Sha256::digest(&bytes)) != digest {
            return Err(ObscuraError::Evidence(
                "evidence content does not match its SHA-256 reference".into(),
            ));
        }
        Ok(bytes)
    }

    /// Resolves and verifies a compact `sha256:<digest>:<artifact_id>` reference.
    pub fn read_hashed_reference(&self, reference: &str) -> Result<Vec<u8>, ObscuraError> {
        let mut parts = reference.splitn(3, ':');
        let (Some("sha256"), Some(digest), Some(artifact_id)) =
            (parts.next(), parts.next(), parts.next())
        else {
            return Err(ObscuraError::Evidence(
                "invalid hashed evidence reference".into(),
            ));
        };
        if digest.len() != 64
            || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            || PathBuf::from(artifact_id)
                .file_name()
                .and_then(|name| name.to_str())
                != Some(artifact_id)
        {
            return Err(ObscuraError::Evidence(
                "invalid hashed evidence reference".into(),
            ));
        }
        let expected_prefix = format!("{digest}.");
        let extension = artifact_id.strip_prefix(&expected_prefix).ok_or_else(|| {
            ObscuraError::Evidence("artifact ID does not match evidence digest".into())
        })?;
        if !matches!(extension, "png" | "json" | "bin") {
            return Err(ObscuraError::Evidence(
                "unsupported evidence artifact extension".into(),
            ));
        }

        let root = self.root.canonicalize().map_err(|error| {
            ObscuraError::Evidence(format!("failed to resolve evidence directory: {error}"))
        })?;
        let path = root.join(artifact_id).canonicalize().map_err(|error| {
            ObscuraError::Evidence(format!("failed to resolve evidence: {error}"))
        })?;
        if !path.starts_with(&root) {
            return Err(ObscuraError::Evidence(
                "evidence reference does not identify an artifact in this store".into(),
            ));
        }
        let bytes = read_evidence_bytes(path)?;
        if format!("{:x}", Sha256::digest(&bytes)) != digest {
            return Err(ObscuraError::Evidence(
                "evidence content does not match its SHA-256 reference".into(),
            ));
        }
        Ok(bytes)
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

/// Validate native observation evidence against the private local store.
///
/// The observation's status and hash spelling are not trusted: every referenced filename is
/// resolved through [`EvidenceStore::read_hashed_reference`] and its bytes are re-hashed.
pub fn verify_native_mobile_observation(
    observation: &rgaa_core::NativeMobileObservation,
    store: &EvidenceStore,
) -> Result<(), ObscuraError> {
    observation
        .validate()
        .map_err(|error| ObscuraError::Evidence(error.to_string()))?;
    for evidence in observation.evidence_refs() {
        store.read_hashed_reference(&evidence.hashed_reference())?;
    }
    Ok(())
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

fn read_evidence_bytes(path: PathBuf) -> Result<Vec<u8>, ObscuraError> {
    let file = File::open(path)
        .map_err(|error| ObscuraError::Evidence(format!("failed to read evidence: {error}")))?;
    let size = file
        .metadata()
        .map_err(|error| ObscuraError::Evidence(format!("failed to inspect evidence: {error}")))?
        .len();
    if size > MAX_EVIDENCE_BYTES {
        return Err(ObscuraError::Evidence(
            "evidence artifact exceeds the 32 MiB read limit".into(),
        ));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(MAX_EVIDENCE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| ObscuraError::Evidence(format!("failed to read evidence: {error}")))?;
    if bytes.len() as u64 > MAX_EVIDENCE_BYTES {
        return Err(ObscuraError::Evidence(
            "evidence artifact exceeds the 32 MiB read limit".into(),
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("orca-evidence-{label}-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn read_verified_returns_written_artifact_bytes() {
        let root = temp_store("read");
        let store = EvidenceStore::new(&root);
        let expected = b"local accessibility evidence".to_vec();
        let reference = store
            .write(EvidenceArtifact::new("tree", expected.clone()))
            .unwrap();
        assert_eq!(store.read_verified(&reference).unwrap(), expected);
        let path = PathBuf::from(&reference.path);
        let artifact_id = path.file_name().unwrap().to_string_lossy();
        let compact_reference = format!("{}:{artifact_id}", reference.sha256);
        assert_eq!(
            store.read_hashed_reference(&compact_reference).unwrap(),
            b"local accessibility evidence"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn read_verified_rejects_modified_content_and_paths_outside_store() {
        let root = temp_store("reject");
        let store = EvidenceStore::new(&root);
        let reference = store
            .write(EvidenceArtifact::new("state", b"original".to_vec()))
            .unwrap();
        fs::write(&reference.path, b"modified").unwrap();
        assert!(store.read_verified(&reference).is_err());
        let outside = temp_store("outside");
        fs::write(&outside, b"original").unwrap();
        assert!(store
            .read_hashed_reference(&format!("{}:../outside", reference.sha256))
            .is_err());
        let mut outside_reference = reference;
        outside_reference.path = outside.to_string_lossy().into_owned();
        assert!(store.read_verified(&outside_reference).is_err());
        fs::remove_file(outside).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn write_repairs_a_corrupt_existing_artifact() {
        let root = temp_store("repair");
        let store = EvidenceStore::new(&root);
        let bytes = b"valid artifact".to_vec();
        let reference = store
            .write(EvidenceArtifact::new("tree", bytes.clone()))
            .unwrap();
        fs::write(&reference.path, b"corrupt").unwrap();

        let repaired = store
            .write(EvidenceArtifact::new("tree", bytes.clone()))
            .unwrap();

        assert_eq!(store.read_verified(&repaired).unwrap(), bytes);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn native_observation_evidence_must_exist_locally_and_match_its_digest() {
        let root = temp_store("native");
        let store = EvidenceStore::new(&root);
        let reference = store
            .write(EvidenceArtifact::new("tree", b"native tree".to_vec()))
            .unwrap();
        let artifact_id = PathBuf::from(&reference.path)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let mut observation = rgaa_core::NativeMobileObservation {
            schema_version: rgaa_core::NATIVE_MOBILE_OBSERVATION_SCHEMA_VERSION,
            capability: rgaa_core::NativeMobileAdapter::capability(
                rgaa_core::NativeMobilePlatform::Android,
            ),
            support: rgaa_core::NativeMobileSupport::RequiresReview,
            platform: rgaa_core::NativeMobilePlatform::Android,
            app_id: "com.example.shop".into(),
            app_version: "test".into(),
            os_version: "14".into(),
            locale: "fr-FR".into(),
            assistive_configuration: vec![],
            journey_id: "native".into(),
            journey_state: rgaa_core::NativeJourneyState::Startup,
            screens: vec![],
            events: vec![],
            evidence: vec![rgaa_core::NativeEvidenceRef {
                kind: "tree".into(),
                sha256: reference.sha256,
                artifact_id,
            }],
            requirement_ids: vec![],
            mapping_references: vec![],
            limitations: vec![],
        };
        verify_native_mobile_observation(&observation, &store).unwrap();
        observation.support = rgaa_core::NativeMobileSupport::Collected;
        observation.capability.collector = Some("fixture-real-device".into());
        observation.capability.real_device_collection = true;
        verify_native_mobile_observation(&observation, &store).unwrap();
        observation.evidence[0].sha256 = "sha256:fake".into();
        assert!(verify_native_mobile_observation(&observation, &store).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
