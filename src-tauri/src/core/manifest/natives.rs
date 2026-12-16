use std::fs::File;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::error::{AppError, AppResult};

/// Extracts a native library archive into `target_dir`.
///
/// Directories are skipped, entries starting with one of `excludes`
/// (for example `META-INF/`) are ignored, and unsafe paths are rejected.
/// Returns the number of extracted files.
pub fn extract_natives(
    archive_path: &Path,
    target_dir: &Path,
    excludes: &[String],
) -> AppResult<usize> {
    let file = File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| {
        AppError::Other(format!(
            "Failed to open native archive {}: {error}",
            archive_path.display()
        ))
    })?;

    std::fs::create_dir_all(target_dir)?;
    let mut extracted = 0usize;

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| {
            AppError::Other(format!(
                "Failed to read native archive {}: {error}",
                archive_path.display()
            ))
        })?;
        if entry.is_dir() {
            continue;
        }

        let Some(relative) = safe_relative_path(entry.enclosed_name().as_deref()) else {
            tracing::warn!(
                archive = %archive_path.display(),
                entry = %entry.name(),
                "skipping native archive entry with an unsafe path"
            );
            continue;
        };

        let normalized = relative.to_string_lossy().replace('\\', "/");
        if excludes
            .iter()
            .any(|prefix| normalized.starts_with(prefix.as_str()))
        {
            continue;
        }

        let destination = target_dir.join(&relative);
        if !destination.starts_with(target_dir) {
            continue;
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut output = File::create(&destination)?;
        io::copy(&mut entry, &mut output)?;
        extracted += 1;
    }

    Ok(extracted)
}

/// Accepts only relative paths made of normal components (`a/b/c`).
fn safe_relative_path(path: Option<&Path>) -> Option<PathBuf> {
    let path = path?;
    let mut safe = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => safe.push(part),
            _ => return None,
        }
    }
    if safe.as_os_str().is_empty() {
        None
    } else {
        Some(safe)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).expect("create zip");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, body) in entries {
            writer.start_file(*name, options).expect("start entry");
            writer.write_all(body).expect("write entry");
        }
        writer.finish().expect("finish zip");
    }

    #[test]
    fn extracts_entries_and_honours_excludes() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("natives.jar");
        write_zip(
            &archive,
            &[
                ("META-INF/MANIFEST.MF", b"manifest"),
                ("lwjgl.dll", b"dll-bytes"),
                ("sub/helper.dll", b"nested"),
            ],
        );
        let target = dir.path().join("natives");

        let count = extract_natives(&archive, &target, &["META-INF/".to_owned()]).expect("extract");

        assert_eq!(count, 2);
        assert!(!target.join("META-INF/MANIFEST.MF").exists());
        assert_eq!(
            std::fs::read(target.join("lwjgl.dll")).expect("read"),
            b"dll-bytes"
        );
        assert_eq!(
            std::fs::read(target.join("sub/helper.dll")).expect("read"),
            b"nested"
        );
    }

    #[test]
    fn rejects_parent_directory_entries() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("evil.jar");
        write_zip(&archive, &[("../escape.txt", b"evil"), ("ok.dll", b"ok")]);
        let target = dir.path().join("natives");

        let count = extract_natives(&archive, &target, &[]).expect("extract");

        assert_eq!(count, 1);
        assert!(target.join("ok.dll").exists());
        assert!(!dir.path().join("escape.txt").exists());
    }

    #[test]
    fn invalid_archive_is_an_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("broken.jar");
        std::fs::write(&archive, b"not a zip").expect("write");

        assert!(extract_natives(&archive, &dir.path().join("natives"), &[]).is_err());
    }
}
