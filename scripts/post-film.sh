#!/usr/bin/env bash
# Shows a film of the tests in a pull request.
# GitHub has no API that attaches a video to a comment, but it plays a GIF from an address. So the film goes into the
# branch "films". That branch is always one commit without a parent, and an old film leaves no history behind.
#
# Usage: scripts/post-film.sh FOLDER NAME [PULL_REQUEST]
#   FOLDER        has film.md, and film.gif and film.mp4 when a film exists. tests/page writes them into its results
#   NAME          names the files in the branch, for example pr-12
#   PULL_REQUEST  gets one comment for each NAME. A new film replaces the old one there
set -euo pipefail
folder=$1 name=$2 pull_request=${3-}
repo=${GITHUB_REPOSITORY:-$(gh repo view --json nameWithOwner --jq .nameWithOwner)}
work=$(mktemp -d "${TMPDIR:-/tmp}/groceries-film.XXXXXX")
trap 'rm -rf "$work"' EXIT
marker="<!-- film: $name -->"

{
  echo "$marker"
  if [[ -s $folder/film.gif ]]; then
    old=
    if git fetch --quiet --depth 1 origin films 2>/dev/null; then
      old=$(git rev-parse FETCH_HEAD)
    fi
    export GIT_INDEX_FILE=$work/index
    if [[ -n $old ]]; then
      git read-tree "$old"
    fi
    for kind in gif mp4; do
      git update-index --add --cacheinfo "100644,$(git hash-object -w "$folder/film.$kind"),$name.$kind"
    done
    commit=$(git -c user.name=films -c user.email=films@groceries.example commit-tree -m "Films of the tests" "$(git write-tree)")
    # The lease fails when another run posted a film in this second. Nothing is lost then, so run it again.
    git push --quiet --force-with-lease="films:$old" origin "$commit:refs/heads/films"
    # The number after the address makes GitHub load the new film instead of the one that it remembers.
    echo "![The film of the test](https://raw.githubusercontent.com/$repo/films/$name.gif?$commit)"
    echo
    echo "[Download it as a sharper video](https://github.com/$repo/raw/films/$name.mp4)"
    echo
  fi
  cat "$folder/film.md"
} >"$work/comment.md"

if [[ -n ${GITHUB_STEP_SUMMARY-} ]]; then
  cat "$work/comment.md" >>"$GITHUB_STEP_SUMMARY"
fi
if [[ -n $pull_request ]]; then
  comments=repos/$repo/issues/$pull_request/comments
  known=$(gh api --paginate "$comments" --jq ".[] | select(.body | startswith(\"$marker\")) | .id" | head -1)
  target=("$comments" --method POST)
  if [[ -n $known ]]; then
    target=("repos/$repo/issues/comments/$known" --method PATCH)
  fi
  jq --null-input --rawfile body "$work/comment.md" '{$body}' | gh api "${target[@]}" --input - --jq .html_url
fi
