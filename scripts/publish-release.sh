#!/usr/bin/env bash
# Run from the intended clean checkout after independently reviewing its commit and ZIP.
set -euo pipefail

fail() { printf '%s\n' "$1" >&2; exit 1; }
[[ $# == 1 ]] || fail 'Supply one stable version tag'
tag=$1
repo="${GH_REPO:?Set the reviewed owner/repository}"
commit="${RDF_REVIEWED_SHA:?Set the full reviewed commit SHA}"
digest="${RDF_EXPECTED_ZIP_SHA256:?Set the approved ZIP SHA-256}"
dir="${RDF_RELEASE_DIR:-dist}"
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail 'Only stable release tags are allowed'
[[ "$repo" =~ ^[a-zA-Z0-9_.-]+/RDF$ ]] || fail 'Expected an explicit owner/RDF'
[[ "$commit" =~ ^[0-9a-f]{40}$ && "$digest" =~ ^[0-9a-f]{64}$ ]] || fail 'Use full lowercase hashes'
[[ "${GH_HOST:-github.com}" == github.com ]] || fail 'Unexpected GitHub host'
export GH_HOST=github.com GH_PROMPT_DISABLED=1 GIT_OPTIONAL_LOCKS=0
if [[ "${GITHUB_ACTIONS:-}" == true ]]; then
    [[ "${GITHUB_EVENT_NAME:-}" == workflow_dispatch && "${GITHUB_REPOSITORY:-}" == "$repo" &&
       "${GITHUB_REF:-}" == "refs/tags/$tag" && "${GITHUB_SHA:-}" == "$commit" ]] ||
        fail 'Dispatch, repository, tag or commit mismatch'
fi

prefix=$(git rev-parse --show-prefix)
[[ -z "${prefix%$'\r'}" && -f .github/release-target.json ]] ||
    fail 'Run from the repository root'
head=$(git rev-parse --verify 'HEAD^{commit}')
[[ "${head%$'\r'}" == "$commit" ]] || fail 'HEAD is not the reviewed commit'
dirty=$(git status --porcelain=v1 --untracked-files=normal)
[[ -z "$dirty" ]] || fail 'Use a clean checkout of the reviewed commit'
origin=$(git remote get-url origin)
origin="${origin%$'\r'}"
origin="${origin%/}"
origin="${origin%.git}"
case "${origin,,}" in
    "https://github.com/${repo,,}"|"git@github.com:${repo,,}"|"ssh://git@github.com/${repo,,}") ;;
    *) fail 'origin does not identify the requested GitHub repository' ;;
esac

asset="RDF-$tag-windows-x64.zip"
[[ -f "$dir/$asset" && -f "$dir/$asset.sha256" ]] || fail 'Missing ZIP or checksum'
# A private snapshot prevents a concurrently replaced dist file being uploaded after verification.
stage=$(mktemp -d "$dir/.rdf-release.XXXXXXXX")
cleanup() {
    rm -f -- "$stage/$asset" "$stage/$asset.sha256" "$stage/notes.md"
    rmdir -- "$stage"
}
trap cleanup EXIT
visibility=$(python -X utf8 - "$tag" "$repo" "$dir/$asset" "$stage" "$digest" <<'PY'
import hashlib
import json
from pathlib import Path
import re
import shutil
import sys
import tomllib

tag, repository, source, stage, expected = sys.argv[1:]
source, stage = Path(source), Path(stage)
policy = json.loads(Path(".github/release-target.json").read_text("utf8"))
if policy["repository"] != repository or policy["visibility"] not in ("public", "private"):
    raise SystemExit("Release policy and repository disagree")
manifest = tomllib.loads(Path("Cargo.toml").read_text("utf8"))["package"]
versions = [p["version"] for p in tomllib.loads(Path("Cargo.lock").read_text("utf8"))["package"]
            if p["name"] == "rdf"]
if manifest["name"] != "rdf" or versions != [manifest["version"]] or tag != "v" + manifest["version"]:
    raise SystemExit("Tag must match Cargo.toml and Cargo.lock")
lines = Path("RELEASE_NOTES.md").read_text("utf8").splitlines()
heading = "## RDF " + tag
if lines.count(heading) != 1:
    raise SystemExit("Require exactly one matching release notes heading")
start = lines.index(heading) + 1
end = next((i for i in range(start, len(lines)) if lines[i].startswith("## ")), len(lines))
notes = "\n".join(lines[start:end]).strip()
if not notes:
    raise SystemExit("Empty release notes")
if policy["visibility"] == "public":
    text = Path("README.md").read_text("utf8") + "\n" + notes
    links = re.findall(r"(?i)github\.com[:/]([\w.-]+/RDF)(?:\.git)?(?=[/#?\s)>\]\x22`]|$)", text)
    if any(link.casefold() != repository.casefold() for link in links):
        raise SystemExit("Review links to another RDF repository in public-facing text")
    if re.search(r"(?i)\b[A-Z]:[\\/](?:AIWorkspace|Users)[\\/]", text):
        raise SystemExit("Review local workspace paths in public-facing text")
(stage / "notes.md").write_text(notes + "\n", encoding="utf8", newline="\n")
bundle = stage / source.name
checksum = Path(str(bundle) + ".sha256")
shutil.copyfile(source, bundle)
shutil.copyfile(Path(str(source) + ".sha256"), checksum)
with bundle.open("rb") as stream:
    actual = hashlib.file_digest(stream, "sha256").hexdigest()
if actual != expected or checksum.read_text("ascii").splitlines() != [f"{expected}  {bundle.name}"]:
    raise SystemExit("ZIP, checksum and approved digest must match")
print(policy["visibility"])
PY
)
visibility="${visibility%$'\r'}"
# This checks both binaries against the target tree and pins every runtime notice and DLL.
CARGO_NET_OFFLINE=true python -X utf8 scripts/check_licenses.py --zip "$stage/$asset"

identity=$(gh api "repos/$repo" --jq '[.full_name,.visibility] | @tsv')
[[ "${identity%$'\r'}" == "$repo"$'\t'"$visibility" ]] || fail 'Remote identity or visibility mismatch'
existing=$(gh api --paginate "repos/$repo/releases?per_page=100" --jq '.[].tag_name')
while IFS= read -r release; do
    [[ "${release%$'\r'}" != "$tag" ]] || fail 'Release or draft already exists'
done <<< "$existing"

# Resolve this exact tag ref, including annotated tags. Never create, move or delete a tag.
endpoint="repos/$repo/git/ref/tags/$tag"
for ((depth=0; depth<8; depth++)); do
    ref=$(gh api "$endpoint" --jq '[.object.type,.object.sha] | @tsv')
    ref="${ref%$'\r'}"
    if [[ "$ref" == "commit"$'\t'"$commit" ]]; then
        break
    fi
    [[ "$ref" =~ ^tag$'\t'([0-9a-f]{40})$ ]] || fail 'Tag does not resolve to the reviewed commit'
    endpoint="repos/$repo/git/tags/${BASH_REMATCH[1]}"
done
[[ "$ref" == "commit"$'\t'"$commit" ]] || fail 'Unresolved tag chain'
gh release create "$tag" --repo "$repo" --verify-tag --title "RDF $tag" \
    --notes-file "$stage/notes.md" "$stage/$asset" "$stage/$asset.sha256"
