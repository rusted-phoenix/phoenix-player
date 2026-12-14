# Catalog & Source Protocol Notes

Phoenix uses **Cinemeta (`https://v3-cinemeta.strem.io`)** as its default metadata
catalog for movies, TV series, posters/fanart, trailers, episode lists, and credits
(`director`, `writer`, `cast`), cached on disk (`catalog_cache/`) with per-endpoint TTLs
(7 days for movie metadata, 6 hours for series metadata, 30 minutes for catalog pages) and
per-host `429`/`403`/`503` cooldowns. Any other Stremio catalog addon can replace it.

Phoenix Player ships with **no stream sources**. Users add Stremio addons (`stream`,
`subtitles`, `catalog`) in **Settings → Sources & Addons** (or via JSON import/export).

Parser fixtures live in `crates/*/tests/fixtures/`. Their structure is captured from the
real APIs; titles, release names and hashes are replaced with open films (Sintel) or
made-up ones.

## Default Metadata Catalog: Stremio Catalog Protocol (`v3-cinemeta.strem.io` or custom)

| Endpoint | Returns |
|---|---|
| `GET /catalog/{movie\|series}/{top\|imdbRating\|year}[/genre=…&skip=…].json` | `{ metas: [CinemetaMeta] }` (50 per page) |
| `GET /catalog/{movie\|series}/top/search={query}.json` | `{ metas: [CinemetaMeta] }` |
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
- `P136` also lists broad genres ("drama film" `Q130232`); those are ignored.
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
  2 s in total (catalog lookups run meanwhile), never waits for the candidates' themes
  (filled in the background, used on the next visit), and for a title taken from the
  user's history (Home "Because you watched") asks Wikidata nothing at all.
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
