//! Source lists as written in `IMAGE_SOURCES` and the media sources file.

use std::env;
use std::fs;
use std::path::Path;

use super::vars::optional_string_var;

pub fn parse_image_sources(value: &str) -> Result<Vec<String>, String> {
    let stripped = value.trim();
    if stripped.is_empty() {
        return Ok(Vec::new());
    }
    if stripped.starts_with('[') {
        let parsed: Vec<String> = serde_json::from_str(stripped)
            .map_err(|error| format!("IMAGE_SOURCES must be a JSON string array: {error}"))?;
        return Ok(parsed
            .into_iter()
            .map(|part| expand_local_source_spec(part.trim()))
            .filter(|part| !part.is_empty())
            .collect());
    }
    for separator in ['\n', ';', ','] {
        if stripped.contains(separator) {
            return Ok(stripped
                .split(separator)
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(expand_local_source_spec)
                .collect());
        }
    }
    Ok(vec![expand_local_source_spec(stripped)])
}

pub fn parse_media_sources_file(value: &str) -> Result<Vec<String>, String> {
    Ok(value
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(expand_local_source_spec)
        .filter(|line| !line.is_empty())
        .collect())
}

pub(super) fn read_media_sources_files(
    target_path: &Path,
    seed_path: Option<&Path>,
    target_required: bool,
) -> Result<Vec<String>, String> {
    match read_media_sources_file(target_path) {
        Ok(sources) => return Ok(sources),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "Could not read MEDIA_SOURCES_FILE {}: {error}",
                target_path.display()
            ));
        }
    }

    if let Some(seed_path) = seed_path {
        return read_media_sources_file(seed_path).map_err(|error| {
            format!(
                "Could not read MEDIA_SOURCES_SEED_FILE {}: {error}",
                seed_path.display()
            )
        });
    }

    if target_required {
        return Err(format!(
            "Could not read MEDIA_SOURCES_FILE {}: file does not exist",
            target_path.display()
        ));
    }

    Ok(Vec::new())
}

fn read_media_sources_file(path: &Path) -> std::io::Result<Vec<String>> {
    fs::read_to_string(path).and_then(|value| {
        parse_media_sources_file(&value)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    })
}

fn expand_local_source_spec(value: &str) -> String {
    if has_uri_scheme(value) {
        return value.to_string();
    }

    let expanded = expand_env_vars(value);
    if let Some(home) = home_dir() {
        if expanded == "~" {
            return home;
        }
        if let Some(rest) = expanded.strip_prefix("~/") {
            return format!("{home}/{rest}");
        }
    }
    expanded
}

fn has_uri_scheme(value: &str) -> bool {
    value
        .find(':')
        .map(|index| {
            value[..index].chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
            })
        })
        .unwrap_or(false)
}

fn expand_env_vars(value: &str) -> String {
    let mut output = String::new();
    let mut chars = value.chars().peekable();

    while let Some(character) = chars.next() {
        if character != '$' {
            output.push(character);
            continue;
        }

        if chars.peek() == Some(&'{') {
            chars.next();
            let mut name = String::new();
            for next in chars.by_ref() {
                if next == '}' {
                    break;
                }
                name.push(next);
            }
            output.push_str(&env::var(name).unwrap_or_default());
            continue;
        }

        let mut name = String::new();
        while let Some(next) = chars.peek() {
            if next.is_ascii_alphanumeric() || *next == '_' {
                name.push(*next);
                chars.next();
            } else {
                break;
            }
        }
        if name.is_empty() {
            output.push('$');
        } else {
            output.push_str(&env::var(name).unwrap_or_default());
        }
    }

    output
}

fn home_dir() -> Option<String> {
    optional_string_var("HOME")
}
