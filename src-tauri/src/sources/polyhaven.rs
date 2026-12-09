//! Poly Haven (https://polyhaven.com): CC0 textures, HDRIs and models through its public API.
use super::{
    CatalogItem, DownloadPlan, Kind, LibraryId, PlannedFile, SIZES, license_from_slug, resolve_size,
};
use serde_json::Value;

pub const API: &str = "https://api.polyhaven.com";
/// Texture maps downloaded for a material (`nor_dx`: Unreal uses DirectX normals). Missing ones are skipped.
const TEXTURE_MAPS: [&str; 7] = [
    "Diffuse",
    "nor_dx",
    "Rough",
    "AO",
    "Displacement",
    "Metal",
    "arm",
];

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// Items from `/assets` (a dict keyed by asset id); several type queries can be merged first.
pub fn parse_catalog(json: &Value) -> Vec<CatalogItem> {
    let Some(map) = json.as_object() else {
        return vec![];
    };
    map.iter()
        .filter_map(|(id, a)| {
            let kind = match a["type"].as_u64()? {
                0 => Kind::Hdri,
                1 => Kind::Material,
                2 => Kind::Model,
                _ => return None,
            };
            let max = a["max_resolution"][0].as_u64().unwrap_or(0);
            let author = a["authors"]
                .as_object()
                .map(|o| o.keys().cloned().collect::<Vec<_>>().join(", "))
                .filter(|s| !s.is_empty());
            Some(CatalogItem {
                source: LibraryId::PolyHaven,
                id: id.clone(),
                title: a["name"].as_str().unwrap_or(id).to_string(),
                kind,
                categories: strings(&a["categories"]),
                tags: strings(&a["tags"]),
                thumbnail: a["thumbnail_url"].as_str().map(String::from),
                page_url: format!("https://polyhaven.com/a/{id}"),
                author,
                license: license_from_slug("cc0"),
                sizes: SIZES
                    .iter()
                    .filter(|s| s.trim_end_matches('K').parse::<u64>().unwrap_or(0) * 1024 <= max)
                    .map(|s| s.to_string())
                    .collect(),
            })
        })
        .collect()
}

fn file(v: &Value, rel_path: String) -> Option<PlannedFile> {
    Some(PlannedFile {
        url: v["url"].as_str()?.to_string(),
        rel_path,
        size: v["size"].as_u64(),
        md5: v["md5"].as_str().map(String::from),
        unzip: false,
    })
}

fn basename(url: &str) -> String {
    url.rsplit('/').next().unwrap_or(url).to_string()
}

fn by_url(v: &Value) -> Option<PlannedFile> {
    file(v, basename(v["url"].as_str()?))
}

/// What to download from `/files/{id}` for `kind` at the picked size (resolved to one the asset has).
pub fn plan_files(kind: Kind, files: &Value, picked: &str) -> Option<DownloadPlan> {
    let sized = match kind {
        Kind::Material => &files["Diffuse"],
        Kind::Model => &files["fbx"],
        Kind::Hdri => &files["hdri"],
        _ => return None,
    };
    let available: Vec<String> = sized
        .as_object()?
        .keys()
        .map(|k| k.to_uppercase())
        .collect();
    let resolved = resolve_size(&available, picked)?;
    let res = resolved.to_lowercase();
    let files_out: Vec<PlannedFile> = match kind {
        Kind::Material => TEXTURE_MAPS
            .iter()
            .filter_map(|m| {
                let r = &files[*m][&res];
                by_url(&r["png"]).or_else(|| by_url(&r["jpg"]))
            })
            .collect(),
        Kind::Model => {
            let fbx = &files["fbx"][&res]["fbx"];
            let mut v = vec![by_url(fbx)?];
            if let Some(inc) = fbx["include"].as_object() {
                v.extend(inc.iter().filter_map(|(path, f)| file(f, path.clone())));
            }
            v
        }
        _ => vec![by_url(&files["hdri"][&res]["hdr"])?],
    };
    (!files_out.is_empty()).then_some(DownloadPlan {
        resolved_size: resolved,
        files: files_out,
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
    fn names(plan: &crate::sources::DownloadPlan) -> Vec<String> {
        let mut v: Vec<String> = plan.files.iter().map(|f| f.rel_path.clone()).collect();
        v.sort();
        v
    }

    #[test]
    fn ph_catalog_maps_kinds_and_sizes() {
        let items = parse_catalog(&fixture("ph_assets.json"));
        assert_eq!(items.len(), 3);
        let rock = items.iter().find(|i| i.id == "rock_wall_08").unwrap();
        assert_eq!(rock.kind, Kind::Material);
        assert_eq!(rock.sizes, vec!["1K", "2K", "4K", "8K"]);
        assert_eq!(rock.title, "Rock Wall 08");
        assert_eq!(rock.page_url, "https://polyhaven.com/a/rock_wall_08");
        assert!(
            rock.thumbnail
                .as_deref()
                .unwrap()
                .starts_with("https://cdn.polyhaven.com/")
        );
        assert_eq!(rock.license.slug, "cc0");
        assert_eq!(rock.author.as_deref(), Some("Amal Kumar"));
        let chair = items.iter().find(|i| i.id == "ArmChair_01").unwrap();
        assert_eq!(chair.kind, Kind::Model);
        assert_eq!(chair.sizes, vec!["1K", "2K", "4K"]);
        let hdri = items.iter().find(|i| i.id == "abandoned_parking").unwrap();
        assert_eq!(hdri.kind, Kind::Hdri);
    }

    #[test]
    fn ph_texture_plan_takes_png_maps_and_dx_normal() {
        let plan = plan_files(Kind::Material, &fixture("ph_files_texture.json"), "1K").unwrap();
        assert_eq!(plan.resolved_size, "1K");
        let n = names(&plan);
        assert_eq!(n.len(), 6, "{n:?}"); // Diffuse, nor_dx, Rough, AO, Displacement, arm
        assert!(n.iter().all(|f| f.ends_with(".png")), "{n:?}");
        assert!(n.iter().any(|f| f.contains("nor_dx")), "{n:?}");
        assert!(!n.iter().any(|f| f.contains("nor_gl")), "{n:?}");
        assert!(
            plan.files
                .iter()
                .all(|f| f.md5.is_some() && f.size.is_some() && !f.unzip)
        );
    }

    #[test]
    fn ph_texture_plan_falls_back_to_jpg_when_png_missing() {
        let plan = plan_files(Kind::Material, &fixture("ph_files_texture.json"), "2K").unwrap();
        let rough: Vec<_> = plan
            .files
            .iter()
            .filter(|f| f.rel_path.contains("rough"))
            .collect();
        assert_eq!(rough.len(), 1);
        assert!(rough[0].rel_path.ends_with(".jpg"));
        assert_eq!(
            plan.files
                .iter()
                .filter(|f| f.rel_path.ends_with(".png"))
                .count(),
            5
        );
    }

    #[test]
    fn ph_model_plan_includes_dependencies() {
        let files = fixture("ph_files_model.json");
        let plan = plan_files(Kind::Model, &files, "2K").unwrap();
        let includes = files["fbx"]["2k"]["fbx"]["include"].as_object().unwrap();
        assert_eq!(plan.files.len(), 1 + includes.len());
        assert!(plan.files[0].rel_path.ends_with(".fbx"));
        for k in includes.keys() {
            assert!(plan.files.iter().any(|f| &f.rel_path == k), "missing {k}");
        }
    }

    #[test]
    fn ph_hdri_plan_resolves_down() {
        let plan = plan_files(Kind::Hdri, &fixture("ph_files_hdri.json"), "8K").unwrap();
        assert_eq!(plan.resolved_size, "4K");
        assert_eq!(plan.files.len(), 1);
        assert!(
            plan.files[0].rel_path.ends_with("_4k.hdr"),
            "{:?}",
            plan.files[0]
        );
    }
}
