# Captures the TMDB responses the phoenix-tmdb parser tests read
# (crates/phoenix-tmdb/tests/fixtures). Needs the TMDB API Read Access Token in
# $env:PHOENIX_TMDB_TOKEN or in secrets.json ("tmdb_token"). The token is sent
# only as a Bearer header and is never written to a file or printed.
#
#   powershell -ExecutionPolicy Bypass -File tools\tmdb-fixtures.ps1

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root 'crates\phoenix-tmdb\tests\fixtures'
New-Item -ItemType Directory -Force $out | Out-Null

$token = $env:PHOENIX_TMDB_TOKEN
if (-not $token) {
    $secrets = Join-Path $root 'secrets.json'
    if (Test-Path $secrets) {
        $token = (Get-Content $secrets -Raw | ConvertFrom-Json).tmdb_token
    }
}
if (-not $token) { throw 'No TMDB token: set PHOENIX_TMDB_TOKEN or tmdb_token in secrets.json.' }

$api = 'https://api.themoviedb.org/3'
$lang = 'language=en-US'

function Save-Tmdb([string]$name, [string]$path, [string]$auth = "Bearer $token") {
    $file = Join-Path $out $name
    $code = & curl.exe -s -o $file -w '%{http_code}' -H "Authorization: $auth" -H 'Accept: application/json' "$api$path"
    # Keep TMDB's bytes as sent (no re-indent: Windows PowerShell would add a BOM
    # and rewrite the JSON). Parse only to read the ids the next requests need.
    $json = [IO.File]::ReadAllText($file) | ConvertFrom-Json
    Write-Host "$name <- HTTP $code"
    return $json
}

# Open film (Sintel) and the show the Cinemeta fixtures already use.
$sintel = (Save-Tmdb 'find_sintel.json' "/find/tt1727587?external_source=imdb_id&$lang").movie_results[0].id
Save-Tmdb 'find_unknown.json' "/find/tt0000001999?external_source=imdb_id&$lang" | Out-Null
Save-Tmdb 'movie_sintel.json' "/movie/$sintel`?$lang&append_to_response=external_ids%2Ckeywords%2Ccredits%2Crelease_dates%2Cvideos" | Out-Null
$bb = (Save-Tmdb 'find_breaking_bad.json' "/find/tt0903747?external_source=imdb_id&$lang").tv_results[0].id
Save-Tmdb 'tv_breaking_bad.json' "/tv/$bb`?$lang&append_to_response=external_ids%2Ckeywords%2Ccredits%2Ccontent_ratings%2Cvideos" | Out-Null
Save-Tmdb 'tv_breaking_bad_seasons.json' "/tv/$bb`?$lang&append_to_response=season%2F0%2Cseason%2F1%2Cseason%2F2" | Out-Null
Save-Tmdb 'trending_movie.json' "/trending/movie/week?$lang&page=1" | Out-Null
Save-Tmdb 'discover_movie.json' "/discover/movie?include_adult=false&$lang&page=1&sort_by=vote_average.desc&vote_count.gte=5000" | Out-Null
Save-Tmdb 'search_movie_sintel.json' "/search/movie?query=sintel&include_adult=false&$lang&page=1" | Out-Null
$nolan = (Save-Tmdb 'search_person_nolan.json' "/search/person?query=Christopher+Nolan&include_adult=false&$lang").results[0].id
Save-Tmdb 'person_credits_nolan.json' "/person/$nolan/combined_credits?$lang" | Out-Null
Save-Tmdb 'authentication_ok.json' '/authentication' | Out-Null
# A rejected token, for the 401 body (a dummy value, not the real token).
Save-Tmdb 'authentication_rejected.json' '/authentication' 'Bearer invalid-token-for-fixture' | Out-Null
