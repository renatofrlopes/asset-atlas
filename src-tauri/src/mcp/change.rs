//! What agents can change, once the user allows it: queue downloads and adds, read the lists
//! again, check and repair downloads, and cancel what an agent started. Differing project files
//! are always kept, and large downloads wait for the user's answer in the app.
use super::plan::{Planned, Preview, Total, Work, plan};
use super::tools::{AssetRef, Source};
use super::{Host, News};
use crate::download::DownloadJob;
use crate::jobs::JobBoard;
use crate::projects::UeProject;
use crate::state::AppState;
use crate::verify::FileStatus;
use futures::FutureExt;
use futures::future::{BoxFuture, Shared};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Unanswered requests at once: more would only pile up dialogs.
const MAX_WAITING: usize = 5;
/// Answered requests remembered, so the agent can read the answer.
const KEEP_ANSWERED: usize = 20;
/// An agent may have a source read again this often.
const REFRESH_EVERY: Duration = Duration::from_secs(5 * 60);
/// A finished check is handed out this long. After that the files are checked again.
const CHECK_KEPT: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    Waiting,
    Approved,
    Declined,
}

/// A download too large to start without asking the user.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub id: String,
    pub state: Answer,
    /// Where the assets go, when they're also added to a project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub assets: Vec<Asked>,
    pub total_bytes: u64,
    /// Some sizes aren't known, so the total is too low.
    pub size_incomplete: bool,
    /// The jobs it became, once approved.
    pub job_keys: Vec<String>,
    /// Assets that couldn't be started after the approval.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
    #[serde(skip)]
    work: Vec<Work>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    pub title: String,
    pub bytes: Option<u64>,
}

impl Request {
    pub fn waiting(&self) -> bool {
        self.state == Answer::Waiting
    }
    fn keys(&self) -> Vec<String> {
        self.work.iter().map(Work::key).collect()
    }
}

type CheckResult = Result<(crate::verify::VerifyReport, u64), String>;

struct Check {
    result: Shared<BoxFuture<'static, CheckResult>>,
    ended: Arc<Mutex<Option<Instant>>>,
}

struct Bad {
    files: Vec<String>,
    bytes: u64,
}

/// What agents have going on.
#[derive(Default)]
pub struct AgentWork {
    /// Jobs agents queued, with the run they were (see `JobBoard::run`).
    runs: Mutex<HashMap<String, u64>>,
    /// Oldest first.
    asks: Mutex<(u64, Vec<Request>)>,
    refreshed: Mutex<HashMap<Source, Instant>>,
    checks: Mutex<HashMap<(String, String), Check>>,
    bad: Mutex<HashMap<(String, String), Bad>>,
}

impl AgentWork {
    /// Whether an agent started the job now (or last) under this key. The user may have
    /// started the same one again since.
    pub fn started(&self, board: &JobBoard, key: &str) -> bool {
        let runs = self.runs.lock().unwrap();
        runs.get(key).is_some_and(|n| board.run(key) == Some(*n))
    }

    /// Newest first.
    pub fn requests(&self) -> Vec<Request> {
        let a = self.asks.lock().unwrap();
        a.1.iter().rev().cloned().collect()
    }

    pub fn request(&self, id: &str) -> Option<Request> {
        self.requests().into_iter().find(|r| r.id == id)
    }

    /// Oldest first.
    pub fn waiting(&self) -> Vec<Request> {
        let a = self.asks.lock().unwrap();
        a.1.iter().filter(|r| r.waiting()).cloned().collect()
    }

    /// Adds a request, or returns the waiting one for the same work.
    fn ask(&self, mut r: Request) -> Result<Request, String> {
        let mut a = self.asks.lock().unwrap();
        let (next, all) = &mut *a;
        let keys = r.keys();
        if let Some(same) = all.iter().find(|o| o.waiting() && o.keys() == keys) {
            return Ok(same.clone());
        }
        if all.iter().filter(|o| o.waiting()).count() >= MAX_WAITING {
            return Err(format!(
                "{MAX_WAITING} downloads already wait for the user's approval in Asset Atlas. Wait for an answer first."
            ));
        }
        *next += 1;
        r.id = format!("approval:{next}");
        all.push(r.clone());
        let answered = all.iter().filter(|o| !o.waiting()).count();
        let mut extra = answered.saturating_sub(KEEP_ANSWERED);
        all.retain(|o| {
            let drop = extra > 0 && !o.waiting();
            extra -= usize::from(drop);
            !drop
        });
        Ok(r)
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut Request)) {
        if let Some(r) = self.asks.lock().unwrap().1.iter_mut().find(|r| r.id == id) {
            f(r);
        }
    }
}

pub fn allowed(state: &AppState) -> Result<(), String> {
    if state.config.lock().unwrap().agents_change {
        Ok(())
    } else {
        Err("The user hasn't allowed agents to download or add assets. They can switch it on in Asset Atlas, under Agents.".into())
    }
}

/// Queues work and remembers that an agent did.
fn queue(host: &dyn Host, work: Work) -> Result<bool, String> {
    let key = work.key();
    let queued = host.enqueue(work)?;
    if queued && let Some(run) = host.app_state().jobs.run(&key) {
        let state = host.app_state();
        let mut runs = state.agents.work.runs.lock().unwrap();
        runs.insert(key, run);
        // Jobs the app has forgotten don't need remembering here.
        runs.retain(|k, n| state.jobs.run(k) == Some(*n));
    }
    Ok(queued)
}

// ───────────── download_assets, add_to_project ─────────────

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Queued,
    AlreadyQueued,
    AlreadyDownloaded,
    WaitingForApproval,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartedAsset {
    #[serde(flatten)]
    pub asset: Preview,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    /// For get_jobs and cancel_job.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job_key: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartResult {
    pub assets: Vec<StartedAsset>,
    pub total_download_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_id: Option<String>,
    pub message: String,
}

impl StartResult {
    /// Nothing was started because at least one asset can't be done.
    pub fn refused(&self) -> bool {
        self.assets.iter().any(|a| a.asset.error.is_some())
    }
}

/// Downloads the assets, and adds them to `project` if there is one. All or nothing: one asset
/// that can't be done stops the call before anything is queued.
pub async fn start(
    host: &dyn Host,
    project: Option<UeProject>,
    assets: &[AssetRef],
) -> Result<StartResult, String> {
    let state = host.app_state();
    allowed(state)?;
    let planned = plan(state, project.as_ref(), assets).await?;
    begin(host, project, planned)
}

fn begin(
    host: &dyn Host,
    project: Option<UeProject>,
    planned: Vec<Planned>,
) -> Result<StartResult, String> {
    let state = host.app_state();
    // Planning can take a while: the user may have switched changes off meanwhile.
    allowed(state)?;
    let total = Total::of(planned.iter().map(|p| &p.preview));
    let mut out = StartResult {
        assets: vec![],
        total_download_bytes: total.bytes,
        approval_id: None,
        message: String::new(),
    };
    let as_is = |p: Planned, outcome| StartedAsset {
        job_key: p.work.as_ref().map(Work::key),
        outcome: p
            .work
            .is_none()
            .then_some(Outcome::AlreadyDownloaded)
            .or(outcome),
        asset: p.preview,
    };
    if planned.iter().any(|p| p.preview.error.is_some()) {
        out.assets = planned
            .into_iter()
            .map(|p| StartedAsset {
                asset: p.preview,
                outcome: None,
                job_key: None,
            })
            .collect();
        out.message = "Nothing was started, because of the errors above.".into();
        return Ok(out);
    }
    if total.needs_approval() {
        let r = state.agents.work.ask(Request {
            id: String::new(),
            state: Answer::Waiting,
            project: project.map(|p| p.name),
            assets: planned
                .iter()
                .filter(|p| p.preview.needs_download)
                .map(|p| Asked {
                    title: p.preview.title.clone().unwrap_or_default(),
                    bytes: p.preview.download_bytes,
                })
                .collect(),
            total_bytes: total.bytes,
            size_incomplete: total.incomplete,
            job_keys: vec![],
            problems: vec![],
            work: planned.iter().filter_map(|p| p.work.clone()).collect(),
        })?;
        host.tell(News::Approvals);
        out.assets = planned
            .into_iter()
            .map(|p| as_is(p, Some(Outcome::WaitingForApproval)))
            .collect();
        out.message = format!(
            "Nothing has started yet. {}, so Asset Atlas is asking the user. Tell them, then call get_jobs with this approval id and wait_seconds. Once approved, it lists the job keys.",
            if total.incomplete {
                "The download size isn't known"
            } else {
                "This downloads more than 10 GB"
            }
        );
        out.approval_id = Some(r.id);
        return Ok(out);
    }
    let mut names = vec![];
    for p in planned {
        let outcome = match &p.work {
            None => None,
            Some(w) => Some(if queue(host, w.clone())? {
                names.push(p.preview.title.clone().unwrap_or_default());
                Outcome::Queued
            } else {
                Outcome::AlreadyQueued
            }),
        };
        out.assets.push(as_is(p, outcome));
    }
    if let Some(first) = names.first() {
        let more = match names.len() {
            1 => String::new(),
            n => format!(" and {} more", n - 1),
        };
        let what = match &project {
            Some(p) => format!("is adding {first}{more} to {}", p.name),
            None => format!("is downloading {first}{more}"),
        };
        host.tell(News::Did(format!("An AI agent {what}.")));
    }
    out.message = match (&project, names.is_empty()) {
        (_, true) => "Nothing new to start.".into(),
        (None, _) => "Follow the jobs with get_jobs.".into(),
        (Some(_), _) => "Follow the jobs with get_jobs. When they're done, list_asset_files shows the files: gamePath for Fab assets; for free assets pass project_path, and import them from there.".into(),
    };
    Ok(out)
}

/// The user's answer to a large download.
pub fn answer(host: &dyn Host, id: &str, allow: bool) -> Result<(), String> {
    let state = host.app_state();
    if allow {
        allowed(state)?;
    }
    let agents = &state.agents.work;
    // Taken in one step, so two clicks can't start it twice.
    let work = {
        let mut a = agents.asks.lock().unwrap();
        let r =
            a.1.iter_mut()
                .find(|r| r.id == id && r.waiting())
                .ok_or("This request was already answered.")?;
        let work = std::mem::take(&mut r.work);
        if allow {
            r.job_keys = work.iter().map(Work::key).collect();
            r.state = Answer::Approved;
        } else {
            r.state = Answer::Declined;
        }
        work
    };
    if allow {
        for w in work {
            let key = w.key();
            if let Err(e) = queue(host, w) {
                agents.update(id, |r| {
                    r.job_keys.retain(|k| *k != key);
                    r.problems.push(e);
                });
            }
        }
    }
    host.tell(News::Approvals);
    Ok(())
}

/// Declines everything still waiting: the user switched changes off.
pub fn drop_waiting(host: &dyn Host) {
    for r in host.app_state().agents.work.waiting() {
        let _ = answer(host, &r.id, false);
    }
}

// ───────────── cancel_job ─────────────

pub fn cancel(state: &AppState, key: &str) -> Result<(), String> {
    allowed(state)?;
    let job = state
        .jobs
        .get(key)
        .ok_or_else(|| format!("No job {key}. Use a key from get_jobs."))?;
    if !state.agents.work.started(&state.jobs, key) {
        return Err("The user started this job, so only they can cancel it.".into());
    }
    if job.finished() {
        return Err(format!("This job has already ended ({}).", job.state));
    }
    state.downloads.cancel(key);
    Ok(())
}

/// The app's own wording says less about what to do.
fn signed_in(e: String) -> String {
    if e == crate::error::AppError::NotLoggedIn.to_string() {
        super::look::NOT_SIGNED_IN.into()
    } else {
        e
    }
}

// ───────────── refresh_library ─────────────

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Refreshed {
    pub source: Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assets: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// Counts a refresh of `s`, or says how long to wait.
fn take_refresh(state: &AppState, s: Source, now: Instant) -> Result<(), String> {
    let mut last = state.agents.work.refreshed.lock().unwrap();
    if let Some(ago) = last.get(&s).map(|t| now.duration_since(*t))
        && ago < REFRESH_EVERY
    {
        return Err(format!(
            "Refreshed less than 5 minutes ago. Try again in {} seconds.",
            (REFRESH_EVERY - ago).as_secs() + 1
        ));
    }
    last.insert(s, now);
    Ok(())
}

pub async fn refresh(host: Arc<dyn Host>, sources: Vec<Source>) -> Vec<Refreshed> {
    let state = host.app_state();
    let mut out: Vec<Refreshed> = vec![];
    for s in sources {
        if out.iter().any(|r| r.source == s) {
            continue;
        }
        let done = match take_refresh(state, s, Instant::now()) {
            Err(e) => Err(e),
            Ok(()) => match s.library() {
                None => {
                    let r = crate::library::fetch_library(state).await;
                    if r.is_ok() {
                        host.tell(News::Library);
                    }
                    r.map(|l| l.results.len()).map_err(signed_in)
                }
                Some(l) => crate::sources::commands::load_catalog(&state.data_dir, l, true)
                    .await
                    .and_then(|c| c.note.map_or(Ok(c.items.len()), Err)),
            },
        };
        out.push(Refreshed {
            source: s,
            assets: done.as_ref().ok().copied(),
            problem: done.err(),
        });
    }
    out
}

// ───────────── verify_asset, repair_asset ─────────────

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BadFile {
    pub path: String,
    pub problem: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckView {
    pub engine_version: String,
    /// Still checking: call verify_asset again to go on waiting.
    pub checking: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bad: Option<usize>,
    /// The first 50 bad files.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bad_files: Vec<BadFile>,
    /// What repair_asset would download.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repair_bytes: Option<u64>,
}

/// The downloaded (or half-downloaded) version to check.
fn local_version(state: &AppState, id: &str, asked: Option<&str>) -> Result<String, String> {
    let item = super::look::fab_item(state, id)?;
    let here = [&item.downloaded[..], &item.incomplete[..]].concat();
    let v = match asked {
        Some(v) => super::look::plain_version(v).to_string(),
        None => here.first().cloned().unwrap_or_default(),
    };
    if here.contains(&v) {
        Ok(v)
    } else {
        Err(format!(
            "{} isn't downloaded{}.",
            item.title,
            asked.map(|_| format!(" for {v}")).unwrap_or_default()
        ))
    }
}

fn idle(state: &AppState, id: &str) -> Result<(), String> {
    let busy = state
        .jobs
        .list()
        .iter()
        .any(|j| j.asset_id == id && !j.finished());
    if busy {
        return Err(
            "This asset is being downloaded or copied. Wait for that to end (get_jobs).".into(),
        );
    }
    Ok(())
}

/// Checks a download, waiting up to `wait` for the result. The check goes on without the caller.
pub async fn verify(
    host: Arc<dyn Host>,
    id: &str,
    version: Option<&str>,
    wait: Duration,
) -> Result<CheckView, String> {
    let state = host.app_state();
    allowed(state)?;
    let version = local_version(state, id, version)?;
    let key = (id.to_string(), version.clone());
    let work = &state.agents.work;
    let running = |mine: bool| {
        let mut c = work.checks.lock().unwrap();
        c.retain(|_, c| {
            c.ended
                .lock()
                .unwrap()
                .is_none_or(|t| t.elapsed() < CHECK_KEPT)
        });
        if mine {
            c.get(&key).map(|c| c.result.clone())
        } else {
            c.values()
                .find(|c| c.ended.lock().unwrap().is_none())
                .map(|c| c.result.clone())
        }
    };
    let result = match running(true) {
        Some(r) => r,
        None => {
            idle(state, id)?;
            if running(false).is_some() {
                return Err("Another download is being checked. Try again when it's done.".into());
            }
            state.agents.manifests.take().await?;
            let title = super::look::fab_item(state, id)?.title;
            host.tell(News::Did(format!("An AI agent is checking {title}.")));
            start_check(host.clone(), key.clone())
        }
    };
    let Ok(done) = tokio::time::timeout(wait, result).await else {
        return Ok(CheckView {
            engine_version: version,
            checking: true,
            files: None,
            bad: None,
            bad_files: vec![],
            repair_bytes: None,
        });
    };
    work.checks.lock().unwrap().remove(&key);
    let (report, bytes) = done.map_err(signed_in)?;
    Ok(CheckView {
        engine_version: version,
        checking: false,
        files: Some(report.total),
        bad: Some(report.bad.len()),
        bad_files: report
            .bad
            .into_iter()
            .take(50)
            .map(|(path, s)| BadFile {
                path,
                problem: match s {
                    FileStatus::Ok => "ok",
                    FileStatus::Missing => "missing",
                    FileStatus::SizeMismatch { .. } => "wrong size",
                    FileStatus::HashMismatch => "wrong content",
                },
            })
            .collect(),
        repair_bytes: (bytes > 0).then_some(bytes),
    })
}

fn start_check(
    host: Arc<dyn Host>,
    key: (String, String),
) -> Shared<BoxFuture<'static, CheckResult>> {
    let ended = Arc::new(Mutex::new(None));
    let (h, k, e) = (host.clone(), key.clone(), ended.clone());
    let task = tokio::spawn(async move {
        let state = h.app_state();
        let r = crate::verify::verify_local(state, &k.0, &k.1, |_, _| {}).await;
        if let Ok((report, bytes)) = &r {
            let mut bad = state.agents.work.bad.lock().unwrap();
            if report.bad.is_empty() {
                bad.remove(&k);
            } else {
                let files = report.bad.iter().map(|(p, _)| p.clone()).collect();
                bad.insert(
                    k,
                    Bad {
                        files,
                        bytes: *bytes,
                    },
                );
            }
        }
        r
    });
    let result = async move {
        let r = task
            .await
            .unwrap_or_else(|_| Err("The check failed (see the app's log).".into()));
        *e.lock().unwrap() = Some(Instant::now());
        r
    }
    .boxed()
    .shared();
    // Polled here too, so `ended` is set even when nobody waits any more.
    tokio::spawn(result.clone());
    let check = Check {
        result: result.clone(),
        ended,
    };
    let state = host.app_state();
    state.agents.work.checks.lock().unwrap().insert(key, check);
    result
}

/// Downloads the files the last check found bad again.
pub fn repair(host: &dyn Host, id: &str, version: Option<&str>) -> Result<StartResult, String> {
    let state = host.app_state();
    allowed(state)?;
    let version = local_version(state, id, version)?;
    idle(state, id)?;
    let key = (id.to_string(), version.clone());
    let (item, artifact, _) = crate::verify::resolve_local(state, id, &version)?;
    let mut bads = state.agents.work.bad.lock().unwrap();
    let bad = bads
        .get(&key)
        .ok_or("No bad files are known. Run verify_asset first.")?;
    let planned = Planned {
        preview: Preview {
            source: Some(Source::Fab),
            id: id.into(),
            title: Some(item.title.clone()),
            engine_version: Some(version.clone()),
            needs_download: true,
            download_bytes: Some(bad.bytes),
            ..Default::default()
        },
        work: Some(Work::Fab(DownloadJob {
            asset_id: item.asset_id,
            namespace: item.namespace,
            title: item.title,
            artifact_id: artifact,
            engine_version: version,
            only_files: Some(bad.files.clone()),
        })),
    };
    bads.remove(&key);
    drop(bads);
    begin(host, None, vec![planned])
}
