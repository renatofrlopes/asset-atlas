//! Works out what downloading an asset or adding it to a project takes, before anything starts.
//! `preview_add` stops there; the change tools put the resulting work on the queue.
use super::look::{self, Fab};
use super::tools::{AssetRef, Source};
use crate::add::{check_add, copy_job, job_for};
use crate::copy::VersionCheck;
use crate::download::{DownloadJob, JobInfo};
use crate::library::{LibraryItem, version_key};
use crate::projects::{Engine, UeProject};
use crate::sources::commands::{free_root, plan_for, queue_key};
use crate::sources::{CatalogItem, DownloadPlan, LibraryId, resolve_size};
use crate::state::AppState;
use serde::Serialize;
use std::path::PathBuf;

/// Something to put on the app's queue.
#[derive(Debug, Clone)]
pub enum Work {
    Fab(DownloadJob),
    Free {
        lib: LibraryId,
        item: Box<CatalogItem>,
        plan: DownloadPlan,
        root: PathBuf,
    },
    FabAdd {
        job: Box<DownloadJob>,
        info: JobInfo,
        project: UeProject,
    },
    FreeAdd {
        lib: LibraryId,
        id: String,
        project: UeProject,
    },
}

impl Work {
    /// The key its job gets.
    pub fn key(&self) -> String {
        match self {
            Work::Fab(job) => JobInfo::download(job).key,
            Work::Free {
                lib, item, plan, ..
            } => queue_key(*lib, &item.id, &plan.resolved_size),
            Work::FabAdd { info, .. } => info.key.clone(),
            Work::FreeAdd { lib, id, project } => crate::freecopy::add_key(*lib, id, project),
        }
    }
}

/// What happens to one asset.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub source: Option<Source>,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Fab: the build that is used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine_version: Option<String>,
    /// Free assets: the texture size that is used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    pub needs_download: bool,
    /// Absent when a download is needed but its size isn't known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_bytes: Option<u64>,
    /// The project folder it goes into.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    /// Files already in the project with different content. They are kept, not replaced. Not
    /// known yet when the asset has to be downloaded first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub differing_files_kept: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// Why this can't be done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One asset, and the work it takes (`None`: nothing to do, or it can't be done).
pub struct Planned {
    pub preview: Preview,
    pub work: Option<Work>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewResult {
    pub project: String,
    pub engine: Engine,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_engine_version: Option<String>,
    pub assets: Vec<Preview>,
    pub total_download_bytes: u64,
    /// Some download sizes aren't known, so the total is too low.
    pub size_incomplete: bool,
    /// Adding these would first ask the user in the app.
    pub needs_approval: bool,
}

/// The project in the app's list with this path. Agents can't name any other folder.
pub fn listed_project(state: &AppState, path: &str) -> Result<UeProject, String> {
    crate::add::pick_project(
        crate::projects::listed(state),
        path,
        crate::platform::Os::current(),
    )
    .ok_or_else(|| {
        format!(
            "{path} isn't in Asset Atlas's project list. Use a path from list_projects, or ask the user to add the project in the app."
        )
    })
}

/// The version from `all` a project can use best: its own, else the closest older one, else
/// the oldest.
fn best_for(all: &[String], project: Option<&str>) -> Option<String> {
    let newest = all.iter().max_by_key(|v| version_key(v));
    let Some(p) = project.map(version_key) else {
        return newest.cloned();
    };
    all.iter()
        .filter(|v| version_key(v) <= p)
        .max_by_key(|v| version_key(v))
        .or(all.iter().min_by_key(|v| version_key(v)))
        .cloned()
}

/// The build to use when the agent names none: a downloaded one if the project can load it,
/// else the best of all builds.
pub fn default_build(item: &LibraryItem, project: Option<&str>) -> Option<String> {
    let loads = |v: &String| project.is_none_or(|p| version_key(v) <= version_key(p));
    best_for(&item.downloaded, project)
        .filter(loads)
        .or_else(|| best_for(&look::engine_versions(item), project))
}

fn choose(item: &LibraryItem, r: &AssetRef, project: Option<&str>) -> Result<String, String> {
    match r.engine_version.as_deref() {
        Some(v) => look::pick_build(item, Some(v)),
        None => default_build(item, project)
            .ok_or_else(|| format!("{} has no Unreal build.", item.title)),
    }
}

fn fab_item<'a>(fab: Option<&'a Fab>, id: &str) -> Result<&'a LibraryItem, String> {
    fab.ok_or(look::NO_LIBRARY)?
        .items
        .get(id)
        .ok_or_else(|| look::no_fab_asset(id))
}

/// The size of the download, noting on `p` when it can't be had.
async fn size_fab(state: &AppState, item: &LibraryItem, version: &str, p: &mut Preview) {
    match look::build_size(state, item, version).await {
        Ok(b) => p.download_bytes = Some(b.download_bytes),
        Err(e) => p.warnings.push(format!("Download size unknown: {e}")),
    }
}

async fn fab(
    state: &AppState,
    fab: Option<&Fab>,
    r: &AssetRef,
    project: Option<&UeProject>,
) -> Result<Planned, String> {
    let item = fab_item(fab, &r.id)?;
    let project = project
        .map(|p| crate::add::require_unreal(p.clone()))
        .transpose()?;
    let engine = project.as_ref().and_then(|p| p.engine_version.clone());
    let engine = engine.as_deref();
    let version = choose(item, r, engine)?;
    let needs_download = !item.downloaded.contains(&version);
    let mut p = Preview {
        title: Some(item.title.clone()),
        engine_version: Some(version.clone()),
        needs_download,
        download_bytes: (!needs_download).then_some(0),
        ..Default::default()
    };
    let work = match project {
        Some(project) => {
            let check = check_add(state, item, version.clone(), needs_download, &project).await?;
            if check.version_check == VersionCheck::AssetNewer {
                return Err(format!(
                    "{} is for Unreal {version}, and {} uses {}: Unreal can't load assets from a newer version. It has builds for {}.",
                    item.title,
                    project.name,
                    engine.unwrap_or("an older one"),
                    look::engine_versions(item).join(", "),
                ));
            }
            p.warnings.extend(match check.version_check {
                VersionCheck::Unknown => {
                    Some("This project's Unreal version isn't known.".to_string())
                }
                _ => check.message,
            });
            p.differing_files_kept = (!needs_download).then_some(check.conflicts);
            let content = std::path::Path::new(&project.dir).join("Content");
            p.destination = Some(content.display().to_string());
            let (job, info) = copy_job(item, version.clone(), &project)?;
            Some(Work::FabAdd {
                job: Box::new(job),
                info,
                project,
            })
        }
        None if needs_download => Some(Work::Fab(job_for(item, &version)?)),
        None => None,
    };
    if needs_download {
        size_fab(state, item, &version, &mut p).await;
    }
    Ok(Planned { preview: p, work })
}

const NO_FOLDER: &str = "No folder is set for free assets. Ask the user to download one from the Poly Haven or ambientCG tab first: the app then asks for a folder.";

async fn free(
    state: &AppState,
    lib: LibraryId,
    r: &AssetRef,
    project: Option<&UeProject>,
) -> Result<Planned, String> {
    if r.engine_version.is_some() {
        return Err("engine_version is for Fab assets only.".into());
    }
    let item = look::free_item(state, lib, &r.id)?;
    let root = free_root(state).ok_or(NO_FOLDER)?;
    let setting = state.config.lock().unwrap().free_size.clone();
    let mut p = Preview {
        title: Some(item.title.clone()),
        ..Default::default()
    };
    match project {
        Some(project) => {
            let c = crate::freecopy::check_free(state, lib.key(), &item.id, &project.path).await?;
            p.needs_download = c.needs_download;
            p.size = Some(c.size);
            p.differing_files_kept = (!c.needs_download).then_some(c.conflicts);
            let dest = crate::freecopy::dest_dir(project, lib, &item.id);
            p.destination = Some(dest.display().to_string());
        }
        None => {
            let size = resolve_size(&item.sizes, &setting);
            let done = look::free_states(state, lib).remove(&item.id);
            p.needs_download = !size
                .as_ref()
                .is_some_and(|s| done.is_some_and(|d| d.complete.contains(s)));
            p.size = size;
        }
    }
    let mut plan = None;
    if p.needs_download {
        match plan_for(lib, &item, &setting).await {
            Ok(d) => {
                p.size = Some(d.resolved_size.clone());
                p.download_bytes = d.files.iter().map(|f| f.size).sum();
                plan = Some(d);
            }
            // Without a plan there's nothing to download.
            Err(e) => return Err(format!("Couldn't read the files of {}: {e}", item.title)),
        }
        if p.download_bytes.is_none() {
            p.warnings.push("Download size unknown.".into());
        }
    } else {
        p.download_bytes = Some(0);
    }
    if item.license.attribution {
        p.warnings.push(format!(
            "License {}: the author must be credited.",
            item.license.label
        ));
    }
    if !item.license.commercial {
        p.warnings.push(format!(
            "License {}: no commercial use.",
            item.license.label
        ));
    }
    let work = match (project, plan) {
        (Some(project), _) => Some(Work::FreeAdd {
            lib,
            id: item.id,
            project: project.clone(),
        }),
        (None, Some(plan)) => Some(Work::Free {
            lib,
            item: Box::new(item),
            plan,
            root,
        }),
        (None, None) => None,
    };
    Ok(Planned { preview: p, work })
}

pub const MAX_ASSETS: usize = 20;

/// Plans each asset: into `project`, or only a download.
pub async fn plan(
    state: &AppState,
    project: Option<&UeProject>,
    assets: &[AssetRef],
) -> Result<Vec<Planned>, String> {
    if assets.is_empty() || assets.len() > MAX_ASSETS {
        return Err(format!("Name between 1 and {MAX_ASSETS} assets."));
    }
    let library = assets
        .iter()
        .any(|r| r.source == Source::Fab)
        .then(|| look::fab(state))
        .flatten();
    let mut out = Vec::new();
    for r in assets {
        let done = match r.source.library() {
            None => fab(state, library.as_ref(), r, project).await,
            Some(l) => free(state, l, r, project).await,
        };
        let mut one = done.unwrap_or_else(|e| Planned {
            preview: Preview {
                error: Some(e),
                ..Default::default()
            },
            work: None,
        });
        one.preview.source = Some(r.source);
        one.preview.id = r.id.clone();
        out.push(one);
    }
    Ok(out)
}

/// One call may download this much before the user is asked (owner's decision).
pub const FREE_HAND: u64 = 10 * 1024 * 1024 * 1024;

/// What a set of downloads adds up to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Total {
    pub bytes: u64,
    /// Some sizes aren't known.
    pub incomplete: bool,
}

impl Total {
    pub fn of<'a>(v: impl IntoIterator<Item = &'a Preview>) -> Total {
        let mut t = Total {
            bytes: 0,
            incomplete: false,
        };
        for p in v.into_iter().filter(|p| p.error.is_none()) {
            match p.download_bytes {
                Some(n) => t.bytes = t.bytes.saturating_add(n),
                None => t.incomplete = true,
            }
        }
        t
    }
    pub fn needs_approval(self) -> bool {
        self.incomplete || self.bytes > FREE_HAND
    }
}

pub async fn preview(
    state: &AppState,
    project: UeProject,
    assets: &[AssetRef],
) -> Result<PreviewResult, String> {
    let assets: Vec<Preview> = plan(state, Some(&project), assets)
        .await?
        .into_iter()
        .map(|p| p.preview)
        .collect();
    let total = Total::of(&assets);
    Ok(PreviewResult {
        project: project.name,
        engine: project.engine,
        project_engine_version: project.engine_version,
        assets,
        total_download_bytes: total.bytes,
        size_incomplete: total.incomplete,
        needs_approval: total.needs_approval(),
    })
}
