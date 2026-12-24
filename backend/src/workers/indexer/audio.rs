use super::cancel::await_with_cancel;
use super::payload::PayloadBuildOptions;
use super::recorder::IndexRunRecorder;
use super::{embed_media_with_cancel, ImageIndexer, IndexOneOutcome};
use crate::workers::media::audio::decode_source_audio_segments_cancellable;
use crate::workers::media::faces::FaceAnalysis;
use crate::workers::sources::SourceImage;
use crate::workers::workflows::MediaFileKind;

impl ImageIndexer {
    pub(super) async fn index_audio(
        &self,
        source_image: &SourceImage,
        recorder: &mut IndexRunRecorder,
    ) -> Result<IndexOneOutcome, String> {
        let (settings, _workflow) = self.workflow_settings(MediaFileKind::Audio)?;
        recorder.check_cancelled()?;
        let segments = source_image
            .with_local_media_path(&settings, |path| {
                decode_source_audio_segments_cancellable(
                    path,
                    &source_image.id_base,
                    &settings,
                    || recorder.is_cancelled(),
                )
            })
            .await?;
        let mut outcome = IndexOneOutcome::default();
        let total = segments.len();
        for (index, segment) in segments.iter().enumerate() {
            recorder.current_part("audio_segment", index, total);
            recorder.check_cancelled()?;
            let face_analysis = FaceAnalysis::default();
            let payload = self.build_payload(
                source_image,
                &segment.media,
                &settings,
                PayloadBuildOptions::new(&face_analysis).with_audio_segment(segment),
            )?;
            let vector = embed_media_with_cancel(
                self.embedder.clone(),
                segment.media.sampled_frames.clone(),
                settings.gif_motion_weight,
                recorder,
            )
            .await?;
            recorder.check_cancelled()?;
            let point_id = payload.id.clone();
            await_with_cancel(self.store.upsert_media(&payload, vector), recorder).await??;
            recorder.committed_point(&point_id);
            outcome.insert(point_id);
        }
        Ok(outcome)
    }
}
