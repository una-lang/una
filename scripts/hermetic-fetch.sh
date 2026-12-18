#!/bin/bash
# The readiness fetch of the hermetic gate runs (#2707, docs/release-gates.md §2 "Hermetic
# runs"): every network input of the gates, fetched before a run into the cache of
# scripts/hermetic.sh (addressed by SHA-256) or the tool's own cache, each checked by its digest,
# so that the run itself needs no network. Run from the repository's root (the gated clone, whose
# locks name the inputs). A mismatched digest, a tool at another version than its pin, or an
# input that cannot be fetched fails, naming the input: never a skip.
#
# The inputs, in order (after a check that the scripts that take them are this change's):
#   build-toolchain   the toolchain of rust-toolchain.toml (channel, components, targets),
#                     installed from the channel manifest pinned by digest
#                     (scripts/install-build-toolchain.sh)
#   crates            the crates of Cargo.lock and fuzz/Cargo.lock (`cargo fetch --locked`; cargo
#                     checks each crate against the lock's checksum)
#   advisory-db       the RustSec database of cargo-deny (at its pinned version), fetched again by
#                     every fetch run, with its commit and fetch time; an offline run takes it
#                     only when fetched within 24 hours and its last commit is at most 7 days old
#   checking-nightly  the nightly of scripts/check-toolchain.toml, installed from the channel
#                     manifest pinned by digest, and Miri's sysroot
#                     (scripts/install-check-toolchain.sh)
#   lean              the Lean release archive of formal/lean-toolchain (scripts/install-lean.sh)
#   lake.batteries    the lake dependency of formal/, a mirror checked by its git tree
#                     (scripts/lake-packages.sh)
#   z3-standalone     the Z3 project's release executable (scripts/install-z3.sh, z3.lock)
#   z3-source         the pinned Z3 source tarball (z3.lock), from which a missing Z3 library
#                     is built without the mirror (UNA_Z3_SOURCE)
#   tools             cargo-nextest and rustup at the versions of tools.lock (versions only, not
#                     their bytes); shellcheck by its digest, taken again from its archive into
#                     the cache (tools/shellcheck-<version>)
#   docker            with --docker only: the base images the Docker gates name by digest
#                     (scripts/local-ci/Dockerfile*, scripts/linux-archive-smoke.sh), pulled for
#                     UNA_FETCH_DOCKER_PLATFORMS (default linux/arm64; one platform per
#                     reference, which the image store keeps)
#   apt-snapshot      the age of scripts/local-ci/Dockerfile's apt snapshot, a warning over 14 days
#
# Modes:
#   (none)      fetch what is missing, verify everything, write the record
#   --verify    no network at all (UNA_OFFLINE=1, CARGO_NET_OFFLINE=true): verify that every
#               input is present and matches its pin; what scripts/release-gates.sh runs first
#   --dry-run   no network and no change: print each input, where it comes from and the digest
#               it is checked against
# --record FILE writes the record: one line per input, `input<TAB>pin<TAB>detail`, where pin is
# the digest, commit or version checked. Exit 0 when every input is ready, 1 otherwise.
#
# Usage: scripts/hermetic-fetch.sh [--verify | --dry-run] [--docker] [--record FILE]
set -u

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root" || exit 2
. scripts/hermetic.sh 2> /dev/null || {
    echo "hermetic: FAIL: not ready: no scripts/hermetic.sh (a partial revert of #2707); revert the whole change, or scripts/hermetic-fetch.sh with it" >&2
    exit 1
}

mode=fetch docker="" record=""
while [ $# -gt 0 ]; do
    case $1 in
        --verify) mode=verify ;;
        --dry-run) mode=dry-run ;;
        --docker) docker=1 ;;
        --record)
            [ $# -ge 2 ] || { echo "usage: scripts/hermetic-fetch.sh [--verify | --dry-run] [--docker] [--record FILE]" >&2; exit 2; }
            record=$2
            shift
            ;;
        *)
            echo "usage: scripts/hermetic-fetch.sh [--verify | --dry-run] [--docker] [--record FILE]" >&2
            exit 2
            ;;
    esac
    shift
done
if [ "$mode" != fetch ]; then
    # No network: nothing downloads, cargo is --frozen, and rustup never installs a toolchain,
    # component or target that a command names (rust-toolchain.toml, +channel).
    export UNA_OFFLINE=1 CARGO_NET_OFFLINE=true RUSTUP_AUTO_INSTALL=0
fi

tools=supply-chain/tools.lock
z3lock=supply-chain/z3.lock
rows=()
failed=()

# note INPUT PIN DETAIL: one row of the record.
note() {
    rows+=("$1"$'\t'"$2"$'\t'"$3")
    echo "hermetic: $1: $2 ($3)"
}
bad() {
    failed+=("$1")
    echo "hermetic: FAIL: $1: $2" >&2
}
plan() {
    echo "hermetic: would $1"
}

host_triple() {
    case "$(uname -s) $(uname -m)" in
        "Darwin arm64") echo aarch64-apple-darwin ;;
        "Darwin x86_64") echo x86_64-apple-darwin ;;
        "Linux aarch64") echo aarch64-unknown-linux-gnu ;;
        "Linux x86_64") echo x86_64-unknown-linux-gnu ;;
        *) echo unknown ;;
    esac
}

input_crates() {
    local locks
    locks="Cargo.lock $(hermetic_sha256 Cargo.lock), fuzz/Cargo.lock $(hermetic_sha256 fuzz/Cargo.lock)"
    if [ "$mode" = dry-run ]; then
        plan "fetch the crates of $locks (cargo fetch --locked; each crate checked against the lock's checksum)"
        return
    fi
    if cargo fetch --locked && cargo fetch --locked --manifest-path fuzz/Cargo.toml; then
        note crates "$(hermetic_sha256 Cargo.lock)" "$locks; every locked crate in ${CARGO_HOME:-$HOME/.cargo}/registry"
    else
        bad crates "cargo fetch --locked${CARGO_NET_OFFLINE:+ (offline)} of Cargo.lock or fuzz/Cargo.lock"
    fi
}

input_advisory_db() {
    local want have dbs found db fresh
    want=$(sed -n 's/^cargo-deny = "\(.*\)"$/\1/p' "$tools")
    if [ "$mode" = dry-run ]; then
        plan "fetch the RustSec advisory database with cargo-deny $want (cargo deny fetch db, at every fetch run), record its commit and fetch time, and hold it to $HERMETIC_ADVISORY_HOURS hours since that fetch and 7 days since its last commit"
        return
    fi
    have=$(cargo deny --version 2> /dev/null)
    if [ "$have" != "cargo-deny $want" ]; then
        bad advisory-db "${have:-cargo-deny is missing}, but $tools pins $want: cargo install --locked cargo-deny@$want"
        return
    fi
    if [ "$mode" = fetch ] && ! cargo deny fetch db; then
        bad advisory-db "the advisory database could not be fetched"
        return
    fi
    dbs=${CARGO_HOME:-$HOME/.cargo}/advisory-dbs
    found=()
    for db in "$dbs"/advisory-db-*/; do
        [ -d "$db/.git" ] && found+=("$db")
    done
    if [ ${#found[@]} -ne 1 ]; then
        bad advisory-db "expected one advisory database in $dbs, found ${#found[@]}"
        return
    fi
    if [ "$mode" = fetch ] && ! hermetic_advisory_stamp "${found[0]}"; then
        bad advisory-db "cannot record the fetch of the advisory database"
        return
    fi
    if ! fresh=$(hermetic_advisory_fresh "${found[0]}"); then
        bad advisory-db "the advisory database is not fresh (above)"
        return
    fi
    note advisory-db "${fresh%% *}" "${fresh#* }, cargo-deny $want"
}

input_checking_nightly() {
    local channel digest
    channel=$(lock_value "$tools" checking-nightly channel)
    digest=$(lock_value "$tools" checking-nightly manifest_sha256)
    if [ "$mode" = dry-run ]; then
        plan "install $channel from the channel manifest of SHA-256 $digest ($(lock_value "$tools" checking-nightly url)), check rustc's commit and every component hash, and build Miri's sysroot"
        return
    fi
    if [ "$mode" = fetch ] && ! scripts/install-check-toolchain.sh --verify > /dev/null 2>&1; then
        scripts/install-check-toolchain.sh || { bad checking-nightly "scripts/install-check-toolchain.sh"; return; }
    fi
    if scripts/install-check-toolchain.sh --verify; then
        note checking-nightly "$digest" "$channel, the channel manifest's SHA-256"
    else
        bad checking-nightly "$channel is missing or not the toolchain of the pinned manifest: scripts/install-check-toolchain.sh"
    fi
}

input_archive() {
    local name=$1 script=$2 path
    if [ "$mode" = dry-run ]; then
        plan "fetch the $name archive of this host by its digest ($script --fetch)"
        return
    fi
    if path=$("$script" --fetch); then
        note "$name" "$(basename "$path")" "$path"
    else
        bad "$name" "$script --fetch"
    fi
}

input_batteries() {
    local rev tree
    rev=$(lock_value "$tools" lake.batteries rev)
    tree=$(lock_value "$tools" lake.batteries tree)
    if [ "$mode" = dry-run ]; then
        plan "mirror Batteries $rev from $(lock_value "$tools" lake.batteries url) into $(hermetic_cache)/git/batteries.git, checked by its tree $tree"
        return
    fi
    if scripts/lake-packages.sh --mirror; then
        note lake.batteries "$rev" "tree $tree, mirror $(hermetic_cache)/git/batteries.git"
    else
        bad lake.batteries "scripts/lake-packages.sh --mirror"
    fi
}

input_z3_source() {
    local url digest path
    url=$(sed -n 's/^mirror *= *"\([^"]*\)"$/\1/p' "$z3lock")
    digest=$(sed -n 's/^source_sha256 *= *"\([^"]*\)"$/\1/p' "$z3lock")
    if [ "$mode" = dry-run ]; then
        plan "fetch the Z3 source tarball $url by its SHA-256 $digest"
        return
    fi
    if path=$(hermetic_fetch "$url" "$digest" "the Z3 source tarball"); then
        note z3-source "$digest" "$path"
    else
        bad z3-source "the tarball of $z3lock"
    fi
}

input_tools() {
    local host want have asset digest url archive dir
    host=$(host_triple)
    want=$(lock_value "$tools" nextest version)
    case $host in *-apple-darwin) asset=universal-apple-darwin ;; *) asset=$host ;; esac
    digest=$(lock_value "$tools" nextest "$asset")
    if [ "$mode" = dry-run ]; then
        plan "check the versions of cargo-nextest $want and rustup $(lock_value "$tools" rustup version) (their versions only, not their bytes)"
    else
        have=$(cargo nextest --version 2> /dev/null | sed -n '1s/^cargo-nextest \([^ ]*\).*/\1/p')
        if [ "$have" = "$want" ]; then
            note cargo-nextest "$want" "version checked, not its bytes (the release asset $asset to install from is SHA-256 $digest)"
        else
            bad cargo-nextest "${have:-missing}, but $tools pins $want"
        fi
    fi
    want=$(lock_value "$tools" rustup version)
    digest=$(lock_value "$tools" rustup "$host")
    if [ "$mode" != dry-run ]; then
        have=$(rustup --version 2> /dev/null | sed -n '1s/^rustup \([^ ]*\).*/\1/p')
        if [ "$have" = "$want" ]; then
            note rustup "$want" "version checked, not its bytes (rustup-init of $host to install from is SHA-256 $digest)"
        else
            bad rustup "${have:-missing}, but $tools pins $want"
        fi
    fi
    want=$(lock_value "$tools" shellcheck version)
    case $host in
        aarch64-apple-darwin) asset=darwin.aarch64 ;;
        x86_64-apple-darwin) asset=darwin.x86_64 ;;
        aarch64-unknown-linux-gnu) asset=linux.aarch64 ;;
        *) asset=linux.x86_64 ;;
    esac
    digest=$(lock_value "$tools" shellcheck "$asset")
    url=$(lock_value "$tools" shellcheck url | sed "s/@ASSET@/$asset/")
    dir=$(hermetic_cache)/tools/shellcheck-$want
    if [ "$mode" = dry-run ]; then
        plan "fetch shellcheck $want ($url, SHA-256 $digest) and install it in $dir"
        return
    fi
    # Taken again from the verified archive at every run, never trusted by its name in the cache.
    if archive=$(hermetic_fetch "$url" "$digest" "shellcheck $want") \
        && rm -rf "${dir:?}" && mkdir -p "$dir" \
        && tar -xzf "$archive" -C "$dir" --strip-components 1 "shellcheck-v$want/shellcheck" \
        && [ "$("$dir/shellcheck" --version | sed -n 's/^version: //p')" = "$want" ]; then
        note shellcheck "$digest" "$want, $dir/shellcheck"
    else
        bad shellcheck "shellcheck $want from $url"
    fi
}

input_docker() {
    local refs ref platform have
    refs=$(grep -ohE '[a-z0-9._/-]+:[a-z0-9._-]+@sha256:[0-9a-f]{64}' \
        scripts/local-ci/Dockerfile scripts/local-ci/Dockerfile.release scripts/linux-archive-smoke.sh | sort -u)
    for platform in ${UNA_FETCH_DOCKER_PLATFORMS:-linux/arm64}; do
        for ref in $refs; do
            if [ "$mode" = dry-run ]; then
                plan "pull $ref for $platform (Docker checks the digest)"
                continue
            fi
            # The image in the store must be the platform's: an image of another platform under
            # the same reference is not this input.
            have=$(docker image inspect --format '{{.Os}}/{{.Architecture}}' "$ref" 2> /dev/null)
            if [ "$have" != "$platform" ] && [ "$mode" = fetch ] \
                && ! docker pull --quiet --platform "$platform" "$ref" > /dev/null; then
                bad docker "cannot pull $ref for $platform"
                continue
            fi
            have=$(docker image inspect --format '{{.Os}}/{{.Architecture}}' "$ref" 2> /dev/null)
            if [ "$have" = "$platform" ]; then
                note docker "${ref#*@}" "${ref%@*}, $platform"
            else
                bad docker "$ref for $platform is not in the Docker image store (${have:-absent}); readiness pulls it (scripts/hermetic-fetch.sh --docker)"
            fi
        done
    done
}

# The files that take or pin the inputs must be this change's (#2707): a commit that reverted
# one of them, but not this script, would hand an offline run a script that downloads, or would call
# it with an option it reads as a directory. Each must carry the mark of its offline contract;
# one that does not stops this script before any input, so the run could not run (exit 4)
# rather than download. The whole change, or this script with it, is the unit of a revert.
check_scripts() {
    local entry script mark stale=""
    for entry in \
        "scripts/hermetic.sh:hermetic_advisory_fresh" "supply-chain/tools.lock:[build-toolchain]" \
        "scripts/local-ci/Dockerfile:UBUNTU_SNAPSHOT" \
        "scripts/install-z3.sh:hermetic_fetch" "scripts/install-lean.sh:hermetic_fetch" \
        "scripts/build-z3.sh:UNA_OFFLINE" "scripts/lake-packages.sh:--mirror" \
        "scripts/install-check-toolchain.sh:hermetic_manifest_check" \
        "scripts/install-build-toolchain.sh:hermetic_manifest_check" \
        "scripts/deps-audit.sh:hermetic_advisory_fresh"; do
        script=${entry%%:*} mark=${entry#*:}
        grep -q -F -e "$mark" "$script" 2> /dev/null || stale="$stale $script"
    done
    if [ -n "$stale" ]; then
        echo "hermetic: FAIL: not ready: files that predate the hermetic runs (a partial revert of #2707):$stale; revert the whole change, or scripts/hermetic-fetch.sh with them" >&2
        exit 1
    fi
}

input_build_toolchain() {
    local channel digest line
    channel=$(lock_value "$tools" build-toolchain channel)
    digest=$(lock_value "$tools" build-toolchain manifest_sha256)
    if [ "$mode" = dry-run ]; then
        plan "install the build toolchain $channel of rust-toolchain.toml, with its components and targets, from the channel manifest of SHA-256 $digest ($(lock_value "$tools" build-toolchain url)), and check every component hash"
        return
    fi
    if [ "$mode" = fetch ] && ! scripts/install-build-toolchain.sh --verify > /dev/null 2>&1; then
        scripts/install-build-toolchain.sh > /dev/null || { bad build-toolchain "scripts/install-build-toolchain.sh"; return; }
    fi
    if line=$(scripts/install-build-toolchain.sh --verify); then
        note build-toolchain "$digest" "${line#install-build-toolchain: }"
    else
        bad build-toolchain "$channel is missing, lacks a component or target, or is not the toolchain of the pinned manifest: scripts/install-build-toolchain.sh"
    fi
}

# The apt snapshot of scripts/local-ci/Dockerfile (#2707) moves forward weekly for security
# fixes, by a reviewed change: one older than 14 days is named, a warning in the record.
note_snapshot() {
    local snapshot when age
    snapshot=$(sed -n 's/^ARG UBUNTU_SNAPSHOT=\([0-9]\{8\}T[0-9]\{6\}Z\)$/\1/p' scripts/local-ci/Dockerfile)
    [ -n "$snapshot" ] || { bad apt-snapshot "scripts/local-ci/Dockerfile names no UBUNTU_SNAPSHOT"; return; }
    [ "$mode" != dry-run ] || { plan "check the age of the apt snapshot $snapshot"; return; }
    when=$(date -u -j -f '%Y%m%dT%H%M%SZ' "$snapshot" +%s 2> /dev/null \
        || date -u -d "${snapshot:0:4}-${snapshot:4:2}-${snapshot:6:2} ${snapshot:9:2}:${snapshot:11:2}:${snapshot:13:2}" +%s)
    age=$((($(date -u +%s) - when) / 86400))
    if [ "$age" -gt 14 ]; then
        note apt-snapshot "$snapshot" "WARNING: $age days old, over 14: move UBUNTU_SNAPSHOT forward for security fixes"
        echo "hermetic: WARNING: the apt snapshot $snapshot of scripts/local-ci/Dockerfile is $age days old; move it forward" >&2
    else
        note apt-snapshot "$snapshot" "$age days old"
    fi
}

echo "hermetic: $mode of the gates' inputs, cache $(hermetic_cache)"
check_scripts
input_build_toolchain
input_crates
input_advisory_db
input_checking_nightly
input_archive lean scripts/install-lean.sh
input_batteries
input_archive z3-standalone scripts/install-z3.sh
input_z3_source
input_tools
[ -z "$docker" ] || input_docker
note_snapshot

if [ "$mode" = dry-run ]; then
    echo "hermetic: dry run, nothing fetched or checked"
    exit 0
fi
if [ -n "$record" ]; then
    {
        printf 'input\tpin\tdetail\n'
        [ ${#rows[@]} -eq 0 ] || printf '%s\n' "${rows[@]}"
    } > "$record" || { echo "hermetic: cannot write the record $record" >&2; exit 1; }
fi
if [ ${#failed[@]} -gt 0 ]; then
    echo "hermetic: FAIL: not ready: ${failed[*]}" >&2
    exit 1
fi
echo "hermetic: PASS: every input is ready (${#rows[@]})"
