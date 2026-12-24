//! Downloads the source assets and derives the query assets from them.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufReader, Write};
use std::path::Path;
use std::process::Command;

use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::{AnimationDecoder, DynamicImage, Frame, ImageFormat};

use super::manifest::{Asset, Derivation, Manifest};
use super::overlay::draw_text_overlay;

pub(super) fn materialize_corpus(manifest: &Manifest, output_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(output_dir)
        .map_err(|error| format!("failed to create {}: {error}", output_dir.display()))?;
    let assets_by_id = manifest
        .assets
        .iter()
        .map(|asset| (asset.id.as_str(), asset.clone()))
        .collect::<BTreeMap<_, _>>();
    let client = reqwest::blocking::Client::builder()
        .user_agent("media-similarity-quality-corpus/0.1")
        .build()
        .map_err(|error| format!("failed to build HTTP client: {error}"))?;

    for asset in manifest
        .assets
        .iter()
        .filter(|asset| asset.role == "source")
    {
        let target = output_dir.join(&asset.filename);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
        }
        if target.is_file() {
            continue;
        }
        let url = asset
            .download_url
            .as_deref()
            .ok_or_else(|| format!("source asset `{}` has no download_url", asset.id))?;
        let response = client
            .get(url)
            .send()
            .map_err(|error| format!("failed to download `{}`: {error}", asset.id))?;
        if !response.status().is_success() {
            return Err(format!(
                "failed to download `{}` from {url}: HTTP {}",
                asset.id,
                response.status()
            ));
        }
        let bytes = response
            .bytes()
            .map_err(|error| format!("failed to read `{}` response: {error}", asset.id))?;
        fs::write(&target, bytes)
            .map_err(|error| format!("failed to write {}: {error}", target.display()))?;
    }

    for asset in manifest.assets.iter().filter(|asset| asset.role == "query") {
        let copy_of = asset
            .copy_of
            .as_deref()
            .ok_or_else(|| format!("query asset `{}` has no copy_of", asset.id))?;
        let source = assets_by_id
            .get(copy_of)
            .ok_or_else(|| format!("query asset `{}` copies unknown `{copy_of}`", asset.id))?;
        let source_path = output_dir.join(&source.filename);
        let target_path = output_dir.join(&asset.filename);
        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
        }
        let derivation = asset
            .derivation
            .as_ref()
            .ok_or_else(|| format!("query asset `{}` has no derivation", asset.id))?;
        derive_query_asset(asset, derivation, &source_path, &target_path)?;
    }
    write_attribution(manifest, output_dir)?;
    Ok(())
}

pub(super) fn ensure_materialized(manifest: &Manifest, output_dir: &Path) -> Result<(), String> {
    for asset in &manifest.assets {
        let path = output_dir.join(&asset.filename);
        if !path.is_file() {
            return Err(format!(
                "quality asset `{}` is missing at {}; run `bun run quality:download` first",
                asset.id,
                path.display()
            ));
        }
    }
    Ok(())
}

fn write_attribution(manifest: &Manifest, output_dir: &Path) -> Result<(), String> {
    let mut file = fs::File::create(output_dir.join("ATTRIBUTION.md"))
        .map_err(|error| format!("failed to write attribution: {error}"))?;
    writeln!(file, "# Attribution\n").map_err(|error| error.to_string())?;
    for asset in manifest
        .assets
        .iter()
        .filter(|asset| asset.role == "source")
    {
        writeln!(
            file,
            "- **{}**: {}; {}; {}",
            asset.title,
            asset
                .attribution
                .as_deref()
                .unwrap_or("unknown attribution"),
            asset.license.as_deref().unwrap_or("unknown license"),
            asset.page_url.as_deref().unwrap_or("")
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn derive_query_asset(
    asset: &Asset,
    derivation: &Derivation,
    source_path: &Path,
    target_path: &Path,
) -> Result<(), String> {
    match derivation.kind.as_str() {
        "overlay_text" => derive_overlay_text(source_path, target_path, derivation),
        "gif_overlay_text" => derive_gif_overlay_text(source_path, target_path, derivation),
        "audio_reencode" => derive_audio(source_path, target_path, derivation),
        "video_reencode" => derive_video(source_path, target_path, derivation),
        "append_pdf_comment" => derive_pdf_comment(source_path, target_path, derivation),
        other => Err(format!(
            "asset `{}` has unsupported derivation `{other}`",
            asset.id
        )),
    }
}

fn derive_overlay_text(
    source_path: &Path,
    target_path: &Path,
    derivation: &Derivation,
) -> Result<(), String> {
    let mut image = image::open(source_path)
        .map_err(|error| format!("failed to decode {}: {error}", source_path.display()))?
        .to_rgb8();
    draw_text_overlay(
        &mut image,
        derivation.text.as_deref().unwrap_or("QUALITY QUERY"),
        derivation.position.as_deref().unwrap_or("bottom_right"),
    );
    DynamicImage::ImageRgb8(image)
        .save_with_format(target_path, image_format_for_path(target_path)?)
        .map_err(|error| format!("failed to write {}: {error}", target_path.display()))
}

fn derive_gif_overlay_text(
    source_path: &Path,
    target_path: &Path,
    derivation: &Derivation,
) -> Result<(), String> {
    let file = fs::File::open(source_path)
        .map_err(|error| format!("failed to open {}: {error}", source_path.display()))?;
    let decoder = GifDecoder::new(BufReader::new(file))
        .map_err(|error| format!("failed to decode {}: {error}", source_path.display()))?;
    let frames = decoder
        .into_frames()
        .collect_frames()
        .map_err(|error| format!("failed to decode GIF frames: {error}"))?;
    let output = fs::File::create(target_path)
        .map_err(|error| format!("failed to create {}: {error}", target_path.display()))?;
    let mut encoder = GifEncoder::new(output);
    encoder
        .set_repeat(Repeat::Infinite)
        .map_err(|error| error.to_string())?;
    for frame in frames {
        let delay = frame.delay();
        let mut image = DynamicImage::ImageRgba8(frame.into_buffer()).to_rgb8();
        draw_text_overlay(
            &mut image,
            derivation.text.as_deref().unwrap_or("QUALITY"),
            derivation.position.as_deref().unwrap_or("bottom_right"),
        );
        let rgba = DynamicImage::ImageRgb8(image).to_rgba8();
        encoder
            .encode_frame(Frame::from_parts(rgba, 0, 0, delay))
            .map_err(|error| format!("failed to encode GIF frame: {error}"))?;
    }
    Ok(())
}

fn derive_audio(
    source_path: &Path,
    target_path: &Path,
    derivation: &Derivation,
) -> Result<(), String> {
    let mut command = Command::new("ffmpeg");
    command
        .arg("-y")
        .arg("-v")
        .arg("error")
        .arg("-ss")
        .arg(format!(
            "{:.3}",
            derivation.start_seconds.unwrap_or(0.0).max(0.0)
        ))
        .arg("-t")
        .arg(format!(
            "{:.3}",
            derivation.duration_seconds.unwrap_or(5.0).max(0.001)
        ))
        .arg("-i")
        .arg(source_path);
    if let Some(volume) = derivation.volume {
        command.arg("-filter:a").arg(format!("volume={volume:.3}"));
    }
    command.arg("-c:a").arg("libvorbis").arg(target_path);
    run_command(&mut command, "derive audio query")
}

fn derive_video(
    source_path: &Path,
    target_path: &Path,
    derivation: &Derivation,
) -> Result<(), String> {
    let mut command = Command::new("ffmpeg");
    command
        .arg("-y")
        .arg("-v")
        .arg("error")
        .arg("-ss")
        .arg(format!(
            "{:.3}",
            derivation.start_seconds.unwrap_or(0.0).max(0.0)
        ))
        .arg("-t")
        .arg(format!(
            "{:.3}",
            derivation.duration_seconds.unwrap_or(12.0).max(0.001)
        ))
        .arg("-i")
        .arg(source_path);
    if let Some(width) = derivation.scale_width {
        command.arg("-vf").arg(format!("scale={width}:-2"));
    }
    command
        .arg("-c:v")
        .arg("libvpx")
        .arg("-c:a")
        .arg("libvorbis")
        .arg(target_path);
    run_command(&mut command, "derive video query")
}

fn derive_pdf_comment(
    source_path: &Path,
    target_path: &Path,
    derivation: &Derivation,
) -> Result<(), String> {
    let mut bytes = fs::read(source_path)
        .map_err(|error| format!("failed to read {}: {error}", source_path.display()))?;
    bytes.extend_from_slice(b"\n% ");
    bytes.extend_from_slice(
        derivation
            .comment
            .as_deref()
            .unwrap_or("QUALITY QUERY")
            .as_bytes(),
    );
    bytes.extend_from_slice(b"\n");
    fs::write(target_path, bytes)
        .map_err(|error| format!("failed to write {}: {error}", target_path.display()))
}

fn run_command(command: &mut Command, label: &str) -> Result<(), String> {
    let output = command
        .output()
        .map_err(|error| format!("{label} failed to start: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            format!("{label} failed with status {}", output.status)
        } else {
            format!("{label} failed: {stderr}")
        })
    }
}

fn image_format_for_path(path: &Path) -> Result<ImageFormat, String> {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("jpg" | "jpeg") => Ok(ImageFormat::Jpeg),
        Some("png") => Ok(ImageFormat::Png),
        Some("webp") => Ok(ImageFormat::WebP),
        Some("bmp") => Ok(ImageFormat::Bmp),
        Some("tif" | "tiff") => Ok(ImageFormat::Tiff),
        other => Err(format!("unsupported image output extension `{other:?}`")),
    }
}

#[cfg(test)]
mod tests {
    use image::{ImageBuffer, Rgb};
    use uuid::Uuid;

    use super::{derive_overlay_text, Derivation};

    #[test]
    fn derived_static_image_changes_bytes_and_stays_decodable() {
        let root = std::env::temp_dir().join(format!("quality-corpus-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("source.png");
        let target = root.join("target.jpg");
        let image = ImageBuffer::from_pixel(96, 64, Rgb([120_u8, 160, 200]));
        image.save(&source).unwrap();

        derive_overlay_text(
            &source,
            &target,
            &Derivation {
                kind: "overlay_text".to_string(),
                text: Some("QUALITY QUERY".to_string()),
                position: Some("bottom_right".to_string()),
                start_seconds: None,
                duration_seconds: None,
                volume: None,
                scale_width: None,
                comment: None,
            },
        )
        .unwrap();

        assert_ne!(
            std::fs::read(&source).unwrap(),
            std::fs::read(&target).unwrap()
        );
        assert!(image::open(&target).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }
}
