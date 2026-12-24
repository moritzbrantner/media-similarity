//! The checked-in corpus description and the rules it has to follow.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize)]
pub(super) struct Manifest {
    pub(super) version: u32,
    pub(super) name: String,
    pub(super) description: String,
    pub(super) default_output_dir: String,
    pub(super) assets: Vec<Asset>,
    pub(super) searches: Vec<SearchCase>,
}

#[derive(Clone, Deserialize)]
pub(super) struct Asset {
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) role: String,
    pub(super) filename: String,
    pub(super) title: String,
    pub(super) identity: String,
    pub(super) download_url: Option<String>,
    pub(super) page_url: Option<String>,
    pub(super) license: Option<String>,
    pub(super) attribution: Option<String>,
    pub(super) copy_of: Option<String>,
    pub(super) derivation: Option<Derivation>,
    pub(super) expected_top_match: Option<String>,
    pub(super) expected_top_k: Option<Vec<String>>,
    pub(super) expected_non_matches: Option<Vec<String>>,
    pub(super) expected_ocr_terms: Option<Vec<String>>,
    pub(super) expected_transcript_terms: Option<Vec<String>>,
    pub(super) capability: Option<String>,
}

#[derive(Clone, Deserialize)]
pub(super) struct Derivation {
    #[serde(rename = "type")]
    pub(super) kind: String,
    pub(super) text: Option<String>,
    pub(super) position: Option<String>,
    pub(super) start_seconds: Option<f64>,
    pub(super) duration_seconds: Option<f64>,
    pub(super) volume: Option<f32>,
    pub(super) scale_width: Option<u32>,
    pub(super) comment: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct SearchCase {
    pub(super) id: String,
    pub(super) query_asset: String,
    pub(super) expected_identity: String,
    pub(super) expected_top_match: String,
    pub(super) expected_top_k: Vec<String>,
    pub(super) expected_non_matches: Vec<String>,
    #[serde(default)]
    pub(super) expected_ocr_terms: Vec<String>,
    #[serde(default)]
    pub(super) expected_transcript_terms: Vec<String>,
    pub(super) capability: String,
}

pub(super) fn load_manifest(path: &Path) -> Result<Manifest, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|error| format!("failed to parse {}: {error}", path.display()))
}

pub(super) fn validate_manifest(manifest: &Manifest) -> Result<(), String> {
    if manifest.version != 1 {
        return Err(format!(
            "unsupported quality corpus version {}",
            manifest.version
        ));
    }
    require_field("name", &manifest.name)?;
    require_field("description", &manifest.description)?;
    let mut ids = BTreeSet::new();
    let mut source_ids = BTreeSet::new();
    let mut source_kinds = BTreeSet::new();
    let mut assets_by_id = BTreeMap::new();
    for asset in &manifest.assets {
        require_field("asset id", &asset.id)?;
        require_field("asset kind", &asset.kind)?;
        require_field("asset role", &asset.role)?;
        require_field("asset filename", &asset.filename)?;
        require_field("asset title", &asset.title)?;
        require_field("asset identity", &asset.identity)?;
        if !ids.insert(asset.id.as_str()) {
            return Err(format!("duplicate asset id `{}`", asset.id));
        }
        assets_by_id.insert(asset.id.as_str(), asset);
        if !valid_asset_kind(&asset.kind) {
            return Err(format!(
                "asset `{}` has unsupported kind `{}`",
                asset.id, asset.kind
            ));
        }
        if !filename_matches_kind(&asset.filename, &asset.kind) {
            return Err(format!(
                "asset `{}` filename `{}` does not match kind `{}`",
                asset.id, asset.filename, asset.kind
            ));
        }
        if Path::new(&asset.filename).is_absolute() || asset.filename.contains("..") {
            return Err(format!(
                "asset `{}` filename must stay inside the output dir",
                asset.id
            ));
        }
        match asset.role.as_str() {
            "source" => {
                source_ids.insert(asset.id.as_str());
                source_kinds.insert(asset.kind.as_str());
                require_https("download_url", asset.download_url.as_deref(), &asset.id)?;
                require_https("page_url", asset.page_url.as_deref(), &asset.id)?;
                require_field("license", asset.license.as_deref().unwrap_or_default())?;
                require_field(
                    "attribution",
                    asset.attribution.as_deref().unwrap_or_default(),
                )?;
                if asset.derivation.is_some() {
                    return Err(format!(
                        "source asset `{}` must not have derivation",
                        asset.id
                    ));
                }
            }
            "query" => {
                let copy_of = asset
                    .copy_of
                    .as_deref()
                    .ok_or_else(|| format!("query asset `{}` needs copy_of", asset.id))?;
                require_field("copy_of", copy_of)?;
                let derivation = asset
                    .derivation
                    .as_ref()
                    .ok_or_else(|| format!("query asset `{}` needs derivation", asset.id))?;
                validate_derivation(asset, derivation)?;
                require_field(
                    "expected_top_match",
                    asset.expected_top_match.as_deref().unwrap_or_default(),
                )?;
                if asset.expected_top_k.as_ref().is_none_or(Vec::is_empty) {
                    return Err(format!("query asset `{}` needs expected_top_k", asset.id));
                }
                if asset
                    .expected_non_matches
                    .as_ref()
                    .is_none_or(Vec::is_empty)
                {
                    return Err(format!(
                        "query asset `{}` needs expected_non_matches",
                        asset.id
                    ));
                }
                require_field(
                    "capability",
                    asset.capability.as_deref().unwrap_or_default(),
                )?;
            }
            other => {
                return Err(format!(
                    "asset `{}` has unsupported role `{other}`",
                    asset.id
                ))
            }
        }
        validate_expected_terms(
            asset,
            "expected_ocr_terms",
            asset.expected_ocr_terms.as_deref(),
        )?;
        validate_expected_terms(
            asset,
            "expected_transcript_terms",
            asset.expected_transcript_terms.as_deref(),
        )?;
    }
    for required_kind in ["static_image", "animated_gif", "audio", "video", "pdf"] {
        if !source_kinds.contains(required_kind) {
            return Err(format!("missing `{required_kind}` source asset"));
        }
    }
    for asset in &manifest.assets {
        if let Some(copy_of) = asset.copy_of.as_deref() {
            let Some(source) = assets_by_id.get(copy_of) else {
                return Err(format!(
                    "asset `{}` copies unknown source `{copy_of}`",
                    asset.id
                ));
            };
            if !source_ids.contains(copy_of) {
                return Err(format!(
                    "asset `{}` copies non-source asset `{copy_of}`",
                    asset.id
                ));
            }
            if source.kind != asset.kind {
                return Err(format!(
                    "asset `{}` kind `{}` does not match copied source `{copy_of}` kind `{}`",
                    asset.id, asset.kind, source.kind
                ));
            }
        }
        for id in asset
            .expected_top_match
            .iter()
            .chain(asset.expected_top_k.iter().flatten())
            .chain(asset.expected_non_matches.iter().flatten())
        {
            if !ids.contains(id.as_str()) {
                return Err(format!(
                    "asset `{}` references missing asset `{id}`",
                    asset.id
                ));
            }
        }
    }
    for search in &manifest.searches {
        require_field("search id", &search.id)?;
        require_field("search capability", &search.capability)?;
        require_field("search expected identity", &search.expected_identity)?;
        require_field("search expected top match", &search.expected_top_match)?;
        let query = assets_by_id
            .get(search.query_asset.as_str())
            .ok_or_else(|| format!("search `{}` references missing query", search.id))?;
        if query.role != "query" {
            return Err(format!(
                "search `{}` query_asset `{}` is not a query asset",
                search.id, search.query_asset
            ));
        }
        if query.identity != search.expected_identity {
            return Err(format!(
                "search `{}` expected identity `{}` does not match query asset identity `{}`",
                search.id, search.expected_identity, query.identity
            ));
        }
        if search.expected_top_k.is_empty() || search.expected_non_matches.is_empty() {
            return Err(format!(
                "search `{}` needs expected_top_k and expected_non_matches",
                search.id
            ));
        }
        for id in search
            .expected_top_k
            .iter()
            .chain(&search.expected_non_matches)
            .chain(std::iter::once(&search.expected_top_match))
        {
            if !ids.contains(id.as_str()) {
                return Err(format!(
                    "search `{}` references missing asset `{id}`",
                    search.id
                ));
            }
        }
    }
    Ok(())
}

fn validate_expected_terms(
    asset: &Asset,
    field: &str,
    terms: Option<&[String]>,
) -> Result<(), String> {
    let Some(terms) = terms else {
        return Ok(());
    };
    if terms.is_empty() {
        return Err(format!("asset `{}` {field} must not be empty", asset.id));
    }
    if let Some(term) = terms.iter().find(|term| term.trim().is_empty()) {
        return Err(format!(
            "asset `{}` {field} contains empty term `{term}`",
            asset.id
        ));
    }
    Ok(())
}

fn validate_derivation(asset: &Asset, derivation: &Derivation) -> Result<(), String> {
    match derivation.kind.as_str() {
        "overlay_text" => {
            if asset.kind != "static_image" {
                return Err(format!(
                    "asset `{}` overlay_text requires static_image",
                    asset.id
                ));
            }
            require_field(
                "derivation.text",
                derivation.text.as_deref().unwrap_or_default(),
            )
        }
        "gif_overlay_text" => {
            if asset.kind != "animated_gif" {
                return Err(format!(
                    "asset `{}` gif_overlay_text requires animated_gif",
                    asset.id
                ));
            }
            require_field(
                "derivation.text",
                derivation.text.as_deref().unwrap_or_default(),
            )
        }
        "audio_reencode" => {
            if asset.kind != "audio" {
                return Err(format!(
                    "asset `{}` audio_reencode requires audio",
                    asset.id
                ));
            }
            require_positive_duration(asset, derivation)
        }
        "video_reencode" => {
            if asset.kind != "video" {
                return Err(format!(
                    "asset `{}` video_reencode requires video",
                    asset.id
                ));
            }
            require_positive_duration(asset, derivation)?;
            if derivation.scale_width.is_some_and(|width| width < 16) {
                return Err(format!("asset `{}` scale_width is too small", asset.id));
            }
            Ok(())
        }
        "append_pdf_comment" => {
            if asset.kind != "pdf" {
                return Err(format!(
                    "asset `{}` append_pdf_comment requires pdf",
                    asset.id
                ));
            }
            require_field(
                "derivation.comment",
                derivation.comment.as_deref().unwrap_or_default(),
            )
        }
        other => Err(format!(
            "asset `{}` has unsupported derivation `{other}`",
            asset.id
        )),
    }
}

fn require_positive_duration(asset: &Asset, derivation: &Derivation) -> Result<(), String> {
    match derivation.duration_seconds {
        Some(value) if value.is_finite() && value > 0.0 => Ok(()),
        _ => Err(format!(
            "asset `{}` derivation needs positive duration_seconds",
            asset.id
        )),
    }
}

fn valid_asset_kind(kind: &str) -> bool {
    matches!(
        kind,
        "static_image" | "animated_gif" | "audio" | "video" | "pdf"
    )
}

fn filename_matches_kind(filename: &str, kind: &str) -> bool {
    let filename = filename.to_ascii_lowercase();
    match kind {
        "static_image" => [".jpg", ".jpeg", ".png", ".webp", ".bmp", ".tiff"]
            .iter()
            .any(|extension| filename.ends_with(extension)),
        "animated_gif" => filename.ends_with(".gif"),
        "audio" => [".ogg", ".mp3", ".wav", ".flac", ".m4a", ".aac", ".opus"]
            .iter()
            .any(|extension| filename.ends_with(extension)),
        "video" => [".mp4", ".mov", ".m4v", ".webm", ".mkv", ".avi"]
            .iter()
            .any(|extension| filename.ends_with(extension)),
        "pdf" => filename.ends_with(".pdf"),
        _ => false,
    }
}

pub(super) fn require_field(label: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        Err(format!("{label} must not be empty"))
    } else {
        Ok(())
    }
}

fn require_https(label: &str, value: Option<&str>, asset_id: &str) -> Result<(), String> {
    match value {
        Some(value) if value.starts_with("https://") => Ok(()),
        _ => Err(format!("asset `{asset_id}` needs https {label}")),
    }
}
