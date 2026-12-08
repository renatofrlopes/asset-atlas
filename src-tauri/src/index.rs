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
    pub fn load(dir: &Path) -> DownloadIndex {
        std::fs::read_to_string(dir.join("index.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        crate::config::write_json(dir, "index.json", self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        assert!(DownloadIndex::load(d.path()).0.is_empty());
        let mut i = DownloadIndex::default();
        i.0.insert(
            "a1".into(),
            IndexEntry {
                artifact_id: "art".into(),
                build_version: "b".into(),
                engine_version: "5.7".into(),
                folder: "T UE_5.7".into(),
            },
        );
        i.save(d.path()).unwrap();
        assert_eq!(DownloadIndex::load(d.path()), i);
    }
}
