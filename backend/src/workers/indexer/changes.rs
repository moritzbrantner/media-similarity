use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Local paths the source watcher saw changing since the last run.
#[derive(Clone, Debug, Default)]
pub(crate) struct LocalIndexChanges {
    paths: BTreeSet<PathBuf>,
    recursive_paths: BTreeSet<PathBuf>,
    full_rescan: bool,
}

impl LocalIndexChanges {
    pub(crate) fn record(&mut self, path: PathBuf, recursive: bool) {
        if recursive {
            self.recursive_paths.insert(path.clone());
        }
        self.paths.insert(path);
    }

    pub(crate) fn require_full_rescan(&mut self) {
        self.full_rescan = true;
    }

    pub(crate) fn paths(&self) -> &BTreeSet<PathBuf> {
        &self.paths
    }

    pub(crate) fn is_recursive(&self, path: &Path) -> bool {
        self.recursive_paths.contains(path)
    }

    pub(crate) fn full_rescan(&self) -> bool {
        self.full_rescan
    }

    pub(crate) fn len(&self) -> usize {
        self.paths.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.paths.is_empty() && !self.full_rescan
    }
}
