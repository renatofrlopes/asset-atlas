//! Fab's limited-time free picks: which they are, when they end, and the badge count.
use super::FabError;
use super::api::{self, StoreListing};
use super::claim::owned_on_fab;
use super::page::Requester;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

/// How often the picks are checked while the app runs (seconds).
pub const EVERY: u64 = 6 * 3600;
const FILE: &str = "fab-picks.json";

/// The last check, kept in the app's data folder.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PicksState {
    /// When fab.com was last asked (seconds since 1970).
    pub checked_at: Option<u64>,
    /// Pick ids the user has seen in the dialog.
    pub seen: Vec<String>,
    pub picks: Vec<StoreListing>,
    /// Picks the fab.com account owns; `None` when that isn't known (signed out).
    pub owned: Option<Vec<String>>,
    /// When the free period ends (fab.com's date, UTC).
    pub ends: Option<String>,
}

impl PicksState {
    pub fn load(dir: &Path) -> PicksState {
        std::fs::read_to_string(dir.join(FILE))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::write(dir.join(FILE), serde_json::to_string(self)?)
    }

    pub fn owned_set(&self) -> Option<HashSet<String>> {
        self.owned.as_ref().map(|v| v.iter().cloned().collect())
    }
}

pub fn due(st: &PicksState, now: u64) -> bool {
    st.checked_at.is_none_or(|t| now.saturating_sub(t) >= EVERY)
}

/// The badge count: Unreal picks not owned (signed in), or not yet seen (ownership unknown).
pub fn badge(picks: &[StoreListing], owned: Option<&HashSet<String>>, seen: &[String]) -> usize {
    picks
        .iter()
        .filter(|p| p.unreal)
        .filter(|p| match owned {
            Some(o) => !o.contains(&p.uid),
            None => !seen.contains(&p.uid),
        })
        .count()
}

/// What one check found.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub picks: Vec<StoreListing>,
    pub owned: Option<HashSet<String>>,
    pub ends: Option<String>,
}

/// Asks fab.com for the current picks (home page), when they end (first pick's detail) and
/// which are owned. Ownership is `None` when fab.com is signed out or won't say.
pub async fn check(r: &dyn Requester) -> Result<Check, FabError> {
    let resp = r.request("GET", "/i/layouts/homepage", None).await?;
    let picks = api::parse_picks(api::classify(&resp)?)?;
    if picks.is_empty() {
        return Ok(Check {
            picks,
            owned: Some(HashSet::new()),
            ends: None,
        });
    }
    let ends = match r
        .request("GET", &format!("/i/listings/{}", picks[0].uid), None)
        .await
    {
        Ok(resp) => api::classify(&resp).ok().and_then(api::free_until),
        Err(_) => None,
    };
    let uids: Vec<String> = picks.iter().map(|p| p.uid.clone()).collect();
    let owned = owned_on_fab(r, &uids).await.ok();
    Ok(Check { picks, owned, ends })
}

/// Records a check in the state.
pub fn apply(st: &mut PicksState, c: Check, now: u64) {
    st.checked_at = Some(now);
    st.picks = c.picks;
    st.ends = c.ends;
    st.owned = c.owned.map(|o| {
        let mut v: Vec<String> = o.into_iter().collect();
        v.sort();
        v
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fabweb::testutil::{Fake, ok};

    const HOME: &str = include_str!("testdata/homepage.json");
    const LISTING_PICK: &str = include_str!("testdata/listing_pick.json");

    fn pick(uid: &str, unreal: bool) -> StoreListing {
        StoreListing {
            uid: uid.into(),
            title: uid.into(),
            seller: "S".into(),
            thumbnail: None,
            listing_type: "3d-model".into(),
            free: false,
            price: Some("$10.00".into()),
            url: format!("https://www.fab.com/listings/{uid}"),
            unreal,
        }
    }

    #[test]
    fn due_after_six_hours() {
        let mut st = PicksState::default();
        assert!(due(&st, 1_000));
        st.checked_at = Some(1_000);
        assert!(!due(&st, 1_000 + 6 * 3600 - 1));
        assert!(due(&st, 1_000 + 6 * 3600));
    }

    #[test]
    fn badge_signed_in_counts_unclaimed_unreal() {
        let picks = [pick("a", true), pick("b", true), pick("c", true)];
        let owned = HashSet::from(["b".to_string()]);
        assert_eq!(badge(&picks, Some(&owned), &["a".into()]), 2);
    }

    #[test]
    fn badge_signed_out_counts_unseen() {
        let picks = [pick("a", true), pick("b", true), pick("c", true)];
        assert_eq!(badge(&picks, None, &["a".into(), "b".into()]), 1);
        assert_eq!(badge(&picks, None, &[]), 3);
    }

    #[test]
    fn not_for_unreal_never_counted() {
        let picks = [pick("a", false), pick("b", true)];
        assert_eq!(badge(&picks, Some(&HashSet::new()), &[]), 1);
        assert_eq!(badge(&picks, None, &[]), 1);
    }

    #[tokio::test]
    async fn check_reads_picks_end_and_ownership() {
        let picks = crate::fabweb::api::parse_picks(HOME).unwrap();
        let states = format!(
            r#"[{{"uid":"{}","acquired":true}},{{"uid":"{}","acquired":false}}]"#,
            picks[0].uid, picks[1].uid
        );
        let f = Fake::new(vec![ok(200, HOME), ok(200, LISTING_PICK), ok(200, &states)]);
        let c = check(&f).await.unwrap();
        assert_eq!(c.picks.len(), 3);
        assert_eq!(c.ends.as_deref(), Some("2026-12-15T14:59:00Z"));
        assert_eq!(c.owned, Some(HashSet::from([picks[0].uid.clone()])));
        let calls = f.calls();
        assert_eq!(calls[0], "GET /i/layouts/homepage ");
        assert_eq!(calls[1], format!("GET /i/listings/{} ", picks[0].uid));
        assert!(calls[2].starts_with("GET /i/users/me/listings-states?"));
    }

    #[tokio::test]
    async fn check_signed_out_has_no_ownership() {
        let f = Fake::new(vec![ok(200, HOME), ok(200, LISTING_PICK), ok(401, "{}")]);
        let c = check(&f).await.unwrap();
        assert_eq!(c.picks.len(), 3);
        assert_eq!(c.owned, None);
    }

    #[tokio::test]
    async fn check_with_no_picks_asks_nothing_more() {
        let f = Fake::new(vec![ok(200, r#"{"blades":[]}"#)]);
        let c = check(&f).await.unwrap();
        assert!(c.picks.is_empty());
        assert_eq!(c.ends, None);
        assert_eq!(f.calls().len(), 1);
    }

    #[tokio::test]
    async fn check_challenge_is_an_error() {
        let f = Fake::new(vec![ok(403, "<!DOCTYPE html>")]);
        assert_eq!(check(&f).await.unwrap_err(), FabError::Challenge);
    }

    #[test]
    fn state_saves_and_loads() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(PicksState::load(d.path()), PicksState::default());
        let mut st = PicksState::default();
        apply(
            &mut st,
            Check {
                picks: vec![pick("a", true)],
                owned: Some(HashSet::from(["a".to_string()])),
                ends: Some("2026-12-15T14:59:00Z".into()),
            },
            42,
        );
        st.seen = vec!["a".into()];
        st.save(d.path()).unwrap();
        let back = PicksState::load(d.path());
        assert_eq!(back, st);
        assert_eq!(back.checked_at, Some(42));
        assert_eq!(back.owned, Some(vec!["a".to_string()]));
        std::fs::write(d.path().join("fab-picks.json"), "{bad").unwrap();
        assert_eq!(PicksState::load(d.path()), PicksState::default());
    }
}
