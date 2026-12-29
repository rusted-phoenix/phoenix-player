# Catalog & Source Protocol Notes

Phoenix Player ships with **no stream sources**. Users add Stremio stream and
subtitle addons in **Settings → Sources & addons** or import them as JSON.
Version 2.0 ignores catalog addresses in older settings and addon bundles.

## Metadata sources

The app defaults to **TMDB**. The client sends the built-in or user-supplied
API Read Access Token as a Bearer header. If the token is missing or TMDB
rejects it, the app uses Cinemeta. Users can also select **Cinemeta** directly.
Switching providers clears recommendation results and previews.

The app keeps IMDb IDs across providers. With TMDB selected, it fetches series
details from TMDB and the episode list from Cinemeta in parallel to preserve
the numbering used by stream addons and watch history. If the list is empty
or unavailable, it requests the seasons from TMDB.

Phoenix ranks recommendations on the device. Catalog requests still fetch
titles and ranking metadata, including TMDB keywords or Wikidata themes
in Cinemeta mode.

With TMDB, one list per keyword (`/discover/{movie|tv}?with_keywords=<id>`, most votes
first, at least 20 votes for movies and 10 for series) finds titles on the same subject.
Its `total_results` says how rare the keyword is. TMDB also tags moods ("hopeful"),
places and production facts ("sequel") as keywords. Phoenix counts the first two
less and ignores the last.

For a large library, the first page of the same list also shows how well known a subject
is: the votes of its best-known titles, plus an estimate for the rest. Phoenix compares
that with how many of the library's titles have the subject, so superheroes don't stand
out only because hits are full of them. These counts are saved with the library details
and looked up again after 60 days.

Searching while you type asks no server. The app keeps a list of well-known titles per source
in `catalog_cache/titles/` and loads it slowly in the background, waiting while a video is open.
With TMDB it is built from `/discover/{movie|tv}`, 20 titles per page: the most popular (50 pages)
and the best known since last year (40) every week, the most voted (250) every month.
`/discover` has no IMDb ids, so a title's id is looked up when it is opened. About one
in ten series with under 100 votes has none, so titles that little known are checked in advance.

TMDB's own search (`/search/movie`, `/search/tv`, `/search/person`) runs after Enter, or when
nothing in the list matches. It finds whole titles well, but few unfinished words and hardly
any typos, so the app adds the matches from its list to the results.

Parser fixtures live in `crates/*/tests/fixtures/`. Their structure is captured from the
real APIs; titles, release names and hashes are replaced with open films (Sintel) or
made-up ones.

## Cinemeta catalog protocol (`v3-cinemeta.strem.io`)

The disk cache (`catalog_cache/`) keeps movie metadata for 7 days, series
metadata for 6 hours and listings for 30 minutes. The client applies per-host
cooldowns after `429`, `403` or `503` responses.

| Endpoint | Returns |
|---|---|
| `GET /catalog/{movie\|series}/{top\|imdbRating\|year}[/genre=…&skip=…].json` | `{ metas: [CinemetaMeta] }` (50 per page) |
| `GET /catalog/{movie\|series}/top/search={query}.json` | `{ metas: [CinemetaMeta] }` |
| `GET https://cinemeta-catalogs.strem.io/feed.json` | About 20,000 well-known titles (3.8 MB) with `id`, `name`, `releaseInfo`, `type`, `poster` and `popularity`; the title list for searching while you type, loaded weekly |
| `GET /meta/{movie\|series}/{imdb}.json` | `{ meta: CinemetaMeta }` (full metadata + `videos[]` episodes) |

### Cinemeta quirks (verified in `cinemeta_movies.json` & `cinemeta_show.json`)

- **Catalog items are rich, search hits are thin:** `top/genre=…` items carry `genres`,
  `director`, `writer`, `cast`, `imdbRating`, `popularity` (float), `country`. `search=` hits
  only have `id`/`imdb_id`/`name`/`poster`/`releaseInfo`; hydrate thin hits via `/meta`
  (bounded concurrency = 6, disk-cached).
- **Search matches people:** `search=Christopher Nolan` returns his filmography (plus titles
  *about* him). Used for "More Like This".
- **Catalog ids per manifest:** `top` = "Popular" (genre filter), `year` = "New" (`genre=<year>`,
  filter by `released` date), `imdbRating` = "Featured" (not pre-sorted by rating, so filter and
  sort client-side by `imdbRating` + `popularity`). Browse Sort maps 1:1 onto these three
  (Popular, Newest, Featured) and follows the manifest's contract: `year` marks its `genre` extra
  as required and its options are years, so Newest lists one year at a time
  (`year/genre=2025.json`), with the years read from `manifest.json` (default: the first, the
  newest). Newest has no genre filter (`year/genre=Action` returns nothing), as in Stremio.
- **`director`, `writer`, `cast` can be `null`:** deserialize as `Option<Vec<String>>` rather than
  `#[serde(default)] Vec<String>`, which fails on explicit JSON `null`. For shows, `creators` uses
  `director` when non-empty, else `writer`.
- **`imdbRating`** may be a float, numeric string (`"9.5"`), or empty string (`""`).
- **`year`** may be a number, 4-digit string (`"2026"`), or range (`"2008–2013"`); extract the
  first 4 ASCII digits.
- **`poster`** often returns `/poster/small/...`; rewrite to `/poster/medium/...` for crisp
  desktop artwork (falling back to `images.metahub.space`).
- **`trailers[].source`** is usually a bare YouTube video ID; prefix with
  `https://www.youtube.com/watch?v=` when not already an HTTP URL.

## Wikidata themes for "More Like This" (`query.wikidata.org/sparql`)

Keyless SPARQL, used only to learn what a title is about (`themes.rs`, `wikidata.rs`).

- Lookup by IMDb id: `?item wdt:P345 "tt…"`. Fine genres are `P136` ("vampire film"
  `Q2137852`), main subjects `P921` ("vampire" `Q46721`). Films and series use different
  genre items for one idea ("vampire television program" `Q101893835`), so the app folds
  them into one concept key.
- `P136` also lists broad genres ("drama film" `Q130232`). They need no word list: a
  fact counts by how few of the compared titles have it (`facts.rs`).
- `P8345` (media franchise) ties spin-offs together, `wikibase:sitelinks` (Wikipedia
  editions) says how well known a title is. Cinemeta's `popularity` only says what is
  watched this week.
- **Bundled facts:** `crates/phoenix-catalog/data/title_facts.bin` (581 KB) holds genres,
  subjects, franchises, editions and TMDB's number (`P4947` film, `P4983` series) of every
  film and series at least ten Wikipedias write about (34,491 titles; layout in
  `bundle.rs`). Wikidata is asked only about other titles.
  Personal picks search this table on the device, and with TMDB "More Like This" finds
  titles in it that TMDB's lists don't have (the number saves looking them up). Renew it before a release:
  `cargo test -p phoenix-catalog renew_the_bundled_facts -- --ignored`. Wikidata data
  is CC0.
- Best-known titles with a theme: order by `wikibase:sitelinks`, filter films by `P31` in
  film / feature film / animated film, series by television series / miniseries /
  animated (television) series / web series / anime television series.
- GET with `format=json` for theme lists (cached a week), POST (form body) for batches of
  titles (up to 150 ids). Send a descriptive `User-Agent` with a contact URL.
- Ask for names (`rdfs:label`) in a separate query: inline `OPTIONAL` labels made a
  100-title batch 3–5× slower (≈1 s → 3–5 s). Names are needed only for ids outside the
  curated concepts (generic-genre filter) and are kept for good.
- Speed varies: usually 0.2–1 s, a cold query sometimes ~10 s. Each title's themes are
  remembered for 30 days (`wikidata_themes.json`, saved at most every 0.5 s), filled ahead
  of time for titles in public lists on screen. An open title not known yet is asked
  about in one query with names (`facets_query`: ~0.5–0.8 s, vs. a batch plus a names
  query ~1–1.4 s). "More Like This" gives the open title's themes and its theme lists
  2 s in total (catalog lookups run meanwhile), waits up to 0.7 s for facts about the
  candidates that aren't bundled (what comes later is used on the next visit), and for a
  title taken from the user's history (Home "Because you watched") asks Wikidata nothing
  at all.
- Theme lists come from the bundle when it knows at least 20 titles with the theme.
- Fixtures: `crates/phoenix-catalog/tests/fixtures/wikidata_*.json`.

## User-Configured Stream Addons: Stremio Stream Protocol

Any Stremio-compatible stream addon URL (`https://addon.example/manifest.json` or
`stremio://addon.example/manifest.json`) is normalized to its base URL and queried at:

| Endpoint | Returns |
|---|---|
| `GET /manifest.json` | Addon name, version, and declared `resources` (`stream`, `subtitles`, `catalog`) |
| `GET /stream/movie/{imdb}.json` | `{ streams: [...] }` |
| `GET /stream/series/{imdb}:{season}:{episode}.json` | `{ streams: [...] }` |

Parser notes (`crates/phoenix-sources/src/lib.rs`):
- Reads `infoHash` (40-char hex) or extracts `btih:` from `magnet:` `url`.
- Supports both `title` and `description` (Stremio v3 spec), `fileIdx`, `behaviorHints.filename`,
  `behaviorHints.videoSize`, and `sources` (`tracker:...` entries).
- A source's size is `behaviorHints.videoSize` (the one file that is played and downloaded)
  when the addon sends it, else the size in the title, which is often the whole torrent
  (a season pack for an episode).
- Builds the magnet from the info hash plus any `tracker:` entries the addon sent (no
  trackers are hardcoded; DHT finds peers otherwise), deduplicates across addons by
  `(info_hash, file_index)`, and sorts by swarm health (`seeds + peers`).
