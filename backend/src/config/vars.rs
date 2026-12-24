//! Readers for single environment variables. An empty value counts as unset.

use std::env;
use std::path::PathBuf;

pub(super) fn string_var(name: &str, default: String) -> String {
    optional_string_var(name).unwrap_or(default)
}

pub(super) fn optional_string_var(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub(super) fn path_var(name: &str, default: PathBuf) -> PathBuf {
    optional_string_var(name)
        .map(PathBuf::from)
        .unwrap_or(default)
}

pub(super) fn bool_var(name: &str, default: bool) -> bool {
    optional_string_var(name)
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(default)
}

pub(super) fn bounded_u32_var(name: &str, default: u32, min: u32, max: u32) -> Result<u32, String> {
    match optional_string_var(name) {
        Some(value) => {
            let parsed = value
                .parse::<u32>()
                .map_err(|_| format!("{name} must be an integer"))?;
            if parsed < min || parsed > max {
                Err(format!("{name} must be between {min} and {max}"))
            } else {
                Ok(parsed)
            }
        }
        None => Ok(default),
    }
}

pub(super) fn bounded_u64_var(name: &str, default: u64, min: u64, max: u64) -> Result<u64, String> {
    match optional_string_var(name) {
        Some(value) => {
            let parsed = value
                .parse::<u64>()
                .map_err(|_| format!("{name} must be an integer"))?;
            if parsed < min || parsed > max {
                Err(format!("{name} must be between {min} and {max}"))
            } else {
                Ok(parsed)
            }
        }
        None => Ok(default),
    }
}

pub(super) fn bounded_usize_var(
    name: &str,
    default: usize,
    min: usize,
    max: usize,
) -> Result<usize, String> {
    match optional_string_var(name) {
        Some(value) => {
            let parsed = value
                .parse::<usize>()
                .map_err(|_| format!("{name} must be an integer"))?;
            if parsed < min || parsed > max {
                Err(format!("{name} must be between {min} and {max}"))
            } else {
                Ok(parsed)
            }
        }
        None => Ok(default),
    }
}

pub(super) fn bounded_f32_var(name: &str, default: f32, min: f32, max: f32) -> Result<f32, String> {
    match optional_string_var(name) {
        Some(value) => {
            let parsed = value
                .parse::<f32>()
                .map_err(|_| format!("{name} must be a number"))?;
            if !parsed.is_finite() || parsed < min || parsed > max {
                Err(format!("{name} must be between {min} and {max}"))
            } else {
                Ok(parsed)
            }
        }
        None => Ok(default),
    }
}

pub(super) fn optional_bounded_u32_var(
    name: &str,
    min: u32,
    max: u32,
) -> Result<Option<u32>, String> {
    match optional_string_var(name) {
        Some(value) => {
            let parsed = value
                .parse::<u32>()
                .map_err(|_| format!("{name} must be an integer"))?;
            if parsed < min || parsed > max {
                Err(format!("{name} must be between {min} and {max}"))
            } else {
                Ok(Some(parsed))
            }
        }
        None => Ok(None),
    }
}

pub(super) fn optional_bounded_usize_var(
    name: &str,
    min: usize,
    max: usize,
) -> Result<Option<usize>, String> {
    match optional_string_var(name) {
        Some(value) => {
            let parsed = value
                .parse::<usize>()
                .map_err(|_| format!("{name} must be an integer"))?;
            if parsed < min || parsed > max {
                Err(format!("{name} must be between {min} and {max}"))
            } else {
                Ok(Some(parsed))
            }
        }
        None => Ok(None),
    }
}
