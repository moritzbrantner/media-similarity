//! The indexing ledger file: what the last run was doing, so an interrupted run can resume.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::workers::sources::SourceImage;

pub(super) const INDEXING_LEDGER_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct IndexingLedger {
    pub version: u32,
    pub active_run: Option<IndexLedgerRun>,
}

impl IndexingLedger {
    pub(super) fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(content) => match serde_json::from_str::<Self>(&content) {
                Ok(mut ledger) => {
                    if ledger.version == 0 {
                        ledger.version = INDEXING_LEDGER_VERSION;
                    }
                    ledger
                }
                Err(error) => {
                    tracing::warn!(
                        path = %path.display(),
                        %error,
                        "indexing ledger is invalid; ignoring it until the next write"
                    );
                    Self::empty()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::empty(),
            Err(error) => {
                tracing::warn!(
                    path = %path.display(),
                    %error,
                    "could not read indexing ledger; ignoring it until the next write"
                );
                Self::empty()
            }
        }
    }

    pub(super) fn empty() -> Self {
        Self {
            version: INDEXING_LEDGER_VERSION,
            active_run: None,
        }
    }

    pub(super) fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                format!(
                    "Could not create indexing ledger directory {}: {error}",
                    parent.display()
                )
            })?;
        }
        let temp_path = path.with_extension(format!("{}.tmp", Uuid::new_v4().simple()));
        let json = serde_json::to_string_pretty(self).map_err(|error| error.to_string())?;
        let mut temp = fs::File::create(&temp_path)
            .map_err(|error| format!("Could not create indexing ledger temp file: {error}"))?;
        temp.write_all(json.as_bytes())
            .map_err(|error| format!("Could not write indexing ledger temp file: {error}"))?;
        temp.flush()
            .map_err(|error| format!("Could not flush indexing ledger temp file: {error}"))?;
        fs::rename(&temp_path, path)
            .map_err(|error| format!("Could not replace indexing ledger file: {error}"))
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct IndexLedgerRun {
    pub run_id: String,
    pub status: IndexLedgerRunStatus,
    pub collection: String,
    pub indexing_profile: String,
    pub started_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub totals: IndexLedgerRunTotals,
    pub sources: BTreeMap<String, IndexLedgerSource>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum IndexLedgerRunStatus {
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct IndexLedgerRunTotals {
    pub pending: usize,
    pub already_indexed: usize,
    pub indexed: usize,
    pub skipped: usize,
    pub failed: usize,
    pub pruned: usize,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct IndexLedgerSource {
    pub source_uri: String,
    pub source_item_uri: String,
    pub display_path: String,
    pub size_bytes: u64,
    pub modified_at: f64,
    pub indexing_profile: String,
    pub status: IndexLedgerSourceStatus,
    pub committed_point_ids: Vec<String>,
    pub current_part: Option<IndexLedgerSourcePart>,
    pub error: Option<String>,
    pub updated_at: DateTime<Utc>,
}

impl IndexLedgerSource {
    pub(super) fn matches_source(&self, source: &SourceImage, indexing_profile: &str) -> bool {
        self.source_item_uri == source.item_uri
            && self.size_bytes == source.size_bytes
            && (self.modified_at - source.modified_at).abs() <= 0.001
            && self.indexing_profile == indexing_profile
    }

    pub(super) fn is_incomplete(&self) -> bool {
        matches!(
            self.status,
            IndexLedgerSourceStatus::Running
                | IndexLedgerSourceStatus::Failed
                | IndexLedgerSourceStatus::Cancelled
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum IndexLedgerSourceStatus {
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct IndexLedgerSourcePart {
    pub kind: String,
    pub index: usize,
    pub total: usize,
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::{
        IndexLedgerRun, IndexLedgerRunStatus, IndexLedgerRunTotals, IndexLedgerSource,
        IndexLedgerSourceStatus, IndexingLedger,
    };
    use crate::workers::sources::SourceImage;

    #[test]
    fn missing_ledger_loads_as_empty() {
        let path = temp_path("missing.json");
        let ledger = IndexingLedger::load(&path);

        assert!(ledger.active_run.is_none());
        assert_eq!(ledger.version, 1);
    }

    #[test]
    fn invalid_ledger_is_ignored_and_replaced_on_save() {
        let path = temp_path("invalid.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{not json").unwrap();

        let mut ledger = IndexingLedger::load(&path);
        ledger.active_run = Some(run());
        ledger.save(&path).unwrap();

        let parsed = IndexingLedger::load(&path);
        assert!(parsed.active_run.is_some());
    }

    #[test]
    fn save_creates_parent_and_writes_parseable_json() {
        let path = temp_path("nested/ledger.json");
        let ledger = IndexingLedger {
            version: 1,
            active_run: Some(run()),
        };

        ledger.save(&path).unwrap();

        let parsed = IndexingLedger::load(&path);
        assert_eq!(
            parsed.active_run.unwrap().status,
            IndexLedgerRunStatus::Running
        );
    }

    #[test]
    fn incomplete_statuses_are_reported() {
        for status in [
            IndexLedgerSourceStatus::Running,
            IndexLedgerSourceStatus::Failed,
            IndexLedgerSourceStatus::Cancelled,
        ] {
            let source = source(status, Vec::new());
            assert!(source.is_incomplete());
        }

        assert!(!source(
            IndexLedgerSourceStatus::Completed,
            vec!["point".to_string()]
        )
        .is_incomplete());
    }

    #[test]
    fn source_signature_matches_current_file() {
        let image = SourceImage::test_local_image("/images/cat.jpg", 42, 100.0);
        let source = source(
            IndexLedgerSourceStatus::Completed,
            vec!["point".to_string()],
        );

        assert!(source.matches_source(&image, "profile"));
        assert!(!source.matches_source(&image, "other"));
    }

    fn run() -> IndexLedgerRun {
        IndexLedgerRun {
            run_id: "run".to_string(),
            status: IndexLedgerRunStatus::Running,
            collection: "collection".to_string(),
            indexing_profile: "profile".to_string(),
            started_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            totals: IndexLedgerRunTotals::default(),
            sources: Default::default(),
        }
    }

    fn source(
        status: IndexLedgerSourceStatus,
        committed_point_ids: Vec<String>,
    ) -> IndexLedgerSource {
        IndexLedgerSource {
            source_uri: "/images".to_string(),
            source_item_uri: "/images/cat.jpg".to_string(),
            display_path: "/images/cat.jpg".to_string(),
            size_bytes: 42,
            modified_at: 100.0,
            indexing_profile: "profile".to_string(),
            status,
            committed_point_ids,
            current_part: None,
            error: None,
            updated_at: chrono::Utc::now(),
        }
    }

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("image-sim-ledger-test-{}", uuid::Uuid::new_v4()))
            .join(name)
    }
}
