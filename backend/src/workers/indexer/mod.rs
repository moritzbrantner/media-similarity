//! Indexing of source media: plan what changed, index it per media kind, record progress.

use std::collections::BTreeSet;
use std::sync::Arc;

use jobs_core::JobContext;

use crate::config::Settings;
use crate::domain::models::{ImagePayload, IndexResponse};
use crate::storage::MediaVectorStore;
use crate::workers::media::media::DecodedMedia;
use crate::workers::media::visual_embedding::VisualEmbeddingBackend;
use crate::workers::sources::SourceImage;
use crate::workers::workflows::{
    compile_media_workflow, default_media_workflow_library, load_media_workflow_library,
    validate_media_workflow_library, CompiledMediaWorkflow, MediaFileKind, WorkflowMode,
};

mod audio;
pub mod backfill;
mod cancel;
mod changes;
mod image;
mod ledger;
mod payload;
mod pdf;
mod plan;
mod profile;
mod recorder;
mod records;
mod run;
mod video;

pub(crate) use changes::LocalIndexChanges;

use cancel::{await_blocking_with_cancel, await_with_cancel};
use recorder::IndexRunRecorder;

/// Upper bound for the error list of one run, so a broken source cannot flood the response.
const MAX_REPORTED_ERRORS: usize = 50;

#[derive(Clone)]
pub struct ImageIndexer {
    settings: Settings,
    store: Arc<dyn MediaVectorStore>,
    embedder: Arc<dyn VisualEmbeddingBackend>,
}

impl ImageIndexer {
    pub fn new(
        settings: Settings,
        store: Arc<dyn MediaVectorStore>,
        embedder: Arc<dyn VisualEmbeddingBackend>,
    ) -> Self {
        Self {
            settings,
            store,
            embedder,
        }
    }

    pub async fn index_sources(&self) -> IndexResponse {
        self.index_missing_sources(None).await
    }

    pub async fn index_missing_sources(&self, context: Option<&JobContext>) -> IndexResponse {
        let plan = self.plan_sources().await;
        self.index_plan(plan, context).await
    }

    pub(crate) async fn index_changed_local_sources(
        &self,
        changes: &LocalIndexChanges,
        context: Option<&JobContext>,
    ) -> IndexResponse {
        let plan = self.plan_changed_local_sources(changes).await;
        self.index_plan(plan, context).await
    }

    fn workflow_settings(
        &self,
        kind: MediaFileKind,
    ) -> Result<(Settings, CompiledMediaWorkflow), String> {
        let library = load_media_workflow_library(&self.settings.processing_workflows_file)
            .ok()
            .filter(|library| validate_media_workflow_library(library).is_empty())
            .unwrap_or_else(|| default_media_workflow_library(&self.settings));
        let workflow = compile_media_workflow(kind, WorkflowMode::Index, &library)?;
        let mut settings = self.settings.clone();
        workflow.apply_to_settings(&mut settings);
        Ok((settings, workflow))
    }

    /// The visual vector, or `None` when visual embedding is switched off.
    async fn embed_media(
        &self,
        media: &DecodedMedia,
        settings: &Settings,
        recorder: &IndexRunRecorder,
    ) -> Result<Option<Vec<f32>>, String> {
        if !settings.visual_embedding_enabled {
            return Ok(None);
        }
        let embedder = self.embedder.clone();
        let frames = media.sampled_frames.clone();
        let motion_weight = settings.gif_motion_weight;
        await_blocking_with_cancel(
            move || embedder.embed_media(&frames, motion_weight),
            recorder,
        )
        .await?
        .map(Some)
    }

    /// Stores the media points of one item and records each as committed in the ledger. Called
    /// once every part is ready, so an item that fails halfway leaves no new points behind.
    async fn commit_points(
        &self,
        points: Vec<(ImagePayload, Option<Vec<f32>>)>,
        recorder: &mut IndexRunRecorder,
    ) -> Result<IndexOneOutcome, String> {
        let mut outcome = IndexOneOutcome::default();
        for (payload, vector) in points {
            recorder.check_cancelled()?;
            await_with_cancel(self.store.upsert_media(&payload, vector), recorder).await??;
            recorder.committed_point(&payload.id);
            outcome.insert(payload.id);
        }
        Ok(outcome)
    }
}

#[derive(Default)]
struct IndexOneOutcome {
    indexed: usize,
    point_ids: BTreeSet<String>,
}

impl IndexOneOutcome {
    fn insert(&mut self, point_id: String) {
        self.indexed += 1;
        self.point_ids.insert(point_id);
    }
}

fn source_file_kind(source_image: &SourceImage) -> MediaFileKind {
    if source_image.is_video() {
        return MediaFileKind::Video;
    }
    if source_image.is_audio() {
        return MediaFileKind::Audio;
    }
    if source_image.is_pdf() {
        return MediaFileKind::Pdf;
    }
    if source_image
        .filename
        .rsplit_once('.')
        .map(|(_, extension)| extension.eq_ignore_ascii_case("gif"))
        .unwrap_or(false)
    {
        MediaFileKind::AnimatedGif
    } else {
        MediaFileKind::StaticImage
    }
}
