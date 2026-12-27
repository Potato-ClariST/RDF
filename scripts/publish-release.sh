#!/usr/bin/env bash
set -euo pipefail

tag="${1:?Provide the version tag}"
zip="dist/RDF-$tag-windows-x64.zip"
test -f "$zip"
test -f "$zip.sha256"

if gh release view "$tag" --json tagName >/dev/null 2>&1; then
    gh release upload "$tag" "$zip" "$zip.sha256" --clobber
else
    notes=$(awk -v heading="## RDF $tag" '
        { sub(/\r$/, "") }
        /^## / { if (found) exit; found = ($0 == heading); next }
        found { print }
    ' RELEASE_NOTES.md)
    test -n "$notes"
    flags=(--verify-tag --title "RDF $tag" --notes "$notes")
    if [[ "$tag" == *-* ]]; then
        flags+=(--prerelease)
    fi
    gh release create "$tag" "${flags[@]}" "$zip" "$zip.sha256"
fi
