//! Speech activity, tempo and segment analysis of decoded samples.

use std::path::Path;
use std::process::Command;

use audio_analysis_core::FrameSpec;
use audio_analysis_rhythm::{
    detect_onsets, estimate_tempo, onset_envelope, Onset, OnsetDetectorConfig, TempoEstimatorConfig,
};
use audio_analysis_speakers::{
    EnergyVadConfig, EnergyVoiceActivityDetector, SpeakerAudio, VoiceActivityDetector,
};

use super::command::{check_cancelled, command_error, run_command_output_cancellable};
use super::speakers::attach_voice_registry;
use super::transcription::attach_audio_transcription;
use super::{AUDIO_ANALYSIS_MAX_SECONDS, AUDIO_SEGMENT_MIN_SECONDS};
use crate::config::Settings;
use crate::domain::models::{AudioAnalysis, AudioSegmentGuess, AudioSpeechSegment};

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
    let mut analysis = analyze_audio_samples(&samples, AUDIO_ANALYSIS_SAMPLE_RATE)
        .map_err(|error| error.to_string())?;
    check_cancelled(is_cancelled)?;
    attach_voice_registry(
        &mut analysis,
        &samples,
        AUDIO_ANALYSIS_SAMPLE_RATE,
        settings,
    )?;
    check_cancelled(is_cancelled)?;
    attach_audio_transcription(&mut analysis, path, settings)?;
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
) -> video_analysis_core::Result<AudioAnalysis> {
    if sample_rate == 0 || samples.is_empty() {
        return Ok(AudioAnalysis {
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

    let audio = SpeakerAudio::mono(samples, sample_rate)?;
    let mut vad = EnergyVoiceActivityDetector::new(EnergyVadConfig {
        rms_threshold: 0.01,
        frame_seconds: 0.03,
        hop_seconds: 0.01,
        min_speech_seconds: 0.12,
        merge_gap_seconds: 0.08,
    })?;
    let speech_segments = vad.detect_speech(&audio)?;
    let analyzed_seconds = samples.len() as f64 / sample_rate as f64;
    let speech_seconds = speech_segments
        .iter()
        .map(|span| span.duration_seconds())
        .sum::<f64>();
    let speech_ratio = if analyzed_seconds > f64::EPSILON {
        (speech_seconds / analyzed_seconds).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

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
    let speech_segments = speech_segments
        .into_iter()
        .map(|span| AudioSpeechSegment {
            start_seconds: span.start_seconds,
            end_seconds: span.end_seconds,
            confidence: span.score.clamp(0.0, 1.0),
        })
        .collect::<Vec<_>>();
    let audio_segments = guess_audio_segments(analyzed_seconds, &speech_segments, &onsets);

    Ok(AudioAnalysis {
        speech_detected: !speech_segments.is_empty(),
        speech_ratio,
        speech_segments,
        audio_segments,
        recognized_voices: Vec::new(),
        transcript_text: String::new(),
        transcript_language: None,
        transcript_segments: Vec::new(),
        tempo_bpm: tempo.bpm.map(|bpm| (bpm * 10.0).round() / 10.0),
        tempo_confidence: tempo.confidence.clamp(0.0, 1.0),
        tempo_onset_count: tempo.onset_count as u32,
    })
}

fn guess_audio_segments(
    duration_seconds: f64,
    speech_segments: &[AudioSpeechSegment],
    onsets: &[Onset],
) -> Vec<AudioSegmentGuess> {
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
        } else if onset_count > 0 {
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
    use super::analyze_audio_samples;

    #[test]
    fn audio_analysis_detects_speech_activity() {
        let sample_rate = 2_000;
        let samples = (0..sample_rate)
            .map(|index| {
                let phase = index as f32 * 2.0 * std::f32::consts::PI * 220.0 / sample_rate as f32;
                phase.sin() * 0.2
            })
            .collect::<Vec<_>>();
        let analysis = analyze_audio_samples(&samples, sample_rate).unwrap();
        assert!(analysis.speech_detected);
        assert!(analysis.speech_ratio > 0.5);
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

        let analysis = analyze_audio_samples(&samples, sample_rate).unwrap();
        let detected = analysis.tempo_bpm.unwrap();
        assert!(
            (detected - bpm).abs() <= 2.0,
            "expected {bpm}, got {detected}"
        );
        assert!(analysis.tempo_confidence > 0.5);
    }

    #[test]
    fn audio_analysis_handles_silence() {
        let analysis = analyze_audio_samples(&vec![0.0; 2_000], 2_000).unwrap();
        assert!(!analysis.speech_detected);
        assert_eq!(analysis.speech_ratio, 0.0);
        assert_eq!(analysis.tempo_bpm, None);
    }
}
