use crate::ObscuraError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::PathBuf;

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
}

impl EvidenceStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn write(&self, evidence: EvidenceArtifact) -> Result<EvidenceRef, ObscuraError> {
        fs::create_dir_all(&self.root).map_err(|error| {
            ObscuraError::Evidence(format!("failed to create evidence directory: {error}"))
        })?;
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
        let destination = self.root.join(format!("{digest:x}.{extension}"));
        if !destination.exists() {
            let temporary = self
                .root
                .join(format!(".{digest:x}.{}.tmp", uuid::Uuid::new_v4()));
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temporary)
                .map_err(|error| {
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
            if let Err(error) = File::open(&self.root).and_then(|directory| directory.sync_all()) {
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
    ///
    /// The reference path must resolve inside the store, and its filename must
    /// match the digest and artifact kind used by [`Self::write`].
    ///
    /// # Errors
    /// Returns [`ObscuraError::Evidence`] if the reference is malformed, points
    /// outside the store, exceeds 32 MiB, cannot be read, or the stored bytes no
    /// longer match the recorded SHA-256 digest.
    pub fn read_verified(&self, reference: &EvidenceRef) -> Result<Vec<u8>, ObscuraError> {
        let digest = reference
            .sha256
            .strip_prefix("sha256:")
            .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or_else(|| ObscuraError::Evidence("invalid SHA-256 evidence reference".into()))?;
        let extension = match reference.kind.as_str() {
            "screenshot" => "png",
            "tree" | "state" => "json",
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
        let actual = format!("{:x}", Sha256::digest(&bytes));
        if actual != digest {
            return Err(ObscuraError::Evidence(
                "evidence content does not match its SHA-256 reference".into(),
            ));
        }
        Ok(bytes)
    }

    /// Resolves and verifies a compact `sha256:<digest>:<artifact_id>` reference.
    ///
    /// # Errors
    /// Returns [`ObscuraError::Evidence`] if the reference is malformed, its
    /// artifact ID is not a filename in this store, the artifact exceeds 32 MiB,
    /// or the digest does not match the stored bytes.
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

    // Bound the read itself as well as the initial metadata check so concurrent
    // growth cannot allocate beyond the configured limit.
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

fn write_and_sync(file: &mut File, bytes: &[u8]) -> std::io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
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
            .expect("artifact is written");

        assert_eq!(
            store.read_verified(&reference).expect("digest matches"),
            expected.clone()
        );
        let artifact_id = PathBuf::from(&reference.path)
            .file_name()
            .expect("artifact has a filename")
            .to_string_lossy()
            .into_owned();
        let compact_reference = format!("{}:{artifact_id}", reference.sha256);
        assert_eq!(
            store
                .read_hashed_reference(&compact_reference)
                .expect("compact reference resolves"),
            expected
        );
        fs::remove_dir_all(root).expect("temporary store is removed");
    }

    #[test]
    fn read_verified_rejects_modified_content_and_paths_outside_store() {
        let root = temp_store("reject");
        let store = EvidenceStore::new(&root);
        let reference = store
            .write(EvidenceArtifact::new("state", b"original".to_vec()))
            .expect("artifact is written");
        fs::write(&reference.path, b"modified").expect("artifact is modified for the test");
        assert!(store.read_verified(&reference).is_err());

        let outside = temp_store("outside");
        fs::write(&outside, b"original").expect("outside file is created");
        assert!(store
            .read_hashed_reference(&format!("{}:../outside", reference.sha256))
            .is_err());
        let mut outside_reference = reference;
        outside_reference.path = outside.to_string_lossy().into_owned();
        assert!(store.read_verified(&outside_reference).is_err());

        fs::remove_file(outside).expect("outside file is removed");
        fs::remove_dir_all(root).expect("temporary store is removed");
    }
}
