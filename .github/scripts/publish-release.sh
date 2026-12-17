#!/usr/bin/env bash
set -euo pipefail
packages=$1
tag=$GITHUB_REF_NAME
notes=".github/release-notes/$tag.md"
export GH_REPO="$GITHUB_REPOSITORY"
# Serialize publishers in the workflow and prevent a late-finishing older build
# from sending users of earlier versions to a superseded release.
versions=$(gh api --paginate 'repos/{owner}/{repo}/releases?per_page=100' \
  --jq '.[] | select(.draft == false and .prerelease == false) | .tag_name')
latest=$(printf '%s\n' "$versions" "$tag" | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -1)
[[ "$latest" == "$tag" ]] || { echo "A newer stable release already exists"; exit 1; }

if draft=$(gh release view "$tag" --json isDraft --jq '.isDraft' 2>/dev/null); then
  [[ "$draft" == true ]] || { echo "Release already published; its assets are immutable"; exit 1; }
else
  gh release create "$tag" --draft --verify-tag --title "CareerAssist $tag" --notes-file "$notes"
fi
gh release upload "$tag" "$packages"/* --clobber
# Only the draft is mutable. Check the server's asset names and SHA-256 digests
# before moving the single public latest-release pointer.
asset_api=$(gh release view "$tag" --json apiUrl --jq '.apiUrl')
gh api --paginate "$asset_api/assets?per_page=100" --jq '.[] | [(.digest | sub("^sha256:"; "")), .name] | join("  ")' > "$RUNNER_TEMP/uploaded-assets"
(cd "$packages" && sha256sum -- *) | sort > "$RUNNER_TEMP/local-assets"
sort "$RUNNER_TEMP/uploaded-assets" | diff - "$RUNNER_TEMP/local-assets"
gh release edit "$tag" --draft=false --latest --notes-file "$notes"
