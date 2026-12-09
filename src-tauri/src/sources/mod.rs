//! Free asset libraries: shared catalog types, licenses and size handling.
pub mod ambientcg;
pub mod catalog;
pub mod commands;
pub mod fetchfile;
pub mod folder;
pub mod polyhaven;

use serde::{Deserialize, Serialize};

/// A free asset library the app can browse and download from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LibraryId {
    PolyHaven,
    AmbientCg,
}

impl LibraryId {
    /// Folder name inside the free-library folder.
    pub fn folder(self) -> &'static str {
        match self {
            LibraryId::PolyHaven => "PolyHaven",
            LibraryId::AmbientCg => "ambientCG",
        }
    }
    /// Short id used for the catalog cache file, queue keys and the UI.
    pub fn key(self) -> &'static str {
        match self {
            LibraryId::PolyHaven => "polyhaven",
            LibraryId::AmbientCg => "ambientcg",
        }
    }
    pub fn parse(s: &str) -> Option<LibraryId> {
        [LibraryId::PolyHaven, LibraryId::AmbientCg]
            .into_iter()
            .find(|l| l.key() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Material,
    Hdri,
    Model,
    Decal,
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct License {
    pub slug: String,
    pub label: String,
    pub url: String,
    /// May be used in something sold or published commercially.
    pub commercial: bool,
    /// The author must be credited.
    pub attribution: bool,
}

/// One asset in a library's catalog, in the shape every library shares (and project 2 searches).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogItem {
    pub source: LibraryId,
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub categories: Vec<String>,
    pub tags: Vec<String>,
    pub thumbnail: Option<String>,
    pub page_url: String,
    pub author: Option<String>,
    pub license: License,
    pub sizes: Vec<String>,
}

/// A file to fetch for an asset, placed at `rel_path` inside the size folder.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedFile {
    pub url: String,
    pub rel_path: String,
    pub size: Option<u64>,
    pub md5: Option<String>,
    /// A zip to extract into the size folder (then deleted).
    pub unzip: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DownloadPlan {
    pub resolved_size: String,
    pub files: Vec<PlannedFile>,
}

pub const SIZES: [&str; 4] = ["1K", "2K", "4K", "8K"];

pub fn license_from_slug(slug: &str) -> License {
    let (label, url, commercial, attribution) = match slug {
        "cc0" => (
            "CC0 1.0",
            "https://creativecommons.org/publicdomain/zero/1.0/",
            true,
            false,
        ),
        "by" => (
            "CC BY 4.0",
            "https://creativecommons.org/licenses/by/4.0/",
            true,
            true,
        ),
        "by-sa" => (
            "CC BY-SA 4.0",
            "https://creativecommons.org/licenses/by-sa/4.0/",
            true,
            true,
        ),
        "by-nd" => (
            "CC BY-ND 4.0",
            "https://creativecommons.org/licenses/by-nd/4.0/",
            true,
            true,
        ),
        "by-nc" => (
            "CC BY-NC 4.0",
            "https://creativecommons.org/licenses/by-nc/4.0/",
            false,
            true,
        ),
        "by-nc-sa" => (
            "CC BY-NC-SA 4.0",
            "https://creativecommons.org/licenses/by-nc-sa/4.0/",
            false,
            true,
        ),
        "by-nc-nd" => (
            "CC BY-NC-ND 4.0",
            "https://creativecommons.org/licenses/by-nc-nd/4.0/",
            false,
            true,
        ),
        "ed" => ("Editorial", "", false, true),
        _ => ("Unknown license", "", false, true),
    };
    License {
        slug: slug.to_string(),
        label: label.into(),
        url: url.into(),
        commercial,
        attribution,
    }
}

pub(crate) fn size_num(s: &str) -> Option<u32> {
    s.strip_suffix(['K', 'k'])?.parse().ok()
}

/// The size to download: the picked one if offered, else the largest below it, else the smallest.
pub fn resolve_size(available: &[String], picked: &str) -> Option<String> {
    let want = size_num(picked)?;
    let mut sized: Vec<(u32, &String)> = available
        .iter()
        .filter_map(|s| size_num(s).map(|n| (n, s)))
        .collect();
    sized.sort_by_key(|(n, _)| *n);
    sized
        .iter()
        .rev()
        .find(|(n, _)| *n <= want)
        .or(sized.first())
        .map(|(_, s)| (*s).clone())
}

/// Identifies the app to the libraries' APIs (Poly Haven requires it).
pub fn user_agent() -> String {
    format!(
        "AssetAtlas/{} (+https://github.com/renatofrlopes/asset-atlas)",
        env!("CARGO_PKG_VERSION")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licenses_map_commercial_and_attribution() {
        let l = license_from_slug("cc0");
        assert!(l.commercial && !l.attribution);
        let l = license_from_slug("by");
        assert!(l.commercial && l.attribution);
        for s in ["by-sa", "by-nd"] {
            let l = license_from_slug(s);
            assert!(l.commercial && l.attribution);
        }
        for s in ["by-nc", "by-nc-sa", "by-nc-nd", "ed"] {
            assert!(!license_from_slug(s).commercial);
        }
        assert!(!license_from_slug("something-new").commercial); // unknown = not commercial
    }

    #[test]
    fn resolve_size_exact_then_largest_below_then_smallest() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            resolve_size(&v(&["1K", "2K", "4K"]), "2K").as_deref(),
            Some("2K")
        );
        assert_eq!(
            resolve_size(&v(&["1K", "2K", "4K"]), "8K").as_deref(),
            Some("4K")
        );
        assert_eq!(resolve_size(&v(&["4K", "8K"]), "1K").as_deref(), Some("4K"));
        assert_eq!(resolve_size(&v(&[]), "2K"), None);
    }

    #[test]
    fn user_agent_names_app_and_repo() {
        assert!(user_agent().starts_with(&format!(
            "AssetAtlas/{} (+https://github.com/renatofrlopes/",
            env!("CARGO_PKG_VERSION")
        )));
    }

    #[test]
    fn library_ids_roundtrip() {
        for l in [LibraryId::PolyHaven, LibraryId::AmbientCg] {
            assert_eq!(LibraryId::parse(l.key()), Some(l));
        }
        assert_eq!(LibraryId::PolyHaven.folder(), "PolyHaven");
        assert_eq!(LibraryId::AmbientCg.folder(), "ambientCG");
    }
}
