//! Fab store access through fab.com's own website, from a hidden fab.com page.
//! Unofficial: fab.com has no public API for this (the app says so before first use).
pub mod api;
pub mod claim;
pub mod page;
pub mod picks;
#[cfg(test)]
mod testutil;

/// A fab.com answer as the page saw it.
#[derive(Debug, Clone, PartialEq)]
pub struct FabResponse {
    pub status: u16,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FabError {
    #[error("Signed out of fab.com.")]
    SignedOut,
    #[error("fab.com asked to confirm you're human.")]
    Challenge,
    #[error("fab.com is limiting requests; try again later.")]
    Throttled,
    #[error("fab.com didn't answer in time.")]
    Timeout,
    #[error("Not an allowed fab.com address: {0}")]
    NotAllowed(String),
    #[error("{0}")]
    Other(String),
}

// ───────────────────────── Tauri commands ─────────────────────────

use api::StoreListing;
use page::Requester;
use serde::Serialize;
use std::collections::HashSet;
use tauri::{AppHandle, Manager};

/// One page of store results for the All tab.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorePage {
    /// Listings not already in the user's Fab library.
    pub listings: Vec<StoreListing>,
    /// Cursor for the next page, if there is one.
    pub next: Option<String>,
    /// Free listings here the fab.com account already owns (newer than the cached library).
    pub owned: Vec<String>,
    /// fab.com answered as signed in (only asked for free results).
    pub signed_in: bool,
}

/// Listing uids of the cached Fab library (from each entry's fab.com link).
fn library_uids(app: &AppHandle) -> HashSet<String> {
    let state = app.state::<crate::state::AppState>();
    crate::library::load_cached_library(&state)
        .map(|lib| {
            lib.results
                .iter()
                .filter_map(|a| api::listing_uid_from_url(&a.url))
                .collect()
        })
        .unwrap_or_default()
}

/// Searches the Fab store (Unreal Engine listings): the free ones when `free`, else the paid ones.
#[tauri::command]
pub async fn store_search(
    app: AppHandle,
    query: String,
    free: bool,
    cursor: Option<String>,
) -> Result<StorePage, String> {
    let page = page::shared(&app).await;
    let r = page
        .request(
            "GET",
            &api::search_path(query.trim(), free, cursor.as_deref()),
            None,
        )
        .await
        .map_err(|e| e.to_string())?;
    let (listings, next) = api::parse_search(api::classify(&r).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let listings: Vec<StoreListing> = listings.into_iter().filter(|l| l.free == free).collect();
    let listings = api::drop_owned_library(listings, &library_uids(&app));
    let (owned, signed_in) = if free && !listings.is_empty() {
        let uids: Vec<String> = listings.iter().map(|l| l.uid.clone()).collect();
        match claim::owned_on_fab(page.as_ref(), &uids).await {
            Ok(o) => (o.into_iter().collect(), true),
            Err(_) => (vec![], false),
        }
    } else {
        (vec![], false)
    };
    Ok(StorePage {
        listings,
        next,
        owned,
        signed_in,
    })
}

/// The answer to the fab.com notice: "accepted", "declined", or `None` if never asked.
#[tauri::command]
pub fn get_fab_store(state: tauri::State<'_, crate::state::AppState>) -> Option<String> {
    state.config.lock().unwrap().fab_store.clone()
}

#[tauri::command]
pub fn set_fab_store(
    state: tauri::State<'_, crate::state::AppState>,
    accepted: bool,
) -> Result<(), String> {
    let mut cfg = state.config.lock().unwrap();
    cfg.fab_store = Some(if accepted { "accepted" } else { "declined" }.into());
    cfg.save(&state.data_dir).map_err(|e| e.to_string())
}

/// Checks fab.com is signed in to the same Epic account as the app (claims go to fab.com's
/// account). Ok, or the message to show; never returns either account id.
pub async fn same_account(app: &AppHandle) -> Result<(), String> {
    let launcher = {
        let state = app.state::<crate::state::AppState>();
        let mut egs = state.egs.lock().await;
        crate::auth::ensure_session(&state, &mut egs).await.ok()
    };
    let page = page::shared(app).await;
    let r = page
        .request("GET", "/i/users/me", None)
        .await
        .map_err(|e| e.to_string())?;
    let fab = match api::classify(&r) {
        Ok(body) => api::parse_epic_id(body),
        Err(FabError::SignedOut) => None,
        Err(e) => return Err(e.to_string()),
    };
    claim::check_account(launcher.as_deref(), fab.as_deref())
}

#[tauri::command]
pub async fn fab_account_check(app: AppHandle) -> Result<(), String> {
    same_account(&app).await
}

/// Development aid: claims one listing the way a claim run does and returns fab.com's raw
/// answer to the claim request (debug builds only).
#[tauri::command]
pub async fn fab_debug_claim(app: AppHandle, uid: String) -> Result<(u16, String), String> {
    if !cfg!(debug_assertions) {
        return Err("Not available.".into());
    }
    let page = page::shared(&app).await;
    let r = page
        .request("GET", &format!("/i/listings/{uid}"), None)
        .await
        .map_err(|e| e.to_string())?;
    let detail = api::classify(&r).map_err(|e| e.to_string())?;
    let offer = api::free_offer(detail)
        .map_err(|e| e.to_string())?
        .ok_or("No free license now.")?;
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("offer_id", &offer)
        .finish();
    let r = page
        .request(
            "POST",
            &format!("/i/listings/{uid}/add-to-library"),
            Some(body),
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok((r.status, r.body))
}

// ───────────────────────── claim job ─────────────────────────

use crate::download::{JobInfo, emit};
use tokio_util::sync::CancellationToken;

/// Seconds between claims, so a long run stays gentle on fab.com.
const CLAIM_PAUSE: std::time::Duration = std::time::Duration::from_secs(2);
/// The most listings one "Claim all" run takes.
const CLAIM_CAP: usize = 500;

#[derive(Debug, Clone, serde::Deserialize)]
pub struct ClaimItem {
    pub uid: String,
    pub title: String,
}

fn bare(i: ClaimItem) -> StoreListing {
    StoreListing {
        url: format!("https://www.fab.com/listings/{}", i.uid),
        uid: i.uid,
        title: i.title,
        seller: String::new(),
        thumbnail: None,
        listing_type: String::new(),
        free: true,
        price: None,
        unreal: true,
    }
}

/// Queues a claim run: the given listings, or every free result of `query` (up to 500).
/// Returns false if the same run is already queued.
#[tauri::command]
pub async fn start_claim(
    app: AppHandle,
    items: Option<Vec<ClaimItem>>,
    query: Option<String>,
) -> Result<bool, String> {
    let (key, title) = match (&items, &query) {
        (Some(v), _) if v.len() == 1 => (format!("claim:{}", v[0].uid), v[0].title.clone()),
        (Some(v), _) if !v.is_empty() => {
            let n = CLAIM_RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            (
                format!("claim:list:{n}"),
                format!("{} free listings", v.len()),
            )
        }
        (None, Some(q)) if !q.trim().is_empty() => (
            format!("claim:query:{}", q.trim().to_lowercase()),
            format!("Free Fab results for \"{}\"", q.trim()),
        ),
        _ => return Err("Nothing to claim.".into()),
    };
    let info = JobInfo {
        asset_id: key.clone(),
        key: key.clone(),
        kind: "claim",
        target: None,
        title,
        engine_version: String::new(),
    };
    let (h, i) = (app.clone(), info.clone());
    let accepted = app
        .state::<crate::state::AppState>()
        .downloads
        .spawn(&key, move |tok| run_claim(h, i, items, query, tok));
    if accepted {
        emit(&app, &info, "queued", 0, 0, 0, None);
    }
    Ok(accepted)
}

static CLAIM_RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

async fn run_claim(
    app: AppHandle,
    info: JobInfo,
    items: Option<Vec<ClaimItem>>,
    query: Option<String>,
    tok: CancellationToken,
) {
    match claim_job(&app, &info, items, query, &tok).await {
        Ok(msg) if tok.is_cancelled() => emit(&app, &info, "cancelled", 0, 0, 0, Some(msg)),
        Ok(msg) => emit(&app, &info, "done", 0, 0, 0, Some(msg)),
        Err(e) => emit(&app, &info, "failed", 0, 0, 0, Some(e)),
    }
}

async fn claim_job(
    app: &AppHandle,
    info: &JobInfo,
    items: Option<Vec<ClaimItem>>,
    query: Option<String>,
    tok: &CancellationToken,
) -> Result<String, String> {
    emit(app, info, "checking", 0, 0, 0, None);
    same_account(app).await?;
    let page = page::shared(app).await;
    let (listings, capped) = match (items, query) {
        (Some(v), _) => (v.into_iter().map(bare).collect::<Vec<_>>(), false),
        (None, Some(q)) => claim::collect_free(page.as_ref(), q.trim(), CLAIM_CAP)
            .await
            .map_err(|e| e.to_string())?,
        _ => return Err("Nothing to claim.".into()),
    };
    let mut owned = library_uids(app);
    let ask: Vec<String> = listings
        .iter()
        .filter(|l| !owned.contains(&l.uid))
        .map(|l| l.uid.clone())
        .collect();
    owned.extend(
        claim::owned_on_fab(page.as_ref(), &ask)
            .await
            .map_err(|e| e.to_string())?,
    );
    let total = listings.len() as u64;
    emit(app, info, "claiming", 0, total, 0, None);
    let on_item =
        |done: usize, total: usize| emit(app, info, "claiming", done as u64, total as u64, 0, None);
    let rep =
        claim::claim_listings(page.as_ref(), listings, &owned, CLAIM_PAUSE, tok, &on_item).await;
    let mut msg = claim::summary(&rep);
    if capped {
        msg.push_str(&format!(" (the first {CLAIM_CAP} free results)"));
    }
    app.state::<crate::state::AppState>()
        .claim_reports
        .lock()
        .unwrap()
        .insert(info.key.clone(), claim::ReportView::from(&rep));
    Ok(msg)
}

/// The report of a finished claim run, for its "Details" dialog.
#[tauri::command]
pub fn claim_report(
    state: tauri::State<'_, crate::state::AppState>,
    key: String,
) -> Option<claim::ReportView> {
    state.claim_reports.lock().unwrap().get(&key).cloned()
}

// ───────────────────────── free picks ─────────────────────────

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Runs a picks check and records it; errors are returned (callers decide to stay quiet).
async fn refresh_picks(app: &AppHandle) -> Result<(), FabError> {
    let page = page::shared(app).await;
    let c = picks::check(page.as_ref()).await?;
    let dir = app.state::<crate::state::AppState>().data_dir.clone();
    let mut st = picks::PicksState::load(&dir);
    picks::apply(&mut st, c, now_secs());
    st.save(&dir).map_err(|e| FabError::Other(e.to_string()))
}

/// The free-picks badge count. Checks fab.com when the last check is 6 hours old (only once the
/// fab.com notice was accepted), quietly: a failed check keeps the last known picks. The hidden
/// page is closed again afterwards unless it was already open.
#[tauri::command]
pub async fn picks_badge(app: AppHandle) -> usize {
    let state = app.state::<crate::state::AppState>();
    if state.config.lock().unwrap().fab_store.as_deref() != Some("accepted") {
        return 0;
    }
    let dir = state.data_dir.clone();
    if picks::due(&picks::PicksState::load(&dir), now_secs()) {
        let was_open = app.get_webview_window(page::WINDOW).is_some();
        let _ = refresh_picks(&app).await;
        if !was_open {
            page::shared(&app).await.close();
        }
    }
    let st = picks::PicksState::load(&dir);
    picks::badge(&st.picks, st.owned_set().as_ref(), &st.seen)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PicksView {
    pub picks: Vec<StoreListing>,
    /// Picks the fab.com account owns; `None` when fab.com is signed out.
    pub owned: Option<Vec<String>>,
    pub ends: Option<String>,
    /// When fab.com was last asked (seconds since 1970).
    pub checked_at: Option<u64>,
}

/// The current picks for the dialog (asking fab.com first when `refresh`, or if never asked).
/// Marks them seen, so the badge then counts only new ones.
#[tauri::command]
pub async fn free_picks(app: AppHandle, refresh: bool) -> Result<PicksView, String> {
    let dir = app.state::<crate::state::AppState>().data_dir.clone();
    if refresh || picks::PicksState::load(&dir).checked_at.is_none() {
        refresh_picks(&app).await.map_err(|e| e.to_string())?;
    }
    let mut st = picks::PicksState::load(&dir);
    st.seen = st.picks.iter().map(|p| p.uid.clone()).collect();
    st.save(&dir).map_err(|e| e.to_string())?;
    Ok(PicksView {
        picks: st.picks,
        owned: st.owned,
        ends: st.ends,
        checked_at: st.checked_at,
    })
}
