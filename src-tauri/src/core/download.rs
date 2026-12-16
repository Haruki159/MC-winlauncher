use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::stream::{self, StreamExt};

use crate::core::fs::write_bytes_atomic;
use crate::core::http;
use crate::core::util::{checksum_matches, sha1_file_hex, sha1_hex};
use crate::error::{AppError, AppResult};

/// Parallel file downloads per batch (libraries, assets).
pub const DEFAULT_CONCURRENCY: usize = 8;

const DOWNLOAD_ATTEMPTS: u32 = 3;

/// One file to ensure on disk. When `sha1` is known, an existing file is
/// re-downloaded unless its content hash matches; otherwise `size` (when
/// present) is used as a cheap validity check.
#[derive(Debug, Clone)]
pub struct DownloadItem {
    pub url: String,
    pub destination: PathBuf,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DownloadProgress {
    pub completed: u64,
    pub total: u64,
    pub downloaded: u64,
    pub skipped: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DownloadSummary {
    pub total: usize,
    pub downloaded: usize,
    pub skipped: usize,
}

/// Checks whether `destination` already holds the expected file. Runs on a
/// blocking worker because it hashes the existing file when a SHA-1 is known.
fn is_item_valid(item: &DownloadItem) -> bool {
    let Ok(metadata) = std::fs::metadata(&item.destination) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    if let Some(size) = item.size {
        if metadata.len() != size {
            return false;
        }
    }
    match &item.sha1 {
        Some(expected) => sha1_file_hex(&item.destination)
            .map(|actual| checksum_matches(&actual, expected))
            .unwrap_or(false),
        // Without a hash the size check (when available) is all we can do.
        None => true,
    }
}

async fn try_download(item: &DownloadItem) -> AppResult<()> {
    let bytes = http::get_bytes(&item.url).await?;

    if let Some(expected) = &item.sha1 {
        if !checksum_matches(&sha1_hex(&bytes), expected) {
            return Err(AppError::Other(format!(
                "Checksum mismatch for {}",
                item.destination.display()
            )));
        }
    } else if let Some(expected_size) = item.size {
        if bytes.len() as u64 != expected_size {
            return Err(AppError::Other(format!(
                "Size mismatch for {}: expected {expected_size} bytes, got {}",
                item.destination.display(),
                bytes.len()
            )));
        }
    }

    let destination = item.destination.clone();
    tokio::task::spawn_blocking(move || write_bytes_atomic(&destination, &bytes))
        .await
        .map_err(|error| AppError::Other(format!("Download worker failed: {error}")))??;

    Ok(())
}

/// Downloads a single item with a few retries for transient failures.
pub async fn download_file(item: &DownloadItem) -> AppResult<()> {
    let mut last_error: Option<AppError> = None;

    for attempt in 1..=DOWNLOAD_ATTEMPTS {
        match try_download(item).await {
            Ok(()) => return Ok(()),
            Err(error) => {
                tracing::debug!(
                    attempt,
                    url = %item.url,
                    error = %error,
                    "download attempt failed"
                );
                last_error = Some(error);
                if attempt < DOWNLOAD_ATTEMPTS {
                    tokio::time::sleep(Duration::from_millis(250 * u64::from(attempt))).await;
                }
            }
        }
    }

    Err(last_error.unwrap_or_else(|| AppError::Other(format!("Failed to download {}", item.url))))
}

/// Ensures every item exists on disk with valid content.
///
/// - already valid files are skipped (counted in `summary.skipped`),
/// - missing or corrupted files are downloaded in parallel with `concurrency`
///   workers and verified before an atomic rename,
/// - `on_progress` receives file-count progress (including skipped files in
///   the initial `completed` value).
pub async fn fetch_many<F>(
    items: Vec<DownloadItem>,
    concurrency: usize,
    on_progress: F,
) -> AppResult<DownloadSummary>
where
    F: Fn(DownloadProgress) + Send + Sync,
{
    if items.is_empty() {
        return Ok(DownloadSummary::default());
    }

    // Hashing existing files is blocking I/O: keep it off the async runtime.
    let (needed, skipped): (Vec<DownloadItem>, usize) = tokio::task::spawn_blocking(move || {
        let mut needed = Vec::new();
        let mut skipped = 0usize;
        for item in items {
            if is_item_valid(&item) {
                skipped += 1;
            } else {
                needed.push(item);
            }
        }
        (needed, skipped)
    })
    .await
    .map_err(|error| AppError::Other(format!("Download pre-check failed: {error}")))?;

    let total = (needed.len() + skipped) as u64;
    let mut progress = DownloadProgress {
        completed: skipped as u64,
        total,
        downloaded: 0,
        skipped: skipped as u64,
    };
    on_progress(progress);

    if needed.is_empty() {
        return Ok(DownloadSummary {
            total: total as usize,
            downloaded: 0,
            skipped,
        });
    }

    let workers = concurrency.max(1);
    let mut downloads = stream::iter(needed.into_iter().map(|item| async move {
        let result = download_file(&item).await;
        (item, result)
    }))
    .buffer_unordered(workers);

    while let Some((item, result)) = downloads.next().await {
        if let Err(error) = result {
            tracing::warn!(url = %item.url, error = %error, "download failed");
            return Err(AppError::Other(format!(
                "Failed to download {}: {}",
                item.destination.display(),
                error
            )));
        }
        progress.completed += 1;
        progress.downloaded += 1;
        on_progress(progress);
    }

    Ok(DownloadSummary {
        total: total as usize,
        downloaded: progress.downloaded as usize,
        skipped,
    })
}

/// Validates an existing file against an optional SHA-1 checksum.
pub fn file_matches_sha1(path: &Path, sha1: &str) -> bool {
    sha1_file_hex(path)
        .map(|actual| checksum_matches(&actual, sha1))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::spawn_file_server;

    fn item(url: &str, destination: PathBuf, body: Option<&[u8]>) -> DownloadItem {
        DownloadItem {
            url: url.to_owned(),
            destination,
            sha1: body.map(|bytes| sha1_hex(bytes)),
            size: body.map(|bytes| bytes.len() as u64),
        }
    }

    #[tokio::test]
    async fn downloads_missing_files_and_skips_valid_ones() {
        let dir = tempfile::tempdir().expect("temp dir");
        let body = b"mini launcher download payload";
        let server = spawn_file_server(&[("/a.bin", body.as_slice())]).await;

        let existing = dir.path().join("nested").join("existing.bin");
        write_bytes_atomic(&existing, body).expect("seed existing file");
        let missing = dir.path().join("nested").join("missing.bin");

        let report = std::sync::Mutex::new(Vec::<DownloadProgress>::new());
        let summary = fetch_many(
            vec![
                item(&format!("{}/a.bin", server.base_url), existing, Some(body)),
                item(
                    &format!("{}/a.bin", server.base_url),
                    missing.clone(),
                    Some(body),
                ),
            ],
            DEFAULT_CONCURRENCY,
            |progress| report.lock().expect("lock").push(progress),
        )
        .await
        .expect("downloads succeed");

        assert_eq!(summary.total, 2);
        assert_eq!(summary.skipped, 1);
        assert_eq!(summary.downloaded, 1);
        assert_eq!(std::fs::read(&missing).expect("downloaded file"), body);
        assert_eq!(
            server.request_count(),
            1,
            "only the missing file is fetched"
        );

        let reports = report.lock().expect("lock");
        assert_eq!(reports.first().expect("initial").skipped, 1);
        assert_eq!(reports.last().expect("final").completed, 2);
    }

    #[tokio::test]
    async fn redownloads_corrupted_files() {
        let dir = tempfile::tempdir().expect("temp dir");
        let body = b"fresh content";
        let server = spawn_file_server(&[("/fresh.bin", body.as_slice())]).await;
        let destination = dir.path().join("fresh.bin");
        std::fs::write(&destination, b"corrupted!").expect("seed corrupt file");

        let summary = fetch_many(
            vec![item(
                &format!("{}/fresh.bin", server.base_url),
                destination.clone(),
                Some(body),
            )],
            4,
            |_| {},
        )
        .await
        .expect("download succeeds");

        assert_eq!(summary.downloaded, 1);
        assert_eq!(summary.skipped, 0);
        assert_eq!(std::fs::read(&destination).expect("read"), body);
    }

    #[tokio::test]
    async fn checksum_mismatch_fails_without_writing_destination() {
        let dir = tempfile::tempdir().expect("temp dir");
        let server = spawn_file_server(&[("/tampered.bin", b"evil payload".as_slice())]).await;
        let destination = dir.path().join("tampered.bin");

        let mut tampered = item(
            &format!("{}/tampered.bin", server.base_url),
            destination.clone(),
            Some(b"expected payload"),
        );
        tampered.sha1 = Some(sha1_hex(b"expected payload"));

        let error = fetch_many(vec![tampered], 2, |_| {})
            .await
            .expect_err("checksum mismatch must fail");
        assert!(
            error.to_string().contains("Checksum mismatch"),
            "unexpected error: {error}"
        );
        assert!(!destination.exists());
    }

    #[tokio::test]
    async fn missing_remote_file_surfaces_a_network_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let server = spawn_file_server(&[("/known.bin", b"known".as_slice())]).await;

        let error = fetch_many(
            vec![DownloadItem {
                url: format!("{}/unknown.bin", server.base_url),
                destination: dir.path().join("unknown.bin"),
                sha1: None,
                size: None,
            }],
            2,
            |_| {},
        )
        .await
        .expect_err("404 must fail");

        assert!(
            error.to_string().contains("404"),
            "unexpected error: {error}"
        );
    }

    #[tokio::test]
    async fn empty_item_list_is_a_noop() {
        let summary = fetch_many(Vec::new(), 4, |_| {}).await.expect("noop");
        assert_eq!(summary, DownloadSummary::default());
    }

    #[test]
    fn file_matches_sha1_compares_case_insensitively() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("data.bin");
        std::fs::write(&path, b"abc").expect("write");

        assert!(file_matches_sha1(
            &path,
            "A9993E364706816ABA3E25717850C26C9CD0D89D"
        ));
        assert!(!file_matches_sha1(&path, "0000"));
        assert!(!file_matches_sha1(&dir.path().join("missing"), "0000"));
    }
}
