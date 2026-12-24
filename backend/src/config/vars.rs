//! Readers for single environment variables. An empty value counts as unset.

use std::env;
use std::fmt::Display;
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::str::FromStr;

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

pub(super) fn bool_var(name: &str, default: bool) -> Result<bool, String> {
    let Some(value) = optional_string_var(name) else {
        return Ok(default);
    };
    match value.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(format!("{name} must be true or false, got `{value}`")),
    }
}

pub(super) fn number_var<T>(name: &str, default: T, allowed: RangeInclusive<T>) -> Result<T, String>
where
    T: FromStr + PartialOrd + Display,
{
    Ok(optional_number_var(name, allowed)?.unwrap_or(default))
}

pub(super) fn optional_number_var<T>(
    name: &str,
    allowed: RangeInclusive<T>,
) -> Result<Option<T>, String>
where
    T: FromStr + PartialOrd + Display,
{
    let Some(value) = optional_string_var(name) else {
        return Ok(None);
    };
    match value.parse::<T>() {
        Ok(number) if allowed.contains(&number) => Ok(Some(number)),
        _ => Err(format!(
            "{name} must be a number between {} and {}, got `{value}`",
            allowed.start(),
            allowed.end()
        )),
    }
}
