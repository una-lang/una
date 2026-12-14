#!/bin/sh
# Installs the Z3 release pinned in verification.lock as DIR/bin/z3.
#
# Usage: scripts/install-z3.sh DIR
#        scripts/install-z3.sh --fetch   only fetch the archive into the cache and print its path
#                                        (scripts/hermetic-fetch.sh, #2707)
#
# The version comes from verification.lock (spec/12 §9). Each download is checked against the
# SHA-256 digest published with the GitHub release, recorded in the [standalone] table of
# supply-chain/z3.lock, so changing solver_version requires adding the new release assets and
# digests there. The archive comes from the cache of scripts/hermetic.sh (#2707).
set -eu

if [ "$#" -ne 1 ]; then
    echo "usage: scripts/install-z3.sh DIR" >&2
    exit 2
fi
dest=$1
fetch_only=""
[ "$dest" = --fetch ] && fetch_only=1
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
version=$(sed -n 's/^solver_version *= *"\([^"]*\)"$/\1/p' "$root/verification.lock")
if [ -z "$version" ]; then
    echo "error: verification.lock has no solver_version" >&2
    exit 2
fi
. "$root/scripts/hermetic.sh"

platform="$(uname -s) $(uname -m)"
case "$platform" in
    "Linux x86_64") asset=z3-$version-x64-glibc-2.39 ;;
    "Linux aarch64") asset=z3-$version-arm64-glibc-2.38 ;;
    "Darwin arm64") asset=z3-$version-arm64-osx-13.3 ;;
    "Darwin x86_64") asset=z3-$version-x64-osx-13.3 ;;
    *)
        echo "error: no pinned z3 $version build for $platform; add its release asset and SHA-256 digest to the [standalone] table of supply-chain/z3.lock" >&2
        exit 2 ;;
esac
lock="$root/supply-chain/z3.lock"
sha256=$(lock_value "$lock" standalone "$asset") || {
    echo "error: supply-chain/z3.lock pins no SHA-256 for $asset in its [standalone] table" >&2
    exit 2
}
url=$(lock_value "$lock" standalone url | sed "s/@ASSET@/$asset/")

# The archive, from the cache of scripts/hermetic.sh, downloaded and checked by its digest when
# the cache does not hold it; an offline run (UNA_OFFLINE=1, #2707) never downloads it.
zip=$(hermetic_fetch "$url" "$sha256" "$asset.zip") || exit 1
if [ -n "$fetch_only" ]; then
    printf '%s\n' "$zip"
    exit 0
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
unzip -q "$zip" "$asset/bin/z3" -d "$tmp"
mkdir -p "$dest/bin"
cp "$tmp/$asset/bin/z3" "$dest/bin/z3"
chmod +x "$dest/bin/z3"
echo "installed z3 $version at $dest/bin/z3"
