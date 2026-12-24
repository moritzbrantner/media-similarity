//! Assigning registered voices to the speech segments of an analysis.

use crate::config::Settings;
use crate::domain::models::{AudioAnalysis, AudioRecognizedVoice};
use crate::workers::media::voice::{VoiceRegistry, VoiceRegistryMatch};

pub(super) fn attach_voice_registry(
    analysis: &mut AudioAnalysis,
    samples: &[f32],
    sample_rate: u32,
    settings: &Settings,
) -> Result<(), String> {
    if samples.is_empty() || analysis.audio_segments.is_empty() {
        return Ok(());
    }

    let mut registry = VoiceRegistry::load(settings)?;
    let mut by_voice = std::collections::BTreeMap::<String, AudioRecognizedVoiceAccumulator>::new();
    for segment in analysis
        .audio_segments
        .iter_mut()
        .filter(|segment| segment.kind == "speech")
    {
        let start = (segment.start_seconds * sample_rate as f64).round() as usize;
        let end = (segment.end_seconds * sample_rate as f64).round() as usize;
        if end <= start
            || end.min(samples.len()) - start.min(samples.len()) < sample_rate as usize / 4
        {
            continue;
        }
        let VoiceRegistryMatch {
            id,
            label,
            score,
            confidence: _,
        } = registry.recognize_or_enroll(
            &samples[start.min(samples.len())..end.min(samples.len())],
            sample_rate,
        )?;
        segment.speaker_id = Some(id.clone());
        segment.speaker_label = Some(label.clone());
        let entry = by_voice
            .entry(id.clone())
            .or_insert_with(|| AudioRecognizedVoiceAccumulator {
                id,
                label,
                segment_count: 0,
                total_seconds: 0.0,
                score_sum: 0.0,
            });
        entry.segment_count += 1;
        entry.total_seconds += segment.end_seconds - segment.start_seconds;
        entry.score_sum += score;
    }
    registry.save_if_changed()?;
    analysis.recognized_voices = by_voice
        .into_values()
        .map(|value| AudioRecognizedVoice {
            id: value.id,
            label: value.label,
            segment_count: value.segment_count,
            total_seconds: (value.total_seconds * 1000.0).round() / 1000.0,
            confidence: if value.segment_count == 0 {
                0.0
            } else {
                (value.score_sum / value.segment_count as f32).clamp(0.0, 1.0)
            },
        })
        .collect();
    Ok(())
}

#[derive(Debug)]
struct AudioRecognizedVoiceAccumulator {
    id: String,
    label: String,
    segment_count: u32,
    total_seconds: f64,
    score_sum: f32,
}
