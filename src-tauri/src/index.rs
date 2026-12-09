//! Record of assets this app downloaded.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexEntry {
    pub artifact_id: String,
    pub build_version: String,
    pub engine_version: String,
    pub folder: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DownloadIndex(pub HashMap<String, IndexEntry>);

impl DownloadIndex {
    /// Entries for one asset, one per engine version.
    fn key(asset_id: &str, engine_version: &str) -> String {
        format!("{asset_id}|{engine_version}")
    }
    pub fn entries(&self, asset_id: &str) -> Vec<&IndexEntry> {
        let prefix = format!("{asset_id}|");
        let mut v: Vec<&IndexEntry> = self
            .0
            .iter()
            .filter(|(k, _)| k.starts_with(&prefix))
            .map(|(_, e)| e)
            .collect();
        v.sort_by(|a, b| a.engine_version.cmp(&b.engine_version));
        v
    }
    pub fn get(&self, asset_id: &str, engine_version: &str) -> Option<&IndexEntry> {
        self.entries(asset_id)
            .into_iter()
            .find(|e| e.engine_version == engine_version)
    }
    pub fn insert(&mut self, asset_id: &str, entry: IndexEntry) {
        self.0
            .insert(Self::key(asset_id, &entry.engine_version), entry);
    }
    /// Loads `index.json`; entries from older versions (keyed by asset id only)
    /// are re-keyed as `asset|engine version`.
    pub fn load(dir: &Path) -> DownloadIndex {
        let raw: HashMap<String, IndexEntry> = std::fs::read_to_string(dir.join("index.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut idx = DownloadIndex::default();
        for (k, e) in raw {
            let asset = k.split_once('|').map_or(k.as_str(), |(a, _)| a).to_string();
            idx.insert(&asset, e);
        }
        idx
    }
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        crate::config::write_json(dir, "index.json", self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(ver: &str) -> IndexEntry {
        IndexEntry {
            artifact_id: "art".into(),
            build_version: "b".into(),
            engine_version: ver.into(),
            folder: format!("T UE_{ver}"),
        }
    }

    #[test]
    fn keeps_one_entry_per_engine_version() {
        let mut i = DownloadIndex::default();
        i.insert("a1", entry("5.6"));
        i.insert("a1", entry("5.7"));
        i.insert("a1", entry("5.7"));
        assert_eq!(i.entries("a1").len(), 2);
        assert_eq!(i.get("a1", "5.6").unwrap().folder, "T UE_5.6");
        assert!(i.get("a2", "5.6").is_none());
    }

    #[test]
    fn migrates_old_asset_only_keys() {
        let d = tempfile::tempdir().unwrap();
        let old = serde_json::json!({ "a1": entry("5.7") });
        std::fs::write(d.path().join("index.json"), old.to_string()).unwrap();
        let mut i = DownloadIndex::load(d.path());
        assert_eq!(i.get("a1", "5.7").unwrap().folder, "T UE_5.7");
        i.insert("a1", entry("5.8"));
        assert_eq!(i.entries("a1").len(), 2, "old entry not overwritten");
    }

    #[test]
    fn index_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        assert!(DownloadIndex::load(d.path()).0.is_empty());
        let mut i = DownloadIndex::default();
        i.insert("a1", entry("5.7"));
        i.save(d.path()).unwrap();
        assert_eq!(DownloadIndex::load(d.path()), i);
    }
}
