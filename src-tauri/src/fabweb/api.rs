//! Reading fab.com's answers into the app's types (pure; tested on scrubbed samples).
use super::{FabError, FabResponse};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

/// A Fab store listing as the app shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreListing {
    pub uid: String,
    pub title: String,
    pub seller: String,
    pub thumbnail: Option<String>,
    pub listing_type: String,
    /// Has a free license now (claimable).
    pub free: bool,
    /// Starting price as fab.com's search gives it (USD), for paid listings.
    pub price: Option<String>,
    pub url: String,
    /// Has an Unreal Engine format.
    pub unreal: bool,
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

/// One search-style listing object (search results, home page tiles).
fn listing(v: &Value) -> Option<StoreListing> {
    let uid = v.get("uid")?.as_str()?.to_string();
    let start = v.get("startingPrice");
    let price = start.and_then(|p| p.get("price")).and_then(Value::as_f64);
    let discounted = start
        .and_then(|p| p.get("discountedPrice"))
        .and_then(Value::as_f64);
    let free = price == Some(0.0) || discounted == Some(0.0);
    let images = v
        .pointer("/thumbnails/0/images")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let thumbnail = images
        .iter()
        .find(|i| i.get("width").and_then(Value::as_u64).unwrap_or(0) >= 200)
        .or(images.last())
        .and_then(|i| i.get("url"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let unreal = v
        .get("assetFormats")
        .and_then(Value::as_array)
        .is_some_and(|f| {
            f.iter().any(|f| {
                f.pointer("/assetFormatType/code").and_then(Value::as_str) == Some("unreal-engine")
            })
        });
    Some(StoreListing {
        url: format!("https://www.fab.com/listings/{uid}"),
        title: s(&v["title"]),
        seller: s(&v["user"]["sellerName"]),
        thumbnail,
        listing_type: s(&v["listingType"]),
        free,
        price: match price {
            Some(p) if !free => Some(format!("${p:.2}")),
            _ => None,
        },
        unreal,
        uid,
    })
}

/// A search page: its listings and the cursor of the next page (`None` on the last).
pub fn parse_search(json: &str) -> Result<(Vec<StoreListing>, Option<String>), FabError> {
    let v: Value = serde_json::from_str(json)
        .map_err(|e| FabError::Other(format!("Unexpected answer: {e}")))?;
    let results = v
        .get("results")
        .and_then(Value::as_array)
        .ok_or_else(|| FabError::Other("Unexpected answer: no results".into()))?;
    let next = v
        .pointer("/cursors/next")
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok((results.iter().filter_map(listing).collect(), next))
}

fn licenses(json: &str) -> Result<Vec<Value>, FabError> {
    let v: Value = serde_json::from_str(json)
        .map_err(|e| FabError::Other(format!("Unexpected answer: {e}")))?;
    Ok(v.get("licenses")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

/// The offer to claim from a listing's detail: the first license free at `now` (ISO-8601 UTC,
/// `YYYY-MM-DDTHH:MM:SSZ`), either priced 0 or discounted to 0 within its discount dates.
pub fn free_offer(listing_json: &str, now: &str) -> Result<Option<String>, FabError> {
    Ok(licenses(listing_json)?.iter().find_map(|l| {
        let t = &l["priceTier"];
        let is_free = t["price"].as_f64() == Some(0.0)
            || (t["discountedPrice"].as_f64() == Some(0.0)
                && t["discountStartDate"].as_str().is_none_or(|d| d <= now)
                && t["discountEndDate"].as_str().is_none_or(|d| now <= d));
        is_free.then(|| s(&l["offerId"])).filter(|o| !o.is_empty())
    }))
}

/// When a limited-time free period ends (a license's discount end date), if it has one.
pub fn free_until(listing_json: &str) -> Option<String> {
    licenses(listing_json).ok()?.iter().find_map(|l| {
        let t = &l["priceTier"];
        (t["discountedPrice"].as_f64() == Some(0.0))
            .then(|| t["discountEndDate"].as_str().map(str::to_string))
            .flatten()
    })
}

/// Sorts an answer into its JSON body or the error the user should see.
pub fn classify(r: &FabResponse) -> Result<&str, FabError> {
    let html = r.body.trim_start().starts_with('<');
    match r.status {
        _ if html => Err(FabError::Challenge),
        200..=299 => Ok(&r.body),
        401 => Err(FabError::SignedOut),
        403 | 429 => Err(FabError::Throttled),
        0 => Err(FabError::Other(format!(
            "Couldn't reach fab.com: {}",
            r.body
        ))),
        s => Err(FabError::Other(format!("fab.com answered {s}"))),
    }
}

/// Leaves out listings already in the user's Fab library (shown in "Your Fab library").
pub fn drop_owned_library(
    listings: Vec<StoreListing>,
    library_uids: &HashSet<String>,
) -> Vec<StoreListing> {
    listings
        .into_iter()
        .filter(|l| !library_uids.contains(&l.uid))
        .collect()
}

/// The listing uid in a library entry's `https://www.fab.com/listings/<uid>` link.
pub fn listing_uid_from_url(url: &str) -> Option<String> {
    let uid = url.strip_prefix("https://www.fab.com/listings/")?;
    (uid.len() == 36 && uid.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
        .then(|| uid.to_string())
}

/// A store search request: Unreal Engine listings, one page of 24, free ones only if `free`.
pub fn search_path(query: &str, free: bool, cursor: Option<&str>) -> String {
    let mut q = url::form_urlencoded::Serializer::new(String::new());
    q.append_pair("q", query)
        .append_pair("asset_formats", "unreal-engine")
        .append_pair("count", "24");
    if free {
        q.append_pair("is_free", "1");
    }
    if let Some(c) = cursor {
        q.append_pair("cursor", c);
    }
    format!("/i/listings/search?{}", q.finish())
}

/// The Epic account id fab.com is signed in to (`epicId` in `/i/users/me`).
pub fn parse_epic_id(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    v.get("epicId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// The listings owned, from `/i/users/me/listings-states` (`acquired: true`).
pub fn parse_states(json: &str) -> Result<HashSet<String>, FabError> {
    let v: Value = serde_json::from_str(json)
        .map_err(|e| FabError::Other(format!("Unexpected answer: {e}")))?;
    let list = v
        .as_array()
        .ok_or_else(|| FabError::Other("Unexpected answer: no listing states".into()))?;
    Ok(list
        .iter()
        .filter(|x| x["acquired"].as_bool() == Some(true))
        .filter_map(|x| x["uid"].as_str().map(str::to_string))
        .collect())
}

/// The limited-time free picks on fab.com's home page (`isLimitedFreeContent` blocks).
pub fn parse_picks(json: &str) -> Result<Vec<StoreListing>, FabError> {
    let v: Value = serde_json::from_str(json)
        .map_err(|e| FabError::Other(format!("Unexpected answer: {e}")))?;
    let mut seen = HashSet::new();
    Ok(v.get("blades")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|b| b["isLimitedFreeContent"].as_bool() == Some(true))
        .flat_map(|b| b["tiles"].as_array().cloned().unwrap_or_default())
        .filter_map(|t| listing(&t["listing"]))
        .filter(|l| seen.insert(l.uid.clone()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const FREE: &str = include_str!("testdata/search_free.json");
    const PAID: &str = include_str!("testdata/search_paid.json");
    const LAST: &str = include_str!("testdata/search_last_page.json");
    const HOME: &str = include_str!("testdata/homepage.json");
    const LISTING_FREE: &str = include_str!("testdata/listing_free.json");
    const LISTING_PICK: &str = include_str!("testdata/listing_pick.json");
    const SIGNED_OUT: &str = include_str!("testdata/signed_out_401.json");

    fn resp(status: u16, body: &str) -> FabResponse {
        FabResponse {
            status,
            body: body.to_string(),
        }
    }

    #[test]
    fn parse_search_free_and_paid() {
        let (free, next) = parse_search(FREE).unwrap();
        assert_eq!(free.len(), 4);
        assert!(free.iter().all(|l| l.free && l.unreal && l.price.is_none()));
        assert_eq!(next.as_deref(), Some("bz0yNA=="));
        let l = &free[0];
        assert!(!l.uid.is_empty() && !l.title.is_empty() && !l.seller.is_empty());
        assert_eq!(l.url, format!("https://www.fab.com/listings/{}", l.uid));
        assert!(
            l.thumbnail
                .as_deref()
                .unwrap()
                .starts_with("https://media.fab.com/")
        );
        assert_eq!(l.listing_type, "3d-model");

        let (paid, _) = parse_search(PAID).unwrap();
        assert!(paid.iter().all(|l| !l.free));
        assert_eq!(paid[0].price.as_deref(), Some("$599.99"));

        let (_, none) = parse_search(LAST).unwrap();
        assert_eq!(none, None);
    }

    #[test]
    fn parse_search_rejects_garbage() {
        assert!(parse_search("<html>").is_err());
    }

    #[test]
    fn free_offer_from_listing_detail() {
        let now = "2026-12-10T12:00:00Z";
        // free personal license: its offer is claimed
        let o = free_offer(LISTING_FREE, now).unwrap();
        assert_eq!(o.as_deref(), Some("9edeec3a3c88435fb61d87e8757ee742"));
        // a limited-time pick: free by a 100% discount while it lasts
        assert_eq!(
            free_offer(LISTING_PICK, now).unwrap().as_deref(),
            Some("e0a1d9014c134583a33dc7b15775aeb4")
        );
        assert_eq!(
            free_offer(LISTING_PICK, "2026-12-16T00:00:00Z").unwrap(),
            None
        );
        assert_eq!(
            free_offer(LISTING_PICK, "2026-11-30T00:00:00Z").unwrap(),
            None
        );
    }

    #[test]
    fn free_until_reads_the_discount_end() {
        assert_eq!(
            free_until(LISTING_PICK).as_deref(),
            Some("2026-12-15T14:59:00Z")
        );
        assert_eq!(free_until(LISTING_FREE), None);
    }

    #[test]
    fn classify_maps_statuses() {
        assert_eq!(classify(&resp(200, "{}")).unwrap(), "{}");
        assert_eq!(classify(&resp(204, "")).unwrap(), "");
        assert_eq!(classify(&resp(401, SIGNED_OUT)), Err(FabError::SignedOut));
        assert_eq!(classify(&resp(403, "{}")), Err(FabError::Throttled));
        assert_eq!(classify(&resp(429, "{}")), Err(FabError::Throttled));
        assert_eq!(
            classify(&resp(403, "<!DOCTYPE html><title>Just a moment...</title>")),
            Err(FabError::Challenge)
        );
        assert_eq!(
            classify(&resp(200, "  <html><body>")),
            Err(FabError::Challenge)
        );
        assert!(matches!(
            classify(&resp(500, "{}")),
            Err(FabError::Other(_))
        ));
        assert!(matches!(
            classify(&resp(0, "TypeError: Failed to fetch")),
            Err(FabError::Other(_))
        ));
    }

    #[test]
    fn store_hits_drop_owned_library_items() {
        let (free, _) = parse_search(FREE).unwrap();
        let owned: HashSet<String> = [free[1].uid.clone()].into();
        let left = drop_owned_library(free.clone(), &owned);
        assert_eq!(left.len(), free.len() - 1);
        assert!(left.iter().all(|l| l.uid != free[1].uid));
    }

    #[test]
    fn library_uid_from_url() {
        assert_eq!(
            listing_uid_from_url(
                "https://www.fab.com/listings/741803fe-c4b1-462e-87a7-ae84ca4a5eb0"
            ),
            Some("741803fe-c4b1-462e-87a7-ae84ca4a5eb0".into())
        );
        assert_eq!(listing_uid_from_url("https://example.com/listings/x"), None);
        assert_eq!(listing_uid_from_url(""), None);
    }

    #[test]
    fn epic_id_from_me() {
        assert_eq!(
            parse_epic_id(r#"{"uid":"u","epicId":"abc123","displayName":"x"}"#),
            Some("abc123".into())
        );
        assert_eq!(parse_epic_id(r#"{"epicId":""}"#), None);
        assert_eq!(parse_epic_id("<html>"), None);
    }

    #[test]
    fn owned_from_listing_states() {
        let owned = parse_states(
            r#"[{"uid":"a","acquired":true,"entitlementId":"e","wishlisted":false},
                {"uid":"b","acquired":false,"entitlementId":null,"wishlisted":true}]"#,
        )
        .unwrap();
        assert_eq!(owned, HashSet::from(["a".to_string()]));
        assert!(parse_states("{}").is_err());
    }

    #[test]
    fn search_paths() {
        assert_eq!(
            search_path("medieval tower", true, None),
            "/i/listings/search?q=medieval+tower&asset_formats=unreal-engine&count=24&is_free=1"
        );
        assert_eq!(
            search_path("a&b=c", false, Some("bz0yNA==")),
            "/i/listings/search?q=a%26b%3Dc&asset_formats=unreal-engine&count=24&cursor=bz0yNA%3D%3D"
        );
    }

    #[test]
    fn parse_picks_reads_limited_free() {
        let picks = parse_picks(HOME).unwrap();
        assert_eq!(picks.len(), 3);
        assert!(picks.iter().all(|l| l.unreal));
        assert_eq!(picks[0].title, "Toy Maker's Workshop Environment");
        assert_eq!(picks[0].price.as_deref(), Some("$39.99"));
        assert!(parse_picks(r#"{"blades":[]}"#).unwrap().is_empty());
    }
}
