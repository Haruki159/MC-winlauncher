use std::sync::OnceLock;
use std::time::Duration;

use reqwest::StatusCode;
use serde::de::DeserializeOwned;

use crate::error::{AppError, AppResult};

/// Shared HTTP client (rustls, connection pooling, gzip).
pub fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!("WinLauncher/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60))
            .build()
            .expect("failed to build the HTTP client")
    })
}

fn network_error(url: &str, error: impl std::fmt::Display) -> AppError {
    AppError::network(format!("{url}: {error}"))
}

fn status_error(url: &str, status: StatusCode) -> AppError {
    AppError::network(format!("{url} responded with HTTP {}", status.as_u16()))
}

/// Sends a GET request and fails with `AppError::Network` on non-2xx statuses.
pub async fn get(url: &str) -> AppResult<reqwest::Response> {
    let response = client()
        .get(url)
        .send()
        .await
        .map_err(|error| network_error(url, error))?;

    let status = response.status();
    if !status.is_success() {
        return Err(status_error(url, status));
    }

    Ok(response)
}

pub async fn get_bytes(url: &str) -> AppResult<Vec<u8>> {
    let response = get(url).await?;
    let bytes = response
        .bytes()
        .await
        .map_err(|error| network_error(url, error))?;
    Ok(bytes.to_vec())
}

pub async fn get_text(url: &str) -> AppResult<String> {
    let bytes = get_bytes(url).await?;
    String::from_utf8(bytes)
        .map_err(|error| AppError::Other(format!("{url}: invalid UTF-8 ({error})")))
}

pub async fn get_json<T: DeserializeOwned>(url: &str) -> AppResult<T> {
    let bytes = get_bytes(url).await?;
    serde_json::from_slice::<T>(&bytes)
        .map_err(|error| AppError::Other(format!("Invalid JSON from {url}: {error}")))
}

/// Like [`get_json`], but HTTP 400/404 mean "nothing there" and yield `None`.
/// Used for loader endpoints that reject unknown Minecraft versions this way.
pub async fn get_json_optional<T: DeserializeOwned>(url: &str) -> AppResult<Option<T>> {
    let response = client()
        .get(url)
        .send()
        .await
        .map_err(|error| network_error(url, error))?;

    let status = response.status();
    if status == StatusCode::NOT_FOUND || status == StatusCode::BAD_REQUEST {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(status_error(url, status));
    }

    let bytes = response
        .bytes()
        .await
        .map_err(|error| network_error(url, error))?;
    serde_json::from_slice::<T>(&bytes)
        .map(Some)
        .map_err(|error| AppError::Other(format!("Invalid JSON from {url}: {error}")))
}
