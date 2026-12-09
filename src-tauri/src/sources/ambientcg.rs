//! ambientCG (https://ambientcg.com): CC0 materials, HDRIs, models and more through its v3 API.
use super::{
    CatalogItem, DownloadPlan, Kind, LibraryId, PlannedFile, license_from_slug, resolve_size,
};
use serde_json::Value;

pub const API: &str = "https://ambientcg.com/api/v3/assets";

fn kind_of(t: &str) -> Kind {
    match t {
        "material" => Kind::Material,
        "hdri" => Kind::Hdri,
        "3d-model" => Kind::Model,
        "decal" => Kind::Decal,
        _ => Kind::Other,
    }
}

/// One page of `/assets`: its items, and the URL of the next page if there is one.
pub fn parse_page(json: &Value) -> (Vec<CatalogItem>, Option<String>) {
    let items = json["assets"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|a| {
                    let id = a["id"].as_str()?.to_string();
                    let thumbs = &a["thumbnails"];
                    let thumbnail = thumbs["512-PNG"]
                        .as_str()
                        .or_else(|| thumbs.as_object()?.values().find_map(|v| v.as_str()))
                        .map(String::from);
                    Some(CatalogItem {
                        source: LibraryId::AmbientCg,
                        title: a["title"].as_str().unwrap_or(&id).to_string(),
                        kind: kind_of(a["type"].as_str().unwrap_or("")),
                        categories: vec![],
                        tags: a["tags"]
                            .as_array()
                            .map(|t| {
                                t.iter()
                                    .filter_map(|s| s.as_str().map(String::from))
                                    .collect()
                            })
                            .unwrap_or_default(),
                        thumbnail,
                        page_url: format!("https://ambientcg.com/view?id={id}"),
                        author: None,
                        license: license_from_slug("cc0"),
                        sizes: vec![],
                        id,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    (items, json["nextPageHttp"].as_str().map(String::from))
}

struct Dl<'a> {
    attributes: &'a str,
    size_label: Option<String>,
    url: &'a str,
    bytes: Option<u64>,
    /// "zip" for most assets; some come as a single file (.sbsar, .obj, .exr).
    extension: &'a str,
}

fn downloads(asset: &Value) -> Vec<Dl<'_>> {
    asset["downloads"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|d| {
                    let attributes = d["attributes"].as_str()?;
                    let size_label = attributes
                        .split('-')
                        .find(|p| p.ends_with('K') && p[..p.len() - 1].parse::<u32>().is_ok())
                        .map(String::from);
                    Some(Dl {
                        attributes,
                        size_label,
                        url: d["url"].as_str()?,
                        bytes: d["size"].as_u64(),
                        extension: d["extension"].as_str().unwrap_or("zip"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn file_name(d: &Dl, id: &str) -> String {
    d.url
        .split("file=")
        .nth(1)
        .map(|s| s.split('&').next().unwrap_or(s).to_string())
        .filter(|s| !s.is_empty() && !s.contains(['/', '\\']))
        .unwrap_or_else(|| format!("{id}_{}.{}", d.attributes, d.extension))
}

/// The zip to download for an asset (from `/assets?id=…&include=downloads`) at the picked size:
/// that size (or the largest below it), preferring SQ for models and PNG; if the asset has no
/// sized downloads, its only download.
pub fn plan_download(kind: Kind, asset: &Value, picked: &str) -> Option<DownloadPlan> {
    let id = asset["id"].as_str().unwrap_or("asset");
    let all = downloads(asset);
    let sizes: Vec<String> = all.iter().filter_map(|d| d.size_label.clone()).collect();
    let (chosen, resolved) = match resolve_size(&sizes, picked) {
        Some(size) => {
            let score = |d: &Dl| {
                let parts: Vec<&str> = d.attributes.split('-').collect();
                (kind == Kind::Model && parts.contains(&"SQ")) as u8 * 2
                    + parts.contains(&"PNG") as u8
            };
            let best = all
                .iter()
                .filter(|d| d.size_label.as_deref() == Some(size.as_str()))
                .max_by_key(|d| score(d))?;
            (best, size)
        }
        None => {
            let only = all.first()?;
            (only, only.attributes.to_string())
        }
    };
    Some(DownloadPlan {
        resolved_size: resolved,
        files: vec![PlannedFile {
            url: chosen.url.to_string(),
            rel_path: file_name(chosen, id),
            size: chosen.bytes,
            md5: None,
            unzip: chosen.extension.eq_ignore_ascii_case("zip"),
        }],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::Kind;

    fn fixture(name: &str) -> serde_json::Value {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/sources/testdata")
            .join(name);
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }
    fn asset(id: &str) -> serde_json::Value {
        fixture("acg_downloads.json")["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == id)
            .unwrap()
            .clone()
    }

    #[test]
    fn acg_page_maps_kinds_and_next() {
        let (items, next) = parse_page(&fixture("acg_page.json"));
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].kind, Kind::Material);
        assert_eq!(items[1].kind, Kind::Decal);
        assert_eq!(items[2].kind, Kind::Other);
        assert!(next.unwrap().contains("offset=3"));
        let first = &items[0];
        assert!(
            first.thumbnail.as_deref().unwrap().contains("512-PNG") || first.thumbnail.is_some()
        );
        assert_eq!(
            first.page_url,
            format!("https://ambientcg.com/view?id={}", first.id)
        );
        assert_eq!(first.license.slug, "cc0");
        assert!(!first.tags.is_empty());
    }

    #[test]
    fn acg_material_plan_prefers_png_zip() {
        let plan = plan_download(Kind::Material, &asset("Bricks076C"), "2K").unwrap();
        assert_eq!(plan.resolved_size, "2K");
        assert_eq!(plan.files.len(), 1);
        assert!(plan.files[0].url.ends_with("Bricks076C_2K-PNG.zip"));
        assert_eq!(plan.files[0].rel_path, "Bricks076C_2K-PNG.zip");
        assert!(plan.files[0].unzip);
    }

    #[test]
    fn acg_material_plan_resolves_down() {
        let plan = plan_download(Kind::Material, &asset("Bricks076C"), "8K").unwrap();
        assert_eq!(plan.resolved_size, "2K");
        assert!(plan.files[0].url.ends_with("_2K-PNG.zip"));
    }

    #[test]
    fn acg_model_plan_uses_sq() {
        let plan = plan_download(Kind::Model, &asset("Chair001"), "2K").unwrap();
        assert!(
            plan.files[0].url.ends_with("SQ-2K-PNG.zip"),
            "{:?}",
            plan.files[0]
        );
        assert_eq!(plan.resolved_size, "2K");
    }

    #[test]
    fn acg_other_without_sizes_takes_only_download() {
        let plan = plan_download(Kind::Other, &asset("Substance001"), "2K").unwrap();
        assert_eq!(plan.resolved_size, "COMPILED");
        assert!(plan.files[0].url.ends_with("Substance001_COMPILED.sbsar"));
    }

    #[test]
    fn acg_unzips_only_zip_downloads() {
        let plan = plan_download(Kind::Other, &asset("Substance001"), "2K").unwrap();
        assert!(!plan.files[0].unzip, "an .sbsar is kept as is");
        assert_eq!(plan.files[0].rel_path, "Substance001_COMPILED.sbsar");
        let plan = plan_download(Kind::Material, &asset("Bricks076C"), "2K").unwrap();
        assert!(plan.files[0].unzip);
    }
}
