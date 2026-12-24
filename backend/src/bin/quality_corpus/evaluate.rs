//! Indexes the corpus into its own collection and runs every search case against it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use image_similarity_service::api::AppState;
use image_similarity_service::config::{parse_extensions, Settings};
use image_similarity_service::domain::models::{ImagePayload, SearchResult};
use image_similarity_service::storage::StoredPoint;
use image_similarity_service::workers::indexer::ImageIndexer;
use image_similarity_service::workers::media::audio::decode_audio_segments;
use image_similarity_service::workers::media::image_io::load_media_bytes;
use image_similarity_service::workers::media::media::DecodedMedia;
use image_similarity_service::workers::media::models::{model_status, ModelRole};
use image_similarity_service::workers::media::pdf::decode_pdf;
use image_similarity_service::workers::media::video::decode_video_scenes;
use image_similarity_service::workers::search::{ImageSearchService, SearchFilters};
use uuid::Uuid;

use super::manifest::{Asset, Manifest, SearchCase};
use super::report::{
    finalize_report_metrics, regression_metrics, QualityReport, SearchEvaluation, SearchHit,
    TextTermEvaluation, ToolStatus,
};
use super::CliOptions;

pub(super) fn evaluate_corpus(
    repo_root: &Path,
    manifest: &Manifest,
    output_dir: &Path,
    options: &CliOptions,
) -> Result<QualityReport, String> {
    let run_id = Uuid::new_v4().to_string();
    let collection = options
        .collection
        .clone()
        .unwrap_or_else(|| format!("quality-{run_id}"));
    let run_dir = output_dir.join(".quality-run").join(&run_id);
    fs::create_dir_all(&run_dir)
        .map_err(|error| format!("failed to create {}: {error}", run_dir.display()))?;

    let result =
        evaluate_corpus_with_run_dir(repo_root, manifest, output_dir, &run_dir, &collection);
    match &result {
        Ok(report) if !options.keep_artifacts => {
            cleanup_qdrant_collection(&collection, report).map_err(|error| {
                format!("quality evaluation passed but cleanup failed: {error}")
            })?;
            fs::remove_dir_all(&run_dir).map_err(|error| {
                format!(
                    "quality evaluation passed but failed to remove {}: {error}",
                    run_dir.display()
                )
            })?;
        }
        _ => {}
    }
    result
}

fn evaluate_corpus_with_run_dir(
    _repo_root: &Path,
    manifest: &Manifest,
    output_dir: &Path,
    run_dir: &Path,
    collection: &str,
) -> Result<QualityReport, String> {
    let mut settings = Settings::from_env()?;
    settings.source_image_dir = output_dir.join("sources");
    settings.image_sources = vec![settings.source_image_dir.to_string_lossy().to_string()];
    settings.media_sources_file = run_dir.join("media-sources.txt");
    settings.thumbnail_dir = run_dir.join("thumbnails");
    settings.upload_dir = run_dir.join("uploads");
    settings.indexing_ledger_file = run_dir.join("indexing-ledger.json");
    settings.processing_workflows_file = run_dir.join("processing-workflows.json");
    settings.voice_registry_path = run_dir.join("recognized-voices.json");
    settings.smart_albums_file = run_dir.join("smart-albums.json");
    settings.qdrant_collection = collection.to_string();
    settings.qdrant_request_timeout_ms = settings.qdrant_request_timeout_ms.max(120_000);
    settings.default_search_limit = settings.default_search_limit.max(12);
    settings.audio_transcription_enabled = true;
    settings.ocr_enabled = true;
    settings.video_max_frames = settings.video_max_frames.or(Some(40));
    settings.image_extensions = parse_extensions(".jpg,.jpeg,.png,.webp,.bmp,.tif,.tiff,.gif")?;
    settings.audio_extensions = parse_extensions(".mp3,.wav,.flac,.m4a,.aac,.ogg,.opus")?;
    settings.pdf_extensions = parse_extensions(".pdf")?;

    fs::create_dir_all(&settings.thumbnail_dir).map_err(|error| error.to_string())?;
    fs::create_dir_all(&settings.upload_dir).map_err(|error| error.to_string())?;

    let tool_statuses = required_tool_statuses();
    let missing_tools = tool_statuses
        .iter()
        .filter(|status| !status.available)
        .map(|status| {
            format!(
                "{}: {}",
                status.name,
                status.detail.clone().unwrap_or_default()
            )
        })
        .collect::<Vec<_>>();
    if !missing_tools.is_empty() {
        return Err(format!(
            "quality evaluation requires media tools:\n{}",
            missing_tools.join("\n")
        ));
    }

    let model_statuses = vec![
        model_status(ModelRole::VisualEmbedding, &settings),
        model_status(ModelRole::FaceDetection, &settings),
        model_status(ModelRole::FaceEmbedding, &settings),
        model_status(ModelRole::AudioTranscription, &settings),
    ];
    let inactive = model_statuses
        .iter()
        .filter(|status| !status.active)
        .map(|status| {
            format!(
                "{} model `{}` is not active: {}",
                status.label,
                status.configured,
                status.detail.clone().unwrap_or_default()
            )
        })
        .collect::<Vec<_>>();
    if !inactive.is_empty() {
        return Err(format!(
            "quality evaluation requires active visual, face detection, face embedding, and audio transcription models:\n{}",
            inactive.join("\n")
        ));
    }

    let source_lookup = source_asset_lookup(manifest, output_dir)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(async {
        let state = Arc::new(AppState::new(settings.clone()));
        let indexer = ImageIndexer::new(
            settings.clone(),
            state.store.clone(),
            state.embedder.clone(),
        );
        let index_response = indexer.index_sources().await;
        if index_response.failed > 0 {
            return Err(format!(
                "quality indexing failed with {} failure(s): {:?}",
                index_response.failed, index_response.errors
            ));
        }

        let points = state.store.scroll_media_points().await?;
        assert_sources_indexed(manifest, &source_lookup, &points)?;
        let service = ImageSearchService::new(
            settings.clone(),
            state.store.clone(),
            state.embedder.clone(),
        );
        let assets_by_id = manifest
            .assets
            .iter()
            .map(|asset| (asset.id.as_str(), asset))
            .collect::<BTreeMap<_, _>>();
        let mut evaluations = Vec::new();
        for search in &manifest.searches {
            let evaluation = evaluate_search_case(
                search,
                &assets_by_id,
                output_dir,
                &settings,
                &service,
                &source_lookup,
            )
            .await;
            evaluations.push(evaluation);
        }
        let report = QualityReport {
            corpus: manifest.name.clone(),
            description: manifest.description.clone(),
            collection: settings.qdrant_collection.clone(),
            index_response: Some(index_response),
            searches: evaluations,
            regression_metrics: regression_metrics(manifest, &model_statuses, &tool_statuses, &[]),
            model_statuses,
            tool_statuses,
        };
        Ok(finalize_report_metrics(report))
    })
}

fn cleanup_qdrant_collection(collection: &str, report: &QualityReport) -> Result<(), String> {
    let settings = Settings::from_env()?;
    let client = reqwest::blocking::Client::new();
    let mut last_error = None;
    for base_url in settings
        .qdrant_url
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let url = format!(
            "{}/collections/{collection}",
            base_url.trim_end_matches('/')
        );
        match client.delete(&url).send() {
            Ok(response) if response.status().is_success() || response.status().as_u16() == 404 => {
                return Ok(());
            }
            Ok(response) => {
                last_error = Some(format!("{url}: HTTP {}", response.status()));
            }
            Err(error) => {
                last_error = Some(format!("{url}: {error}"));
            }
        }
    }
    Err(last_error.unwrap_or_else(|| {
        format!(
            "no Qdrant URL configured while cleaning collection {} from report {}",
            collection, report.collection
        )
    }))
}

fn source_asset_lookup(
    manifest: &Manifest,
    output_dir: &Path,
) -> Result<BTreeMap<String, String>, String> {
    let mut lookup = BTreeMap::new();
    for asset in manifest
        .assets
        .iter()
        .filter(|asset| asset.role == "source")
    {
        let path = output_dir.join(&asset.filename);
        let resolved = path.canonicalize().map_err(|error| {
            format!(
                "failed to resolve source asset `{}` at {}: {error}",
                asset.id,
                path.display()
            )
        })?;
        lookup.insert(resolved.to_string_lossy().to_string(), asset.id.clone());
    }
    Ok(lookup)
}

fn assert_sources_indexed(
    manifest: &Manifest,
    source_lookup: &BTreeMap<String, String>,
    points: &[StoredPoint],
) -> Result<(), String> {
    let mut indexed_source_assets = BTreeSet::new();
    for point in points {
        let Some(payload) = &point.payload else {
            continue;
        };
        let payload: ImagePayload =
            serde_json::from_value(payload.clone()).map_err(|error| error.to_string())?;
        if let Some(asset_id) = payload
            .source_item_uri
            .as_deref()
            .and_then(|uri| source_lookup.get(uri))
        {
            indexed_source_assets.insert(asset_id.clone());
        }
    }
    let missing = manifest
        .assets
        .iter()
        .filter(|asset| asset.role == "source")
        .filter(|asset| !indexed_source_assets.contains(&asset.id))
        .map(|asset| asset.id.clone())
        .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "quality indexing produced no media points for source asset(s): {}",
            missing.join(", ")
        ))
    }
}

async fn evaluate_search_case(
    search: &SearchCase,
    assets_by_id: &BTreeMap<&str, &Asset>,
    output_dir: &Path,
    settings: &Settings,
    service: &ImageSearchService,
    source_lookup: &BTreeMap<String, String>,
) -> SearchEvaluation {
    let mut evaluation = SearchEvaluation {
        id: search.id.clone(),
        capability: search.capability.clone(),
        query_asset: search.query_asset.clone(),
        expected_top_match: search.expected_top_match.clone(),
        top_match: None,
        top_k: Vec::new(),
        expected_non_match_violations: Vec::new(),
        ocr_terms: Vec::new(),
        transcript_terms: Vec::new(),
        passed: false,
        error: None,
    };
    let Some(query_asset) = assets_by_id.get(search.query_asset.as_str()) else {
        evaluation.error = Some("query asset missing from manifest".to_string());
        return evaluation;
    };
    let query_path = output_dir.join(&query_asset.filename);
    match search_query_asset(query_asset, &query_path, settings, service, source_lookup).await {
        Ok(results) => {
            evaluation.top_k = results;
            evaluation.top_match = evaluation
                .top_k
                .first()
                .and_then(|hit| hit.asset_id.clone());
            evaluation.expected_non_match_violations = expected_non_match_violations(
                &evaluation.top_k,
                &search.expected_top_match,
                &search.expected_non_matches,
            );
            evaluation.ocr_terms = evaluate_text_terms(
                &search.expected_ocr_terms,
                &search.expected_top_match,
                service,
                source_lookup,
            )
            .await;
            evaluation.transcript_terms = evaluate_text_terms(
                &search.expected_transcript_terms,
                &search.expected_top_match,
                service,
                source_lookup,
            )
            .await;
            let top_matches =
                evaluation.top_match.as_deref() == Some(search.expected_top_match.as_str());
            let text_passes = evaluation
                .ocr_terms
                .iter()
                .chain(&evaluation.transcript_terms)
                .all(|term| term.matched_expected_asset);
            evaluation.passed =
                top_matches && evaluation.expected_non_match_violations.is_empty() && text_passes;
            if !evaluation.passed && evaluation.error.is_none() {
                evaluation.error = Some(format!(
                    "expected top match `{}`, got {:?}",
                    search.expected_top_match, evaluation.top_match
                ));
            }
        }
        Err(error) => {
            evaluation.error = Some(error);
        }
    }
    evaluation
}

async fn search_query_asset(
    asset: &Asset,
    path: &Path,
    settings: &Settings,
    service: &ImageSearchService,
    source_lookup: &BTreeMap<String, String>,
) -> Result<Vec<SearchHit>, String> {
    let media = decode_query_media(asset, path, settings)?;
    let mut results = Vec::new();
    for item in &media {
        let response = service
            .search_media_filtered(item, Some(12), None, SearchFilters::default())
            .await?;
        results.extend(response.results);
    }
    Ok(search_hits(deduplicate_results(results), source_lookup))
}

fn decode_query_media(
    asset: &Asset,
    path: &Path,
    settings: &Settings,
) -> Result<Vec<DecodedMedia>, String> {
    match asset.kind.as_str() {
        "static_image" | "animated_gif" => {
            let raw = fs::read(path)
                .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
            Ok(vec![load_media_bytes(&raw, settings)?])
        }
        "audio" => decode_audio_segments(path, settings)
            .map(|segments| segments.into_iter().map(|segment| segment.media).collect()),
        "video" => decode_video_scenes(path, settings)
            .map(|scenes| scenes.into_iter().map(|scene| scene.media).collect()),
        "pdf" => {
            let pdf = decode_pdf(path, settings)?;
            let mut media = pdf
                .pages
                .into_iter()
                .map(|page| page.media)
                .collect::<Vec<_>>();
            media.push(pdf.document_media);
            Ok(media)
        }
        other => Err(format!("unsupported query media kind `{other}`")),
    }
}

fn deduplicate_results(results: Vec<SearchResult>) -> Vec<SearchResult> {
    let mut by_media_id = BTreeMap::<String, SearchResult>::new();
    for result in results {
        by_media_id
            .entry(result.image.id.clone())
            .and_modify(|existing| {
                if result.relevance_score.unwrap_or(result.vector_score)
                    > existing.relevance_score.unwrap_or(existing.vector_score)
                {
                    *existing = result.clone();
                }
            })
            .or_insert(result);
    }
    let mut deduped = by_media_id.into_values().collect::<Vec<_>>();
    deduped.sort_by(|left, right| {
        right
            .relevance_score
            .unwrap_or(right.vector_score)
            .total_cmp(&left.relevance_score.unwrap_or(left.vector_score))
    });
    deduped.truncate(12);
    deduped
}

fn search_hits(
    results: Vec<SearchResult>,
    source_lookup: &BTreeMap<String, String>,
) -> Vec<SearchHit> {
    results
        .into_iter()
        .map(|result| SearchHit {
            asset_id: result
                .image
                .source_item_uri
                .as_deref()
                .and_then(|uri| source_lookup.get(uri))
                .cloned(),
            media_id: result.image.id,
            filename: result.image.filename,
            media_kind: result.image.media_kind,
            vector_score: result.vector_score,
            relevance_score: result.relevance_score,
            hash_distance: result.hash_distance,
            near_duplicate: result.near_duplicate,
        })
        .collect()
}

async fn evaluate_text_terms(
    terms: &[String],
    expected_asset_id: &str,
    service: &ImageSearchService,
    source_lookup: &BTreeMap<String, String>,
) -> Vec<TextTermEvaluation> {
    let mut evaluations = Vec::new();
    for term in terms {
        let top_k = match service
            .search_text_filtered(Some(12), term, SearchFilters::default())
            .await
        {
            Ok(response) => search_hits(response.results, source_lookup),
            Err(_) => Vec::new(),
        };
        evaluations.push(TextTermEvaluation {
            term: term.clone(),
            matched_expected_asset: top_k
                .iter()
                .any(|hit| hit.asset_id.as_deref() == Some(expected_asset_id)),
            top_k,
        });
    }
    evaluations
}

fn expected_non_match_violations(
    hits: &[SearchHit],
    expected_top_match: &str,
    expected_non_matches: &[String],
) -> Vec<String> {
    let expected_rank = hits
        .iter()
        .position(|hit| hit.asset_id.as_deref() == Some(expected_top_match))
        .unwrap_or(usize::MAX);
    expected_non_matches
        .iter()
        .filter_map(|asset_id| {
            let rank = hits
                .iter()
                .position(|hit| hit.asset_id.as_deref() == Some(asset_id.as_str()))?;
            (rank < expected_rank).then(|| asset_id.clone())
        })
        .collect()
}

fn required_tool_statuses() -> Vec<ToolStatus> {
    [
        "ffmpeg",
        "ffprobe",
        "pdfinfo",
        "pdftoppm",
        "pdftotext",
        "tesseract",
    ]
    .into_iter()
    .map(tool_status)
    .collect()
}

fn tool_status(name: &str) -> ToolStatus {
    let output = Command::new(name).arg(tool_version_arg(name)).output();
    match output {
        Ok(output) if output.status.success() => ToolStatus {
            name: name.to_string(),
            available: true,
            detail: None,
        },
        Ok(output) => ToolStatus {
            name: name.to_string(),
            available: false,
            detail: Some(String::from_utf8_lossy(&output.stderr).trim().to_string()),
        },
        Err(error) => ToolStatus {
            name: name.to_string(),
            available: false,
            detail: Some(error.to_string()),
        },
    }
}

fn tool_version_arg(name: &str) -> &'static str {
    match name {
        "pdfinfo" | "pdftoppm" | "pdftotext" => "-v",
        "tesseract" => "--version",
        _ => "-version",
    }
}

#[cfg(test)]
mod tests {
    use super::tool_version_arg;

    #[test]
    fn uses_supported_version_flags_for_required_tools() {
        assert_eq!(tool_version_arg("ffmpeg"), "-version");
        assert_eq!(tool_version_arg("ffprobe"), "-version");
        assert_eq!(tool_version_arg("pdfinfo"), "-v");
        assert_eq!(tool_version_arg("pdftoppm"), "-v");
        assert_eq!(tool_version_arg("pdftotext"), "-v");
        assert_eq!(tool_version_arg("tesseract"), "--version");
    }
}
