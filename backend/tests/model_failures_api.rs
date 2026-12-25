//! A model that fails must be reported, must leave nothing stored and must be tried again. A stage
//! that is switched off is not a failure.

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use image::RgbImage;
use reqwest::StatusCode;
use serde_json::{json, Value};

use image_similarity_service::config::{parse_extensions, Settings};
use image_similarity_service::domain::models::EvidenceStatus;
use image_similarity_service::workers::media::visual_embedding::{
    LegacyColorEmbedder, VisualEmbeddingBackend,
};

mod support;

use support::harness::TestApp;
use support::media_fixtures::{
    has_tool, write_pattern_image, write_test_pdf, write_two_scene_video, write_voice_like_audio,
};

const FAILURE: &str = "visual embedding with `test-model` failed: out of memory";

/// Works except for the calls whose number is in `failing`.
struct FlakyEmbedder {
    colors: LegacyColorEmbedder,
    calls: AtomicUsize,
    failing: std::ops::Range<usize>,
}

impl VisualEmbeddingBackend for FlakyEmbedder {
    fn model_name(&self) -> &str {
        "test-model"
    }

    fn vector_size(&self) -> usize {
        self.colors.vector_size()
    }

    fn embed_image(&self, image: &RgbImage) -> Result<Vec<f32>, String> {
        if self
            .failing
            .contains(&self.calls.fetch_add(1, Ordering::SeqCst))
        {
            return Err(FAILURE.to_string());
        }
        self.colors.embed_image(image)
    }
}

async fn app(failing: std::ops::Range<usize>, configure: impl FnOnce(&mut Settings)) -> TestApp {
    TestApp::with_embedder(
        |settings| {
            let root = settings.source_image_dir.parent().unwrap().to_path_buf();
            settings.indexing_ledger_file = root.join("ledger.json");
            settings.processing_workflows_file = root.join("workflows.json");
            settings.face_analysis_enabled = false;
            configure(settings);
        },
        |settings| {
            Arc::new(FlakyEmbedder {
                colors: LegacyColorEmbedder::new(
                    "test-colors",
                    settings.visual_embedding_vector_size,
                ),
                calls: AtomicUsize::new(0),
                failing,
            })
        },
    )
    .await
}

fn write_two_images(app: &TestApp) {
    write_pattern_image(&app.source_path("a.png"), 48, 48, [220, 30, 30], [0; 3]);
    write_pattern_image(&app.source_path("b.png"), 48, 48, [30, 30, 220], [0; 3]);
}

#[tokio::test]
async fn a_failed_visual_embedding_fails_only_its_item_and_is_retried() {
    let app = app(0..1, |_| {}).await;
    write_two_images(&app);

    let job = app.post_json("/api/jobs/index", json!({})).await;
    let job_id = job["spec"]["id"].as_str().unwrap();
    let job = app
        .wait_for_job_status(job_id, &["Failed", "Succeeded"])
        .await;

    assert_eq!(job["status"], "Failed");
    assert_eq!(job["metadata"]["failed"], "1");
    assert_eq!(job["metadata"]["indexed"], "1");
    assert!(
        job["logs"].as_array().unwrap().iter().any(|log| {
            let message = log["message"].as_str().unwrap();
            message.contains("a.png") && message.contains(FAILURE)
        }),
        "{job}"
    );
    let stored = app.stored_media_payloads();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].filename, "b.png");
    let ledger: Value =
        serde_json::from_slice(&fs::read(&app.state.settings.indexing_ledger_file).unwrap())
            .unwrap();
    assert!(ledger.to_string().contains(FAILURE), "{ledger}");

    let retry = app.index().await;

    assert_eq!((retry.indexed, retry.already_indexed), (1, 1));
    assert_eq!(retry.failed, 0, "{:?}", retry.errors);
    assert_eq!(app.stored_media_payloads().len(), 2);
}

#[tokio::test]
async fn an_item_whose_later_part_fails_stores_none_of_its_parts() {
    if !has_tool("pdftoppm") {
        return;
    }
    let app = app(1..2, |_| {}).await;
    write_test_pdf(&app.source_path("two.pdf"), &["first page", "second page"]);

    let failed = app.index().await;

    assert_eq!((failed.indexed, failed.failed), (0, 1));
    assert!(failed.errors[0].contains(FAILURE), "{:?}", failed.errors);
    assert!(app.stored_media_payloads().is_empty());

    let retry = app.index().await;

    assert_eq!((retry.indexed, retry.failed), (3, 0), "{:?}", retry.errors);
}

#[tokio::test]
async fn a_failed_query_embedding_is_an_error_instead_of_a_result_list() {
    let app = app(2..3, |_| {}).await;
    write_two_images(&app);
    assert_eq!(app.index().await.indexed, 2);
    let query = fs::read(app.source_path("a.png")).unwrap();

    let failed = app
        .raw_search_upload("a.png", "image/png", query.clone(), None)
        .await;

    assert_eq!(failed.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body: Value = failed.json().await.unwrap();
    assert_eq!(body["detail"], FAILURE);
    let found = app.search_upload("a.png", "image/png", query, None).await;
    assert_eq!(found.results[0].image.filename, "a.png");
    assert_eq!(
        found.query_visual_embedding_model.as_deref(),
        Some("test-model")
    );
}

#[tokio::test]
async fn switched_off_visual_embedding_is_reported_and_can_be_switched_on_later() {
    let app = app(0..0, |settings| settings.visual_embedding_enabled = false).await;
    write_two_images(&app);

    let indexed = app.index().await;

    assert_eq!((indexed.indexed, indexed.failed), (2, 0));
    assert!(app
        .stored_media_payloads()
        .iter()
        .all(|payload| payload.visual_embedding_model.is_none()));
    let query = fs::read(app.source_path("a.png")).unwrap();
    let search = app
        .raw_search_upload("a.png", "image/png", query.clone(), None)
        .await;
    assert_eq!(search.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body: Value = search.json().await.unwrap();
    assert!(
        body["detail"]
            .as_str()
            .unwrap()
            .starts_with("visual embedding is switched off"),
        "{body}"
    );
    let text = app
        .search_text_with_params(vec![("ocr_text", "anything".to_string())])
        .await;
    assert!(text.results.is_empty());

    set_indexing_option(&app, "visual_embedding_enabled", true).await;
    assert_eq!(app.index().await.indexed, 2);

    let found = app.search_upload("a.png", "image/png", query, None).await;
    assert_eq!(found.results[0].image.filename, "a.png");
}

#[tokio::test]
async fn missing_face_models_fail_the_item_until_face_analysis_is_switched_off() {
    let app = app(0..0, |settings| {
        let root = settings.source_image_dir.parent().unwrap().to_path_buf();
        settings.face_analysis_enabled = true;
        settings.face_detection_model_path = root.join("missing-detector.onnx");
        settings.face_embedding_model_path = root.join("missing-embedder.onnx");
    })
    .await;
    write_two_images(&app);

    for _ in 0..2 {
        let failed = app.index().await;

        assert_eq!((failed.indexed, failed.failed), (0, 2));
        assert!(
            failed.errors.iter().all(|error| {
                error.contains("face detection with `")
                    && error.contains("the model is not available")
            }),
            "{:?}",
            failed.errors
        );
        assert!(app.stored_media_payloads().is_empty());
    }

    set_indexing_option(&app, "face_analysis_enabled", false).await;
    let switched_off = app.index().await;

    assert_eq!((switched_off.indexed, switched_off.failed), (2, 0));
}

#[cfg(unix)]
#[tokio::test]
async fn failed_text_recognition_fails_the_item_and_is_retried() {
    let app = app(0..0, |settings| {
        settings.ocr_enabled = true;
        settings.ocr_command = ocr_command(settings).to_string_lossy().to_string();
    })
    .await;
    write_pattern_image(&app.source_path("a.png"), 48, 48, [220, 30, 30], [0; 3]);

    let missing = app.index().await;
    install_ocr_command(&app, "echo 'no language data' >&2; exit 1");
    let broken = app.index().await;

    assert_eq!((missing.indexed, missing.failed), (0, 1));
    assert!(
        missing.errors[0].contains("text recognition with `")
            && missing.errors[0].contains("the command is unavailable"),
        "{:?}",
        missing.errors
    );
    assert_eq!((broken.indexed, broken.failed), (0, 1));
    assert!(
        broken.errors[0].contains("no language data"),
        "{:?}",
        broken.errors
    );
    assert!(app.stored_media_payloads().is_empty());

    install_ocr_command(&app, "echo 'total due'");
    let repaired = app.index().await;

    assert_eq!((repaired.indexed, repaired.failed), (1, 0));
    assert_eq!(app.stored_media_payloads()[0].ocr_text, "total due");
}

#[cfg(unix)]
#[tokio::test]
async fn an_image_without_text_is_an_ordinary_result() {
    let app = app(0..0, |settings| {
        settings.ocr_enabled = true;
        settings.ocr_command = ocr_command(settings).to_string_lossy().to_string();
    })
    .await;
    install_ocr_command(&app, "exit 0");
    write_pattern_image(&app.source_path("a.png"), 48, 48, [220, 30, 30], [0; 3]);

    let indexed = app.index().await;
    let again = app.index().await;

    assert_eq!((indexed.indexed, indexed.failed), (1, 0));
    assert_eq!((again.indexed, again.already_indexed), (0, 1));
    assert!(app.stored_media_payloads()[0].ocr_text.is_empty());
}

#[tokio::test]
async fn failed_text_recognition_in_a_video_fails_the_item() {
    if !has_tool("ffmpeg") {
        return;
    }
    let app = app(0..0, |settings| {
        settings.ocr_enabled = true;
        settings.ocr_command = ocr_command(settings).to_string_lossy().to_string();
        settings.image_extensions.insert(".mp4".to_string());
    })
    .await;
    write_two_scene_video(&app.source_path("clip.mp4"));

    let failed = app.index().await;

    assert_eq!((failed.indexed, failed.failed), (0, 1));
    assert!(
        failed.errors[0].contains("text recognition with `"),
        "{:?}",
        failed.errors
    );
    assert!(app.stored_media_payloads().is_empty());

    set_indexing_option(&app, "ocr_enabled", false).await;
    let switched_off = app.index().await;

    assert_eq!(switched_off.failed, 0, "{:?}", switched_off.errors);
    assert_eq!(app.stored_media_payloads()[0].media_kind, "video_scene");
}

#[tokio::test]
async fn a_missing_speech_model_fails_the_item_until_transcription_is_switched_off() {
    if !has_tool("ffmpeg") || !has_tool("ffprobe") {
        return;
    }
    let app = app(0..0, |settings| {
        let root = settings.source_image_dir.parent().unwrap().to_path_buf();
        settings.model_bundle_dir = root.join("no-models");
        settings.audio_transcription_enabled = true;
        settings.audio_extensions = parse_extensions(".wav").unwrap();
        settings.image_extensions.insert(".wav".to_string());
    })
    .await;
    write_voice_like_audio(&app.source_path("tone.wav"));
    write_pattern_image(&app.source_path("a.png"), 48, 48, [220, 30, 30], [0; 3]);

    let failed = app.index().await;
    let retried = app.index().await;

    assert_eq!((failed.indexed, failed.failed), (1, 1));
    assert_eq!((retried.already_indexed, retried.failed), (1, 1));
    for error in failed.errors.iter().chain(&retried.errors) {
        assert!(
            error.contains("audio transcription with `")
                && error.contains("the model is not available"),
            "{error}"
        );
    }
    assert_eq!(app.stored_media_payloads().len(), 1);

    set_indexing_option(&app, "audio_transcription_enabled", false).await;
    let switched_off = app.index().await;

    assert_eq!(switched_off.failed, 0, "{:?}", switched_off.errors);
    let stored = app.stored_media_payloads();
    let audio = stored
        .iter()
        .find_map(|payload| payload.audio_analysis.as_ref())
        .unwrap();
    assert_eq!(audio.speech_status, EvidenceStatus::NotRequested);
    assert!(!audio.speech_detected);
}

async fn set_indexing_option(app: &TestApp, name: &str, value: bool) {
    let config = app.get_json("/api/source-config").await;
    let mut indexing = config["indexing"].clone();
    indexing[name] = json!(value);
    app.put_json("/api/source-config", json!({ "indexing": indexing }))
        .await;
}

fn ocr_command(settings: &Settings) -> std::path::PathBuf {
    settings.source_image_dir.parent().unwrap().join("ocr.sh")
}

#[cfg(unix)]
fn install_ocr_command(app: &TestApp, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = ocr_command(&app.state.settings);
    fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}
