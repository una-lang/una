#!/bin/sh
# Installs the checking toolchain of scripts/check-toolchain.toml (#766) through rustup, with
# Miri and the standard library's sources, and verifies it. It changes neither the default
# toolchain nor the build toolchain of rust-toolchain.toml.
#
# The verification (#2707): rustc's commit is the one check-toolchain.toml pins, and the channel
# manifest the toolchain was installed from is the one the [checking-nightly] table of
# supply-chain/tools.lock pins by its SHA-256. rustup checks every component it downloads against
# the hashes of the manifest it read and keeps that manifest in the toolchain
# (lib/rustlib/multirust-channel-manifest.toml, re-serialized, so its own digest is not the
# pin's): every hash it names must be one of the pinned manifest's. The pinned manifest comes from
# the cache of scripts/hermetic.sh, downloaded and checked by its digest when missing. Then
# Miri's sysroot is built (`cargo miri setup`), so that the sanitize gate's Miri needs no crate it
# would fetch (checked offline by --verify).
#
# Usage: scripts/install-check-toolchain.sh [--verify]
#   --verify   install nothing (RUSTUP_AUTO_INSTALL=0) and fetch nothing beyond the pinned
#              manifest (none at all when offline, UNA_OFFLINE=1): fail unless the installed
#              toolchain is the pinned one and Miri's sysroot is ready offline
set -eu
cd "$(dirname "$0")/.."
. scripts/hermetic.sh
verify_only=""
case "${1:-}:$#" in
    --verify:1)
        verify_only=1
        export RUSTUP_AUTO_INSTALL=0
        ;;
    :0) ;;
    *)
        echo "usage: scripts/install-check-toolchain.sh [--verify]" >&2
        exit 2
        ;;
esac

fail() {
    echo "install-check-toolchain: $1" >&2
    exit 1
}

channel=$(sed -n 's/^channel *= *"\(.*\)"$/\1/p' scripts/check-toolchain.toml)
commit=$(sed -n 's/^commit *= *"\(.*\)"$/\1/p' scripts/check-toolchain.toml)
[ -n "$channel" ] && [ -n "$commit" ] || fail "scripts/check-toolchain.toml names no channel and commit"
pinned_channel=$(lock_value supply-chain/tools.lock checking-nightly channel) || pinned_channel=""
[ "$pinned_channel" = "$channel" ] \
    || fail "scripts/check-toolchain.toml names $channel, and the [checking-nightly] table of supply-chain/tools.lock ${pinned_channel:-names none}"
url=$(lock_value supply-chain/tools.lock checking-nightly url) || fail "no [checking-nightly] url in supply-chain/tools.lock"
digest=$(lock_value supply-chain/tools.lock checking-nightly manifest_sha256) \
    || fail "no [checking-nightly] manifest_sha256 in supply-chain/tools.lock"
manifest=$(hermetic_fetch "$url" "$digest" "the channel manifest of $channel") || exit 1

if [ -z "$verify_only" ]; then
    rustup toolchain install "$channel" --profile minimal --component miri,rust-src --no-self-update
fi
have=$(rustc +"$channel" -vV 2> /dev/null | sed -n 's/^commit-hash: //p')
[ "$have" = "$commit" ] || fail "$channel is commit ${have:-missing}, not $commit; run scripts/install-check-toolchain.sh"

installed=$(rustc +"$channel" --print sysroot)/lib/rustlib/multirust-channel-manifest.toml
[ -f "$installed" ] || fail "$channel has no channel manifest at $installed"
count=$(hermetic_manifest_check "$installed" "$manifest") \
    || fail "$channel is not the toolchain of the manifest that supply-chain/tools.lock pins (SHA-256 $digest)"
echo "install-check-toolchain: $channel ($commit), installed from the manifest of SHA-256 $digest ($count component hashes)"

# Miri's sysroot: built at install, and checked offline at --verify, where `cargo miri setup`
# is a no-op on a sysroot in place and fails on one that would need a crate it lacks.
if [ -z "$verify_only" ]; then
    cargo +"$channel" miri setup || fail "cargo +$channel miri setup"
else
    CARGO_NET_OFFLINE=true cargo +"$channel" miri setup > /dev/null 2>&1 \
        || fail "Miri's sysroot of $channel is not ready offline; run scripts/install-check-toolchain.sh"
fi
echo "install-check-toolchain: $channel ($commit) ready"
