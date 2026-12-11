# fab.com endpoints, as seen from inside a fab.com page (2026-12-10)

These are unofficial endpoints, used by fab.com's own site. They were all called with `fetch` inside a hidden
fab.com page through the app's bridge (`src-tauri/src/fabweb/page.rs`). The `testdata/` samples are trimmed
and scrubbed: English text, USD.

## Verified signed out

| Request | Result | Notes |
|---|---|---|
| `GET /i/users/context` | 200 JSON | `countryCode`, `currencyCode`, `featureFlags`; no account fields signed out |
| `GET /i/listings/search?q=…&is_free=1&asset_formats=unreal-engine&count=24` | 200 JSON | see below |
| `GET /i/listings/search?q=…&asset_formats=unreal-engine&count=24` | 200 JSON | mixed prices; paid = `startingPrice.price > 0` |
| `GET /i/listings/{uid}` | 200 JSON | full licenses with `offerId` and `priceTier` |
| `GET /i/layouts/homepage` | 200 JSON, ~415 KB | arrives as 3 bridge chunks; limited-time free picks |
| `GET /i/users/me/listings-states?listing_ids=…` | **401** `{"detail": "...credentials were not provided."}` | needs a fab.com sign-in |

### Search

- **Response:** `{results, cursors: {next, previous}, next, previous, aggregations}`.
  - `results[]` fields: `uid`, `title`, `listingType`, `isFree`, `startingPrice {price, offerId, priceTierId}`, `assetFormats[].assetFormatType.code`, `thumbnails[0].images[]` (`url`, `width`), `user.sellerName`, `category`, `licenses`, `ratings`.
- **Paging:** at most **24 results per page**, whatever `count` says. The next page is `cursor=<cursors.next>`; it is `null` on the last page.
- **No total count:** "Claim all (N)" must page through to count. `aggregate_on=listing_types` is rejected with a 400.
- **`is_free=1`** returns listings with a free license (`startingPrice.price == 0`). In those results `isFree` is true only when every license is free, so `startingPrice` is the field to use.
- **`asset_formats=unreal-engine`** filters to listings with an Unreal Engine format; every result checked had that format.
- **Prices:** search prices come from USD price tiers (e.g. `…_USD_3999_…` → 39.99). The listing detail is in the user's currency.

### Licenses (listing detail)

- `licenses[]` holds `name`, `slug` (`personal`/`professional`), `offerId`, and `priceTier {price, discountedPrice, discountStartDate, discountEndDate, currencyCode}`.
- **A license is free** when `price == 0`, or when `discountedPrice == 0` and now is within the discount dates. Limited-time picks are paid listings with a 100% discount on every license.

### Limited-time free picks

- `GET /i/layouts/homepage` → `blades[]`. The pick block has **`isLimitedFreeContent: true`** (`url: "/limited-time-free"`), and `tiles[].listing` is a search-style listing.
- **The end date** is `discountEndDate` on the listing detail's licenses; the block title has it only as localized text.
- On 2026-12-10 there were 3 picks, all with Unreal formats.

### The user's library ↔ store listings

- Cached `library.json` entries hold `url = https://www.fab.com/listings/<uid>` (232 of 234 entries), so ownership against the local library can match by listing uid.

## Verified signed in (2026-12-11, owner present, 2 claim requests)

- **The account:** `GET /i/users/me` holds `epicId`, the Epic account id, used for the same-account check. `/i/users/context` has no account fields even when signed in.
- **Ownership:** `GET /i/users/me/listings-states?listing_ids=A&listing_ids=B` → `[{uid, acquired, entitlementId, wishlisted}]`. Owned means `acquired: true`.
- **Claiming:** `POST /i/listings/{uid}/add-to-library` with a form body `offer_id=<offerId of the license priced 0>`, plus the `X-CsrfToken` header from the `fab_csrftoken` cookie.
  - **Success:** `204` with an empty body; the listing is then `acquired: true`.
  - **A license free only through a 100% discount** (a limited-time pick): `400 {"detail":{"offerId":["Not free."]}}`. Picks go through fab.com's own checkout, so the app opens them on fab.com and doesn't claim them.
- **Sign-in:** works in the app's fab.com window, which has its own browser storage (`fab-web` in the app's data folder) and stays signed in across restarts.

## Not verified yet

- **The answer for claiming a listing that's already owned.** Claim runs skip owned listings beforehand, using the listing states.
- **A Cloudflare challenge page:** none appeared in about 25 requests.
