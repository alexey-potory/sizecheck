#!/usr/bin/env bash
set -euo pipefail

tag="v${VERSION:?Missing release version}"
assets=(sizecheck-windows-x64.exe sizecheck-linux-x64 sizecheck-macos-arm64)
(cd dist && sha256sum "${assets[@]}" > SHA256SUMS)
git add Cargo.toml Cargo.lock

if git show-ref --verify --quiet "refs/tags/$tag"; then
  # Retry a failed upload only for the exact source and version already tagged.
  tagged=$(git rev-parse "$tag^{commit}")
  if [[ "$tagged" != "$GITHUB_SHA" && "$(git rev-parse "$tagged^")" != "$GITHUB_SHA" ]]; then
    echo "Tag $tag belongs to a different run. Leaving it unchanged."
    exit 0
  fi
  git diff --cached --exit-code "$tagged" --
else
  # A newer push includes these changes and will plan its own release.
  latest=$(git ls-remote --exit-code origin refs/heads/master | cut -f1)
  if [[ "$latest" != "$GITHUB_SHA" ]]; then
    echo "A newer push has reached master. Skipping publication."
    exit 0
  fi
  if ! git diff --cached --quiet; then
    git config user.name "github-actions[bot]"
    git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
    git commit -m "chore(release): bump version to $VERSION" \
      -m "Keep CLI and MCP versions aligned with the published tag." \
      -m "Co-authored-by: Codex <noreply@openai.com>"
    git log -1 --format=%B
  fi
  git tag "$tag"
  git push --atomic origin HEAD:refs/heads/master "refs/tags/$tag"
fi

if draft=$(gh release view "$tag" --json isDraft --jq .isDraft); then
  if [[ "$draft" == false ]]; then
    echo "$tag is already published."
    exit 0
  fi
else
  gh release create "$tag" --verify-tag --draft --title "$tag" --notes-file release-notes.md
fi
gh release upload "$tag" "${assets[@]/#/dist/}" dist/SHA256SUMS --clobber
gh release edit "$tag" --draft=false
