#!/bin/sh
# Gives lake the dependency of formal/ (Batteries) from a local mirror, checked by its git tree,
# so that `lake build` never fetches it (#2707, hermetic gate runs). The commit is the one
# formal/lake-manifest.json pins, which must equal the [lake.batteries] table of
# supply-chain/tools.lock; the tree of that commit must be the table's `tree`, the content digest.
#
# The mirror is a bare clone in the cache of scripts/hermetic.sh (git/batteries.git), filled at
# readiness by scripts/hermetic-fetch.sh. When formal/.lake/packages/batteries is already at the
# commit, nothing changes. Otherwise it is cloned from the mirror, checked out at the commit, its
# tree checked, and its remote set to the manifest's URL, as lake would have left it; lake then
# finds the package at the manifest's commit and fetches nothing. An offline run
# (UNA_OFFLINE=1) whose mirror lacks the commit fails, naming it; an online one fetches it into
# the mirror first.
#
# Usage: scripts/lake-packages.sh [--mirror]
#   --mirror   only fill and check the mirror (scripts/hermetic-fetch.sh); formal/ is not touched
set -eu
mirror_only=""
case "${1:-}:$#" in
    --mirror:1) mirror_only=1 ;;
    :0) ;;
    *)
        echo "usage: scripts/lake-packages.sh [--mirror]" >&2
        exit 2
        ;;
esac

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
. "$root/scripts/hermetic.sh"

fail() {
    echo "lake-packages: FAIL: $1" >&2
    exit 1
}

lock=$root/supply-chain/tools.lock
url=$(lock_value "$lock" lake.batteries url) || fail "supply-chain/tools.lock has no [lake.batteries] url"
rev=$(lock_value "$lock" lake.batteries rev) || fail "supply-chain/tools.lock has no [lake.batteries] rev"
tree=$(lock_value "$lock" lake.batteries tree) || fail "supply-chain/tools.lock has no [lake.batteries] tree"
manifest=$root/formal/lake-manifest.json
# The manifest's only package: its URL and commit, which must be the lock's.
manifest_rev=$(sed -n 's/^.*"rev": *"\([0-9a-f]*\)".*$/\1/p' "$manifest")
manifest_url=$(sed -n 's/^.*"url": *"\([^"]*\)".*$/\1/p' "$manifest")
[ "$(printf '%s\n' "$manifest_rev" | wc -l | tr -d ' ')" = 1 ] \
    || fail "formal/lake-manifest.json must pin exactly one package (Batteries)"
[ "$manifest_rev" = "$rev" ] \
    || fail "formal/lake-manifest.json pins Batteries at $manifest_rev, supply-chain/tools.lock at $rev"
[ "$manifest_url" = "$url" ] \
    || fail "formal/lake-manifest.json fetches Batteries from $manifest_url, supply-chain/tools.lock from $url"

package=$root/formal/.lake/packages/batteries
if [ -z "$mirror_only" ] && [ -d "$package/.git" ] \
    && [ "$(git -C "$package" rev-parse HEAD 2> /dev/null)" = "$rev" ] \
    && [ "$(git -C "$package" rev-parse 'HEAD^{tree}')" = "$tree" ] \
    && [ -z "$(git -C "$package" status --porcelain --untracked-files=no)" ]; then
    echo "lake-packages: batteries at $rev (tree $tree), already in place"
    exit 0
fi

mirror=$(hermetic_cache)/git/batteries.git
if ! git -C "$mirror" cat-file -e "$rev^{commit}" 2> /dev/null; then
    if hermetic_offline; then
        fail "offline run (UNA_OFFLINE=1), and the mirror $mirror lacks Batteries $rev; readiness fetches it with scripts/hermetic-fetch.sh"
    fi
    echo "lake-packages: fetching Batteries $rev into the mirror $mirror"
    if [ ! -d "$mirror" ]; then
        mkdir -p "$(dirname "$mirror")"
        git clone --quiet --bare "$url" "$mirror" || fail "cannot clone $url into $mirror"
    fi
    git -C "$mirror" fetch --quiet origin "$rev" || fail "cannot fetch $rev from $url"
    git -C "$mirror" cat-file -e "$rev^{commit}" 2> /dev/null || fail "$url has no commit $rev"
fi
have=$(git -C "$mirror" rev-parse "$rev^{tree}") || fail "the tree of $rev in $mirror"
[ "$have" = "$tree" ] \
    || fail "Batteries $rev in $mirror has the tree $have, not $tree (supply-chain/tools.lock)"
if [ -n "$mirror_only" ]; then
    echo "lake-packages: the mirror $mirror holds Batteries $rev (tree $tree)"
    exit 0
fi

rm -rf "${package:?}"
mkdir -p "$(dirname "$package")"
git clone --quiet --no-checkout "$mirror" "$package" || fail "cannot clone the mirror $mirror"
git -C "$package" checkout --quiet --detach "$rev" || fail "cannot check out $rev"
git -C "$package" remote set-url origin "$url"
[ "$(git -C "$package" rev-parse 'HEAD^{tree}')" = "$tree" ] || fail "the checkout of $rev is not the tree $tree"
echo "lake-packages: batteries at $rev (tree $tree), from the mirror $mirror"
