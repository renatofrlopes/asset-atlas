//! Persistent app configuration.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub vault_override: Option<PathBuf>,
    pub max_concurrent_assets: u8,
    pub extra_projects: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            vault_override: None,
            max_concurrent_assets: 3,
            extra_projects: vec![],
        }
    }
}

impl Config {
    pub fn load(dir: &Path) -> Config {
        std::fs::read_to_string(dir.join("config.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        write_json(dir, "config.json", self)
    }
}

pub fn app_data_dir() -> PathBuf {
    let d = dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("fab-multi-downloader");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Atomically writes `value` as JSON to `dir/name` (temp file + rename).
pub fn write_json<T: Serialize>(dir: &Path, name: &str, value: &T) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(tmp, dir.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_and_corrupt_default() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Config::load(d.path()).max_concurrent_assets, 3);
        let c = Config {
            vault_override: Some(PathBuf::from("X:\\v")),
            max_concurrent_assets: 5,
            extra_projects: vec![PathBuf::from("E:\\P\\P.uproject")],
        };
        c.save(d.path()).unwrap();
        assert_eq!(Config::load(d.path()), c);
        std::fs::write(d.path().join("config.json"), "{not json").unwrap();
        assert_eq!(Config::load(d.path()), Config::default());
    }
}
