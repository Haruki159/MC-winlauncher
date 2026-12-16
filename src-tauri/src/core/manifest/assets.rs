use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::core::download::DownloadItem;

pub const MOJANG_RESOURCES_URL: &str = "https://resources.download.minecraft.net";

/// Asset index as stored in `shared/assets/indexes/<id>.json`.
/// Keys keep the original snake_case names used by Mojang.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AssetIndex {
    /// Legacy indexes: objects must be copied to `<game dir>/resources/<name>`.
    #[serde(default, rename = "virtual")]
    pub virtual_assets: bool,
    /// Legacy flag (pre-1.7) with the same effect as `virtual`.
    #[serde(default)]
    pub map_to_resources: bool,
    #[serde(default)]
    pub objects: HashMap<String, AssetObject>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetObject {
    /// SHA-1 of the object; also its file name under `assets/objects/<first two hex>/`.
    pub hash: String,
    pub size: u64,
}

/// Builds one download item per unique asset object. Objects are addressed by
/// their SHA-1, so the hash doubles as the integrity checksum.
pub fn asset_download_items(index: &AssetIndex, objects_dir: &Path) -> Vec<DownloadItem> {
    let mut unique: HashMap<&str, &AssetObject> = HashMap::new();
    for object in index.objects.values() {
        unique.entry(object.hash.as_str()).or_insert(object);
    }

    unique
        .into_values()
        .filter_map(|object| {
            let prefix = object.hash.get(..2)?;
            Some(DownloadItem {
                url: format!("{MOJANG_RESOURCES_URL}/{prefix}/{}", object.hash),
                destination: objects_dir.join(prefix).join(&object.hash),
                sha1: Some(object.hash.clone()),
                size: Some(object.size),
            })
        })
        .collect()
}

/// Maps logical asset names to their object files for legacy (`virtual` /
/// `map_to_resources`) indexes. Entries with unsafe path components are skipped.
pub fn legacy_asset_mappings(
    index: &AssetIndex,
    objects_dir: &Path,
) -> Vec<(std::path::PathBuf, std::path::PathBuf)> {
    let mut mappings = Vec::new();
    for (name, object) in &index.objects {
        let Some(prefix) = object.hash.get(..2) else {
            continue;
        };
        let relative = Path::new(name);
        if relative
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
        {
            tracing::warn!(name, "skipping unsafe legacy asset name");
            continue;
        }
        mappings.push((
            objects_dir.join(prefix).join(&object.hash),
            relative.to_path_buf(),
        ));
    }
    mappings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_index_parses_mojang_json() {
        let index: AssetIndex = serde_json::from_str(
            r#"{
                "objects": {
                    "minecraft/sounds/a.ogg": {"hash": "abc123", "size": 10},
                    "minecraft/sounds/b.ogg": {"hash": "def456", "size": 20}
                },
                "virtual": true
            }"#,
        )
        .expect("valid index");
        assert!(index.virtual_assets);
        assert!(!index.map_to_resources);
        assert_eq!(index.objects.len(), 2);
    }

    #[test]
    fn download_items_are_deduplicated_by_hash() {
        let index: AssetIndex = serde_json::from_str(
            r#"{
                "objects": {
                    "a": {"hash": "0123456789abcdef0123456789abcdef01234567", "size": 5},
                    "b": {"hash": "0123456789abcdef0123456789abcdef01234567", "size": 5},
                    "c": {"hash": "fedcba9876543210fedcba9876543210fedcba98", "size": 7}
                }
            }"#,
        )
        .expect("valid index");

        let items = asset_download_items(&index, Path::new("/assets/objects"));
        assert_eq!(items.len(), 2);
        let first = items
            .iter()
            .find(|item| item.sha1.as_deref() == Some("0123456789abcdef0123456789abcdef01234567"))
            .expect("first object");
        assert_eq!(
            first.url,
            "https://resources.download.minecraft.net/01/0123456789abcdef0123456789abcdef01234567"
        );
        assert!(first
            .destination
            .ends_with("01/0123456789abcdef0123456789abcdef01234567"));
        assert_eq!(first.size, Some(5));
    }

    #[test]
    fn legacy_mappings_skip_unsafe_names() {
        let index: AssetIndex = serde_json::from_str(
            r#"{
                "virtual": true,
                "objects": {
                    "minecraft/lang/ru.json": {"hash": "aabbcc", "size": 1},
                    "../escape.txt": {"hash": "ddeeff", "size": 1}
                }
            }"#,
        )
        .expect("valid index");

        let mappings = legacy_asset_mappings(&index, Path::new("objects"));
        assert_eq!(mappings.len(), 1);
        assert_eq!(mappings[0].1, Path::new("minecraft/lang/ru.json"));
    }
}
