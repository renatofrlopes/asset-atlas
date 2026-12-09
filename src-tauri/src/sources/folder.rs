//! The free-library folder: `<root>/<Library>/<id>/<size>/`, with markers for finished and
//! unfinished downloads and a license file per asset size.
use super::{CatalogItem, LibraryId};
use crate::download::safe_join;
use crate::error::AppError;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Written last, when every file of a size is in place.
pub const DONE: &str = ".assetatlas.json";
/// Present while a size is being downloaded.
pub const INCOMPLETE: &str = ".assetatlas-incomplete";

pub fn size_dir(root: &Path, lib: LibraryId, id: &str, size: &str) -> Result<PathBuf, AppError> {
    if id.contains(['/', '\\']) || size.contains(['/', '\\']) {
        return Err(AppError::Other(format!("Unsafe asset id: {id}")));
    }
    safe_join(&root.join(lib.folder()), &format!("{id}/{size}"))
}

#[derive(Default, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetState {
    pub complete: Vec<String>,
    pub incomplete: Vec<String>,
}

fn subdirs(p: &Path) -> impl Iterator<Item = (String, PathBuf)> {
    std::fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
}

/// Which sizes of which assets are downloaded (or half-downloaded) in the library folder.
/// True when a size folder finished downloading (its DONE marker exists).
pub fn is_complete(dir: &Path) -> bool {
    dir.join(DONE).is_file()
}

pub fn scan(root: &Path, lib: LibraryId) -> HashMap<String, AssetState> {
    let mut out = HashMap::new();
    for (id, asset_dir) in subdirs(&root.join(lib.folder())) {
        let mut st = AssetState::default();
        for (size, dir) in subdirs(&asset_dir) {
            if dir.join(DONE).is_file() {
                st.complete.push(size);
            } else if dir.join(INCOMPLETE).is_file() {
                st.incomplete.push(size);
            }
        }
        if !st.complete.is_empty() || !st.incomplete.is_empty() {
            out.insert(id, st);
        }
    }
    out
}

pub fn license_text(item: &CatalogItem) -> String {
    let lib = match item.source {
        LibraryId::PolyHaven => "Poly Haven",
        LibraryId::AmbientCg => "ambientCG",
    };
    let by = item
        .author
        .as_deref()
        .map(|a| format!(" by {a}"))
        .unwrap_or_default();
    let mut t = format!(
        "{}{by}\nFrom {lib}: {}\n\nLicense: {}\n",
        item.title, item.page_url, item.license.label
    );
    if !item.license.url.is_empty() {
        t += &format!("{}\n", item.license.url);
    }
    t += &format!(
        "Commercial use: {}\nAttribution required: {}\n\nCredit: \"{}\"{by}, {lib} ({}), {}\n",
        if item.license.commercial { "yes" } else { "no" },
        if item.license.attribution {
            "yes"
        } else {
            "no (appreciated)"
        },
        item.title,
        item.page_url,
        item.license.label
    );
    t
}

/// Marks a size as complete: writes LICENSE.txt, then the DONE marker, then removes INCOMPLETE.
pub fn finish(
    dir: &Path,
    item: &CatalogItem,
    size: &str,
    files: &[String],
) -> Result<(), AppError> {
    std::fs::write(dir.join("LICENSE.txt"), license_text(item))?;
    let meta = serde_json::json!({
        "source": item.source,
        "id": item.id,
        "title": item.title,
        "size": size,
        "license": item.license,
        "pageUrl": item.page_url,
        "files": files,
    });
    crate::config::write_json(dir, DONE, &meta)?;
    match std::fs::remove_file(dir.join(INCOMPLETE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::{CatalogItem, Kind, LibraryId, license_from_slug};

    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"").unwrap();
    }
    fn item() -> CatalogItem {
        CatalogItem {
            source: LibraryId::PolyHaven,
            id: "rock_wall_08".into(),
            title: "Rock Wall 08".into(),
            kind: Kind::Material,
            categories: vec![],
            tags: vec![],
            thumbnail: None,
            page_url: "https://polyhaven.com/a/rock_wall_08".into(),
            author: Some("Amal Kumar".into()),
            license: license_from_slug("cc0"),
            sizes: vec!["2K".into()],
        }
    }

    #[test]
    fn scan_reports_complete_and_incomplete_sizes() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        touch(&r.join("PolyHaven/a/2K").join(DONE));
        touch(&r.join("PolyHaven/a/4K").join(DONE));
        touch(&r.join("PolyHaven/b/2K").join(INCOMPLETE));
        touch(&r.join("PolyHaven/c/2K/whatever.png"));
        let s = scan(r, LibraryId::PolyHaven);
        let mut a = s["a"].complete.clone();
        a.sort();
        assert_eq!(a, vec!["2K", "4K"]);
        assert!(s["a"].incomplete.is_empty());
        assert_eq!(s["b"].incomplete, vec!["2K"]);
        assert!(s["b"].complete.is_empty());
        assert!(!s.contains_key("c"));
        assert!(scan(r, LibraryId::AmbientCg).is_empty());
    }

    #[test]
    fn size_dir_rejects_traversal() {
        let d = tempfile::tempdir().unwrap();
        assert!(size_dir(d.path(), LibraryId::PolyHaven, "../x", "2K").is_err());
        assert!(size_dir(d.path(), LibraryId::PolyHaven, "a/../../x", "2K").is_err());
        assert_eq!(
            size_dir(d.path(), LibraryId::PolyHaven, "a", "2K").unwrap(),
            d.path().join("PolyHaven").join("a").join("2K")
        );
    }

    #[test]
    fn license_text_has_credit_line() {
        let t = license_text(&item());
        assert!(t.contains("Rock Wall 08"));
        assert!(t.contains("CC0 1.0"));
        assert!(t.contains("https://polyhaven.com/a/rock_wall_08"));
        assert!(t.lines().any(|l| l.starts_with("Credit:")), "{t}");
    }

    #[test]
    fn finish_writes_done_last_and_clears_incomplete() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("2K");
        touch(&dir.join(INCOMPLETE));
        finish(&dir, &item(), "2K", &["a.png".into()]).unwrap();
        assert!(dir.join(DONE).exists());
        assert!(dir.join("LICENSE.txt").exists());
        assert!(!dir.join(INCOMPLETE).exists());
        let meta: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join(DONE)).unwrap()).unwrap();
        assert_eq!(meta["size"], "2K");
        assert_eq!(meta["files"][0], "a.png");
    }

    #[test]
    fn is_complete_needs_the_done_marker() {
        let d = tempfile::tempdir().unwrap();
        assert!(!is_complete(d.path()));
        std::fs::write(d.path().join(DONE), "{}").unwrap();
        assert!(is_complete(d.path()));
    }
}
