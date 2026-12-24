//! HTTP transport to Qdrant: base URLs, retries of transient failures and error context.

use std::fmt;
use std::time::Duration;

use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use thiserror::Error;
use url::Url;

use super::store::QdrantImageStore;

const MAX_RETRY_BACKOFF_MS: u64 = 1_000;

#[derive(Clone, Debug, PartialEq)]
pub struct QdrantHttpOptions {
    pub request_timeout_ms: u64,
    pub connect_timeout_ms: u64,
    pub retry_attempts: u32,
    pub retry_backoff_ms: u64,
}

pub(super) fn qdrant_base_urls(url: &str) -> Vec<String> {
    let primary = url.trim().trim_end_matches('/').to_string();
    let mut urls = vec![primary.clone()];
    if let Some(fallback) = qdrant_local_fallback(&primary) {
        urls.push(fallback);
    }
    urls
}

fn qdrant_local_fallback(base_url: &str) -> Option<String> {
    let mut url = Url::parse(base_url).ok()?;
    if url.host_str() != Some("qdrant") {
        return None;
    }
    url.set_host(Some("127.0.0.1")).ok()?;
    Some(url.as_str().trim_end_matches('/').to_string())
}

#[allow(
    clippy::expect_used,
    reason = "the client builder receives only finite durations from validated numeric options"
)]
pub(super) fn qdrant_http_client(options: &QdrantHttpOptions) -> Client {
    Client::builder()
        .timeout(Duration::from_millis(options.request_timeout_ms))
        .connect_timeout(Duration::from_millis(options.connect_timeout_ms))
        .build()
        .expect("Qdrant HTTP client options are valid")
}

impl QdrantImageStore {
    pub(super) async fn send_qdrant(
        &self,
        operation: &'static str,
        path: &str,
        build_request: impl Fn(&str) -> RequestBuilder,
    ) -> Result<Response, QdrantHttpError> {
        let max_attempts = self.http_options.retry_attempts.saturating_add(1).max(1);
        let mut last_error = None;

        for attempt in 1..=max_attempts {
            for base_url in &self.base_urls {
                let fallback_url = format!("{base_url}{path}");
                match build_request(base_url).send().await {
                    Ok(response) if response.status().is_success() => return Ok(response),
                    Ok(response) => {
                        let status = response.status();
                        let url = response.url().to_string();
                        let body = response.text().await.unwrap_or_default();
                        let error = QdrantHttpError::http(
                            operation,
                            &self.collection,
                            url,
                            attempt,
                            status,
                            body,
                        );
                        if !is_retryable_status(status) {
                            return Err(error);
                        }
                        last_error = Some(error);
                    }
                    Err(error) => {
                        let url = error.url().map(ToString::to_string).unwrap_or(fallback_url);
                        let error = QdrantHttpError::request(
                            operation,
                            &self.collection,
                            url,
                            attempt,
                            error.to_string(),
                        );
                        last_error = Some(error);
                    }
                }
            }

            if attempt < max_attempts {
                let delay_ms = retry_delay_ms(self.http_options.retry_backoff_ms, attempt - 1);
                if let Some(error) = &last_error {
                    tracing::warn!(
                        operation,
                        collection = %self.collection,
                        attempt,
                        max_attempts,
                        next_delay_ms = delay_ms,
                        error = %error,
                        "retrying transient Qdrant request failure"
                    );
                }
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
        }

        Err(last_error.unwrap_or_else(|| {
            QdrantHttpError::request(
                operation,
                &self.collection,
                path.to_string(),
                max_attempts,
                "no Qdrant URLs are configured".to_string(),
            )
        }))
    }

    pub(super) async fn parse_json<T: DeserializeOwned>(
        &self,
        operation: &'static str,
        response: Response,
    ) -> Result<T, String> {
        let url = response.url().to_string();
        response.json::<T>().await.map_err(|error| {
            QdrantJsonError {
                operation,
                collection: self.collection.clone(),
                url,
                detail: error.to_string(),
            }
            .to_string()
        })
    }
}

#[derive(Debug, Error)]
#[error(
    "Qdrant {operation} failed for collection {collection} at {url} after {attempts} attempt(s): {kind}"
)]
pub(super) struct QdrantHttpError {
    pub(super) operation: &'static str,
    pub(super) collection: String,
    pub(super) url: String,
    pub(super) attempts: u32,
    pub(super) status: Option<StatusCode>,
    pub(super) kind: QdrantHttpErrorKind,
}

impl QdrantHttpError {
    fn request(
        operation: &'static str,
        collection: &str,
        url: String,
        attempts: u32,
        source: String,
    ) -> Self {
        Self {
            operation,
            collection: collection.to_string(),
            url,
            attempts,
            status: None,
            kind: QdrantHttpErrorKind::Request { source },
        }
    }

    fn http(
        operation: &'static str,
        collection: &str,
        url: String,
        attempts: u32,
        status: StatusCode,
        body: String,
    ) -> Self {
        Self {
            operation,
            collection: collection.to_string(),
            url,
            attempts,
            status: Some(status),
            kind: QdrantHttpErrorKind::Http {
                status,
                body: response_body_snippet(&body),
            },
        }
    }
}

#[derive(Debug)]
pub(super) enum QdrantHttpErrorKind {
    Request { source: String },
    Http { status: StatusCode, body: String },
}

impl fmt::Display for QdrantHttpErrorKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Request { source } => write!(formatter, "{source}"),
            Self::Http { status, body } if body.is_empty() => write!(formatter, "HTTP {status}"),
            Self::Http { status, body } => write!(formatter, "HTTP {status}: {body}"),
        }
    }
}

#[derive(Debug, Error)]
#[error("Qdrant {operation} returned invalid JSON for collection {collection} at {url}: {detail}")]
struct QdrantJsonError {
    operation: &'static str,
    collection: String,
    url: String,
    detail: String,
}

fn response_body_snippet(body: &str) -> String {
    const MAX_BODY_CHARS: usize = 512;
    let trimmed = body.trim();
    let snippet = trimmed.chars().take(MAX_BODY_CHARS).collect::<String>();
    if trimmed.chars().count() > MAX_BODY_CHARS {
        format!("{snippet}...")
    } else {
        snippet
    }
}

fn is_retryable_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::REQUEST_TIMEOUT
            | StatusCode::TOO_MANY_REQUESTS
            | StatusCode::INTERNAL_SERVER_ERROR
            | StatusCode::BAD_GATEWAY
            | StatusCode::SERVICE_UNAVAILABLE
            | StatusCode::GATEWAY_TIMEOUT
    )
}

fn retry_delay_ms(base_delay_ms: u64, attempt_index: u32) -> u64 {
    base_delay_ms
        .saturating_mul(2_u64.saturating_pow(attempt_index))
        .min(MAX_RETRY_BACKOFF_MS)
}

#[cfg(test)]
mod tests {
    use reqwest::StatusCode;

    use super::{is_retryable_status, qdrant_base_urls, retry_delay_ms};

    #[test]
    fn qdrant_service_hostname_falls_back_to_host_port() {
        assert_eq!(
            qdrant_base_urls("http://qdrant:6333/"),
            vec!["http://qdrant:6333", "http://127.0.0.1:6333"]
        );
    }

    #[test]
    fn non_compose_qdrant_urls_are_left_alone() {
        assert_eq!(
            qdrant_base_urls("http://localhost:6333"),
            vec!["http://localhost:6333"]
        );
        assert_eq!(
            qdrant_base_urls("http://qdrant.internal:6333"),
            vec!["http://qdrant.internal:6333"]
        );
    }

    #[test]
    fn qdrant_retry_classifier_matches_transient_http_statuses() {
        for status in [
            StatusCode::REQUEST_TIMEOUT,
            StatusCode::TOO_MANY_REQUESTS,
            StatusCode::INTERNAL_SERVER_ERROR,
            StatusCode::BAD_GATEWAY,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::GATEWAY_TIMEOUT,
        ] {
            assert!(is_retryable_status(status), "{status} should be retryable");
        }

        for status in [
            StatusCode::BAD_REQUEST,
            StatusCode::UNAUTHORIZED,
            StatusCode::FORBIDDEN,
            StatusCode::NOT_FOUND,
            StatusCode::CONFLICT,
            StatusCode::UNPROCESSABLE_ENTITY,
        ] {
            assert!(
                !is_retryable_status(status),
                "{status} should not be retryable"
            );
        }
    }

    #[test]
    fn retry_backoff_is_exponential_and_capped() {
        assert_eq!(retry_delay_ms(100, 0), 100);
        assert_eq!(retry_delay_ms(100, 1), 200);
        assert_eq!(retry_delay_ms(100, 4), 1_000);
    }
}
