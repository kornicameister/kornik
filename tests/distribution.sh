#!/usr/bin/env bash
set -euo pipefail

project="$(cd -- "$(dirname -- "$0")/.." && pwd)"
scripts="$project/scripts"
root="$(mktemp -d)"
trap 'rm -rf -- "$root"' EXIT
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GITHUB_REPOSITORY=kornicameister/kornik GH_FIXTURE="$root/github"
export PATH="$root/stubs:$PATH"
tag=v0.1.0
arm=kornik-aarch64-apple-darwin
intel=kornik-x86_64-apple-darwin
mkdir -p "$GH_FIXTURE/assets" "$root/stubs" "$root/build"
git init -q --bare -b main "$root/remote.git"
git init -q -b main "$root/checkout"
cd "$root/checkout"
git config user.name 'Kornik Test'
git config user.email 'test@example.invalid'
git remote add origin "$root/remote.git"

cp "$project/install.sh" .
printf '[package]\nname = "kornik"\nversion = "0.1.0"\n' > Cargo.toml
git add -- install.sh Cargo.toml
git commit -qm 'Release source'
git tag -a "$tag" -m 'First release'
git tag v0.9.0
git switch -qc detached-release
printf '[package]\nname = "kornik"\nversion = "0.2.0"\n' > Cargo.toml
git commit -qam 'Other branch'
git tag v0.2.0
git switch -q main
git push -q origin main --tags

expect_failure() {
    local pattern="$1"
    shift
    if "$@" > "$root/rejected.out" 2>&1; then
        printf 'Expected failure from: %s\n' "$*" >&2
        exit 1
    fi
    grep -F -- "$pattern" "$root/rejected.out"
}

bash "$scripts/validate-release-tag.sh" "$tag" HEAD
expect_failure 'must point to a commit reachable from main' bash "$scripts/validate-release-tag.sh" v0.2.0
expect_failure 'does not match Cargo.toml' bash "$scripts/validate-release-tag.sh" v0.9.0
expect_failure 'Invalid release tag' bash "$scripts/validate-release-tag.sh" v01.0.0

printf 'Apple Silicon artifact\n' > "$root/build/$arm"
printf 'Intel artifact\n' > "$root/build/$intel"
cp install.sh "$root/build/"
(cd "$root/build" && shasum -a 256 "$arm" > "$arm.sha256" && shasum -a 256 "$intel" > "$intel.sha256")

cat > "$root/stubs/gh" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail

state="$GH_FIXTURE/state"
expected_tag=v0.1.0
asset_dir="$GH_FIXTURE/assets"
log="$GH_FIXTURE/writes"
release() {
    local asset digest draft=false
    [[ "$(cat "$state")" != draft ]] || draft=true
    for asset in "$asset_dir"/*; do
        [[ -f "$asset" ]] || continue
        digest="$(shasum -a 256 < "$asset" | cut -d ' ' -f 1)"
        jq -nc --arg asset "${asset##*/}" --arg digest "sha256:$digest" '{name:$asset,state:"uploaded",digest:$digest}'
    done | jq -sc --arg tag "$expected_tag" --argjson draft "$draft" '{tag_name:$tag,draft:$draft,prerelease:false,assets:.}'
}

case "$1 $2" in
    'api --paginate')
        [[ "$3 $4" == "--slurp repos/$GITHUB_REPOSITORY/releases?per_page=100" ]]
        if [[ -f "$state" ]]; then release | jq -c '[[.]]'; else echo '[[]]'; fi
        ;;
    "api repos/$GITHUB_REPOSITORY/releases/tags/$expected_tag")
        [[ "$(cat "$state")" == published ]]
        release
        ;;
    'release create')
        [[ "$3 $4 $5 $6 $7 $8" == "$expected_tag --repo $GITHUB_REPOSITORY --verify-tag --draft --generate-notes" ]]
        [[ ! -e "$state" ]]
        echo draft > "$state"
        echo 'create draft' >> "$log"
        ;;
    'release upload')
        [[ "$3 $4 $5" == "$expected_tag --repo $GITHUB_REPOSITORY" ]]
        [[ "$(cat "$state")" == draft ]]
        shift 5
        for asset in "$@"; do
            name="${asset##*/}"
            [[ ! -e "$asset_dir/$name" ]]
            if [[ "$name" == "${FAIL_UPLOAD:-}" ]]; then echo 'Upload interrupted' >&2; exit 1; fi
            cp "$asset" "$asset_dir/$name"
            printf 'upload %s\n' "$name" >> "$log"
        done
        ;;
    'release download')
        [[ "$3 $4 $5 $6 $8" == "$expected_tag --repo $GITHUB_REPOSITORY --pattern --dir" ]]
        cp "$asset_dir/$7" "$9/$7"
        if [[ "$7" == "${CORRUPT_DOWNLOAD:-}" ]]; then echo 'corrupted bytes' >> "$9/$7"; fi
        ;;
    'release edit')
        [[ "$3 $4 $5 $6" == "$expected_tag --repo $GITHUB_REPOSITORY --draft=false" ]]
        [[ "$(cat "$state")" == draft ]]
        echo published > "$state"
        echo 'publish release' >> "$log"
        ;;
    'pr list')
        [[ "$3 $4 $5 $6 $7 $8" == "--repo $GITHUB_REPOSITORY --base main --head tap/kornik-$expected_tag" ]]
        if [[ -f "$GH_FIXTURE/pr" ]]; then cat "$GH_FIXTURE/pr"; else echo '[]'; fi
        ;;
    'pr create')
        [[ "$3 $4 $5 $6 $7 $8" == "--repo $GITHUB_REPOSITORY --base main --head tap/kornik-$expected_tag" ]]
        [[ ! -e "$GH_FIXTURE/pr" ]]
        if [[ "${FAIL_PR_CREATE:-}" == yes ]]; then echo 'Pull request creation interrupted' >&2; exit 1; fi
        echo '[{"state":"OPEN","url":"https://example.invalid/pr/1","isCrossRepository":false}]' > "$GH_FIXTURE/pr"
        echo 'create pull request' >> "$log"
        ;;
    *) echo "Unexpected GitHub operation: $*" >&2; exit 1 ;;
esac
STUB
chmod +x "$root/stubs/gh"

FAIL_UPLOAD="$intel" expect_failure 'Upload interrupted' bash "$scripts/release-assets.sh" publish "$tag" "$root/build"
[[ "$(cat "$GH_FIXTURE/state")" == draft ]]
[[ -f "$GH_FIXTURE/assets/$arm" && ! -e "$GH_FIXTURE/assets/$intel" ]]

bash "$scripts/release-assets.sh" publish "$tag" "$root/build"
[[ "$(cat "$GH_FIXTURE/state")" == published ]]
diff -r -- "$root/build" "$GH_FIXTURE/assets"
[[ "$(wc -l < "$GH_FIXTURE/writes" | tr -d ' ')" == 7 ]]
cp "$GH_FIXTURE/writes" "$root/published-writes"
printf 'Different binary in a later build\n' > "$root/build/$arm"
bash "$scripts/release-assets.sh" publish "$tag" "$root/build"
cmp "$root/published-writes" "$GH_FIXTURE/writes"
grep -Fx 'Apple Silicon artifact' "$GH_FIXTURE/assets/$arm"

branch="refs/heads/tap/kornik-$tag"
CORRUPT_DOWNLOAD="$arm" expect_failure "release SHA-256 does not match $arm" bash "$scripts/promote-tap.sh" "$tag"
[[ -z "$(git ls-remote origin "$branch")" && ! -e "$GH_FIXTURE/pr" ]]
mv "$GH_FIXTURE/assets/$intel" "$root/missing-intel"
expect_failure "Missing uploaded asset $intel" bash "$scripts/promote-tap.sh" "$tag"
[[ -z "$(git ls-remote origin "$branch")" && ! -e "$GH_FIXTURE/pr" ]]
mv "$root/missing-intel" "$GH_FIXTURE/assets/$intel"

FAIL_PR_CREATE=yes expect_failure 'Pull request creation interrupted' bash "$scripts/promote-tap.sh" "$tag"
first_tip="$(git ls-remote origin "$branch")"
[[ -n "$first_tip" && ! -e "$GH_FIXTURE/pr" ]]
bash "$scripts/promote-tap.sh" "$tag"
bash "$scripts/promote-tap.sh" "$tag"
[[ "$(git ls-remote origin "$branch")" == "$first_tip" ]]
[[ "$(grep -Fxc 'create pull request' "$GH_FIXTURE/writes")" == 1 ]]
git fetch -q origin "$branch"
[[ "$(git diff --name-only origin/main...FETCH_HEAD)" == Formula/kornik.rb ]]
bash "$scripts/generate-formula.sh" "$tag" "$GH_FIXTURE/assets" > "$root/expected.rb"
git show FETCH_HEAD:Formula/kornik.rb | cmp - "$root/expected.rb"

git switch -q main
git merge --quiet --ff-only FETCH_HEAD
git push -q origin main
bash "$scripts/promote-tap.sh" "$tag" | grep -F 'already tracks'
[[ "$(grep -Fxc 'create pull request' "$GH_FIXTURE/writes")" == 1 ]]

echo '# different bytes' >> Formula/kornik.rb
expect_failure 'formula for Kornik 0.1.0 differs' bash "$scripts/check-tap-version.sh" "$root/expected.rb" Formula/kornik.rb
sed 's/version "0.1.0"/version "0.10.0"/' "$root/expected.rb" > Formula/kornik.rb
git commit -qam 'A newer formula has merged'
git push -q origin main
expect_failure 'Refusing to promote older version 0.1.0' bash "$scripts/promote-tap.sh" "$tag"
[[ "$(git ls-remote origin "$branch")" == "$first_tip" ]]
[[ "$(grep -Fxc 'create pull request' "$GH_FIXTURE/writes")" == 1 ]]
