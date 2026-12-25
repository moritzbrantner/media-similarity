//! Tempo and segment analysis of decoded samples, with speech as the transcription model heard it.

use std::path::Path;
use std::process::Command;

use audio_analysis_core::FrameSpec;
use audio_analysis_rhythm::{
    detect_onsets, estimate_tempo, onset_envelope, Onset, OnsetDetectorConfig, TempoEstimatorConfig,
};

use super::command::{check_cancelled, command_error, run_command_output_cancellable};
use super::speakers::attach_voice_registry;
use super::transcription::{transcribe_audio, AudioTranscript};
use super::{AUDIO_ANALYSIS_MAX_SECONDS, AUDIO_SEGMENT_MIN_SECONDS};
use crate::config::Settings;
use crate::domain::models::{AudioAnalysis, AudioSegmentGuess, AudioSpeechSegment, EvidenceStatus};

const AUDIO_ANALYSIS_SAMPLE_RATE: u32 = 16_000;

const AUDIO_SEGMENT_MAX_SECONDS: f64 = 30.0;

const AUDIO_SEGMENT_ONSET_SPLIT_SECONDS: f64 = 8.0;

pub(super) fn analyze_audio(path: &Path, settings: &Settings) -> Result<AudioAnalysis, String> {
    analyze_audio_cancellable(path, settings, &mut || false)
}

pub(super) fn analyze_audio_cancellable(
    path: &Path,
    settings: &Settings,
    is_cancelled: &mut impl FnMut() -> bool,
) -> Result<AudioAnalysis, String> {
    check_cancelled(is_cancelled)?;
    let samples =
        extract_mono_f32_samples_cancellable(path, AUDIO_ANALYSIS_SAMPLE_RATE, is_cancelled)?;
    check_cancelled(is_cancelled)?;
    // A track without a single sample has nothing to transcribe.
    let transcript = if samples.is_empty() && settings.audio_transcription_enabled {
        Some(AudioTranscript::default())
    } else {
        transcribe_audio(path, settings)?
    };
    check_cancelled(is_cancelled)?;
    let mut analysis = analyze_audio_samples(&samples, AUDIO_ANALYSIS_SAMPLE_RATE, transcript)
        .map_err(|error| error.to_string())?;
    check_cancelled(is_cancelled)?;
    attach_voice_registry(
        &mut analysis,
        &samples,
        AUDIO_ANALYSIS_SAMPLE_RATE,
        settings,
    )?;
    Ok(analysis)
}

fn extract_mono_f32_samples_cancellable(
    path: &Path,
    sample_rate: u32,
    is_cancelled: &mut impl FnMut() -> bool,
) -> Result<Vec<f32>, String> {
    let mut command = Command::new("ffmpeg");
    command
        .arg("-nostdin")
        .arg("-v")
        .arg("error")
        .arg("-i")
        .arg(path)
        .arg("-map")
        .arg("0:a:0")
        .arg("-t")
        .arg(format!("{AUDIO_ANALYSIS_MAX_SECONDS:.3}"))
        .arg("-vn")
        .arg("-ac")
        .arg("1")
        .arg("-ar")
        .arg(sample_rate.to_string())
        .arg("-f")
        .arg("f32le")
        .arg("pipe:1");
    let output = run_command_output_cancellable(&mut command, is_cancelled)?;
    if !output.status.success() {
        return Err(command_error("ffmpeg", &output.stderr));
    }
    if output.stdout.len() % std::mem::size_of::<f32>() != 0 {
        return Err("ffmpeg returned incomplete f32 audio samples".to_string());
    }
    Ok(output
        .stdout
        .as_chunks::<{ std::mem::size_of::<f32>() }>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .filter(|sample| sample.is_finite())
        .collect())
}

fn analyze_audio_samples(
    samples: &[f32],
    sample_rate: u32,
    transcript: Option<AudioTranscript>,
) -> video_analysis_core::Result<AudioAnalysis> {
    let speech_known = transcript.is_some();
    let speech_status = if speech_known {
        EvidenceStatus::Completed
    } else {
        EvidenceStatus::NotRequested
    };
    let transcript = transcript.unwrap_or_default();
    if sample_rate == 0 || samples.is_empty() {
        return Ok(AudioAnalysis {
            speech_status,
            speech_detected: false,
            speech_ratio: 0.0,
            speech_segments: Vec::new(),
            audio_segments: Vec::new(),
            recognized_voices: Vec::new(),
            transcript_text: String::new(),
            transcript_language: None,
            transcript_segments: Vec::new(),
            tempo_bpm: None,
            tempo_confidence: 0.0,
            tempo_onset_count: 0,
        });
    }

    let analyzed_seconds = samples.len() as f64 / sample_rate as f64;
    let speech_segments = speech_segments(&transcript, analyzed_seconds);
    let speech_seconds = speech_segments
        .iter()
        .map(|segment| segment.end_seconds - segment.start_seconds)
        .sum::<f64>();
    let speech_ratio = (speech_seconds / analyzed_seconds).clamp(0.0, 1.0) as f32;

    let frame_size = (sample_rate as usize / 20).max(1);
    let hop_size = (sample_rate as usize / 100).max(1);
    let frame_spec = FrameSpec::new(frame_size, hop_size)?;
    let envelope = onset_envelope(samples, sample_rate, frame_spec)?;
    let onsets = detect_onsets(
        &envelope,
        OnsetDetectorConfig {
            strength_threshold: 0.03,
            min_interval_seconds: 0.08,
        },
    )?;
    let tempo = estimate_tempo(&onsets, TempoEstimatorConfig::default())?;
    let audio_segments = guess_audio_segments(
        analyzed_seconds,
        speech_known.then_some(speech_segments.as_slice()),
        &onsets,
    );

    Ok(AudioAnalysis {
        speech_status,
        speech_detected: !transcript.text.is_empty(),
        speech_ratio,
        speech_segments,
        audio_segments,
        recognized_voices: Vec::new(),
        transcript_text: transcript.text,
        transcript_language: transcript.language,
        transcript_segments: transcript.segments,
        tempo_bpm: tempo.bpm.map(|bpm| (bpm * 10.0).round() / 10.0),
        tempo_confidence: tempo.confidence.clamp(0.0, 1.0),
        tempo_onset_count: tempo.onset_count as u32,
    })
}

/// The timed parts of the transcript, limited to the analysed length.
fn speech_segments(transcript: &AudioTranscript, analyzed_seconds: f64) -> Vec<AudioSpeechSegment> {
    transcript
        .segments
        .iter()
        .filter_map(|segment| {
            let start_seconds = segment.start_seconds?.clamp(0.0, analyzed_seconds);
            let end_seconds = segment.end_seconds?.clamp(0.0, analyzed_seconds);
            (end_seconds > start_seconds).then_some(AudioSpeechSegment {
                start_seconds,
                end_seconds,
                confidence: segment.confidence,
            })
        })
        .collect()
}

/// `speech_segments` is `None` when nobody looked for speech; the kind of sound is then unknown.
fn guess_audio_segments(
    duration_seconds: f64,
    speech_segments: Option<&[AudioSpeechSegment]>,
    onsets: &[Onset],
) -> Vec<AudioSegmentGuess> {
    let speech_known = speech_segments.is_some();
    let speech_segments = speech_segments.unwrap_or_default();
    if duration_seconds <= 0.0 || !duration_seconds.is_finite() {
        return Vec::new();
    }

    let mut boundaries = vec![0.0, duration_seconds];
    for segment in speech_segments {
        boundaries.push(segment.start_seconds.clamp(0.0, duration_seconds));
        boundaries.push(segment.end_seconds.clamp(0.0, duration_seconds));
    }

    let mut last_onset_boundary = 0.0;
    for onset in onsets {
        if onset.timestamp_seconds <= 0.0 || onset.timestamp_seconds >= duration_seconds {
            continue;
        }
        if onset.timestamp_seconds - last_onset_boundary >= AUDIO_SEGMENT_ONSET_SPLIT_SECONDS {
            boundaries.push(onset.timestamp_seconds);
            last_onset_boundary = onset.timestamp_seconds;
        }
    }

    boundaries.sort_by(f64::total_cmp);
    boundaries.dedup_by(|left, right| (*left - *right).abs() < 0.25);
    let mut expanded = Vec::new();
    for pair in boundaries.windows(2) {
        let mut start = pair[0];
        let end = pair[1];
        while end - start > AUDIO_SEGMENT_MAX_SECONDS {
            expanded.push(start);
            start += AUDIO_SEGMENT_MAX_SECONDS;
        }
        expanded.push(start);
        expanded.push(end);
    }
    expanded.sort_by(f64::total_cmp);
    expanded.dedup_by(|left, right| (*left - *right).abs() < 0.25);

    let mut segments = Vec::new();
    for pair in expanded.windows(2) {
        let start = pair[0].max(0.0);
        let end = pair[1].min(duration_seconds);
        if end - start < AUDIO_SEGMENT_MIN_SECONDS {
            continue;
        }
        let speech_overlap = speech_overlap_seconds(start, end, speech_segments);
        let onset_count = onsets
            .iter()
            .filter(|onset| onset.timestamp_seconds >= start && onset.timestamp_seconds < end)
            .count();
        if speech_overlap <= 0.0 && onset_count == 0 && !speech_segments.is_empty() {
            continue;
        }
        let kind = if speech_overlap / (end - start) >= 0.35 {
            "speech"
        } else if speech_known && onset_count > 0 {
            "music_or_sound"
        } else {
            "audio"
        };
        let confidence = if kind == "speech" {
            (speech_overlap / (end - start)).clamp(0.0, 1.0) as f32
        } else if onset_count > 0 {
            (onset_count as f32 / 6.0).clamp(0.25, 0.85)
        } else {
            0.25
        };
        segments.push(AudioSegmentGuess {
            segment_index: segments.len(),
            kind: kind.to_string(),
            start_seconds: (start * 1000.0).round() / 1000.0,
            end_seconds: (end * 1000.0).round() / 1000.0,
            confidence,
            speaker_id: None,
            speaker_label: None,
        });
    }

    if segments.is_empty() {
        segments.push(AudioSegmentGuess {
            segment_index: 0,
            kind: "audio".to_string(),
            start_seconds: 0.0,
            end_seconds: (duration_seconds * 1000.0).round() / 1000.0,
            confidence: 0.25,
            speaker_id: None,
            speaker_label: None,
        });
    }
    segments
}

fn speech_overlap_seconds(
    start_seconds: f64,
    end_seconds: f64,
    speech_segments: &[AudioSpeechSegment],
) -> f64 {
    speech_segments
        .iter()
        .map(|segment| {
            (segment.end_seconds.min(end_seconds) - segment.start_seconds.max(start_seconds))
                .max(0.0)
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::{analyze_audio_samples, AudioTranscript};
    use crate::domain::models::{AudioTranscriptSegment, EvidenceStatus};

    const SAMPLE_RATE: u32 = 2_000;

    fn loud_tone(seconds: u32) -> Vec<f32> {
        (0..SAMPLE_RATE * seconds)
            .map(|index| {
                let phase = index as f32 * 2.0 * std::f32::consts::PI * 220.0 / SAMPLE_RATE as f32;
                phase.sin() * 0.2
            })
            .collect()
    }

    #[test]
    fn a_loud_tone_is_not_reported_as_speech_while_transcription_is_switched_off() {
        let analysis = analyze_audio_samples(&loud_tone(1), SAMPLE_RATE, None).unwrap();

        assert_eq!(analysis.speech_status, EvidenceStatus::NotRequested);
        assert!(!analysis.speech_detected);
        assert!(analysis.speech_segments.is_empty());
        assert!(analysis
            .audio_segments
            .iter()
            .all(|segment| segment.kind == "audio"));
    }

    #[test]
    fn an_empty_transcript_is_a_completed_result_without_speech() {
        let transcript = Some(AudioTranscript::default());
        let analysis = analyze_audio_samples(&loud_tone(1), SAMPLE_RATE, transcript).unwrap();

        assert_eq!(analysis.speech_status, EvidenceStatus::Completed);
        assert!(!analysis.speech_detected);
        assert_eq!(analysis.speech_ratio, 0.0);
    }

    #[test]
    fn speech_spans_come_from_the_transcript() {
        let segment = |segment_index, start_seconds, end_seconds| AudioTranscriptSegment {
            segment_index,
            start_seconds,
            end_seconds,
            text: "hello".to_string(),
            confidence: None,
        };
        let transcript = AudioTranscript {
            text: "hello hello".to_string(),
            language: Some("en".to_string()),
            segments: vec![segment(0, Some(1.0), Some(3.0)), segment(1, None, None)],
        };
        let analysis = analyze_audio_samples(&loud_tone(4), SAMPLE_RATE, Some(transcript)).unwrap();

        assert!(analysis.speech_detected);
        assert_eq!(analysis.speech_ratio, 0.5);
        assert_eq!(analysis.speech_segments.len(), 1);
        assert_eq!(analysis.transcript_text, "hello hello");
        assert_eq!(analysis.transcript_segments.len(), 2);
        let speech = analysis
            .audio_segments
            .iter()
            .filter(|segment| segment.kind == "speech")
            .map(|segment| (segment.start_seconds, segment.end_seconds))
            .collect::<Vec<_>>();
        assert_eq!(speech, vec![(1.0, 3.0)]);
    }

    #[test]
    fn audio_analysis_estimates_click_track_tempo() {
        let sample_rate = 2_000;
        let seconds = 5;
        let bpm = 120.0;
        let interval = (sample_rate as f32 * 60.0 / bpm) as usize;
        let mut samples = vec![0.0; sample_rate as usize * seconds];
        for start in (0..samples.len()).step_by(interval) {
            for sample in samples.iter_mut().skip(start).take(16) {
                *sample = 1.0;
            }
        }

        let analysis = analyze_audio_samples(&samples, sample_rate, None).unwrap();
        let detected = analysis.tempo_bpm.unwrap();
        assert!(
            (detected - bpm).abs() <= 2.0,
            "expected {bpm}, got {detected}"
        );
        assert!(analysis.tempo_confidence > 0.5);
    }

    #[test]
    fn audio_analysis_handles_silence() {
        let analysis = analyze_audio_samples(&vec![0.0; 2_000], 2_000, None).unwrap();
        assert!(!analysis.speech_detected);
        assert_eq!(analysis.speech_ratio, 0.0);
        assert_eq!(analysis.tempo_bpm, None);
    }
}
