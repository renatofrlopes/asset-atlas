//! Claiming free Fab listings: paced, one at a time, stopping on throttling or a human check.
use super::api::{self, StoreListing};
use super::page::Requester;
use super::{FabError, FabResponse};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum Outcome {
    Claimed,
    AlreadyOwned,
    /// No license is free now: buying it is left to fab.com.
    NeedsCheckout,
    NotUnreal,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClaimReport {
    /// (uid, title, outcome) for every listing handled, in order.
    pub items: Vec<(String, String, Outcome)>,
    /// Why claiming stopped early, if it did; the listings after it are not in `items`.
    pub stopped: Option<FabError>,
}

/// A report as the app shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportView {
    pub items: Vec<ReportItem>,
    pub stopped: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportItem {
    pub uid: String,
    pub title: String,
    pub outcome: Outcome,
}

impl From<&ClaimReport> for ReportView {
    fn from(r: &ClaimReport) -> Self {
        ReportView {
            items: r
                .items
                .iter()
                .map(|(uid, title, outcome)| ReportItem {
                    uid: uid.clone(),
                    title: title.clone(),
                    outcome: outcome.clone(),
                })
                .collect(),
            stopped: r.stopped.as_ref().map(|e| e.to_string()),
        }
    }
}

/// Errors that end the whole run (asking again would not help, or would make it worse).
fn stops(e: &FabError) -> bool {
    matches!(
        e,
        FabError::SignedOut | FabError::Challenge | FabError::Throttled | FabError::Timeout
    )
}

fn detail_is_unreal(detail: &str) -> bool {
    serde_json::from_str::<Value>(detail)
        .ok()
        .and_then(|v| v.get("assetFormats").and_then(Value::as_array).cloned())
        .is_some_and(|f| {
            f.iter().any(|f| {
                f.pointer("/assetFormatType/code").and_then(Value::as_str) == Some("unreal-engine")
            })
        })
}

/// What fab.com's answer to a claim request means.
fn claim_outcome(r: &FabResponse) -> Result<Outcome, FabError> {
    let lower = r.body.to_lowercase();
    if matches!(r.status, 400 | 409) && (lower.contains("already") || lower.contains("owned")) {
        return Ok(Outcome::AlreadyOwned);
    }
    // fab.com's answer for a license it won't add by request (seen live on a 100% discount)
    if r.status == 400 && lower.contains("not free") {
        return Ok(Outcome::NeedsCheckout);
    }
    api::classify(r).map(|_| Outcome::Claimed)
}

/// Claims one listing: reads its detail, picks the free license's offer, and asks for it.
async fn claim_one(r: &dyn Requester, uid: &str) -> Result<Outcome, FabError> {
    let resp = r
        .request("GET", &format!("/i/listings/{uid}"), None)
        .await?;
    let detail = api::classify(&resp)?;
    if !detail_is_unreal(detail) {
        return Ok(Outcome::NotUnreal);
    }
    let Some(offer) = api::free_offer(detail)? else {
        return Ok(Outcome::NeedsCheckout);
    };
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("offer_id", &offer)
        .finish();
    let resp = r
        .request(
            "POST",
            &format!("/i/listings/{uid}/add-to-library"),
            Some(body),
        )
        .await?;
    claim_outcome(&resp)
}

/// Claims `items` one by one, `pause` apart. Listings in `owned` are reported as already owned
/// without asking fab.com. Stops on signed-out, throttling, a human check or a timeout, and
/// after the current listing when `tok` is cancelled. `on_item(done, total)` follows progress.
pub async fn claim_listings(
    r: &dyn Requester,
    items: Vec<StoreListing>,
    owned: &HashSet<String>,
    pause: Duration,
    tok: &CancellationToken,
    on_item: &(dyn Fn(usize, usize) + Send + Sync),
) -> ClaimReport {
    let mut rep = ClaimReport::default();
    let total = items.len();
    let mut asked = false;
    for (i, l) in items.into_iter().enumerate() {
        if tok.is_cancelled() {
            break;
        }
        let outcome = if owned.contains(&l.uid) {
            Outcome::AlreadyOwned
        } else {
            if asked && !pause.is_zero() {
                tokio::time::sleep(pause).await;
            }
            asked = true;
            match claim_one(r, &l.uid).await {
                Ok(o) => o,
                Err(e) if stops(&e) => {
                    rep.stopped = Some(e);
                    break;
                }
                Err(e) => Outcome::Failed(e.to_string()),
            }
        };
        rep.items.push((l.uid, l.title, outcome));
        on_item(i + 1, total);
    }
    rep
}

/// Pages through the free store search for `query`, up to `cap` listings.
/// Returns the listings and whether the cap cut the list short.
pub async fn collect_free(
    r: &dyn Requester,
    query: &str,
    cap: usize,
) -> Result<(Vec<StoreListing>, bool), FabError> {
    let mut out: Vec<StoreListing> = vec![];
    let mut seen = HashSet::new();
    let mut cursor: Option<String> = None;
    loop {
        let resp = r
            .request(
                "GET",
                &api::search_path(query, true, cursor.as_deref()),
                None,
            )
            .await?;
        let (page, next) = api::parse_search(api::classify(&resp)?)?;
        for l in page.into_iter().filter(|l| l.free && l.unreal) {
            if out.len() == cap {
                return Ok((out, true));
            }
            if seen.insert(l.uid.clone()) {
                out.push(l);
            }
        }
        match next {
            Some(c) if out.len() < cap => cursor = Some(c),
            Some(_) => return Ok((out, true)),
            None => return Ok((out, false)),
        }
    }
}

/// Which of `uids` the fab.com account owns, asked 24 listings at a time.
pub async fn owned_on_fab(r: &dyn Requester, uids: &[String]) -> Result<HashSet<String>, FabError> {
    let mut owned = HashSet::new();
    for batch in uids.chunks(24) {
        // built before the await: the serializer isn't Send
        let query = {
            let mut q = url::form_urlencoded::Serializer::new(String::new());
            for u in batch {
                q.append_pair("listing_ids", u);
            }
            q.finish()
        };
        let path = format!("/i/users/me/listings-states?{query}");
        let resp = r.request("GET", &path, None).await?;
        owned.extend(api::parse_states(api::classify(&resp)?)?);
    }
    Ok(owned)
}

/// One line for the end of a run, e.g. "Claimed 21, already owned 1, needs checkout 1".
pub fn summary(rep: &ClaimReport) -> String {
    let count = |f: fn(&Outcome) -> bool| rep.items.iter().filter(|(_, _, o)| f(o)).count();
    let parts = [
        ("Claimed", count(|o| *o == Outcome::Claimed)),
        ("already owned", count(|o| *o == Outcome::AlreadyOwned)),
        ("needs checkout", count(|o| *o == Outcome::NeedsCheckout)),
        ("not for Unreal", count(|o| *o == Outcome::NotUnreal)),
        ("failed", count(|o| matches!(o, Outcome::Failed(_)))),
    ];
    let mut s = parts
        .iter()
        .enumerate()
        .filter(|(i, (_, n))| *i == 0 || *n > 0)
        .map(|(_, (label, n))| format!("{label} {n}"))
        .collect::<Vec<_>>()
        .join(", ");
    if let Some(e) = &rep.stopped {
        s.push_str(&format!(". Stopped: {e}"));
    }
    s
}

/// Claims go to the account fab.com is signed in to, so it must be the app's Epic account.
pub fn check_account(launcher: Option<&str>, fab: Option<&str>) -> Result<(), String> {
    match (launcher, fab) {
        (None, _) => Err("Sign in on the Fab tab first.".into()),
        (Some(_), None) => Err(FabError::SignedOut.to_string()),
        (Some(a), Some(b)) if a == b => Ok(()),
        _ => Err("fab.com is signed in to a different Epic account than the app. Sign in to fab.com with the same account to claim.".into()),
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ` for seconds since 1970 (UTC), to compare with fab.com's dates.
pub fn iso_utc(secs: u64) -> String {
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::future::BoxFuture;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    const LISTING_FREE: &str = include_str!("testdata/listing_free.json");
    const LISTING_PICK: &str = include_str!("testdata/listing_pick.json");

    /// Answers requests from a script, in order, and records what was asked.
    struct Fake {
        answers: Mutex<VecDeque<Result<FabResponse, FabError>>>,
        calls: Mutex<Vec<String>>,
    }
    impl Fake {
        fn new(answers: Vec<Result<FabResponse, FabError>>) -> Fake {
            Fake {
                answers: Mutex::new(answers.into()),
                calls: Mutex::new(vec![]),
            }
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }
    impl Requester for Fake {
        fn request<'a>(
            &'a self,
            method: &'a str,
            path: &'a str,
            body: Option<String>,
        ) -> BoxFuture<'a, Result<FabResponse, FabError>> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("{method} {path} {}", body.unwrap_or_default()));
            let a = self
                .answers
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Err(FabError::Other("no more answers".into())));
            Box::pin(async move { a })
        }
    }

    fn ok(status: u16, body: &str) -> Result<FabResponse, FabError> {
        Ok(FabResponse {
            status,
            body: body.into(),
        })
    }
    fn item(uid: &str) -> StoreListing {
        StoreListing {
            uid: uid.into(),
            title: format!("T {uid}"),
            seller: "S".into(),
            thumbnail: None,
            listing_type: "3d-model".into(),
            free: true,
            price: None,
            url: format!("https://www.fab.com/listings/{uid}"),
            unreal: true,
        }
    }
    async fn run(f: &Fake, uids: &[&str], owned: &[&str]) -> ClaimReport {
        let owned: HashSet<String> = owned.iter().map(|s| s.to_string()).collect();
        claim_listings(
            f,
            uids.iter().map(|u| item(u)).collect(),
            &owned,
            Duration::ZERO,
            &CancellationToken::new(),
            &|_, _| {},
        )
        .await
    }
    fn outcomes(r: &ClaimReport) -> Vec<(&str, &Outcome)> {
        r.items.iter().map(|(u, _, o)| (u.as_str(), o)).collect()
    }

    #[tokio::test]
    async fn claims_in_order_and_reports() {
        let f = Fake::new(vec![
            ok(200, LISTING_FREE),
            ok(204, ""),
            ok(200, LISTING_FREE),
            ok(200, "{}"),
        ]);
        let r = run(&f, &["a", "b"], &[]).await;
        assert_eq!(
            outcomes(&r),
            vec![("a", &Outcome::Claimed), ("b", &Outcome::Claimed)]
        );
        assert_eq!(r.stopped, None);
        assert_eq!(
            f.calls(),
            vec![
                "GET /i/listings/a ",
                "POST /i/listings/a/add-to-library offer_id=9edeec3a3c88435fb61d87e8757ee742",
                "GET /i/listings/b ",
                "POST /i/listings/b/add-to-library offer_id=9edeec3a3c88435fb61d87e8757ee742",
            ]
        );
        assert_eq!(summary(&r), "Claimed 2");
    }

    #[tokio::test]
    async fn skips_owned() {
        let f = Fake::new(vec![ok(200, LISTING_FREE), ok(204, "")]);
        let r = run(&f, &["a", "b"], &["a"]).await;
        assert_eq!(
            outcomes(&r),
            vec![("a", &Outcome::AlreadyOwned), ("b", &Outcome::Claimed)]
        );
        assert_eq!(f.calls().len(), 2, "nothing asked for the owned one");
        assert_eq!(summary(&r), "Claimed 1, already owned 1");
    }

    #[tokio::test]
    async fn already_owned_answer_counts_as_owned() {
        let f = Fake::new(vec![
            ok(200, LISTING_FREE),
            ok(400, r#"{"detail":"You already own this listing."}"#),
        ]);
        let r = run(&f, &["a"], &[]).await;
        assert_eq!(outcomes(&r), vec![("a", &Outcome::AlreadyOwned)]);
    }

    #[tokio::test]
    async fn free_license_is_claimed_paid_only_needs_checkout() {
        // a discounted-to-free pick goes through fab.com's checkout, not a claim request
        let f = Fake::new(vec![ok(200, LISTING_PICK)]);
        let r = run(&f, &["p"], &[]).await;
        assert_eq!(outcomes(&r), vec![("p", &Outcome::NeedsCheckout)]);
        assert_eq!(f.calls().len(), 1, "no claim request for a paid listing");
    }

    #[tokio::test]
    async fn not_free_answer_needs_checkout() {
        // fab.com's live answer for a license it won't add by request
        let f = Fake::new(vec![
            ok(200, LISTING_FREE),
            ok(400, r#"{"detail":{"offerId":["Not free."]}}"#),
        ]);
        let r = run(&f, &["a"], &[]).await;
        assert_eq!(outcomes(&r), vec![("a", &Outcome::NeedsCheckout)]);
    }

    #[tokio::test]
    async fn not_unreal_is_left_alone() {
        let detail = LISTING_FREE.replace("unreal-engine", "unity");
        let f = Fake::new(vec![ok(200, &detail)]);
        let r = run(&f, &["u"], &[]).await;
        assert_eq!(outcomes(&r), vec![("u", &Outcome::NotUnreal)]);
        assert_eq!(f.calls().len(), 1);
    }

    #[tokio::test]
    async fn throttle_stops_and_reports_only_done() {
        let f = Fake::new(vec![
            ok(200, LISTING_FREE),
            ok(204, ""),
            ok(200, LISTING_FREE),
            ok(204, ""),
            ok(429, "{}"),
        ]);
        let r = run(&f, &["a", "b", "c", "d"], &[]).await;
        assert_eq!(
            outcomes(&r),
            vec![("a", &Outcome::Claimed), ("b", &Outcome::Claimed)]
        );
        assert_eq!(r.stopped, Some(FabError::Throttled));
        assert_eq!(f.calls().len(), 5);
        assert_eq!(
            summary(&r),
            "Claimed 2. Stopped: fab.com is limiting requests; try again later."
        );
    }

    #[tokio::test]
    async fn challenge_stops() {
        let f = Fake::new(vec![
            ok(200, LISTING_FREE),
            ok(403, "<!DOCTYPE html><title>Just a moment...</title>"),
        ]);
        let r = run(&f, &["a", "b"], &[]).await;
        assert!(r.items.is_empty());
        assert_eq!(r.stopped, Some(FabError::Challenge));
    }

    #[tokio::test]
    async fn signed_out_stops() {
        let f = Fake::new(vec![ok(200, LISTING_FREE), ok(401, "{}")]);
        let r = run(&f, &["a", "b"], &[]).await;
        assert_eq!(r.stopped, Some(FabError::SignedOut));
    }

    #[tokio::test]
    async fn other_failures_carry_on() {
        let f = Fake::new(vec![
            ok(200, LISTING_FREE),
            ok(500, "{}"),
            ok(200, LISTING_FREE),
            ok(204, ""),
        ]);
        let r = run(&f, &["a", "b"], &[]).await;
        assert!(matches!(r.items[0].2, Outcome::Failed(_)));
        assert_eq!(r.items[1].2, Outcome::Claimed);
        assert_eq!(summary(&r), "Claimed 1, failed 1");
    }

    #[tokio::test]
    async fn cancel_stops_after_current() {
        let f = Fake::new(vec![ok(200, LISTING_FREE), ok(204, "")]);
        let tok = CancellationToken::new();
        let owned = HashSet::new();
        let t2 = tok.clone();
        let r = claim_listings(
            &f,
            vec![item("a"), item("b")],
            &owned,
            Duration::ZERO,
            &tok,
            &move |done, total| {
                assert_eq!(total, 2);
                if done == 1 {
                    t2.cancel();
                }
            },
        )
        .await;
        assert_eq!(outcomes(&r), vec![("a", &Outcome::Claimed)]);
        assert_eq!(f.calls().len(), 2);
    }

    fn page(start: usize, n: usize, next: Option<&str>) -> Result<FabResponse, FabError> {
        let results: Vec<String> = (start..start + n)
            .map(|i| {
                format!(
                    r#"{{"uid":"u{i}","title":"T{i}","listingType":"3d-model","startingPrice":{{"price":0.0}},"assetFormats":[{{"assetFormatType":{{"code":"unreal-engine"}}}}]}}"#
                )
            })
            .collect();
        let next = next.map_or("null".to_string(), |c| format!("\"{c}\""));
        ok(
            200,
            &format!(
                r#"{{"results":[{}],"cursors":{{"next":{next}}}}}"#,
                results.join(",")
            ),
        )
    }

    #[tokio::test]
    async fn claim_all_caps_at_500() {
        let pages: Vec<_> = (0..30).map(|p| page(p * 24, 24, Some("more"))).collect();
        let f = Fake::new(pages);
        let (items, capped) = collect_free(&f, "tree", 500).await.unwrap();
        assert_eq!(items.len(), 500);
        assert!(capped);
        assert_eq!(f.calls().len(), 21);
        assert!(f.calls()[1].contains("cursor=more"));
    }

    #[tokio::test]
    async fn collect_free_stops_at_last_page() {
        let f = Fake::new(vec![page(0, 24, Some("c1")), page(24, 5, None)]);
        let (items, capped) = collect_free(&f, "tree", 500).await.unwrap();
        assert_eq!(items.len(), 29);
        assert!(!capped);
    }

    #[tokio::test]
    async fn owned_on_fab_asks_in_batches_of_24() {
        let uids: Vec<String> = (0..30).map(|i| format!("u{i}")).collect();
        let f = Fake::new(vec![
            ok(
                200,
                r#"[{"uid":"u3","acquired":true},{"uid":"u4","acquired":false}]"#,
            ),
            ok(200, r#"[{"uid":"u29","acquired":true}]"#),
        ]);
        let owned = owned_on_fab(&f, &uids).await.unwrap();
        assert_eq!(owned, HashSet::from(["u3".to_string(), "u29".to_string()]));
        let calls = f.calls();
        assert_eq!(calls.len(), 2);
        assert!(
            calls[0].starts_with("GET /i/users/me/listings-states?listing_ids=u0&listing_ids=u1&")
        );
        assert_eq!(calls[0].matches("listing_ids=").count(), 24);
        assert_eq!(calls[1].matches("listing_ids=").count(), 6);
        assert!(
            owned_on_fab(&Fake::new(vec![]), &[])
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn owned_on_fab_signed_out() {
        let f = Fake::new(vec![ok(401, "{}")]);
        assert_eq!(
            owned_on_fab(&f, &["a".to_string()]).await,
            Err(FabError::SignedOut)
        );
    }

    #[test]
    fn account_mismatch_refuses() {
        assert_eq!(check_account(Some("abc"), Some("abc")), Ok(()));
        assert_eq!(
            check_account(Some("abc"), Some("xyz")),
            Err("fab.com is signed in to a different Epic account than the app. Sign in to fab.com with the same account to claim.".into())
        );
        assert_eq!(
            check_account(Some("abc"), None),
            Err(FabError::SignedOut.to_string())
        );
        assert_eq!(
            check_account(None, Some("abc")),
            Err("Sign in on the Fab tab first.".into())
        );
    }

    #[test]
    fn iso_time() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(1_765_368_000), "2025-12-10T12:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
    }
}
