use super::look::{self, Pace};
use super::tools::*;
use super::*;
use crate::auth::SessionStore;
use crate::jobs::JobSnapshot;
use crate::sources::{CatalogItem, Kind, LibraryId, catalog, folder, license_from_slug};
use egs_api::api::types::fab_library::{Category, FabAsset, FabLibrary, ProjectVersion};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

struct NoSession;
impl SessionStore for NoSession {
    fn load(&self) -> Option<String> {
        None
    }
    fn save(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn clear(&self) {}
}

struct TestHost {
    state: AppState,
    queued: std::sync::Mutex<Vec<plan::Work>>,
    said: std::sync::Mutex<Vec<String>>,
    dir: tempfile::TempDir,
}
impl Host for TestHost {
    fn app_state(&self) -> &AppState {
        &self.state
    }
    /// Shows the job as queued, like the real queue, but never runs it.
    fn enqueue(&self, work: plan::Work) -> Result<bool, String> {
        let key = work.key();
        if self.state.jobs.get(&key).is_some_and(|j| !j.finished()) {
            return Ok(false);
        }
        self.state.jobs.record(job(&key, "queued"));
        self.queued.lock().unwrap().push(work);
        Ok(true)
    }
    fn tell(&self, news: News) {
        self.said.lock().unwrap().push(match news {
            News::Did(t) => t,
            News::Approvals => "approvals".into(),
            News::Library => "library".into(),
        });
    }
}

fn pack(id: &str, title: &str, description: &str, versions: &[&str]) -> FabAsset {
    FabAsset {
        asset_id: id.into(),
        asset_namespace: "ns".into(),
        title: title.into(),
        description: description.into(),
        url: format!("https://www.fab.com/listings/{id}"),
        categories: vec![Category {
            id: "c".into(),
            name: Some("Vehicles".into()),
        }],
        project_versions: versions
            .iter()
            .map(|v| ProjectVersion {
                artifact_id: format!("{id}-{v}"),
                engine_versions: vec![format!("UE_{v}")],
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

/// Junk Cars (5.6 downloaded, 5.7), Bus Stop (5.4), and one brick material, plus an Unreal 5.6
/// project the user added.
fn host() -> TestHost {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let write = |p: &str, text: &str| {
        let p = dir.path().join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write("vault/Junk Cars UE_5.6/Content/Cars/SM_Bus.uasset", "bus");
    write("vault/Junk Cars UE_5.6/Content/Cars/Yard.umap", "yard");
    write("vault/Junk Cars UE_5.6/Content/Cars/read.txt", "hi");
    write("proj/Game.uproject", r#"{"EngineAssociation":"5.6"}"#);
    write("proj/Content/Cars/SM_Bus.uasset", "my own bus");
    write("other/Other.uproject", r#"{"EngineAssociation":"5.6"}"#);
    Config {
        vault_override: Some(dir.path().join("vault")),
        free_library: Some(dir.path().join("free")),
        extra_projects: vec![dir.path().join("proj/Game.uproject")],
        ..Default::default()
    }
    .save(&data)
    .unwrap();
    let lib = FabLibrary {
        results: vec![
            pack(
                "cars",
                "Junk Cars",
                "<p>Rusty &amp; old</p>",
                &["5.6", "5.7"],
            ),
            pack("stop", "Bus Stop", "Where a rusty bus stops", &["5.4"]),
        ],
        ..Default::default()
    };
    crate::config::write_json(&data, "library.json", &lib).unwrap();
    let brick = CatalogItem {
        source: LibraryId::PolyHaven,
        id: "brick_wall".into(),
        title: "Brick Wall".into(),
        kind: Kind::Material,
        categories: vec!["wall".into()],
        tags: vec!["rusty".into()],
        thumbnail: None,
        page_url: "https://polyhaven.com/a/brick_wall".into(),
        author: Some("Someone".into()),
        license: license_from_slug("cc0"),
        sizes: vec!["1K".into(), "2K".into()],
    };
    let size = dir.path().join("free/PolyHaven/brick_wall/2K");
    std::fs::create_dir_all(&size).unwrap();
    std::fs::write(size.join("diff.png"), "x").unwrap();
    folder::finish(&size, &brick, "2K", &["diff.png".into()]).unwrap();
    let cat = catalog::CachedCatalog {
        fetched_at: catalog::now_secs(),
        items: vec![brick],
    };
    catalog::save(&data, LibraryId::PolyHaven, &cat).unwrap();
    TestHost {
        state: AppState::with(data, Box::new(NoSession)),
        queued: Default::default(),
        said: Default::default(),
        dir,
    }
}

use crate::config::Config;

fn ids(r: &look::SearchResult) -> Vec<&str> {
    r.assets.iter().map(|a| a.id.as_str()).collect()
}

#[test]
fn search_joins_sources_and_filters() {
    let h = host();
    let s = &h.state;
    let q = |a: SearchArgs| look::search(s, &a);
    let rusty = q(SearchArgs {
        query: Some("rusty".into()),
        ..Default::default()
    });
    assert_eq!(ids(&rusty), ["stop", "cars", "brick_wall"]);
    assert!(rusty.assets[0].description_only && !rusty.assets[2].description_only);
    assert_eq!(rusty.assets[1].downloaded, ["5.6"]);
    assert_eq!(rusty.assets[1].engine_versions, ["5.7", "5.6"]);
    assert_eq!(rusty.assets[2].downloaded, ["2K"]);
    assert_eq!(rusty.not_loaded, [Source::Ambientcg]);

    let only = |a: SearchArgs| ids(&q(a)).join(",");
    assert_eq!(
        only(SearchArgs {
            engine_version: Some("UE_5.7".into()),
            ..Default::default()
        }),
        "cars,brick_wall"
    );
    assert_eq!(
        only(SearchArgs {
            downloaded: Some(false),
            ..Default::default()
        }),
        "stop"
    );
    assert_eq!(
        only(SearchArgs {
            kind: Some(KindArg::Material),
            ..Default::default()
        }),
        "brick_wall"
    );
    assert_eq!(
        only(SearchArgs {
            query: Some("rusty".into()),
            sources: Some(vec![Source::Polyhaven]),
            ..Default::default()
        }),
        "brick_wall"
    );
}

#[test]
fn search_pages() {
    let h = host();
    let at = |offset| {
        look::search(
            &h.state,
            &SearchArgs {
                limit: Some(2),
                offset,
                ..Default::default()
            },
        )
    };
    let first = at(None);
    assert_eq!((ids(&first).len(), first.total), (2, 3));
    assert_eq!(first.next_offset, Some(2));
    let last = at(Some(2));
    assert_eq!((ids(&last), last.next_offset), (vec!["brick_wall"], None));
    assert!(ids(&at(Some(u32::MAX))).is_empty());
}

#[test]
fn asset_details_are_plain_text_with_known_sizes() {
    let h = host();
    crate::config::write_json(
        &h.state.data_dir,
        "sizes.json",
        &json!({"cars-5.7": {"install": 20, "download": 10}}),
    )
    .unwrap();
    let get = |source, id: &str| {
        look::asset(
            &h.state,
            &AssetRef {
                source,
                id: id.into(),
                engine_version: None,
            },
        )
    };
    let v = serde_json::to_value(get(Source::Fab, "cars").unwrap()).unwrap();
    assert_eq!(v["description"], "Rusty & old");
    assert_eq!(v["builds"][0].get("downloadBytes"), None);
    assert_eq!(v["builds"][1]["downloadBytes"], 10);
    let v = serde_json::to_value(get(Source::Polyhaven, "brick_wall").unwrap()).unwrap();
    assert_eq!(v["licenseDetails"]["label"], "CC0 1.0");
    assert!(get(Source::Fab, "nope").is_err());
    assert!(
        get(Source::Ambientcg, "x")
            .unwrap_err()
            .contains("isn't loaded")
    );
}

#[tokio::test]
async fn files_of_a_downloaded_pack_come_from_disk() {
    let h = host();
    let r = look::files(
        &h.state,
        &FilesArgs {
            id: "cars".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!((r.engine_version.as_deref(), r.total), (Some("5.6"), 3));
    let paths: Vec<_> = r.files.iter().map(|f| f.game_path.as_deref()).collect();
    assert_eq!(
        paths,
        [Some("/Game/Cars/SM_Bus"), Some("/Game/Cars/Yard"), None]
    );
    let few = look::files(
        &h.state,
        &FilesArgs {
            id: "cars".into(),
            contains: Some("sm_".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!((few.total, few.total_bytes), (1, 3));
    let wrong = look::files(
        &h.state,
        &FilesArgs {
            id: "cars".into(),
            engine_version: Some("4.0".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(wrong.contains("5.7, 5.6"), "{wrong}");
}

#[tokio::test]
async fn files_need_a_sign_in_when_not_downloaded() {
    let h = host();
    let e = look::files(
        &h.state,
        &FilesArgs {
            id: "stop".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(e.contains("Not signed in"), "{e}");
}

/// A project's path as the app lists it: temp folders are often behind a link (macOS) or a
/// short name (Windows).
fn shown_path(h: &TestHost, sub: &str) -> String {
    let p = crate::projects::project_at_any(&h.dir.path().join(sub), None);
    p.unwrap().path
}

fn asset_ref(source: Source, id: &str, version: Option<&str>) -> AssetRef {
    AssetRef {
        source,
        id: id.into(),
        engine_version: version.map(Into::into),
    }
}

#[tokio::test]
async fn preview_reports_each_asset() {
    let h = host();
    let path = &shown_path(&h, "proj/Game.uproject");
    let project = plan::listed_project(&h.state, path).unwrap();
    let assets = [
        asset_ref(Source::Fab, "cars", None),
        asset_ref(Source::Fab, "cars", Some("5.7")),
        asset_ref(Source::Fab, "stop", None),
        asset_ref(Source::Polyhaven, "brick_wall", None),
        asset_ref(Source::Fab, "nope", None),
    ];
    let r = plan::preview(&h.state, project, &assets).await.unwrap();
    let a = &r.assets;
    // SM_Bus differs in the project, and would be kept.
    assert_eq!(
        (a[0].needs_download, a[0].differing_files_kept),
        (false, Some(1))
    );
    assert_eq!(a[0].engine_version.as_deref(), Some("5.6"));
    // A newer build can't load in the project.
    assert!(a[1].error.as_ref().unwrap().contains("newer version"));
    // Not signed in: the size stays unknown, and the result says so.
    assert!(
        a[2].needs_download
            && a[2].download_bytes.is_none()
            && r.size_incomplete
            && r.needs_approval
    );
    assert_eq!(
        (a[3].size.as_deref(), a[3].needs_download),
        (Some("2K"), false)
    );
    assert!(a[4].error.is_some());
    // Looking left the project alone.
    let bus = h.dir.path().join("proj/Content/Cars/SM_Bus.uasset");
    assert_eq!(std::fs::read_to_string(bus).unwrap(), "my own bus");
}

#[test]
fn only_listed_projects_are_accepted() {
    let h = host();
    // A real project, but not one in the app's list.
    let other = shown_path(&h, "other/Other.uproject");
    assert!(crate::add::project_for(&other).is_ok());
    let e = plan::listed_project(&h.state, &other).unwrap_err();
    assert!(e.contains("list_projects"), "{e}");
}

#[test]
fn default_build_fits_the_project() {
    let h = host();
    let mut cars = look::fab_item(&h.state, "cars").unwrap();
    let pick = |c: &crate::library::LibraryItem, v| plan::default_build(c, v).unwrap();
    // 5.6 is downloaded: used wherever it loads.
    assert_eq!(pick(&cars, Some("5.10")), "5.6");
    assert_eq!(pick(&cars, None), "5.6");
    cars.downloaded = vec!["5.7".into()];
    assert_eq!(pick(&cars, Some("5.6")), "5.6", "5.7 can't load in 5.6");
    cars.downloaded.clear();
    assert_eq!(pick(&cars, Some("5.6")), "5.6");
    assert_eq!(pick(&cars, Some("5.10")), "5.7");
    assert_eq!(pick(&cars, Some("5.3")), "5.6");
    assert_eq!(pick(&cars, None), "5.7");
}

#[test]
fn game_paths() {
    assert_eq!(look::game_path("Content/A/B.uasset").unwrap(), "/Game/A/B");
    assert_eq!(look::game_path("Content/A/B.uexp"), None);
    assert_eq!(look::game_path("Config/B.uasset"), None);
}

#[test]
fn manifest_reads_are_paced() {
    let mut p = Pace::default();
    let t = Instant::now();
    for _ in 0..10 {
        p.take(t).unwrap();
    }
    assert_eq!(p.take(t + Duration::from_secs(20)), Err(41));
    assert!(p.take(t + Duration::from_secs(60)).is_ok());
    p.pause(t + Duration::from_secs(61));
    assert!(p.take(t + Duration::from_secs(100)).is_err());
    assert!(p.take(t + Duration::from_secs(122)).is_ok());
}

#[test]
fn large_pictures_are_shrunk_and_junk_is_dropped() {
    let mut px = 7u32;
    let noisy = image::RgbImage::from_fn(900, 600, |_, _| {
        px = px.wrapping_mul(1_103_515_245).wrapping_add(12345);
        image::Rgb([(px >> 16) as u8, (px >> 8) as u8, px as u8])
    });
    let mut png = std::io::Cursor::new(vec![]);
    noisy.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let (small, mime) = look::fit_image(png.into_inner()).unwrap();
    assert_eq!(mime, "image/jpeg");
    assert_eq!(image::load_from_memory(&small).unwrap().width(), 512);
    assert!(look::fit_image(b"<html>".to_vec()).is_none());
}

fn job(key: &str, state: &str) -> JobSnapshot {
    JobSnapshot {
        key: key.into(),
        state: state.into(),
        ..Default::default()
    }
}

#[tokio::test(start_paused = true)]
async fn waiting_for_jobs_ends_when_one_does() {
    let h = host();
    let b = &h.state.jobs;
    let wait = async |keys: &[String]| look::jobs(&h.state, keys, Duration::from_secs(30)).await;
    b.record(job("a", "downloading"));
    b.record(job("b", "done"));
    let start = tokio::time::Instant::now();
    let r = wait(&["b".into(), "x".into()]).await;
    assert_eq!((r.jobs.len(), r.unknown), (1, vec!["x".to_string()]));
    assert_eq!(start.elapsed(), Duration::ZERO, "nothing to wait for");
    let end = async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        b.record(job("a", "failed"));
    };
    let (r, _) = tokio::join!(wait(&[]), end);
    assert!(
        r.jobs
            .iter()
            .any(|j| j.job.key == "a" && j.job.state == "failed")
    );
    assert!(start.elapsed() < Duration::from_secs(6));
    b.record(job("a", "queued"));
    wait(&[]).await;
    assert!(
        start.elapsed() >= Duration::from_secs(35),
        "gives up in time"
    );
}

#[tokio::test]
async fn free_jobs_give_a_size_and_not_an_engine_version() {
    let h = host();
    for (key, kind, version) in [
        ("f", "free", "2K"),
        ("a", "freeCopy", "4K"),
        ("u", "copy", "5.8"),
    ] {
        let mut j = job(key, "done");
        (j.kind, j.engine_version) = (kind.into(), version.into());
        h.state.jobs.record(j);
    }
    let shown = async |key: &str| {
        let r = look::jobs(&h.state, &[key.to_string()], Duration::ZERO).await;
        let j = serde_json::to_value(&r).unwrap()["jobs"][0].clone();
        (j["size"].clone(), j["engineVersion"].clone())
    };
    assert_eq!(shown("f").await, (json!("2K"), Value::Null));
    assert_eq!(shown("a").await, (json!("4K"), Value::Null));
    assert_eq!(shown("u").await, (Value::Null, json!("5.8")));
}

// ───────────── changes ─────────────

const GB: u64 = 1024 * 1024 * 1024;

/// A host where agents may change things, and Bus Stop downloads `size` bytes.
fn open_host(size: u64) -> TestHost {
    let h = host();
    h.state.config.lock().unwrap().agents_change = true;
    let sizes = json!({"stop-5.4": {"install": size, "download": size}});
    crate::config::write_json(&h.state.data_dir, "sizes.json", &sizes).unwrap();
    h
}

fn game(h: &TestHost) -> crate::projects::UeProject {
    plan::listed_project(&h.state, &shown_path(h, "proj/Game.uproject")).unwrap()
}

fn queued(h: &TestHost) -> Vec<String> {
    h.queued.lock().unwrap().iter().map(|w| w.key()).collect()
}

#[tokio::test]
async fn nothing_changes_without_permission() {
    let h = open_host(1);
    h.state.config.lock().unwrap().agents_change = false;
    let stop = [asset_ref(Source::Fab, "stop", None)];
    let e = change::start(&h, Some(game(&h)), &stop).await.unwrap_err();
    assert!(e.contains("hasn't allowed"), "{e}");
    assert!(change::repair(&h, "cars", None).is_err());
    assert!(change::cancel(&h.state, "x").is_err());
    let h = Arc::new(h);
    let check = change::verify(h.clone(), "cars", None, Duration::ZERO).await;
    assert!(check.unwrap_err().contains("hasn't allowed"));
    assert!(queued(&h).is_empty());
}

#[tokio::test]
async fn adding_queues_jobs_the_agent_can_follow_and_cancel() {
    let h = open_host(5 * GB);
    let p = game(&h);
    let want = [
        asset_ref(Source::Fab, "stop", None),
        asset_ref(Source::Polyhaven, "brick_wall", None),
    ];
    let r = change::start(&h, Some(p.clone()), &want).await.unwrap();
    assert_eq!((r.total_download_bytes, r.approval_id), (5 * GB, None));
    let key = format!("copy:stop:{}", p.path);
    assert_eq!(r.assets[0].job_key.as_ref(), Some(&key));
    assert_eq!(r.assets[1].outcome, Some(change::Outcome::Queued));
    assert_eq!(queued(&h).len(), 2);
    assert_eq!(
        *h.said.lock().unwrap(),
        ["An AI agent is adding Bus Stop and 1 more to Game."]
    );
    let again = change::start(&h, Some(p), &want[..1]).await.unwrap();
    assert_eq!(
        again.assets[0].outcome,
        Some(change::Outcome::AlreadyQueued)
    );

    // The user's own job, and one the user started again after the agent's ended.
    h.state.jobs.record(job("mine", "downloading"));
    let e = change::cancel(&h.state, "mine").unwrap_err();
    assert!(e.contains("only they"), "{e}");
    change::cancel(&h.state, &key).unwrap();
    h.state.jobs.record(job(&key, "cancelled"));
    assert!(
        change::cancel(&h.state, &key)
            .unwrap_err()
            .contains("ended")
    );
    h.state.jobs.record(job(&key, "queued"));
    assert!(
        change::cancel(&h.state, &key)
            .unwrap_err()
            .contains("only they")
    );
}

#[tokio::test]
async fn one_bad_asset_stops_the_whole_call() {
    let h = open_host(1);
    let want = [
        asset_ref(Source::Fab, "stop", None),
        asset_ref(Source::Fab, "nope", None),
    ];
    let r = change::start(&h, None, &want).await.unwrap();
    assert!(r.refused() && queued(&h).is_empty());
}

#[tokio::test]
async fn downloads_skip_what_is_here() {
    let h = open_host(1);
    let want = [
        asset_ref(Source::Fab, "cars", Some("5.6")),
        asset_ref(Source::Polyhaven, "brick_wall", None),
        asset_ref(Source::Fab, "stop", None),
    ];
    let r = change::start(&h, None, &want).await.unwrap();
    let outcomes: Vec<_> = r.assets.iter().map(|a| a.outcome.unwrap()).collect();
    use change::Outcome::*;
    assert_eq!(outcomes, [AlreadyDownloaded, AlreadyDownloaded, Queued]);
    assert_eq!(queued(&h), ["stop"]);
}

#[test]
fn over_ten_gigabytes_or_unknown_asks() {
    let total = |sizes: &[Option<u64>]| {
        let v: Vec<plan::Preview> = sizes
            .iter()
            .map(|n| plan::Preview {
                download_bytes: *n,
                ..Default::default()
            })
            .collect();
        plan::Total::of(&v).needs_approval()
    };
    assert!(!total(&[Some(10 * GB)]));
    assert!(total(&[Some(10 * GB + 1)]));
    assert!(total(&[Some(6 * GB), Some(6 * GB)]), "counted together");
    assert!(total(&[Some(1), None]));
}

#[tokio::test(start_paused = true)]
async fn large_downloads_wait_for_the_user() {
    let h = open_host(11 * GB);
    let stop = [asset_ref(Source::Fab, "stop", None)];
    let ask = async || {
        change::start(&h, None, &stop)
            .await
            .unwrap()
            .approval_id
            .unwrap()
    };
    let id = ask().await;
    assert!(queued(&h).is_empty());
    assert_eq!(ask().await, id, "asking again doesn't ask the user twice");
    let shown = h.state.agents.work.waiting();
    assert_eq!(
        (shown.len(), shown[0].assets[0].title.as_str()),
        (1, "Bus Stop")
    );

    // The waiting agent hears the answer.
    let answer = async {
        tokio::time::sleep(Duration::from_secs(3)).await;
        change::answer(&h, &id, true).unwrap();
    };
    let keys = [id.clone()];
    let (r, _) = tokio::join!(look::jobs(&h.state, &keys, Duration::from_secs(40)), answer);
    assert_eq!(r.approvals[0].state, change::Answer::Approved);
    assert_eq!(r.approvals[0].job_keys, ["stop"]);
    assert_eq!(queued(&h), ["stop"]);
    assert!(change::answer(&h, &id, true).is_err(), "answered once");
    assert!(h.state.agents.work.started(&h.state.jobs, "stop"));
}

#[tokio::test]
async fn declining_or_switching_off_starts_nothing() {
    let h = open_host(11 * GB);
    let stop = [asset_ref(Source::Fab, "stop", None)];
    let ask = async || {
        change::start(&h, None, &stop)
            .await
            .unwrap()
            .approval_id
            .unwrap()
    };
    let id = ask().await;
    change::answer(&h, &id, false).unwrap();
    let second = ask().await;
    assert_ne!(second, id);
    h.state.config.lock().unwrap().agents_change = false;
    assert!(change::answer(&h, &second, true).is_err());
    change::drop_waiting(&h);
    let states: Vec<_> = h
        .state
        .agents
        .work
        .requests()
        .iter()
        .map(|r| r.state)
        .collect();
    assert_eq!(states, [change::Answer::Declined; 2]);
    assert!(queued(&h).is_empty());
}

#[tokio::test]
async fn free_files_are_listed_from_disk_and_project() {
    let h = open_host(1);
    let args = |project_path| FilesArgs {
        id: "brick_wall".into(),
        source: Some(Source::Polyhaven),
        project_path,
        ..Default::default()
    };
    let r = look::files(&h.state, &args(None)).await.unwrap();
    let names: Vec<_> = r.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(names, ["LICENSE.txt", "diff.png"]);
    let p = game(&h);
    let e = look::files(&h.state, &args(Some(p.path.clone())))
        .await
        .unwrap_err();
    assert!(e.contains("isn't in"), "{e}");
    let dest = crate::freecopy::dest_dir(&p, LibraryId::PolyHaven, "brick_wall");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("diff.png"), "x").unwrap();
    let r = look::files(&h.state, &args(Some(p.path))).await.unwrap();
    assert_eq!((r.total, r.folder), (1, Some(dest.display().to_string())));
}

/// Unreal wants DirectX normals. A model's maps are converted but keep their `gl` names, because
/// the model refers to them; an agent going by the name would convert them back.
#[tokio::test]
async fn converted_normal_maps_with_the_other_name_are_pointed_out() {
    let h = open_host(1);
    let p = game(&h);
    let dest = crate::freecopy::dest_dir(&p, LibraryId::PolyHaven, "brick_wall");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("wall_nor_dx.png"), "x").unwrap();
    let hint = async |project_path, contains: Option<&str>| {
        let a = FilesArgs {
            id: "brick_wall".into(),
            source: Some(Source::Polyhaven),
            project_path,
            contains: contains.map(Into::into),
            ..Default::default()
        };
        let r = look::files(&h.state, &a).await.unwrap();
        serde_json::to_value(&r).unwrap()["importNote"].clone()
    };
    let project = || Some(p.path.clone());
    assert_eq!(hint(project(), None).await, Value::Null, "right name");
    std::fs::write(dest.join("wall_nor_gl.png"), "x").unwrap();
    let note = hint(project(), None).await;
    assert!(note.as_str().unwrap().contains("don't convert"), "{note}");
    assert_eq!(hint(project(), Some("dx")).await, Value::Null, "not listed");
    assert_eq!(hint(None, None).await, Value::Null, "originals");
}

#[tokio::test]
async fn checks_and_repairs_need_a_download_and_a_check() {
    let h = Arc::new(open_host(1));
    let check = async |id: &str| {
        change::verify(h.clone(), id, None, Duration::from_secs(5))
            .await
            .unwrap_err()
    };
    assert!(check("stop").await.contains("isn't downloaded"));
    // Not signed in: the check itself fails, and says why.
    assert!(check("cars").await.contains("Not signed in"));
    let e = change::repair(&*h, "cars", None).unwrap_err();
    assert!(e.contains("verify_asset first"), "{e}");
    let mut busy = job("cars", "downloading");
    busy.asset_id = "cars".into();
    h.state.jobs.record(busy);
    assert!(check("cars").await.contains("being downloaded"));
}

#[tokio::test]
async fn refreshes_are_spaced_out() {
    let h = Arc::new(open_host(1));
    let first = change::refresh(h.clone(), vec![Source::Fab, Source::Fab]).await;
    assert_eq!(first.len(), 1);
    assert!(first[0].problem.as_ref().unwrap().contains("Not signed in"));
    let second = change::refresh(h.clone(), vec![Source::Fab]).await;
    assert!(second[0].problem.as_ref().unwrap().contains("5 minutes"));
}

// ───────────── over HTTP ─────────────

fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

fn post(url: &str, token: &str, body: Value) -> reqwest::RequestBuilder {
    client()
        .post(url)
        .bearer_auth(token)
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json")
        .body(body.to_string())
}

async fn call(v: &AgentsView, method: &str, params: Value) -> Value {
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let (url, token) = (v.url.as_ref().unwrap(), v.token.as_ref().unwrap());
    let r = post(url, token, body).send().await.unwrap();
    assert_eq!(r.status(), 200);
    serde_json::from_str(&r.text().await.unwrap()).unwrap()
}

async fn switched_on() -> (Arc<TestHost>, AgentsView) {
    let h = Arc::new(host());
    h.state.config.lock().unwrap().agents_look = true;
    // Its own port: tests run side by side.
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let access = Access {
        port: free.local_addr().unwrap().port(),
        token: new_token().unwrap(),
    };
    access.save(&h.state.data_dir).unwrap();
    drop(free);
    let v = Agents::restart(h.clone(), true).await;
    assert_eq!(v.error, None);
    (h, v)
}

#[tokio::test]
async fn an_agent_can_look_around() {
    let (_h, v) = switched_on().await;
    let init = call(
        &v,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {},
               "clientInfo": {"name": "t", "version": "1"}}),
    )
    .await;
    assert_eq!(init["result"]["serverInfo"]["name"], "asset-atlas");
    let tools = call(&v, "tools/list", json!({})).await;
    let mut names: Vec<_> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            let name = t["name"].as_str().unwrap();
            let looks = ["get_", "list_", "search_", "preview_"];
            let looks = looks.iter().any(|p| name.starts_with(p));
            assert_eq!(t["annotations"]["readOnlyHint"], looks, "{name}");
            name
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "add_to_project",
            "cancel_job",
            "download_assets",
            "get_asset",
            "get_jobs",
            "get_status",
            "list_asset_files",
            "list_projects",
            "preview_add",
            "refresh_library",
            "repair_asset",
            "search_assets",
            "verify_asset"
        ]
    );
    let tool = async |name: &str, args: Value| {
        let r = call(&v, "tools/call", json!({"name": name, "arguments": args})).await;
        r["result"].clone()
    };
    let r = tool("search_assets", json!({"query": "junk"})).await;
    assert_eq!(r["structuredContent"]["assets"][0]["id"], "cars");
    let r = tool("get_status", json!({})).await;
    assert_eq!(r["structuredContent"]["signedIn"], false);
    assert_eq!(r["structuredContent"]["changesAllowed"], false);
    let want = json!({"assets": [{"source": "fab", "id": "stop"}]});
    assert_eq!(tool("download_assets", want).await["isError"], true);
    let r = tool("list_projects", json!({})).await;
    let listed = r["structuredContent"]["projects"].as_array().unwrap();
    assert!(listed.iter().any(|p| p["engineVersion"] == "5.6"));
    let r = tool("get_asset", json!({"source": "fab", "id": "nope"})).await;
    assert_eq!(r["isError"], true);
}

#[tokio::test]
async fn strangers_are_refused() {
    let (_h, v) = switched_on().await;
    let (url, token) = (v.url.unwrap(), v.token.unwrap());
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}});
    let status = async |r: reqwest::RequestBuilder| r.send().await.unwrap().status().as_u16();
    assert_eq!(status(post(&url, &token, list.clone())).await, 200);
    assert_eq!(status(post(&url, "aa_wrong", list.clone())).await, 401);
    assert_eq!(
        status(client().post(&url).body(list.to_string())).await,
        401
    );
    let web = post(&url, &token, list.clone()).header("Origin", "https://evil.example");
    assert_eq!(status(web).await, 403);
    let rebound = post(&url, &token, list).header("Host", "evil.example");
    assert_eq!(status(rebound).await, 403);
}

#[tokio::test]
async fn switching_off_shuts_the_server_and_on_keeps_the_address() {
    let (h, v) = switched_on().await;
    let url = v.url.clone().unwrap();
    h.state.config.lock().unwrap().agents_look = false;
    let off = Agents::restart(h.clone(), true).await;
    assert_eq!((off.url, off.token), (None, None));
    assert!(client().post(&url).send().await.is_err());
    h.state.config.lock().unwrap().agents_look = true;
    let on = Agents::restart(h.clone(), true).await;
    assert_eq!((on.url, on.token), (v.url, v.token));
}

#[tokio::test]
async fn a_taken_port_is_reported_or_replaced() {
    let (h, v) = switched_on().await;
    h.state.config.lock().unwrap().agents_look = false;
    Agents::restart(h.clone(), true).await;
    let port = Access::load(&h.state.data_dir).unwrap().port;
    let _other = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    h.state.config.lock().unwrap().agents_look = true;
    let stuck = Agents::restart(h.clone(), false).await;
    assert!(stuck.enabled && stuck.url.is_none());
    assert!(stuck.error.unwrap().contains("in use"));
    let moved = Agents::restart(h.clone(), true).await;
    assert!(moved.error.is_none() && moved.url.is_some() && moved.url != v.url);
}

#[cfg(unix)]
#[test]
fn the_token_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let a = Access::load(d.path()).unwrap();
    a.save(d.path()).unwrap();
    a.save(d.path()).unwrap();
    let mode = std::fs::metadata(d.path().join(ACCESS_FILE))
        .unwrap()
        .permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
    assert_eq!(Access::load(d.path()).unwrap(), a);
}

// ───────────── the bridge ─────────────

use bridge::Bridge;
use std::sync::atomic::{AtomicUsize, Ordering};

fn bridge_to(h: &TestHost, starts: &Arc<AtomicUsize>) -> Bridge {
    h.state
        .config
        .lock()
        .unwrap()
        .save(&h.state.data_dir)
        .unwrap();
    let n = starts.clone();
    let start = move || {
        n.fetch_add(1, Ordering::SeqCst);
        Ok(())
    };
    Bridge::new(h.state.data_dir.clone(), Box::new(start)).unwrap()
}

#[tokio::test]
async fn the_bridge_passes_calls_on() {
    let (h, _) = switched_on().await;
    let starts = Arc::new(AtomicUsize::new(0));
    let b = bridge_to(&h, &starts);
    let args = json!({"query": "junk"}).as_object().cloned();
    let r = b.call("search_assets", args).await.unwrap().unwrap();
    assert_eq!(r.structured_content.unwrap()["assets"][0]["id"], "cars");
    // The app's own refusals come through as they are.
    let args = json!({"assets": [{"source": "fab", "id": "stop"}]});
    let r = b.call("download_assets", args.as_object().cloned()).await;
    assert_eq!(r.unwrap().unwrap().is_error, Some(true));
    assert!(b.call("no_such_tool", None).await.unwrap().is_err());

    // A new token is picked up without setting the agent up again.
    let mut access = Access::load(&h.state.data_dir).unwrap();
    access.token = new_token().unwrap();
    access.save(&h.state.data_dir).unwrap();
    Agents::restart(h.clone(), false).await;
    b.call("get_status", None).await.unwrap().unwrap();

    // Closed while the agent works: it stays closed.
    let r = h.state.agents.running.lock().await.take().unwrap();
    r.stop().await;
    let e = b.call("get_status", None).await.unwrap_err();
    assert!(e.contains("was closed"), "{e}");
    assert_eq!(starts.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_bridge_starts_the_app_once() {
    let (h, _) = switched_on().await;
    let r = h.state.agents.running.lock().await.take().unwrap();
    r.stop().await;
    let starts = Arc::new(AtomicUsize::new(0));
    let b = bridge_to(&h, &starts);
    let app = async {
        while starts.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Agents::restart(h.clone(), false).await;
    };
    let (x, y, _) = tokio::join!(
        b.call("get_status", None),
        b.call("list_projects", None),
        app
    );
    x.unwrap().unwrap();
    y.unwrap().unwrap();
    assert_eq!(starts.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_bridge_leaves_the_app_alone_when_switched_off() {
    let h = host();
    let starts = Arc::new(AtomicUsize::new(0));
    let e = bridge_to(&h, &starts)
        .call("get_status", None)
        .await
        .unwrap_err();
    assert!(e.contains("switched off"), "{e}");
    assert_eq!(starts.load(Ordering::SeqCst), 0);
}

/// A client on a pipe, as an agent would talk to the bridge.
#[tokio::test]
async fn the_bridge_shows_its_tools_without_the_app() {
    use rmcp::ServiceExt;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let h = host();
    let starts = Arc::new(AtomicUsize::new(0));
    let b = bridge_to(&h, &starts);
    let (ours, theirs) = tokio::io::duplex(1 << 16);
    tokio::spawn(async move { b.serve(theirs).await.unwrap().waiting().await });
    let (r, mut w) = tokio::io::split(ours);
    let mut lines = BufReader::new(r).lines();
    for m in [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "t", "version": "1"}}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    ] {
        w.write_all(format!("{m}\n").as_bytes()).await.unwrap();
    }
    let mut next = async || -> Value {
        serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap()
    };
    assert_eq!(next().await["result"]["serverInfo"]["name"], "asset-atlas");
    assert_eq!(
        next().await["result"]["tools"].as_array().unwrap().len(),
        13
    );
    assert_eq!(starts.load(Ordering::SeqCst), 0);
}
