#!/bin/sh
# Installs the build toolchain of rust-toolchain.toml (its channel, components and targets)
# through rustup, and verifies it (#2707, hermetic gate runs): the channel is the one the
# [build-toolchain] table of supply-chain/tools.lock names, every component and target the file
# lists is installed, and the channel manifest the toolchain was installed from is the one that
# table pins by its SHA-256 (hermetic_manifest_check of scripts/hermetic.sh: every component hash
# of the installed toolchain's manifest is one of the pinned manifest's). The pinned manifest
# comes from the cache of scripts/hermetic.sh, downloaded and checked by its digest when missing.
#
# Usage: scripts/install-build-toolchain.sh [--verify]
#   --verify   install nothing and reach no network when offline (UNA_OFFLINE=1): rustup's
#              automatic install is off (RUSTUP_AUTO_INSTALL=0), so a missing toolchain,
#              component or target is named and fails, never downloaded
set -eu
cd "$(dirname "$0")/.."
. scripts/hermetic.sh
verify_only=""
case "${1:-}:$#" in
    --verify:1) verify_only=1 ;;
    :0) ;;
    *)
        echo "usage: scripts/install-build-toolchain.sh [--verify]" >&2
        exit 2
        ;;
esac

fail() {
    echo "install-build-toolchain: $1" >&2
    exit 1
}

# rust-toolchain.toml's channel, and its lists as words: `components = ["a", "b"]`.
channel=$(sed -n 's/^channel *= *"\(.*\)"$/\1/p' rust-toolchain.toml)
list() {
    sed -n "s/^$1 *= *\[\(.*\)\]\$/\1/p" rust-toolchain.toml | tr -d '",'
}
components=$(list components)
targets=$(list targets)
[ -n "$channel" ] || fail "rust-toolchain.toml names no channel"
pinned=$(lock_value supply-chain/tools.lock build-toolchain channel) || pinned=""
[ "$pinned" = "$channel" ] \
    || fail "rust-toolchain.toml names $channel, and the [build-toolchain] table of supply-chain/tools.lock ${pinned:-names none}"
url=$(lock_value supply-chain/tools.lock build-toolchain url) || fail "no [build-toolchain] url in supply-chain/tools.lock"
digest=$(lock_value supply-chain/tools.lock build-toolchain manifest_sha256) \
    || fail "no [build-toolchain] manifest_sha256 in supply-chain/tools.lock"
manifest=$(hermetic_fetch "$url" "$digest" "the channel manifest of $channel") || exit 1

if [ -z "$verify_only" ]; then
    set --
    for component in $components; do set -- "$@" --component "$component"; done
    for target in $targets; do set -- "$@" --target "$target"; done
    rustup toolchain install "$channel" --profile minimal --no-self-update "$@" \
        || fail "rustup toolchain install $channel"
fi
# From here on nothing installs, whatever the mode.
export RUSTUP_AUTO_INSTALL=0
host=$(rustc +"$channel" -vV 2> /dev/null | sed -n 's/^host: //p') \
    || fail "the toolchain $channel is not installed; run scripts/install-build-toolchain.sh"
[ -n "$host" ] || fail "the toolchain $channel is not installed; run scripts/install-build-toolchain.sh"
installed=$(rustup component list --installed --toolchain "$channel") \
    || fail "the components of $channel cannot be listed"
missing=""
for component in $components; do
    printf '%s\n' "$installed" | grep -qx -e "$component" -e "$component-$host" || missing="$missing $component"
done
for target in $targets; do
    printf '%s\n' "$installed" | grep -qx "rust-std-$target" || missing="$missing $target"
done
[ -z "$missing" ] || fail "$channel lacks what rust-toolchain.toml lists:$missing; run scripts/install-build-toolchain.sh"

stored=$(rustc +"$channel" --print sysroot)/lib/rustlib/multirust-channel-manifest.toml
[ -f "$stored" ] || fail "$channel has no channel manifest at $stored"
count=$(hermetic_manifest_check "$stored" "$manifest") \
    || fail "$channel is not the toolchain of the manifest that supply-chain/tools.lock pins (SHA-256 $digest)"
echo "install-build-toolchain: $channel ($host), installed from the manifest of SHA-256 $digest ($count component hashes), with${components:+ $components}${targets:+ $targets}"
