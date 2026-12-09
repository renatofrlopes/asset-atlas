//! Fetching each library's catalog and caching it locally (refreshed at most daily).
use super::{CatalogItem, LibraryId, ambientcg, polyhaven, user_agent};
use crate::error::AppError;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_AGE_SECS: u64 = 24 * 60 * 60;
const MAX_PAGES: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedCatalog {
    /// Unix seconds.
    pub fetched_at: u64,
    pub items: Vec<CatalogItem>,
}

fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("catalogs")
}

pub fn load(data_dir: &Path, lib: LibraryId) -> Option<CachedCatalog> {
    let text = std::fs::read_to_string(dir(data_dir).join(format!("{}.json", lib.key()))).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn save(data_dir: &Path, lib: LibraryId, c: &CachedCatalog) -> std::io::Result<()> {
    crate::config::write_json(&dir(data_dir), &format!("{}.json", lib.key()), c)
}

pub fn is_stale(c: &CachedCatalog, now: u64) -> bool {
    now.saturating_sub(c.fetched_at) > MAX_AGE_SECS
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Applies a fetch result: a new catalog is saved; a failure keeps the cached one (if any) and
/// returns a note for the UI.
pub fn refresh(
    data_dir: &Path,
    lib: LibraryId,
    fetched: Result<Vec<CatalogItem>, AppError>,
    now: u64,
) -> (Option<CachedCatalog>, Option<String>) {
    match fetched {
        Ok(items) => {
            let c = CachedCatalog {
                fetched_at: now,
                items,
            };
            if let Err(e) = save(data_dir, lib, &c) {
                log::warn!("couldn't save the {} catalog: {e}", lib.key());
            }
            (Some(c), None)
        }
        Err(e) => (load(data_dir, lib), Some(format!("Couldn't refresh: {e}"))),
    }
}

pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(user_agent())
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .unwrap_or_default()
}

pub async fn get_json(http: &reqwest::Client, url: &str) -> Result<serde_json::Value, AppError> {
    let net = |e: reqwest::Error| AppError::Network(e.to_string());
    let bytes = http
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(net)?
        .bytes()
        .await
        .map_err(net)?;
    serde_json::from_slice(&bytes).map_err(|e| AppError::Network(format!("unexpected reply: {e}")))
}

/// The whole catalog of `lib`, fetched from its API.
pub async fn fetch(http: &reqwest::Client, lib: LibraryId) -> Result<Vec<CatalogItem>, AppError> {
    match lib {
        LibraryId::PolyHaven => {
            let mut all = serde_json::Map::new();
            for t in ["hdris", "textures", "models"] {
                let page = get_json(http, &format!("{}/assets?type={t}", polyhaven::API)).await?;
                if let serde_json::Value::Object(m) = page {
                    all.extend(m);
                }
            }
            Ok(polyhaven::parse_catalog(&serde_json::Value::Object(all)))
        }
        LibraryId::AmbientCg => {
            let mut items = vec![];
            let mut next = Some(format!(
                "{}?limit=500&include=title,tags,type,thumbnails,url",
                ambientcg::API
            ));
            let mut pages = 0;
            while let Some(url) = next.take() {
                let (mut page, n) = ambientcg::parse_page(&get_json(http, &url).await?);
                items.append(&mut page);
                pages += 1;
                if pages < MAX_PAGES {
                    next = n;
                }
            }
            Ok(items)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::AppError;
    use crate::sources::{CatalogItem, Kind, LibraryId, license_from_slug};

    fn item(id: &str) -> CatalogItem {
        CatalogItem {
            source: LibraryId::PolyHaven,
            id: id.into(),
            title: id.into(),
            kind: Kind::Material,
            categories: vec![],
            tags: vec![],
            thumbnail: None,
            page_url: String::new(),
            author: None,
            license: license_from_slug("cc0"),
            sizes: vec![],
        }
    }

    #[test]
    fn catalog_roundtrip_and_corrupt_is_none() {
        let d = tempfile::tempdir().unwrap();
        let c = CachedCatalog {
            fetched_at: 100,
            items: vec![item("a"), item("b")],
        };
        save(d.path(), LibraryId::PolyHaven, &c).unwrap();
        let back = load(d.path(), LibraryId::PolyHaven).unwrap();
        assert_eq!(back.fetched_at, 100);
        assert_eq!(back.items, c.items);
        assert!(load(d.path(), LibraryId::AmbientCg).is_none());
        std::fs::write(d.path().join("catalogs").join("polyhaven.json"), "{nope").unwrap();
        assert!(load(d.path(), LibraryId::PolyHaven).is_none());
    }

    #[test]
    fn stale_after_24h() {
        let c = CachedCatalog {
            fetched_at: 1_000,
            items: vec![],
        };
        assert!(!is_stale(&c, 1_000 + 86_399));
        assert!(is_stale(&c, 1_000 + 86_401));
    }

    #[test]
    fn fetch_failure_keeps_cache() {
        let d = tempfile::tempdir().unwrap();
        let old = CachedCatalog {
            fetched_at: 5,
            items: vec![item("old")],
        };
        save(d.path(), LibraryId::PolyHaven, &old).unwrap();
        let before = std::fs::read(d.path().join("catalogs/polyhaven.json")).unwrap();

        let (c, note) = refresh(
            d.path(),
            LibraryId::PolyHaven,
            Err(AppError::Network("offline".into())),
            999,
        );
        assert_eq!(c.unwrap().items, old.items);
        assert!(note.unwrap().starts_with("Couldn't refresh"));
        assert_eq!(
            std::fs::read(d.path().join("catalogs/polyhaven.json")).unwrap(),
            before
        );

        let (c, note) = refresh(d.path(), LibraryId::PolyHaven, Ok(vec![item("new")]), 999);
        let c = c.unwrap();
        assert_eq!(c.items[0].id, "new");
        assert_eq!(c.fetched_at, 999);
        assert!(note.is_none());
        assert_eq!(
            load(d.path(), LibraryId::PolyHaven).unwrap().items[0].id,
            "new"
        );
    }

    #[test]
    fn fetch_failure_without_cache_is_none() {
        let d = tempfile::tempdir().unwrap();
        let (c, note) = refresh(
            d.path(),
            LibraryId::AmbientCg,
            Err(AppError::Network("offline".into())),
            1,
        );
        assert!(c.is_none());
        assert!(note.is_some());
    }

    /// Hits the real APIs; run by hand with `cargo test --lib live_catalogs -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn live_catalogs() {
        let http = http_client();
        for lib in [LibraryId::PolyHaven, LibraryId::AmbientCg] {
            let items = fetch(&http, lib).await.unwrap();
            println!(
                "{}: {} items, first: {:?}",
                lib.key(),
                items.len(),
                items.first().map(|i| (&i.title, i.kind, &i.sizes))
            );
            assert!(items.len() > 100);
            assert!(
                items
                    .iter()
                    .all(|i| !i.id.is_empty() && !i.title.is_empty())
            );
            assert!(items.iter().filter(|i| i.thumbnail.is_some()).count() > items.len() / 2);
        }
    }
}
