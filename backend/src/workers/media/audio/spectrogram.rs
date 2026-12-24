//! The spectrogram image that represents audio in visual search.

use std::fs;
use std::path::Path;
use std::process::Command;

use uuid::Uuid;

use super::command::{check_cancelled, command_error, run_command_output_cancellable};
use super::AUDIO_SEGMENT_MIN_SECONDS;
use crate::config::Settings;
use crate::domain::models::AudioAnalysis;
use crate::workers::media::image_io::load_image;
use crate::workers::media::media::{DecodedMedia, MediaFrame, MediaKind};

const SPECTROGRAM_WIDTH: u32 = 512;

const SPECTROGRAM_HEIGHT: u32 = 256;

pub(super) fn decode_audio_window(
    path: &Path,
    settings: &Settings,
    window: Option<(f64, f64)>,
    duration_ms: Option<u32>,
    audio_analysis: AudioAnalysis,
) -> Result<DecodedMedia, String> {
    decode_audio_window_cancellable(
        path,
        settings,
        window,
        duration_ms,
        audio_analysis,
        &mut || false,
    )
}

pub(super) fn decode_audio_window_cancellable(
    path: &Path,
    settings: &Settings,
    window: Option<(f64, f64)>,
    duration_ms: Option<u32>,
    audio_analysis: AudioAnalysis,
    is_cancelled: &mut impl FnMut() -> bool,
) -> Result<DecodedMedia, String> {
    let spectrogram_path = settings
        .upload_dir
        .join("audio-spectrograms")
        .join(format!("{}.png", Uuid::new_v4()));
    render_spectrogram_cancellable(path, &spectrogram_path, window, is_cancelled)?;
    check_cancelled(is_cancelled)?;
    let image = match load_image(&spectrogram_path) {
        Ok(image) => image,
        Err(error) => {
            let _ = fs::remove_file(&spectrogram_path);
            return Err(error.to_string());
        }
    };
    let _ = fs::remove_file(&spectrogram_path);

    let frame = MediaFrame {
        image: image.clone(),
        delay_ms: duration_ms
            .unwrap_or(settings.gif_default_frame_delay_ms)
            .max(1),
    };

    Ok(DecodedMedia {
        kind: MediaKind::Audio,
        width: image.width(),
        height: image.height(),
        frame_count: None,
        duration_ms,
        poster: image,
        sampled_frames: vec![frame.clone()],
        preview_frames: vec![frame],
        audio_analysis: Some(audio_analysis),
    })
}

fn render_spectrogram_cancellable(
    input_path: &Path,
    output_path: &Path,
    window: Option<(f64, f64)>,
    is_cancelled: &mut impl FnMut() -> bool,
) -> Result<(), String> {
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let filter = format!(
        "showspectrumpic=s={}x{}:legend=disabled:scale=log",
        SPECTROGRAM_WIDTH, SPECTROGRAM_HEIGHT
    );
    let mut command = Command::new("ffmpeg");
    command.arg("-y").arg("-v").arg("error");
    if let Some((start_seconds, end_seconds)) = window {
        command
            .arg("-ss")
            .arg(format!("{:.3}", start_seconds.max(0.0)))
            .arg("-t")
            .arg(format!(
                "{:.3}",
                (end_seconds - start_seconds).max(AUDIO_SEGMENT_MIN_SECONDS)
            ));
    }
    command
        .arg("-i")
        .arg(input_path)
        .arg("-lavfi")
        .arg(filter)
        .arg("-frames:v")
        .arg("1")
        .arg(output_path);
    let output = run_command_output_cancellable(&mut command, is_cancelled)?;
    if output.status.success() {
        return Ok(());
    }

    Err(command_error("ffmpeg", &output.stderr))
}
