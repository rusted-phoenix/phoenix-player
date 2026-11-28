#!/usr/bin/env bash
# Prints one version's section of CHANGELOG.md: the text between "## [X.Y.Z] - date"
# and the next "## [" heading, without surrounding blank lines. The release workflow
# uses it as the GitHub release notes.
#
# Fails when the section is missing or empty, so a release can't go out without notes.
#
# Usage: bash tools/changelog-section.sh 0.2.0
set -euo pipefail
cd "$(dirname "$0")/.."

fail() { echo "::error::$1" >&2; exit 1; }

version=${1:-}
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Usage: changelog-section.sh MAJOR.MINOR.PATCH"
[[ -f CHANGELOG.md ]] || fail "CHANGELOG.md not found"

section=$(awk -v heading="## [$version]" '
  /^## \[/ {
    if (found) exit
    if (index($0, heading) == 1) { found = 1; next }
  }
  found { print }
' CHANGELOG.md | sed -e '/./,$!d' | sed -e ':a' -e '/^\n*$/{$d;N;ba' -e '}')

[[ -n "${section//[[:space:]]/}" ]] ||
  fail "CHANGELOG.md has no notes for $version. Move the [Unreleased] entries under '## [$version] - YYYY-MM-DD' before tagging."

printf '%s\n' "$section"
