use std::fs;
use std::path::Path;

use uuid::Uuid;

/// Makes `source` available at `output` for the UI, as a hard link where possible.
///
/// An existing output is kept only while it still shows the source: a source that was
/// replaced by another file leaves the old link or copy behind.
pub fn expose_source_file(source: &Path, output: &Path) -> Result<(), String> {
    if shows_current_source(source, output) {
        return Ok(());
    }
    // Swapped in by rename, so a client never sees a missing or half-copied file.
    let staged = output.with_extension(format!("{}.tmp", Uuid::new_v4().simple()));
    let result = fs::hard_link(source, &staged)
        .or_else(|_| fs::copy(source, &staged).map(|_| ()))
        .and_then(|()| fs::rename(&staged, output));
    result.map_err(|error| {
        let _ = fs::remove_file(&staged);
        error.to_string()
    })
}

fn shows_current_source(source: &Path, output: &Path) -> bool {
    let (Ok(source), Ok(output)) = (fs::metadata(source), fs::metadata(output)) else {
        return false;
    };
    let not_newer = match (source.modified(), output.modified()) {
        (Ok(source), Ok(output)) => source <= output,
        _ => false,
    };
    source.len() == output.len() && not_newer
}
