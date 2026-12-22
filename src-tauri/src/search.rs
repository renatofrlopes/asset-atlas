//! Combined search over the Fab library and the free-library catalogs.
use crate::sources::{CatalogItem, LibraryId};
use egs_api::api::types::fab_library::FabLibrary;
use serde::Serialize;

/// One searchable asset. `strong` and `weak` are lowercased.
#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    /// "fab", "polyhaven" or "ambientcg".
    pub source: String,
    pub id: String,
    pub title: String,
    /// Title, categories, and for free assets id and tags.
    pub strong: String,
    /// Fab description as plain text (empty for free assets).
    pub weak: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub source: String,
    pub id: String,
    /// 1: every word in title/categories/tags. 2: some word only in the description.
    pub tier: u8,
}

/// Longest description kept for search, in characters.
const MAX_WEAK: usize = 4000;

/// Plain text from an HTML description: tags, entities and links removed.
pub fn strip_html(s: &str) -> String {
    let mut text = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => {
                in_tag = true;
                text.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    let text = decode_entities(&text);
    let words: Vec<&str> = text
        .split_whitespace()
        .filter(|w| {
            let l = w.to_ascii_lowercase();
            !(l.contains("http://") || l.contains("https://") || l.contains("www."))
        })
        .collect();
    words.join(" ").chars().take(MAX_WEAK).collect()
}

/// Decodes `&#NNN;`, `&#xHH;` and the common named entities; anything else is left as written.
fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // An entity is short: look for its ';' within the next 12 characters (not bytes).
        let end = rest
            .char_indices()
            .take(12)
            .find(|&(_, c)| c == ';')
            .map(|(i, _)| i);
        let decoded = end.and_then(|e| {
            let name = &rest[1..e];
            let c = if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
            } else if let Some(dec) = name.strip_prefix('#') {
                dec.parse().ok().and_then(char::from_u32)
            } else {
                match name {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" | "rsquo" | "lsquo" => Some('\''),
                    "nbsp" => Some(' '),
                    "rdquo" | "ldquo" => Some('"'),
                    "ndash" | "mdash" => Some('-'),
                    _ => None,
                }
            }?;
            Some((c, e + 1))
        });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Lowercased, with curly quotes made straight, so "don't" matches a description's curly apostrophe.
fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            c => c,
        })
        .collect()
}

pub fn fab_docs(lib: &FabLibrary) -> Vec<Doc> {
    lib.results
        .iter()
        .map(|a| {
            let mut strong = a.title.clone();
            for c in a.categories.iter().filter_map(|c| c.name.as_deref()) {
                strong.push(' ');
                strong.push_str(c);
            }
            Doc {
                source: "fab".into(),
                id: a.asset_id.clone(),
                title: a.title.clone(),
                strong: fold(&strong),
                weak: fold(&strip_html(&a.description)),
            }
        })
        .collect()
}

pub fn free_docs(lib: LibraryId, items: &[CatalogItem]) -> Vec<Doc> {
    items
        .iter()
        .map(|i| {
            let strong = [&i.title, &i.id]
                .into_iter()
                .chain(i.categories.iter())
                .chain(i.tags.iter())
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" ");
            Doc {
                source: lib.key().into(),
                id: i.id.clone(),
                title: i.title.clone(),
                strong: fold(&strong),
                weak: String::new(),
            }
        })
        .collect()
}

/// Hits for `query`, ordered: Fab before free, tier 1 before 2, then title A to Z.
pub fn rank(query: &str, docs: &[Doc], sources: &[String]) -> Vec<Hit> {
    let q = fold(query);
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(u8, u8, String, &Doc)> = docs
        .iter()
        .filter(|d| sources.contains(&d.source))
        .filter_map(|d| {
            let tier = if words.iter().all(|w| d.strong.contains(w)) {
                1
            } else if words
                .iter()
                .all(|w| d.strong.contains(w) || d.weak.contains(w))
            {
                2
            } else {
                return None;
            };
            let group = if d.source == "fab" { 0 } else { 1 };
            Some((group, tier, d.title.to_lowercase(), d))
        })
        .collect();
    found.sort_by(|a, b| (a.0, a.1, &a.2, &a.3.id).cmp(&(b.0, b.1, &b.2, &b.3.id)));
    found
        .into_iter()
        .map(|(_, tier, _, d)| Hit {
            source: d.source.clone(),
            id: d.id.clone(),
            tier,
        })
        .collect()
}

use std::path::Path;
use std::time::SystemTime;

use crate::state::AppState;
use std::sync::Arc;

const LIBS: [LibraryId; 2] = [LibraryId::PolyHaven, LibraryId::AmbientCg];

/// A built corpus and the cache modified times it came from.
pub type Corpus = (Vec<Option<SystemTime>>, Arc<Vec<Doc>>);

fn cache_files(data_dir: &Path) -> Vec<std::path::PathBuf> {
    let mut v = vec![data_dir.join("library.json")];
    v.extend(
        LIBS.iter()
            .map(|l| data_dir.join("catalogs").join(format!("{}.json", l.key()))),
    );
    v
}

/// Modified times of the caches the corpus is built from (library, then each catalog).
pub fn corpus_key(data_dir: &Path) -> Vec<Option<SystemTime>> {
    cache_files(data_dir)
        .iter()
        .map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
        .collect()
}

/// Every searchable asset from the cached Fab library and catalogs.
pub fn build_corpus(data_dir: &Path) -> Vec<Doc> {
    let mut docs = std::fs::read_to_string(data_dir.join("library.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<FabLibrary>(&t).ok())
        .map(|lib| fab_docs(&lib))
        .unwrap_or_default();
    for lib in LIBS {
        if let Some(c) = crate::sources::catalog::load(data_dir, lib) {
            docs.extend(free_docs(lib, &c.items));
        }
    }
    docs
}

/// The memoized corpus, rebuilt when any cache file changed.
pub fn corpus(state: &AppState) -> Arc<Vec<Doc>> {
    let key = corpus_key(&state.data_dir);
    let mut memo = state.search_corpus.lock().unwrap();
    if let Some((k, docs)) = memo.as_ref()
        && *k == key
    {
        return docs.clone();
    }
    let docs = Arc::new(build_corpus(&state.data_dir));
    *memo = Some((key, docs.clone()));
    docs
}

#[tauri::command(async)]
pub fn search_all(
    state: tauri::State<'_, AppState>,
    query: String,
    sources: Vec<String>,
) -> Result<Vec<Hit>, String> {
    Ok(rank(&query, &corpus(&state), &sources))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::{Kind, license_from_slug};
    use egs_api::api::types::fab_library::{Category, FabAsset};

    fn doc(source: &str, id: &str, title: &str, strong: &str, weak: &str) -> Doc {
        Doc {
            source: source.into(),
            id: id.into(),
            title: title.into(),
            strong: strong.into(),
            weak: weak.into(),
        }
    }

    fn all() -> Vec<String> {
        vec!["fab".into(), "polyhaven".into(), "ambientcg".into()]
    }

    fn ids(h: Vec<Hit>) -> Vec<String> {
        h.into_iter().map(|h| h.id).collect()
    }

    #[test]
    fn every_word_must_match() {
        let d = [
            doc("polyhaven", "a", "Medieval Wall", "medieval wall stone", ""),
            doc("polyhaven", "b", "Stone Floor", "stone floor", ""),
        ];
        assert_eq!(ids(rank("stone wall", &d, &all())), ["a"]);
    }

    #[test]
    fn strong_match_ranks_above_description_match() {
        let d = [
            doc("fab", "x", "Alpha Kit", "alpha kit", "medieval village"),
            doc("fab", "y", "Zeta Castle", "zeta castle medieval", ""),
        ];
        let h = rank("medieval", &d, &all());
        assert_eq!((h[0].id.as_str(), h[0].tier), ("y", 1));
        assert_eq!((h[1].id.as_str(), h[1].tier), ("x", 2));
    }

    #[test]
    fn fab_group_comes_before_free() {
        let d = [
            doc("polyhaven", "p", "Aardvark Rock", "aardvark rock", ""),
            doc("fab", "f", "Zebra Rock", "zebra rock", ""),
        ];
        assert_eq!(ids(rank("rock", &d, &all())), ["f", "p"]);
    }

    #[test]
    fn free_libraries_interleave_by_title() {
        let d = [
            doc("polyhaven", "p1", "Brick B", "brick b", ""),
            doc("ambientcg", "a1", "Brick A", "brick a", ""),
            doc("polyhaven", "p2", "Brick C", "brick c", ""),
        ];
        assert_eq!(ids(rank("brick", &d, &all())), ["a1", "p1", "p2"]);
    }

    #[test]
    fn empty_query_returns_nothing() {
        assert!(rank("   ", &[doc("fab", "f", "Rock", "rock", "")], &all()).is_empty());
    }

    #[test]
    fn source_toggle_excludes_a_source() {
        let d = [
            doc("fab", "f", "Rock", "rock", ""),
            doc("ambientcg", "a", "Rock", "rock", ""),
        ];
        assert_eq!(ids(rank("rock", &d, &["ambientcg".into()])), ["a"]);
    }

    fn fab_asset(id: &str, title: &str, cats: &[&str], desc: &str) -> FabAsset {
        FabAsset {
            asset_id: id.into(),
            title: title.into(),
            description: desc.into(),
            categories: cats
                .iter()
                .map(|c| Category {
                    id: c.to_string(),
                    name: Some(c.to_string()),
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn hyphen_query_matches_category() {
        let lib = FabLibrary {
            results: vec![
                fab_asset("s", "Ship Kit", &["Sci-Fi"], ""),
                fab_asset("w", "Wasteland", &["Apocalyptic / Post-apocalyptic"], ""),
            ],
            ..Default::default()
        };
        let d = fab_docs(&lib);
        let h = rank("sci-fi", &d, &all());
        assert_eq!((h.len(), h[0].id.as_str(), h[0].tier), (1, "s", 1));
        assert_eq!(ids(rank("Post-Apocalyptic", &d, &all())), ["w"]);
    }

    #[test]
    fn urls_and_tags_dont_match() {
        let s = strip_html(
            r#"<p><a href="https://www.youtube.com/watch?v=1">Trailer</a> A medieval town &amp; castle. See https://bit.ly/3F2</p>"#,
        );
        assert!(s.contains("medieval town & castle"), "{s}");
        for w in ["youtube", "href", "bit.ly", "<p>"] {
            assert!(!s.to_lowercase().contains(w), "{w} in {s}");
        }
    }

    #[test]
    fn free_docs_put_tags_and_id_in_strong() {
        let mut item = cat_item("Bricks076");
        item.source = LibraryId::AmbientCg;
        item.title = "Bricks 076".into();
        item.categories = vec!["Bricks".into()];
        item.tags = vec!["old".into()];
        let d = free_docs(LibraryId::AmbientCg, &[item]);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].source, "ambientcg");
        for w in ["bricks076", "old", "bricks"] {
            assert!(d[0].strong.contains(w), "{w}");
        }
        assert!(d[0].weak.is_empty());
    }

    fn cat_item(id: &str) -> CatalogItem {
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

    fn write_caches(dir: &Path, wall_title: &str) {
        let lib = FabLibrary {
            results: vec![fab_asset("c", "Castle Kit", &["Medieval"], "")],
            ..Default::default()
        };
        crate::config::write_json(dir, "library.json", &lib).unwrap();
        let mut item = cat_item("wall");
        item.title = wall_title.into();
        crate::sources::catalog::save(
            dir,
            LibraryId::PolyHaven,
            &crate::sources::catalog::CachedCatalog {
                fetched_at: 1,
                items: vec![item],
            },
        )
        .unwrap();
    }

    #[test]
    fn build_corpus_reads_both_caches() {
        let d = tempfile::tempdir().unwrap();
        write_caches(d.path(), "Medieval Wall");
        let mut c = build_corpus(d.path());
        c.sort_by(|a, b| a.source.cmp(&b.source));
        let got: Vec<_> = c
            .iter()
            .map(|d| (d.source.as_str(), d.title.as_str()))
            .collect();
        assert_eq!(got, [("fab", "Castle Kit"), ("polyhaven", "Medieval Wall")]);
    }

    #[test]
    fn corpus_rebuilds_when_a_cache_changes() {
        let d = tempfile::tempdir().unwrap();
        write_caches(d.path(), "Medieval Wall");
        let before = corpus_key(d.path());
        assert_eq!(before.len(), 3);
        write_caches(d.path(), "Stone Wall");
        let f = std::fs::File::options()
            .write(true)
            .open(d.path().join("catalogs").join("polyhaven.json"))
            .unwrap();
        f.set_modified(SystemTime::now() + std::time::Duration::from_secs(60))
            .unwrap();
        assert_ne!(before, corpus_key(d.path()));
    }

    #[test]
    fn urls_glued_to_punctuation_dont_match() {
        let s = strip_html("Watch it (https://youtube.com/x) or Video:https://vimeo.com/1 now");
        for w in ["youtube", "vimeo"] {
            assert!(!s.contains(w), "{w} in {s}");
        }
        assert!(s.contains("Watch it") && s.contains("now"), "{s}");
    }

    #[test]
    fn numeric_entities_and_curly_quotes_match_plain_apostrophe() {
        let lib = FabLibrary {
            results: vec![
                fab_asset(
                    "d",
                    "Kit",
                    &[],
                    "<p>Don&#8217;t miss the &#x201C;castle&#x201D;</p>",
                ),
                fab_asset("a", "Artist\u{2019}s Studio", &[], ""),
            ],
            ..Default::default()
        };
        let d = fab_docs(&lib);
        assert_eq!(ids(rank("don't", &d, &all())), ["d"]);
        assert_eq!(ids(rank("\"castle\"", &d, &all())), ["d"]);
        assert_eq!(ids(rank("artist's", &d, &all())), ["a"]);
    }

    #[test]
    fn ampersand_before_non_ascii_text_is_kept() {
        let s = "Tom &\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9} caf\u{e9}";
        assert_eq!(strip_html(s), s);
        assert_eq!(strip_html("A &amp B"), "A &amp B");
    }
}
