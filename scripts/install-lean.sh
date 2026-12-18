#!/bin/sh
# Installs the Lean 4 release pinned in formal/lean-toolchain in DIR, with `lean` and `lake` in
# DIR/bin (the formal track, docs/plan/formal-track.md §6, #46).
#
# Usage: scripts/install-lean.sh DIR
#        scripts/install-lean.sh --fetch   only fetch the archive into the cache and print its path
#                                        (scripts/hermetic-fetch.sh, #2707)
#
# Each download is checked against the SHA-256 digest that GitHub publishes with the release
# asset, recorded in the [lean] table of supply-chain/tools.lock, so changing the toolchain
# requires adding its assets and digests there. The archive comes from the cache of
# scripts/hermetic.sh (#2707), which readiness fills; an offline run never downloads it.
# No `elan`: one pinned release, nothing fetched later.
set -eu

if [ "$#" -ne 1 ]; then
    echo "usage: scripts/install-lean.sh DIR" >&2
    exit 2
fi
dest=$1
fetch_only=""
[ "$dest" = --fetch ] && fetch_only=1
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
toolchain=$(cat "$root/formal/lean-toolchain")
version=${toolchain#leanprover/lean4:v}
if [ "$version" = "$toolchain" ] || [ -z "$version" ]; then
    echo "error: formal/lean-toolchain names no leanprover/lean4 release: $toolchain" >&2
    exit 2
fi
. "$root/scripts/hermetic.sh"

platform="$(uname -s) $(uname -m)"
case "$platform" in
    "Linux x86_64") asset=lean-$version-linux ;;
    "Linux aarch64") asset=lean-$version-linux_aarch64 ;;
    "Darwin arm64") asset=lean-$version-darwin_aarch64 ;;
    "Darwin x86_64") asset=lean-$version-darwin ;;
    *)
        echo "error: no pinned Lean $version build for $platform; add its release asset and SHA-256 digest to the [lean] table of supply-chain/tools.lock" >&2
        exit 2 ;;
esac
lock="$root/supply-chain/tools.lock"
pinned=$(lock_value "$lock" lean version) || pinned=""
if [ "$pinned" != "$version" ]; then
    echo "error: formal/lean-toolchain names Lean $version, and the [lean] table of supply-chain/tools.lock pins ${pinned:-none}" >&2
    exit 2
fi
sha256=$(lock_value "$lock" lean "$asset") || {
    echo "error: supply-chain/tools.lock pins no SHA-256 for $asset in its [lean] table" >&2
    exit 2
}
url=$(lock_value "$lock" lean url | sed "s/@ASSET@/$asset/")

# The archive, from the cache of scripts/hermetic.sh, downloaded and checked by its digest when
# the cache does not hold it; an offline run (UNA_OFFLINE=1, #2707) never downloads it.
zip=$(hermetic_fetch "$url" "$sha256" "$asset.zip") || exit 1
if [ -n "$fetch_only" ]; then
    printf '%s\n' "$zip"
    exit 0
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
unzip -q "$zip" -d "$tmp"
mkdir -p "$dest"
cp -R "$tmp/$asset/." "$dest/"
echo "installed Lean $version at $dest/bin/lean"
