//! Audio files as searchable media: analysis, transcription and spectrogram windows.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use uuid::Uuid;

use crate::config::Settings;
use crate::domain::models::{AudioAnalysis, AudioSegmentGuess};
use crate::workers::media::exposed_source::expose_source_file;
use crate::workers::media::media::DecodedMedia;

mod analysis;
mod command;
mod speakers;
mod spectrogram;
mod transcription;

use analysis::{analyze_audio, analyze_audio_cancellable};
use command::{check_cancelled, command_error, run_command_output_cancellable};
use spectrogram::{decode_audio_window, decode_audio_window_cancellable};

const AUDIO_ANALYSIS_MAX_SECONDS: f64 = 300.0;

const AUDIO_SEGMENT_MIN_SECONDS: f64 = 0.75;

#[derive(Clone, Debug)]
pub struct DecodedAudioSegment {
    pub scene_index: usize,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub speaker_id: Option<String>,
    pub speaker_label: Option<String>,
    pub media: DecodedMedia,
}

#[derive(Clone, Debug)]
pub struct SourceAudioSegment {
    pub scene_index: usize,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub full_audio_url: Option<String>,
    pub media: DecodedMedia,
}

pub fn is_audio_extension(extension: &str) -> bool {
    matches!(
        extension.to_ascii_lowercase().as_str(),
        ".mp3" | ".wav" | ".flac" | ".m4a" | ".aac" | ".ogg" | ".opus" | ".wma" | ".aiff" | ".aif"
    )
}

pub fn is_audio_content_type(content_type: &str) -> bool {
    content_type.to_ascii_lowercase().starts_with("audio/")
}

pub fn audio_upload_path(upload_dir: &Path, filename: Option<&str>) -> PathBuf {
    let extension = filename
        .and_then(|name| Path::new(name).extension())
        .and_then(|extension| extension.to_str())
        .filter(|extension| !extension.is_empty())
        .map(|extension| format!(".{}", extension.to_ascii_lowercase()))
        .filter(|extension| is_audio_extension(extension))
        .unwrap_or_else(|| ".mp3".to_string());
    upload_dir.join(format!("query-{}{extension}", Uuid::new_v4()))
}

pub fn write_audio_upload(path: &Path, raw: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::write(path, raw).map_err(|error| error.to_string())
}

pub fn decode_audio(path: &Path, settings: &Settings) -> Result<DecodedMedia, String> {
    let duration_ms = audio_duration_ms(path).ok();
    let audio_analysis = analyze_audio(path, settings)?;
    decode_audio_window(path, settings, None, duration_ms, audio_analysis)
}

pub fn analyze_audio_track_cancellable(
    path: &Path,
    settings: &Settings,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<AudioAnalysis, String> {
    analyze_audio_cancellable(path, settings, &mut is_cancelled)
}

pub fn decode_audio_segments(
    path: &Path,
    settings: &Settings,
) -> Result<Vec<DecodedAudioSegment>, String> {
    decode_audio_segments_cancellable(path, settings, || false)
}

pub fn decode_audio_segments_cancellable(
    path: &Path,
    settings: &Settings,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Vec<DecodedAudioSegment>, String> {
    check_cancelled(&mut is_cancelled)?;
    let duration_ms = audio_duration_ms_cancellable(path, &mut is_cancelled).ok();
    check_cancelled(&mut is_cancelled)?;
    let audio_analysis = analyze_audio_cancellable(path, settings, &mut is_cancelled)?;
    let windows = analysis_segment_windows(&audio_analysis, duration_ms);
    windows
        .into_iter()
        .enumerate()
        .map(|(scene_index, segment)| {
            check_cancelled(&mut is_cancelled)?;
            let media = decode_audio_window_cancellable(
                path,
                settings,
                Some((segment.start_seconds, segment.end_seconds)),
                Some(segment_duration_ms(&segment)),
                audio_analysis.clone(),
                &mut is_cancelled,
            )?;
            Ok(DecodedAudioSegment {
                scene_index,
                start_seconds: segment.start_seconds,
                end_seconds: segment.end_seconds,
                speaker_id: segment.speaker_id,
                speaker_label: segment.speaker_label,
                media,
            })
        })
        .collect()
}

pub fn decode_source_audio_segments_cancellable(
    path: &Path,
    id_base: &str,
    settings: &Settings,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Vec<SourceAudioSegment>, String> {
    check_cancelled(&mut is_cancelled)?;
    let audio_id = crate::workers::media::image_io::image_id_for_uri(id_base);
    let full_audio_url = expose_source_audio(path, &audio_id, settings)?;
    check_cancelled(&mut is_cancelled)?;
    let segments = decode_audio_segments_cancellable(path, settings, &mut is_cancelled)?;
    Ok(segments
        .into_iter()
        .map(|segment| SourceAudioSegment {
            scene_index: segment.scene_index,
            start_seconds: segment.start_seconds,
            end_seconds: segment.end_seconds,
            full_audio_url: full_audio_url.clone(),
            media: segment.media,
        })
        .collect())
}

pub fn expose_source_audio(
    path: &Path,
    audio_id: &str,
    settings: &Settings,
) -> Result<Option<String>, String> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| !extension.is_empty())
        .unwrap_or("mp3");
    let output_dir = settings.upload_dir.join("source-audio");
    fs::create_dir_all(&output_dir).map_err(|error| error.to_string())?;
    let output_path = output_dir.join(format!("{audio_id}.{extension}"));
    expose_source_file(path, &output_path)?;
    Ok(output_path
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| format!("/uploads/source-audio/{name}")))
}

fn audio_duration_ms(path: &Path) -> Result<u32, String> {
    audio_duration_ms_cancellable(path, &mut || false)
}

fn audio_duration_ms_cancellable(
    path: &Path,
    is_cancelled: &mut impl FnMut() -> bool,
) -> Result<u32, String> {
    let mut command = Command::new("ffprobe");
    command
        .arg("-v")
        .arg("error")
        .arg("-show_entries")
        .arg("format=duration")
        .arg("-of")
        .arg("default=noprint_wrappers=1:nokey=1")
        .arg(path);
    let output = run_command_output_cancellable(&mut command, is_cancelled)?;
    if !output.status.success() {
        return Err(command_error("ffprobe", &output.stderr));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let seconds = text
        .trim()
        .parse::<f64>()
        .map_err(|_| "ffprobe did not return a numeric duration".to_string())?;
    Ok((seconds.max(0.0) * 1000.0).round() as u32)
}

fn analysis_segment_windows(
    analysis: &AudioAnalysis,
    duration_ms: Option<u32>,
) -> Vec<AudioSegmentGuess> {
    if !analysis.audio_segments.is_empty() {
        return analysis.audio_segments.clone();
    }
    let duration_seconds = duration_ms
        .map(|value| value as f64 / 1000.0)
        .unwrap_or(0.0);
    if duration_seconds > 0.0 {
        vec![AudioSegmentGuess {
            segment_index: 0,
            kind: "audio".to_string(),
            start_seconds: 0.0,
            end_seconds: duration_seconds,
            confidence: 0.25,
            speaker_id: None,
            speaker_label: None,
        }]
    } else {
        Vec::new()
    }
}

fn segment_duration_ms(segment: &AudioSegmentGuess) -> u32 {
    ((segment.end_seconds - segment.start_seconds).max(0.001) * 1000.0).round() as u32
}

#[cfg(test)]
mod tests {
    use super::{
        audio_upload_path, decode_source_audio_segments_cancellable, is_audio_content_type,
        is_audio_extension,
    };
    use crate::config::Settings;

    #[test]
    fn audio_detection_accepts_common_types_and_extensions() {
        assert!(is_audio_content_type("audio/mpeg"));
        assert!(is_audio_extension(".MP3"));
        assert!(is_audio_extension(".opus"));
        assert!(!is_audio_extension(".mp4"));
    }

    #[test]
    fn source_audio_decode_stops_before_opening_cancelled_work() {
        let settings = Settings::default();
        let error = decode_source_audio_segments_cancellable(
            std::path::Path::new("/does/not/exist.mp3"),
            "cancelled-audio",
            &settings,
            || true,
        )
        .unwrap_err();

        assert_eq!(error, "job cancelled");
    }

    #[test]
    fn audio_upload_path_keeps_supported_extension() {
        let path = audio_upload_path(std::path::Path::new("/tmp/uploads"), Some("song.FLAC"));
        assert_eq!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("flac")
        );
    }
}
