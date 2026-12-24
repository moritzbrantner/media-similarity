//! Where a cached bundle came from, and whether its files still hash to what was recorded.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use model_runtime::ModelBundle;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{load_role_bundle, ModelRole};
use crate::config::Settings;

pub const PROVENANCE_FILE_NAME: &str = "provenance.json";

/// Where a cached model bundle came from and what its files hashed to when
/// it was downloaded. Persisted as `<bundle root>/provenance.json`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelProvenance {
    pub role: String,
    pub model_id: String,
    pub revision: String,
    /// Sorted by remote `path`.
    pub files: Vec<ModelProvenanceFile>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelProvenanceFile {
    /// Remote path inside the Hugging Face repository.
    pub path: String,
    pub source_url: String,
    pub sha256: String,
    pub size_bytes: u64,
}

/// How a status call checks cached files against recorded provenance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ChecksumVerification {
    /// Hash every recorded file whose hash is not cached (may read GBs).
    Full,
    /// Never hash; report only mismatches already known from the hash cache.
    CachedOnly,
}

/// Record provenance for an already-cached role bundle: hash every cached file
/// and write `<bundle root>/provenance.json` atomically. Never downloads; an
/// uncached or invalid bundle is an error.
pub fn record_model_provenance(
    role: ModelRole,
    settings: &Settings,
) -> Result<ModelProvenance, String> {
    let bundle = load_role_bundle(role, settings)?;
    let mut files = Vec::with_capacity(bundle.manifest.files.len());
    for (remote_path, file) in &bundle.manifest.files {
        let local_path = bundle.root.join(&file.local_path);
        let (sha256, size_bytes) = hash_file(&local_path)?;
        files.push(ModelProvenanceFile {
            path: remote_path.clone(),
            source_url: huggingface_source_url(
                &bundle.manifest.repo_id,
                &bundle.manifest.revision,
                remote_path,
            ),
            sha256,
            size_bytes,
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let provenance = ModelProvenance {
        role: role.as_str().to_string(),
        model_id: bundle.manifest.repo_id.clone(),
        revision: bundle.manifest.revision.clone(),
        files,
    };
    write_provenance(&bundle.root, &provenance)?;
    Ok(provenance)
}

/// Read the recorded provenance for a cached bundle and compare it with the
/// cached files. Returns the provenance plus a detail note for problems.
pub(super) fn bundle_provenance(
    bundle: &ModelBundle,
    verification: ChecksumVerification,
) -> (Option<ModelProvenance>, Option<String>) {
    let provenance = match read_provenance(&bundle.root) {
        Ok(Some(provenance)) => provenance,
        Ok(None) => return (None, None),
        Err(error) => return (None, Some(format!("provenance unavailable: {error}"))),
    };
    let mut mismatched = Vec::new();
    for file in &provenance.files {
        let Some(local_path) = bundle.file_path(&file.path) else {
            mismatched.push(format!("`{}` (not in bundle manifest)", file.path));
            continue;
        };
        let checked = match verification {
            ChecksumVerification::Full => cached_file_sha256(&local_path).map(Some),
            ChecksumVerification::CachedOnly => {
                file_stamp(&local_path).map(|stamp| lookup_cached_sha256(&local_path, &stamp))
            }
        };
        match checked {
            Ok(Some(sha256)) if sha256 == file.sha256 => {}
            Ok(None) => {}
            Ok(Some(_)) => mismatched.push(format!("`{}`", file.path)),
            Err(error) => mismatched.push(format!("`{}` ({error})", file.path)),
        }
    }
    let note = (!mismatched.is_empty()).then(|| {
        format!(
            "checksum mismatch against recorded provenance for cached file(s) {}; re-download the bundle",
            mismatched.join(", ")
        )
    });
    (Some(provenance), note)
}

fn huggingface_source_url(repo_id: &str, revision: &str, remote_path: &str) -> String {
    format!("https://huggingface.co/{repo_id}/resolve/{revision}/{remote_path}")
}

fn write_provenance(bundle_root: &Path, provenance: &ModelProvenance) -> Result<(), String> {
    let target = bundle_root.join(PROVENANCE_FILE_NAME);
    let encoded = serde_json::to_vec_pretty(provenance)
        .map_err(|error| format!("failed to encode model provenance: {error}"))?;
    let nonce = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let temp = bundle_root.join(format!(
        ".{PROVENANCE_FILE_NAME}.{}.{nonce}.tmp",
        std::process::id()
    ));
    let write = || -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(&encoded)?;
        file.sync_all()?;
        // Replaces an existing provenance.json on every platform: `rename` is
        // rename(2) on Unix and a replacing SetFileInformationByHandle /
        // MoveFileExW(MOVEFILE_REPLACE_EXISTING) on Windows.
        std::fs::rename(&temp, &target)
    };
    write().map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        format!("failed to write {}: {error}", target.display())
    })
}

/// Read a recorded provenance file. `Ok(None)` when none was recorded.
fn read_provenance(bundle_root: &Path) -> Result<Option<ModelProvenance>, String> {
    let path = bundle_root.join(PROVENANCE_FILE_NAME);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| format!("{} is not valid provenance: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("failed to read {}: {error}", path.display())),
    }
}

/// SHA-256 for status verification. Large bundles are re-hashed only when the
/// file's size, mtime, inode or ctime changed since the last status call.
fn cached_file_sha256(path: &Path) -> Result<String, String> {
    let stamp = file_stamp(path)?;
    if let Some(sha256) = lookup_cached_sha256(path, &stamp) {
        return Ok(sha256);
    }
    let in_flight = hash_in_flight_lock(path);
    let _guard = in_flight
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // Another caller may have hashed the file while this one waited.
    let stamp = file_stamp(path)?;
    if let Some(sha256) = lookup_cached_sha256(path, &stamp) {
        return Ok(sha256);
    }
    let (sha256, _) = hash_file(path)?;
    let settled = stamp
        .modified
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age >= HASH_CACHE_SETTLE);
    if let Ok(mut cache) = hash_cache().lock() {
        if settled {
            cache.insert(path.to_path_buf(), (stamp, sha256.clone()));
        } else {
            cache.remove(path);
        }
    }
    Ok(sha256)
}

/// Streaming SHA-256 of a file, returning (lowercase hex, byte count).
fn hash_file(path: &Path) -> Result<(String, u64), String> {
    let file = std::fs::File::open(path)
        .map_err(|error| format!("failed to open {}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut reader = BufReader::with_capacity(1 << 20, file);
    let mut size = 0;
    loop {
        let chunk = reader
            .fill_buf()
            .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
        if chunk.is_empty() {
            break;
        }
        hasher.update(chunk);
        let count = chunk.len();
        size += count as u64;
        reader.consume(count);
    }
    let hex = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok((hex, size))
}

/// Identity of a file's on-disk state for the status hash cache.
#[derive(Clone, PartialEq, Eq)]
struct FileStamp {
    size: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    inode: (u64, u64, i64, i64),
}

impl FileStamp {
    fn of(metadata: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            inode: (
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            ),
        }
    }
}

/// A file modified this recently may still change within the same timestamp
/// tick, so its hash is not cached (same idea as git's "racy clean" check).
const HASH_CACHE_SETTLE: Duration = Duration::from_secs(2);

fn hash_cache() -> &'static Mutex<HashMap<PathBuf, (FileStamp, String)>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (FileStamp, String)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// One lock per file path so concurrent cold status calls hash a file once:
/// later callers wait for the first and then read its cached result.
fn hash_in_flight_lock(path: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let locks = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut locks = locks
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    locks.entry(path.to_path_buf()).or_default().clone()
}

fn file_stamp(path: &Path) -> Result<FileStamp, String> {
    std::fs::metadata(path)
        .map(|metadata| FileStamp::of(&metadata))
        .map_err(|error| format!("failed to stat {}: {error}", path.display()))
}

/// Cached SHA-256 for `path` if its stamp is unchanged since it was hashed.
fn lookup_cached_sha256(path: &Path, stamp: &FileStamp) -> Option<String> {
    let cache = hash_cache().lock().ok()?;
    cache
        .get(path)
        .filter(|(cached_stamp, _)| cached_stamp == stamp)
        .map(|(_, sha256)| sha256.clone())
}

#[cfg(test)]
mod tests {
    #[test]
    fn streaming_file_hash_matches_one_shot_across_buffer_boundaries() {
        use sha2::{Digest, Sha256};

        let path = std::env::temp_dir().join(format!("streaming-hash-{}", uuid::Uuid::new_v4()));
        for size in [0, 3, (1 << 20) + 17] {
            let bytes: Vec<u8> = (0..size).map(|index| (index % 251) as u8).collect();
            std::fs::write(&path, &bytes).unwrap();
            let expected: String = Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            assert_eq!(super::hash_file(&path).unwrap(), (expected, size as u64));
        }
        std::fs::remove_file(path).unwrap();
    }
}
