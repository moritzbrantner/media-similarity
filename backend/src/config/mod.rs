//! Typed settings of the service, read and validated once at startup.

use std::collections::BTreeSet;

mod env;
mod settings;
mod source_list;
mod vars;

#[cfg(test)]
mod tests;

pub use settings::{MetadataFilterProvider, Settings, SourceSettings};
pub use source_list::{parse_image_sources, parse_media_sources_file};

pub fn parse_extensions(value: &str) -> Result<BTreeSet<String>, String> {
    let extensions = value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let lower = part.to_ascii_lowercase();
            if lower.starts_with('.') {
                lower
            } else {
                format!(".{lower}")
            }
        })
        .collect::<BTreeSet<_>>();
    if extensions.is_empty() {
        Err("At least one image extension is required".to_string())
    } else {
        Ok(extensions)
    }
}
