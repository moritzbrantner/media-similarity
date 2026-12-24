//! Draws a text label with a built-in bitmap font, so derived images need no font files.

use image::{Rgb, RgbImage};

pub(super) fn draw_text_overlay(image: &mut RgbImage, text: &str, position: &str) {
    let scale = (image.width().min(image.height()) / 160).max(2);
    let padding = 4 * scale;
    let text_width = text.chars().count() as u32 * 6 * scale;
    let text_height = 7 * scale;
    let box_width = text_width + padding * 2;
    let box_height = text_height + padding * 2;
    let margin = 4 * scale;
    let x = match position {
        "bottom_left" | "top_left" => margin,
        _ => image.width().saturating_sub(box_width + margin),
    };
    let y = match position {
        "top_left" | "top_right" => margin,
        _ => image.height().saturating_sub(box_height + margin),
    };

    fill_rect(image, x, y, box_width, box_height, Rgb([0, 0, 0]));
    let mut cursor = x + padding;
    for ch in text.chars() {
        draw_char(image, ch, cursor, y + padding, scale, Rgb([255, 255, 255]));
        cursor += 6 * scale;
    }
}

fn fill_rect(image: &mut RgbImage, x: u32, y: u32, width: u32, height: u32, color: Rgb<u8>) {
    for yy in y..y.saturating_add(height).min(image.height()) {
        for xx in x..x.saturating_add(width).min(image.width()) {
            image.put_pixel(xx, yy, color);
        }
    }
}

fn draw_char(image: &mut RgbImage, ch: char, x: u32, y: u32, scale: u32, color: Rgb<u8>) {
    let bitmap = char_bitmap(ch.to_ascii_uppercase());
    for (row, pattern) in bitmap.iter().enumerate() {
        for (col, value) in pattern.chars().enumerate() {
            if value != '1' {
                continue;
            }
            fill_rect(
                image,
                x + col as u32 * scale,
                y + row as u32 * scale,
                scale,
                scale,
                color,
            );
        }
    }
}

fn char_bitmap(ch: char) -> [&'static str; 7] {
    match ch {
        'A' => [
            "01110", "10001", "10001", "11111", "10001", "10001", "10001",
        ],
        'D' => [
            "11110", "10001", "10001", "10001", "10001", "10001", "11110",
        ],
        'E' => [
            "11111", "10000", "10000", "11110", "10000", "10000", "11111",
        ],
        'I' => [
            "11111", "00100", "00100", "00100", "00100", "00100", "11111",
        ],
        'L' => [
            "10000", "10000", "10000", "10000", "10000", "10000", "11111",
        ],
        'Q' => [
            "01110", "10001", "10001", "10001", "10101", "10010", "01101",
        ],
        'R' => [
            "11110", "10001", "10001", "11110", "10100", "10010", "10001",
        ],
        'T' => [
            "11111", "00100", "00100", "00100", "00100", "00100", "00100",
        ],
        'U' => [
            "10001", "10001", "10001", "10001", "10001", "10001", "01110",
        ],
        'Y' => [
            "10001", "10001", "01010", "00100", "00100", "00100", "00100",
        ],
        ' ' => [
            "00000", "00000", "00000", "00000", "00000", "00000", "00000",
        ],
        _ => [
            "11111", "00001", "00010", "00100", "01000", "10000", "11111",
        ],
    }
}
