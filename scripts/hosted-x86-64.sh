#!/bin/sh
# The native legs of x86_64-unknown-linux-gnu on a GitHub-hosted x86-64 Linux runner (#2106,
# ADR 0124 rule 31 as its amendment of 2026-11-27 reads it, docs/release-gates.md §2 "The
# hosted x86-64 evidence"). The workflow .github/workflows/linux-x86-64.yml runs it, one leg per
# job, on `ubuntu-24.04`; it runs nowhere else that matters, and refuses a machine that is not
# x86-64 Linux, an emulated one, or one whose Docker engine is not x86-64.
#
# Legs:
#   z3-library    the Z3 library of supply-chain/z3.lock, built twice from cold in the release
#                 image (scripts/local-ci/Dockerfile.release, linux/amd64) by
#                 scripts/build-z3.sh --reproducible, which fails unless both builds have one
#                 digest; then the image's packages (`rpm -q`) and the digests of the files its
#                 linker puts into `una`, for the lock's tables of the target
#   linux         scripts/local-ci.sh --linux natively (the tests, the timing oracles, the archive
#                 packed and checked in the release image)
#   archive       the release archive as scripts/local-release.sh builds it, packed by
#                 scripts/release.sh and checked by scripts/check-release.sh in the release image,
#                 then run through scripts/toolchain-free.sh --linux
#   limits-linux  scripts/local-ci.sh --linux --limits natively: the solver limits and the solver
#                 child's confinement cases (scripts/limits.sh) against the shipped library
#
# Output, in OUT: LEG.log (everything the leg printed), LEG.manifest (below), for `archive` the
# archive and its .sha256 file, and SHA256SUMS over every other file. The manifest is lines
# `key=value`: leg, commit (the checkout's HEAD), result (PASS or FAIL), the runner's image
# (ImageOS, ImageVersion), the kernel (uname -srvm), the processor (its model name and count),
# the verdict of scripts/emulation.sh, the Docker engine's architecture, the run's URL and
# attempt, log_sha256, and per leg library_sha256, archive and archive_sha256, or (linux)
# timing_channel_warn, the timing-channel tests that failed on the runner as a warning (#2827),
# space-separated, empty when none did, and timing_channel_runs, each such test's three outcomes
# on the runner, `PATH::TEST=failed,R2,R3` (R2 and R3 its runs again alone, passed or failed;
# Owner decision 67): a warning is only a test that passed both; and timing_channel_record, each
# timing-channel test whose verdict failed on the runner without 2 of 3 and was recorded instead of
# failing the leg, `PATH::TEST=failed,R2,R3` (Owner decision 92: on a hosted runner the quiet Mac's
# verdict decides; scripts/time-channel-record.tsv lists the oracles this may apply to).
# scripts/hosted-evidence.sh reads it on the gate machine.
#
# Before any leg, and again after it, the checkout is refused when an entry of it or a
# directory above it can be written by its group or all users (#2430): una's search for the
# manifest above a loose file stops at the first directory, or manifest, with a mode in 0o022,
# sticky or not (spec/30 §1 rule 4, #2410, #2419), so such a checkout reads every loose case as
# edition 0.1 (#2427), whatever chmod, umask or ACL tool made it so. The workflow's own checkout
# leaves the group write bit on `target` and `.git` at the top of the checkout, where no source
# lies; those two paths, and only those, may be group-writable, never world-writable. A
# symbolic link in the checkout whose real path leaves it is refused, since una canonicalizes a
# loose file before its search and would search from where the link leads (review 1 of #2443,
# M1); the repository tracks no link.
#
# The Z3 libraries kept between runs (#2777). The legs linux, limits-linux and archive each built
# a Z3 library from source in every run, the linux leg two (the tests' in the Ubuntu image and the
# shipped one in the release image), 12 to 19 minutes each on a 4-processor runner. The workflow
# keeps each built library in the GitHub Actions cache, under a key made of the digest of
# supply-chain/z3.lock and the cache key of scripts/build-z3.sh in the image that builds it (the
# pinned tarball, the patches, the recipe, the build script, the compiler and cmake), and gives
# the restored directories to the leg in UNA_HOSTED_Z3_TEST (the Ubuntu image's) and
# UNA_HOSTED_Z3_RELEASE (the release image's). Before the leg, scripts/z3-seed.sh install puts an
# entry into the leg's cache volume only under the key that the image itself computes, and only
# when its bytes check against its build record and the lock's source digest; the release
# image's entry must also be the library that supply-chain/z3.lock records for
# x86_64-unknown-linux-gnu. Anything else is refused, named in the log, and the library is built
# from source as before. The manifest's z3_seed says which libraries came from the cache. The
# z3-library leg never takes one: it builds twice from cold, to show the build reproducible.
#
# Usage: scripts/hosted-x86-64.sh LEG OUT
#        scripts/hosted-x86-64.sh --writable-by-others DIR   (that check alone, on DIR: exit 0
#                                                             when nothing is, 1 if not)
#        scripts/hosted-x86-64.sh --z3-keys LEG     (builds the leg's images and prints
#                                                    release_key=KEY, and for linux test_key=KEY:
#                                                    the keys of scripts/build-z3.sh in them)
#        scripts/hosted-x86-64.sh --z3-export LEG   (after the leg: each library of its cache volume
#                                                    that checks, into UNA_HOSTED_Z3_RELEASE and, for
#                                                    linux, UNA_HOSTED_Z3_TEST, when set; prints
#                                                    release=yes|no, and for linux test=yes|no)
set -u

nl='
'

# The entries of the tree DIR that its group or all users can write, and the directories so
# among DIR's ancestors up to /, one per line, by their real paths. Exempt from the group bit
# (never from the world bit): DIR/target and DIR/.git and what lies below them, those two
# top-level paths only, not any other entry of that name. A directory above DIR writable by
# others on purpose, such as /tmp (mode 1777), is refused too: una's rule makes no exception for
# the sticky bit. A symbolic link's own mode means nothing; each link is resolved to its real
# path instead, and refused when that path cannot be resolved or names nothing, lies outside
# DIR, or lies under the exempt `target` or `.git` while the link does not (una would search
# from there); a real path that stays inside DIR is an entry of the tree, judged by the walk like
# any other. Fails when there is one, when the tree cannot be read whole or `find` fails, which
# proves nothing, and when DIR's real path or an entry's name holds a newline, which a line of
# output cannot name faithfully. The tree is walked from inside DIR with relative paths, so no
# character of DIR's name acts as a pattern of `-path`. O(entries of DIR + its depth + links ×
# their depth).
writable_by_others() {
    case $1 in (*"$nl"*) echo "the directory's name holds a newline"; return 1 ;; esac
    # The sentinel keeps a real path's trailing newline, which `$(...)` would strip.
    wo_dir=$(CDPATH='' cd -P -- "$1" 2>/dev/null && pwd -P && echo x) || { echo "$1: not a directory"; return 1; }
    wo_dir=${wo_dir%"$nl"x}
    case $wo_dir in (*"$nl"*) echo "the real path of $1 holds a newline"; return 1 ;; esac
    wo_odd=$(cd "$wo_dir" && find . -name "*$nl*" -print) || { echo "$wo_dir: find cannot read the whole tree"; return 1; }
    [ -z "$wo_odd" ] || { echo "$wo_dir: an entry's name holds a newline"; return 1; }
    wo_rel=$(cd "$wo_dir" && find . ! -type l \( -perm -0002 -o \( -perm -0020 \
        ! -path ./target ! -path './target/*' ! -path ./.git ! -path './.git/*' \) \) -print) \
        || { echo "$wo_dir: find cannot read the whole tree"; return 1; }
    wo_found=$(printf '%s\n' "$wo_rel" | while IFS= read -r wo_line; do
        case $wo_line in
            ('') ;;
            (.) printf '%s\n' "$wo_dir" ;;
            (*) printf '%s/%s\n' "${wo_dir%/}" "${wo_line#./}" ;;
        esac
    done)
    wo_links=$(cd "$wo_dir" && find . -type l -print) || { echo "$wo_dir: find cannot read the whole tree"; return 1; }
    wo_bad=$(printf '%s\n' "$wo_links" | while IFS= read -r wo_line; do
        [ -n "$wo_line" ] || continue
        wo_link=${wo_dir%/}/${wo_line#./}
        wo_real=$(realpath "$wo_link" 2>/dev/null && echo x) && wo_real=${wo_real%"$nl"x}
        if [ -z "$wo_real" ] || [ ! -e "$wo_real" ]; then
            printf '%s (a symbolic link that cannot be resolved)\n' "$wo_link"
            continue
        fi
        case $wo_real in
            ("$wo_dir" | "${wo_dir%/}"/*) ;;
            (*) printf '%s (a symbolic link to %s, outside the checkout)\n' "$wo_link" "$wo_real"; continue ;;
        esac
        wo_in=${wo_real#"${wo_dir%/}"/}
        case $wo_line in
            (./target | ./target/* | ./.git | ./.git/*) ;;
            (*) case $wo_in in
                    (target | target/* | .git | .git/*)
                        printf '%s (a symbolic link to %s, under the exempt target or .git)\n' "$wo_link" "$wo_real" ;;
                esac ;;
        esac
    done)
    [ -z "$wo_bad" ] || wo_found="$wo_found${wo_found:+
}$wo_bad"
    wo_up=$wo_dir
    while [ "$wo_up" != / ]; do
        wo_up=$(dirname -- "$wo_up")
        wo_here=$(find "$wo_up" -maxdepth 0 \( -perm -0002 -o -perm -0020 \) -print) \
            || { echo "$wo_up: find cannot read its mode"; return 1; }
        [ -z "$wo_here" ] || wo_found="$wo_found${wo_found:+
}$wo_here"
    done
    [ -z "$wo_found" ] && return 0
    printf '%s\n' "$wo_found"
    return 1
}

if [ "$#" -eq 2 ] && [ "$1" = --writable-by-others ]; then
    if found=$(writable_by_others "$2"); then
        echo "writable-by-others: none in or above $2"
        exit 0
    fi
    printf '%s\n' "$found" | sed 's/^/writable-by-others: /'
    exit 1
fi

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd && echo x) || exit 2
root=${root%"$nl"x}
cd "$root" || exit 2

toolchain=$(sed -n 's/^channel *= *"\([^"]*\)"$/\1/p' rust-toolchain.toml)
image="una-local-ci-release:$toolchain"
test_image="una-local-ci:$toolchain"

# The images of the Z3 builds: $1 release (scripts/local-ci/Dockerfile.release) or test
# (scripts/local-ci/Dockerfile, the tests' Ubuntu image), built for linux/amd64; the output of
# docker build goes to stderr.
z3_image() {
    case $1 in
        release) docker build --platform linux/amd64 --build-arg "TOOLCHAIN=$toolchain" \
            --file scripts/local-ci/Dockerfile.release --tag "$image" scripts/local-ci >&2 ;;
        test) docker build --platform linux/amd64 --build-arg "TOOLCHAIN=$toolchain" \
            --file scripts/local-ci/Dockerfile --tag "$test_image" scripts/local-ci >&2 ;;
    esac
}
# The kinds of Z3 library that the leg $1 builds, and the cache volume that holds them: the linux
# leg's two containers share scripts/local-ci.sh's volume, as does limits-linux; archive has its own.
z3_kinds() {
    case $1 in
        linux) echo "test release" ;;
        limits-linux | archive) echo release ;;
    esac
}
z3_volume() {
    case $1 in
        archive) echo una-hosted-z3-cache ;;
        *) echo una-local-ci-z3-cache ;;
    esac
}
# Runs scripts/z3-seed.sh with the arguments $5... in the image of kind $1, with the cache volume
# $2 at /opt/z3-cache and the host directory $3 at /kept, mounted with the suffix $4 (`:ro` to
# install from it, empty to export into it), as the image's user, without network. The release kind's entry
# must be the library that supply-chain/z3.lock records for x86_64-unknown-linux-gnu.
z3_seed_run() {
    kind=$1 volume=$2 dir=$3 access=$4
    shift 4
    case $kind in
        release) seed_image=$image; set -- "$@" --target x86_64-unknown-linux-gnu ;;
        *) seed_image=$test_image ;;
    esac
    docker run --rm --platform linux/amd64 --user 1000:1000 --network none \
        --volume "$root:/work:ro" --volume "$volume:/opt/z3-cache" --volume "$dir:/kept$access" \
        "$seed_image" scripts/z3-seed.sh "$@"
}
# Before the leg $1: each library kept from an earlier run into the leg's cache volume, checked
# by scripts/z3-seed.sh install; a refusal or a missing entry leaves the build from source. Prints
# the line `== z3_seed KIND:cache|KIND:built ...`, which the manifest takes. Fails only when Docker
# does.
z3_seed=""
z3_seed() {
    volume=$(z3_volume "$1")
    for kind in $(z3_kinds "$1"); do
        case $kind in
            release) dir=${UNA_HOSTED_Z3_RELEASE:-} ;;
            *) dir=${UNA_HOSTED_Z3_TEST:-} ;;
        esac
        how=built
        if [ -n "$dir" ] && [ -d "$dir" ]; then
            z3_image "$kind" || return 1
            case $kind in release) owner_image=$image ;; *) owner_image=$test_image ;; esac
            [ -n "$volume_ready" ] || scripts/container-volumes.sh linux/amd64 "$owner_image" "$volume:/opt/z3-cache" || return 1
            volume_ready=1
            z3_seed_run "$kind" "$volume" "$dir" :ro install /kept /opt/z3-cache
            case $? in
                0) how=cache; echo "== the $kind image's Z3 library comes from the cache of an earlier run (#2777)" ;;
                3) echo "== the cache of earlier runs holds no $kind Z3 library of this key: it is built from source (#2777)" ;;
                *) echo "== the $kind Z3 library kept from an earlier run is refused, above: it is built from source (#2777)" ;;
            esac
        else
            echo "== no $kind Z3 library kept from an earlier run: it is built from source (#2777)"
        fi
        z3_seed="${z3_seed:+$z3_seed }$kind:$how"
    done
    echo "== z3_seed $z3_seed (#2777)"
}
volume_ready=""

if [ "$#" -eq 2 ] && [ "$1" = --z3-keys ]; then
    kinds=$(z3_kinds "$2")
    [ -n "$kinds" ] || { echo "usage: scripts/hosted-x86-64.sh --z3-keys linux|limits-linux|archive" >&2; exit 2; }
    for kind in $kinds; do
        z3_image "$kind" || exit 1
        case $kind in release) key_image=$image ;; *) key_image=$test_image ;; esac
        key=$(docker run --rm --platform linux/amd64 --user 1000:1000 --network none \
            --volume "$root:/work:ro" "$key_image" scripts/build-z3.sh --key) || exit 1
        case $key in
            *[!0-9a-f]*) echo "scripts/build-z3.sh --key gave '$key' in the $kind image" >&2; exit 1 ;;
        esac
        [ "${#key}" -eq 64 ] || { echo "scripts/build-z3.sh --key gave '$key' in the $kind image" >&2; exit 1; }
        echo "${kind}_key=$key"
    done
    exit 0
fi

if [ "$#" -eq 2 ] && [ "$1" = --z3-export ]; then
    kinds=$(z3_kinds "$2")
    [ -n "$kinds" ] || { echo "usage: scripts/hosted-x86-64.sh --z3-export linux|limits-linux|archive" >&2; exit 2; }
    for kind in $kinds; do
        case $kind in
            release) dir=${UNA_HOSTED_Z3_RELEASE:-} ;;
            *) dir=${UNA_HOSTED_Z3_TEST:-} ;;
        esac
        saved=no
        if [ -n "$dir" ]; then
            # The container's user, uid 1000, writes the entry into the runner's directory.
            mkdir -p "$dir" && chmod a+rwx "$dir" && z3_image "$kind" \
                && z3_seed_run "$kind" "$(z3_volume "$2")" "$dir" "" export /opt/z3-cache /kept >&2 \
                && [ -n "$(ls -A "$dir")" ] && saved=yes
        fi
        echo "$kind=$saved"
    done
    exit 0
fi

[ "$#" -eq 2 ] || { echo "usage: scripts/hosted-x86-64.sh z3-library|linux|limits-linux|archive OUT" >&2; exit 2; }
leg=$1 out=$2
case $leg in
    z3-library | linux | limits-linux | archive) ;;
    *) echo "usage: scripts/hosted-x86-64.sh z3-library|linux|limits-linux|archive OUT" >&2; exit 2 ;;
esac
mkdir -p "$out" || exit 2
out=$(CDPATH='' cd -- "$out" && pwd)
log=$out/$leg.log
manifest=$out/$leg.manifest
: > "$log"

say() { echo "$*" | tee -a "$log"; }
digest() { sha256sum "$1" | cut -d ' ' -f 1; }

# The machine, before anything runs: x86-64 Linux, natively, with an x86-64 Docker engine.
machine_fail=""
[ "$(uname -s)" = Linux ] && [ "$(uname -m)" = x86_64 ] || machine_fail="this is $(uname -sm), not x86_64 Linux"
emulation=native
scripts/emulation.sh >> "$log" 2>&1 || { emulation=emulated; machine_fail="scripts/emulation.sh does not find this machine native"; }
engine=$(docker info --format '{{.Architecture}}' 2>/dev/null) || engine=""
[ "$engine" = x86_64 ] || machine_fail="the Docker engine is ${engine:-unknown}, not x86_64"
cpu=$(sed -n 's/^model name[[:space:]]*: //p' /proc/cpuinfo 2>/dev/null | head -n 1)
commit=$(git rev-parse HEAD 2>/dev/null) || commit=""
# The checkout, after the machine (#2430): una would read every loose case as edition 0.1.
if [ -z "$machine_fail" ] && ! found=$(writable_by_others "$root"); then
    printf '%s\n' "$found" | sed 's/^/writable-by-others: /' >> "$log"
    machine_fail="the checkout or a directory above it can be written by others, where una's search for a manifest stops (#2427): $(printf '%s' "$found" | head -n 5 | tr '\n' ' ')"
fi

say "== hosted x86-64 leg $leg on $commit"
say "== runner image ${ImageOS:-unknown} ${ImageVersion:-unknown}, kernel $(uname -srvm)"
say "== processor ${cpu:-unknown}, $(nproc) online, emulation $emulation, Docker engine ${engine:-unknown}"

result=FAIL
extra=""

z3_library() {
    docker build --platform linux/amd64 --build-arg "TOOLCHAIN=$toolchain" \
        --file scripts/local-ci/Dockerfile.release --tag "$image" scripts/local-ci || return 1
    # The lock's package names and toolchain files, those of the aarch64 table (one list for
    # both architectures: the Dockerfile pins the same versions for each).
    packages=$(sed -n '/^\[toolchain\.aarch64-unknown-linux-gnu\]$/,/^\[/s/^"\([^"]*\)" *= *"[^"]*"$/\1/p' supply-chain/z3.lock)
    files=$(sed -n '/^\[toolchain-files\.aarch64-unknown-linux-gnu\]$/,/^\[/s/^"\([^"]*\)" *= *"[0-9a-f]*"$/\1/p' supply-chain/z3.lock)
    [ -n "$packages" ] && [ -n "$files" ] || { echo "supply-chain/z3.lock lists no toolchain"; return 1; }
    # A fresh cache in the container, as uid 1000 (the image's user), two cold builds.
    docker run --rm --platform linux/amd64 --user 1000:1000 --network bridge \
        --volume "$root:/work:ro" --env "PACKAGES=$packages" --env "FILES=$files" \
        "$image" sh -c '
            set -e
            cache=$(mktemp -d)
            scripts/build-z3.sh --reproducible --out "$cache"
            key=$(scripts/build-z3.sh --key)
            echo "library: x86_64-unknown-linux-gnu $(sha256sum "$cache/$key/lib/libz3shell.a" | cut -d " " -f 1)"
            sed -n "1,200p" "$cache/$key/build-record.txt"
            for package in $PACKAGES; do
                echo "package: \"$package\" = \"$(rpm -q --queryformat "%{VERSION}-%{RELEASE}" "$package")\""
            done
            for file in $FILES; do
                path=$(cc -print-file-name="$file")
                echo "file: \"$file\" = \"$(sha256sum "$path" | cut -d " " -f 1)\""
            done
            echo "glibc: $(getconf GNU_LIBC_VERSION)"' || return 1
}

# The volume of the checkout's target directory, named as scripts/local-ci.sh names it.
target_volume() {
    printf 'una-local-ci-target-%s' "$(printf '%s' "$root" | sha256sum | cut -c1-12)"
}

# After a failed test step of the linux leg, each failing test once more, alone, in the same
# container image and volumes, for the log only: it tells a test that fails on this machine from
# one that failed beside the others. The leg stays FAIL whatever these runs give.
rerun_alone() {
    # The names from the `failures:` lists (scripts/time-policy.py failed): under --nocapture a
    # test's FAILED comes on a later line than its name (review 1 of #2827).
    failing=$(python3 -I -B scripts/time-policy.py failed --log "$log" | LC_ALL=C sort -u | head -n 12)
    suites=$(sed -n 's/^error: test failed, to rerun pass `\(.*\)`$/\1/p' "$log" | LC_ALL=C sort -u | head -n 4)
    [ -n "$failing" ] && [ -n "$suites" ] || return 0
    echo "== diagnostic only: the failed tests once more, alone (the leg stays FAIL)"
    printf '%s\n' "$suites" | while read -r suite; do
        for name in $failing; do
            echo "== diagnostic: $suite $name"
            # shellcheck disable=SC2086
            docker run --rm --platform linux/amd64 --user 1000:1000 \
                --volume "$root:/work" --volume "$(target_volume):/work/target" \
                --volume una-local-ci-registry:/opt/cargo/registry \
                --volume una-local-ci-z3:/opt/z3 --env UNA_LOCAL_CI_Z3=/opt/z3 \
                --volume una-local-ci-z3-cache:/opt/z3-cache --env UNA_Z3_CACHE=/opt/z3-cache \
                --env CARGO_PROFILE_DEV_OPT_LEVEL=0 \
                "una-local-ci:$toolchain" sh -c 'UNA_Z3_LIB=$(scripts/z3-library.sh) && export UNA_Z3_LIB && cargo test --locked '"$suite"' -- --exact "$1" --nocapture' sh "$name" \
                2>&1 | grep -v '^ *Compiling\|^ *Finished\|^ *Running' | tail -n 30
        done
    done
}

# A GitHub-hosted runner is a noisy machine for the timing oracles (Owner decision 61, #2827):
# with UNA_TIME_CHANNEL_NOISY=1 a failure of the timing steps made only of tests that
# scripts/time-checks.tsv classes timing-channel is a warning (scripts/time-policy.py noisy-run),
# named in the manifest as timing_channel_warn, and the gate machine's `linux` gate passes on it
# only when its quiet Mac's `timing-channels` gate of the same run passes. Since Owner decision 92
# (2026-12-12) a verdict of an oracle of scripts/time-channel-record.tsv that fails without 2 of 3
# is recorded, not failed (`time-policy: RECORD`, timing_channel_record): the quiet Mac's
# `timing-channels` gate decides it. A functional failure, a crash or a build error still fails.
linux() {
    z3_seed linux || return 1
    UNA_TIME_CHANNEL_NOISY=1 scripts/local-ci.sh --linux || { rerun_alone; return 1; }
}

# The release archive of this commit, as scripts/local-release.sh builds it on the gate machine
# (the release image, the checkout at /work, the target directory at /work/target, the commit's
# time), packed by scripts/release.sh, checked by scripts/check-release.sh natively, and then
# run by scripts/toolchain-free.sh --linux; volumes of its own, from cold. The packed archive's
# digest is printed before the check, so that a failed check still shows which bytes it judged;
# only a leg that passes names the archive in its manifest. The trace of the link of `una`
# (scripts/link-trace.sh, GNU ld's) is kept beside it, for the record (#2353).
archive() {
    docker build --platform linux/amd64 --build-arg "TOOLCHAIN=$toolchain" \
        --file scripts/local-ci/Dockerfile.release --tag "$image" scripts/local-ci || return 1
    version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\([^"]*\)"$/\1/p' Cargo.toml)
    name=una-$version-x86_64-unknown-linux-gnu.tar.gz
    # The container's user, uid 1000, writes the archive into OUT, which is the runner's.
    chmod a+rwx "$out" || return 1
    scripts/container-volumes.sh linux/amd64 "$image" una-hosted-target:/work/target \
        una-hosted-registry:/opt/cargo/registry una-hosted-z3-cache:/opt/z3-cache || return 1
    z3_seed archive || return 1
    docker run --rm --platform linux/amd64 --user 1000:1000 \
        --volume "$root:/work" \
        --volume una-hosted-target:/work/target \
        --env "SOURCE_DATE_EPOCH=$(git log -1 --format=%ct HEAD)" \
        --volume una-hosted-registry:/opt/cargo/registry \
        --volume una-hosted-z3-cache:/opt/z3-cache --env UNA_Z3_CACHE=/opt/z3-cache \
        --volume "$out:/out" \
        "$image" sh -c "set -e
            scripts/z3-library.sh > /dev/null
            scripts/release.sh x86_64-unknown-linux-gnu
            cp target/release-archives/$name target/release-archives/$name.sha256 /out/
            cp target/release-remapped/una.link-trace /out/una.link-trace
            chmod 644 /out/$name /out/$name.sha256 /out/una.link-trace
            echo \"packed: \$(cat target/release-archives/$name.sha256)\"
            scripts/check-release.sh x86_64-unknown-linux-gnu" || return 1
    (cd "$out" && sha256sum --check "$name.sha256") || return 1
    unpacked=$(mktemp -d)
    tar -xzf "$out/$name" -C "$unpacked" || return 1
    scripts/toolchain-free.sh "$unpacked/una-$version-x86_64-unknown-linux-gnu/una" examples/events --linux \
        || return 1
}

limits_linux() {
    z3_seed limits-linux || return 1
    scripts/local-ci.sh --linux --limits || return 1
}

if [ -n "$machine_fail" ]; then
    say "hosted x86-64: FAIL ($machine_fail)"
else
    case $leg in
        z3-library) step=z3_library ;;
        linux) step=linux ;;
        limits-linux) step=limits_linux ;;
        archive) step=archive ;;
    esac
    # The leg's output goes to the log and to the job's own output as it comes.
    rm -f "$out/status"
    { "$step" 2>&1; echo "$?" > "$out/status"; } | tee -a "$log"
    if [ "$(cat "$out/status" 2>/dev/null)" = 0 ]; then
        result=PASS
    fi
    # What the leg made, read here: the step ran in the pipeline's subshell.
    # The timing-channel tests that failed on this noisy runner (#2827), each `PATH::TEST`, from
    # the exact lines of scripts/time-policy.py, for the gate machine's confirmation.
    # Each such test ran twice more alone on this runner (Owner decision 67): its three outcomes,
    # `PATH::TEST=failed,R2,R3`, are recorded whatever the leg's result; a warning is only one
    # that passed both, 2 of 3.
    if [ "$leg" = linux ]; then
        runs=$(sed -n 's/^time-policy: RUNS timing-channel \(crates\/[A-Za-z0-9_./-]*::[A-Za-z0-9_]*=failed,[a-z]*,[a-z]*\) (#2827)$/\1/p' "$log" \
            | LC_ALL=C sort -u | tr '\n' ' ')
        warned=""
        if [ "$result" = PASS ]; then
            warned=$(sed -n 's/^time-policy: WARN timing-channel \(crates\/[A-Za-z0-9_./-]*::[A-Za-z0-9_]*\) (noisy runner: failed, then passed 2 runs alone, 2 of 3 on x86-64, #2827)$/\1/p' "$log" \
                | LC_ALL=C sort -u | tr '\n' ' ')
        fi
        # Owner decision 92: the verdicts recorded, not failed, on this hosted runner, whatever
        # the leg's result, for the nightly record.
        recorded=$(sed -n 's/^time-policy: RECORD timing-channel \(crates\/[A-Za-z0-9_./-]*::[A-Za-z0-9_]*=failed,[a-z]*,[a-z]*\) (hosted runner: the quiet Mac decides, Owner decision 92)$/\1/p' "$log" \
            | LC_ALL=C sort -u | tr '\n' ' ')
        extra="timing_channel_warn=${warned% }
timing_channel_runs=${runs% }
timing_channel_record=${recorded% }"
    fi
    # Where the leg's Z3 libraries came from (#2777), from the step's line: KIND:cache or
    # KIND:built for each, as a timing comparison needs to know.
    if [ "$leg" != z3-library ]; then
        seeded=$(sed -n 's/^== z3_seed \([a-z]*:[a-z]*\( [a-z]*:[a-z]*\)*\) (#2777)$/\1/p' "$log" | head -n 1)
        extra="${extra:+$extra
}z3_seed=$seeded"
    fi
    if [ "$result" = PASS ] && [ "$leg" = z3-library ]; then
        library=$(sed -n 's/^library: x86_64-unknown-linux-gnu \([0-9a-f]\{64\}\)$/\1/p' "$log" | head -n 1)
        [ -n "$library" ] && extra="library_sha256=$library" || result=FAIL
    fi
    if [ "$result" = PASS ] && [ "$leg" = archive ]; then
        version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\([^"]*\)"$/\1/p' Cargo.toml)
        name=una-$version-x86_64-unknown-linux-gnu.tar.gz
        # The archive, and the trace of the link of its `una`, both readable by the runner (#2363).
        if [ -f "$out/$name" ] && [ -r "$out/$name" ] && [ -r "$out/una.link-trace" ]; then
            extra="${extra:+$extra
}archive=$name
archive_sha256=$(digest "$out/$name")"
        else
            result=FAIL
        fi
    fi
    # The checkout again, after the leg (review 1 of #2443, L4): nothing the leg did may leave
    # it writable by others.
    if ! found=$(writable_by_others "$root"); then
        printf '%s\n' "$found" | sed 's/^/writable-by-others: /' >> "$log"
        say "hosted x86-64: after the leg, the checkout or a directory above it can be written by others"
        result=FAIL
    fi
    rm -f "$out/status"
    say "hosted x86-64: $result ($leg on $commit)"
fi

{
    echo "leg=$leg"
    echo "commit=$commit"
    echo "result=$result"
    echo "image=${ImageOS:-unknown} ${ImageVersion:-unknown}"
    echo "kernel=$(uname -srvm)"
    echo "cpu=${cpu:-unknown}"
    echo "cpus=$(nproc)"
    echo "emulation=$emulation"
    echo "docker_architecture=${engine:-unknown}"
    echo "run=${GITHUB_SERVER_URL:-}/${GITHUB_REPOSITORY:-}/actions/runs/${GITHUB_RUN_ID:-} attempt ${GITHUB_RUN_ATTEMPT:-}"
    echo "log_sha256=$(digest "$log")"
    [ -n "$extra" ] && printf '%s\n' "$extra"
} > "$manifest"
# Every file's digest, or the leg fails (#2363): a file that sha256sum cannot read would be left
# out of SHA256SUMS, and its status is checked, not the pipeline's last command's.
rm -f "$out/sums.status"
(cd "$out" && find . -maxdepth 1 -type f ! -name SHA256SUMS ! -name sums.status ! -name '*.tar.gz' ! -name '*.tar.gz.sha256' \
    | sed 's|^\./||' | LC_ALL=C sort | { xargs sha256sum > SHA256SUMS; echo "$?" > sums.status; })
sums=$(cat "$out/sums.status" 2>/dev/null)
rm -f "$out/sums.status"
cat "$manifest"
if [ "$sums" != 0 ]; then
    echo "hosted x86-64: FAIL (the digests of $out: sha256sum exited ${sums:-without a status})"
    exit 1
fi
[ "$result" = PASS ]
