#!/usr/bin/env bash
# Works out the app version for a build and, on GitHub Actions, exports it as
# BUILD_NAME / BUILD_NUMBER (passed to `flutter build --build-name/--build-number`).
#
# A vMAJOR.MINOR.PATCH tag wins; any other build uses app/pubspec.yaml's version.
# BUILD_NUMBER = MAJOR*10000 + MINOR*100 + PATCH, so it grows with every release:
# Android refuses an update whose versionCode is lower than the installed one.
#
# Usage: bash tools/release-version.sh
set -euo pipefail
cd "$(dirname "$0")/.."

fail() { echo "::error::$1" >&2; exit 1; }

pubspec_line=$(grep -E '^version:' app/pubspec.yaml || true)
[[ "$pubspec_line" =~ ^version:\ *([0-9]+\.[0-9]+\.[0-9]+) ]] || fail "No MAJOR.MINOR.PATCH version in app/pubspec.yaml"
pubspec_version=${BASH_REMATCH[1]}

if [[ "${GITHUB_REF_TYPE:-}" == "tag" ]]; then
  tag=${GITHUB_REF_NAME:-}
  [[ "$tag" =~ ^v([0-9]+\.[0-9]+\.[0-9]+)$ ]] || fail "Release tags must look like v1.2.3, got '$tag'"
  version=${BASH_REMATCH[1]}
  if [[ "$version" != "$pubspec_version" ]]; then
    echo "::warning::Tag $tag differs from app/pubspec.yaml ($pubspec_version); building $version"
  fi
else
  version=$pubspec_version
fi

IFS=. read -r major minor patch <<<"$version"
(( 10#$minor < 100 && 10#$patch < 100 )) || fail "MINOR and PATCH must stay below 100, got $version"
number=$(( 10#$major * 10000 + 10#$minor * 100 + 10#$patch ))
(( number > 0 )) || fail "Version must be above 0.0.0"

echo "BUILD_NAME=$version"
echo "BUILD_NUMBER=$number"
if [[ -n "${GITHUB_ENV:-}" ]]; then
  printf 'BUILD_NAME=%s\nBUILD_NUMBER=%s\n' "$version" "$number" >>"$GITHUB_ENV"
fi
