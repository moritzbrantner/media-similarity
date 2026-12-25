//! A model that fails must be reported, must leave nothing stored and must be tried again. A stage
//! that is switched off is not a failure.

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use image::RgbImage;
use reqwest::StatusCode;
use serde_json::{json, Value};

use image_similarity_service::config::Settings;
use image_similarity_service::workers::media::visual_embedding::{
    LegacyColorEmbedder, VisualEmbeddingBackend,
};

mod support;

use support::harness::TestApp;
use support::media_fixtures::{has_tool, write_pattern_image, write_test_pdf};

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

    let config = app.get_json("/api/source-config").await;
    let mut indexing = config["indexing"].clone();
    indexing["visual_embedding_enabled"] = json!(true);
    app.put_json("/api/source-config", json!({ "indexing": indexing }))
        .await;
    assert_eq!(app.index().await.indexed, 2);

    let found = app.search_upload("a.png", "image/png", query, None).await;
    assert_eq!(found.results[0].image.filename, "a.png");
}
