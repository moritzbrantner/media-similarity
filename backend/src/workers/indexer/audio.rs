use super::payload::PayloadBuildOptions;
use super::recorder::IndexRunRecorder;
use super::{ImageIndexer, IndexOneOutcome};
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
            let vector = self
                .embed_media(&segment.media, &settings, recorder)
                .await?;
            self.commit_point(&payload, vector, recorder).await?;
            outcome.insert(payload.id);
        }
        Ok(outcome)
    }
}
