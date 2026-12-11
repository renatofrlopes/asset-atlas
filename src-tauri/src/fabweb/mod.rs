//! Fab store access through fab.com's own website, from a hidden fab.com page.
//! Unofficial: fab.com has no public API for this (the app says so before first use).
pub mod api;
pub mod claim;
pub mod page;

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
    let listings = listings.into_iter().filter(|l| l.free == free).collect();
    Ok(StorePage {
        listings: api::drop_owned_library(listings, &library_uids(&app)),
        next,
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
