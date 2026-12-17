#!/usr/bin/env bash
set -euo pipefail

tag="${1:?pass the release tag}"
repository="${GITHUB_REPOSITORY:?set GITHUB_REPOSITORY}"
scripts="$(cd -- "$(dirname -- "$0")" && pwd)"
formula=Formula/kornik.rb
base=refs/remotes/origin/main

fail() { printf 'Kornik tap %s: %s\n' "$tag" "$*" >&2; exit 1; }

bash "$scripts/validate-release-tag.sh" "$tag"
branch="tap/kornik-$tag"
ref="refs/heads/$branch"
work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT

bash "$scripts/release-assets.sh" download "$tag" "$work/assets"
bash "$scripts/generate-formula.sh" "$tag" "$work/assets" > "$work/kornik.rb"
ruby -c "$work/kornik.rb"

git fetch --no-tags origin refs/heads/main:"$base"
if git cat-file -e "$base:$formula" 2>/dev/null; then
    git show "$base:$formula" > "$work/main.rb"
fi
bash "$scripts/check-tap-version.sh" "$work/main.rb" "$work/kornik.rb"
if cmp -s "$work/main.rb" "$work/kornik.rb"; then
    printf 'The tap on main already tracks %s.\n' "$tag"
    exit 0
fi

pull_requests="$(gh pr list --repo "$repository" --base main --head "$branch" --state all \
    --limit 100 --json state,url,isCrossRepository | jq -ce '[.[] | select(.isCrossRepository == false)]')"
state="$(jq -r '
    if length == 0 then "MISSING"
    elif length == 1 then .[0].state
    else error("Multiple promotion pull requests")
    end
' <<< "$pull_requests")"
if [[ "$state" != MISSING && "$state" != OPEN ]]; then
    fail "Promotion already has a $state pull request at $(jq -r '.[0].url' <<< "$pull_requests"). Review the existing pull request."
fi

remote_branch="$(git ls-remote --heads origin "$ref")"
if [[ -n "$remote_branch" ]]; then
    git fetch --no-tags origin "$ref"
    [[ "$(git diff --name-only "$base...FETCH_HEAD")" == "$formula" ]] ||
        fail "Branch $branch must change only $formula."
    git show "FETCH_HEAD:$formula" | cmp -s - "$work/kornik.rb" ||
        fail "Branch $branch does not match the verified release formula."
else
    [[ "$state" == MISSING ]] || fail "Missing branch for the existing pull request."
    git switch --detach "$base"
    mkdir -p -- "$(dirname -- "$formula")"
    cp -- "$work/kornik.rb" "$formula"
    git add -- "$formula"
    git -c user.name='github-actions[bot]' \
        -c user.email='41898282+github-actions[bot]@users.noreply.github.com' \
        commit --only -m "build(homebrew): update Kornik to $tag" -- "$formula"
    git push origin "HEAD:$ref"
fi

if [[ "$state" == OPEN ]]; then
    jq -r '.[0].url' <<< "$pull_requests"
else
    gh pr create --repo "$repository" --base main --head "$branch" \
        --title "build(homebrew): update Kornik to $tag" \
        --body "Update the Kornik formula to the verified macOS assets from release \`$tag\`."
fi
