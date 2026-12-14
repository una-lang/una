#!/bin/sh
# The class F gates on GitHub-hosted runners (#2692, epic #2684, process v6, Owner decision 1 of
# 2026-12-05): the gates of scripts/release-gates.sh that judge function, not time, run here on a
# hosted runner, one leg per job of .github/workflows/class-f.yml, each writing its evidence in the
# form scripts/hosted-x86-64.sh writes it and scripts/hosted-evidence.sh reads it. The Mac's copy
# of each gate stays in the night set until a week of the two agree on the same commits (the
# card's follow-up); nothing here replaces a gate yet.
#
# Legs, each on its one machine (the leg refuses any other, and an emulated one):
#   determinism         Linux x86_64: the conformance suite twice and `una --json check` of every
#                       case and example twice with the release `una`, compared, as the gate
#                       `determinism` runs them
#   docs                Linux x86_64: scripts/doc-links.py, its self-test, and the docs bundle of
#                       scripts/site-bundle.sh with the release `una`, as the gate `docs` runs
#                       them in a run without the release gate; the neutrality pattern is the
#                       Mac's alone (a hosted job holds no secret), so the bundle's neutrality is
#                       `unchecked` here and stays the Mac's check
#   formal              Linux x86_64: scripts/formal.sh, then docs/reviews/formal-m2-replay/check.sh
#   owner-replay        Linux x86_64: scripts/owner-replay-gate.sh 3600
#   hunt                macOS arm64: the hunt's fixed run under sandbox-exec, as the gate `hunt`
#                       runs it, with `--budget record`: its judgments are class F, its whole-run
#                       time budget is class Q and stays the quiet Mac's (scripts/security-hunt)
#   limits-linux-arm64  Linux aarch64: scripts/local-ci.sh --linux-arm64 --limits, natively
#   archive-linux-arm64 Linux aarch64: the archive of aarch64-unknown-linux-gnu as
#                       scripts/local-release.sh builds it (the release image, the commit's
#                       time), checked by scripts/check-release.sh and run by
#                       scripts/toolchain-free.sh --linux-arm64; a second builder of the Mac's archive
#   archive-macos       macOS arm64: the archive of aarch64-apple-darwin, natively, when the
#                       runner's toolchain gives the Z3 library that supply-chain/z3.lock records;
#                       otherwise the mismatch is recorded (result MISMATCH) and no archive made
# The x86-64 legs `limits-linux` and `archive` are .github/workflows/linux-x86-64.yml's
# (scripts/hosted-x86-64.sh), and `native` is in the hosted test run of
# .github/workflows/validate.yml (crates/una-cli/tests/native.rs, its `interpreter::` tests):
# neither is run twice.
#
# The Z3 library: the Linux legs that build `una` on the runner take the library of
# supply-chain/z3.lock, built in the release image (scripts/local-ci/Dockerfile.release), from
# UNA_HOSTED_Z3_DIR when a library there has the lock's digest (the workflow restores the cache of
# validate.yml there), else built here; the macOS legs build it with scripts/z3-library.sh and
# record whether its digest is the lock's.
#
# Output, in OUT: LEG.log, LEG.manifest, for an archive leg the archive and its .sha256 file (and
# for archive-linux-arm64 una.link-trace, the trace of the link of its `una`, #2363), for
# `hunt` hunt-summary.json, and SHA256SUMS over every file but the archives. The manifest is lines
# `key=value`: leg, commit, result (PASS, FAIL, or for archive-macos MISMATCH), image, kernel, cpu,
# cpus, emulation, docker_architecture, run, log_sha256, z3_library_sha256 and z3_library_is_lock
# where a leg builds `una`, and per archive leg archive, archive_sha256 and target (for MISMATCH:
# lock_library_sha256 and cxx instead). The log ends `hosted class F: RESULT (LEG on COMMIT)`.
#
# Usage: scripts/hosted-class-f.sh LEG OUT
set -u

nl='
'
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd && echo x) || exit 2
root=${root%"$nl"x}
cd "$root" || exit 2

LEGS="determinism docs formal owner-replay hunt limits-linux-arm64 archive-linux-arm64 archive-macos"
usage() {
    echo "usage: scripts/hosted-class-f.sh $(echo "$LEGS" | tr ' ' '|') OUT" >&2
    exit 2
}
[ "$#" -eq 2 ] || usage
leg=$1 out=$2
case " $LEGS " in *" $leg "*) ;; *) usage ;; esac
# The machine of each leg: `uname -s` and `uname -m`.
case $leg in
    hunt | archive-macos) want_os=Darwin want_arch=arm64 ;;
    limits-linux-arm64 | archive-linux-arm64) want_os=Linux want_arch=aarch64 ;;
    *) want_os=Linux want_arch=x86_64 ;;
esac
mkdir -p "$out" || exit 2
out=$(CDPATH='' cd -- "$out" && pwd)
log=$out/$leg.log
manifest=$out/$leg.manifest
: > "$log"

say() { echo "$*" | tee -a "$log"; }
digest() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d ' ' -f 1
    else shasum -a 256 "$1" | cut -d ' ' -f 1; fi
}
lock_digest() { # TRIPLE: the [library] digest of supply-chain/z3.lock
    sed -n '/^\[library\]$/,/^\[/s/^"'"$1"'" *= *"\([0-9a-f]\{64\}\)"$/\1/p' supply-chain/z3.lock
}

# The machine, before anything runs.
machine_fail=""
[ "$(uname -s)" = "$want_os" ] && [ "$(uname -m)" = "$want_arch" ] \
    || machine_fail="this is $(uname -sm), not $want_os $want_arch"
emulation=native
scripts/emulation.sh >> "$log" 2>&1 || { emulation=emulated; machine_fail="scripts/emulation.sh does not find this machine native"; }
engine=$(docker info --format '{{.Architecture}}' 2>/dev/null) || engine=""
case $leg in
    limits-linux-arm64 | archive-linux-arm64)
        [ "$engine" = aarch64 ] || machine_fail="the Docker engine is ${engine:-unknown}, not aarch64" ;;
esac
if [ "$(uname -s)" = Linux ]; then
    cpu=$(sed -n 's/^model name[[:space:]]*: //p' /proc/cpuinfo 2>/dev/null | head -n 1)
    [ -n "$cpu" ] || cpu=$(lscpu 2>/dev/null | sed -n 's/^Model name:[[:space:]]*//p' | head -n 1)
    cpus=$(nproc)
else
    cpu=$(sysctl -n machdep.cpu.brand_string 2>/dev/null)
    cpus=$(sysctl -n hw.ncpu 2>/dev/null)
fi
commit=$(git rev-parse HEAD 2>/dev/null) || commit=""
# The checkout (#2430): una's search for a manifest stops at an entry that others can write, so
# such a checkout reads every loose case as edition 0.1 (#2427). The check is
# scripts/hosted-x86-64.sh's own.
checkout_writable() {
    found=$(scripts/hosted-x86-64.sh --writable-by-others "$root" 2>&1) && return 1
    printf '%s\n' "$found" >> "$log"
    return 0
}
if [ -z "$machine_fail" ] && checkout_writable; then
    machine_fail="the checkout or a directory above it can be written by others, where una's search for a manifest stops (#2427)"
fi

say "== hosted class F leg $leg on $commit"
say "== runner image ${ImageOS:-unknown} ${ImageVersion:-unknown}, kernel $(uname -srvm)"
say "== processor ${cpu:-unknown}, ${cpus:-unknown} online, emulation $emulation, Docker engine ${engine:-none}"

toolchain=$(sed -n 's/^channel *= *"\([^"]*\)"$/\1/p' rust-toolchain.toml)
version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\([^"]*\)"$/\1/p' Cargo.toml)
# The development profile unoptimized, as the release gates build it.
CARGO_PROFILE_DEV_OPT_LEVEL=0
export CARGO_PROFILE_DEV_OPT_LEVEL
z3_sha="" z3_lock=""
extra=""

# UNA_Z3_LIB for a leg that builds `una` on the runner. On Linux the lock's library from the
# release image, never another; on macOS scripts/z3-library.sh, its digest recorded.
z3_library() {
    case $want_os in
        Linux)
            triple=$want_arch-unknown-linux-gnu
            want=$(lock_digest "$triple")
            [ -n "$want" ] || { echo "supply-chain/z3.lock has no [library] digest for $triple"; return 1; }
            dir=${UNA_HOSTED_Z3_DIR:-$HOME/.cache/una/hosted-z3}
            lib=$dir/libz3shell.a
            if [ -f "$lib" ] && [ "$(digest "$lib")" = "$want" ]; then
                echo "== the lock's Z3 library from $dir"
            else
                echo "== building the Z3 library of the lock in the release image"
                rm -rf "${dir:?}"
                build=$(mktemp -d) && mkdir -p "$dir" || return 1
                chmod 777 "$build"
                docker build --platform "linux/$(docker_platform)" --build-arg "TOOLCHAIN=$toolchain" \
                    --file scripts/local-ci/Dockerfile.release --tag una-hosted-release scripts/local-ci || return 1
                docker run --rm --platform "linux/$(docker_platform)" --user 1000:1000 \
                    --volume "$root:/work:ro" --volume "$build:/out" --workdir /work \
                    una-hosted-release scripts/build-z3.sh --out /out || return 1
                built=$(find "$build" -path '*/lib/libz3shell.a' -type f | head -n 1)
                [ -n "$built" ] || { echo "the Z3 build wrote no library"; return 1; }
                cp "$built" "$lib" || return 1
            fi
            z3_sha=$(digest "$lib")
            [ "$z3_sha" = "$want" ] || { echo "the Z3 library is $z3_sha, not the lock's $want"; return 1; }
            z3_lock=yes
            echo "== the Z3 library $z3_sha (the lock's: yes; built in the release image)"
            ;;
        Darwin)
            lib=$(scripts/z3-library.sh) || return 1
            z3_sha=$(digest "$lib")
            if [ "$z3_sha" = "$(lock_digest aarch64-apple-darwin)" ]; then z3_lock=yes; else z3_lock=no; fi
            echo "== the Z3 library $z3_sha (the lock's: $z3_lock; $(c++ --version | head -n 1))"
            ;;
    esac
    UNA_Z3_LIB=$lib
    export UNA_Z3_LIB
}
docker_platform() { [ "$want_arch" = x86_64 ] && echo amd64 || echo arm64; }

# The release `una`, as the build gate makes the product (#2254).
product() {
    cargo build --release --locked -p una-cli -p una-rt || return 1
    UNA_PRODUCT=$root/target/release/una
    export UNA_PRODUCT
    echo "== the product: $UNA_PRODUCT, sha256 $(digest "$UNA_PRODUCT")"
}

# The gate `determinism` of scripts/release-gates.sh (gate_determinism), the same commands.
determinism() {
    z3_library && product || return 1
    bash -c '
        set -e
        suite() {
            log=$(mktemp)
            if ! cargo test --quiet -p una-cli --test conformance -- --nocapture > "$log" 2>&1; then
                cat "$log" >&2
                echo "the conformance suite failed" >&2
                exit 1
            fi
            grep -o "conformance: [0-9]* cases" "$log"
            { grep -o "  pending M[0-9]*  .*" "$log" || true; } | LC_ALL=C sort
            grep "^test result: " "$log" | sed -E "s/; finished in .*//"
            rm -f "$log"
        }
        first=$(suite)
        second=$(suite)
        echo "conformance, run 1:"; echo "$first"
        echo "conformance, run 2:"; echo "$second"
        [ -n "$first" ]
        [ "$first" = "$second" ]
        hashes() {
            {
                find tests/conformance -name una.toml -exec dirname {} \;
                find examples -mindepth 2 -maxdepth 2 \( -name una.toml -o -name ita.una \) -exec dirname {} \;
                find tests/conformance -mindepth 2 -maxdepth 2 -type f -name "*.una"
            } | LC_ALL=C sort | while read -r target; do
                printf "%s %s\n" "$("$UNA_PRODUCT" --json check "$target" | sha256sum | cut -c1-16)" "$target"
            done
        }
        scratch=$(mktemp -d)
        hashes > "$scratch/check-1.txt"
        hashes > "$scratch/check-2.txt"
        echo "outputs compared: $(wc -l < "$scratch/check-1.txt")"
        diff "$scratch/check-1.txt" "$scratch/check-2.txt"
        test -z "$(git status --porcelain --untracked-files=no)"'
}

# The gate `docs` (gate_docs) in a run without the release gate: the bundle with the product.
docs() {
    z3_library && product || return 1
    bundle=$(mktemp -d)
    scripts/doc-links.py --self-test && scripts/doc-links.py \
        && UNA_BIN=$UNA_PRODUCT scripts/site-bundle.sh "$bundle/site-bundle" || return 1
    echo "== the docs bundle's neutrality is unchecked here: the pattern is the gate machine's (#2692)"
}

# The gate `formal` (gate_formal).
formal() {
    scripts/formal.sh && docs/reviews/formal-m2-replay/check.sh
}

# The gate `owner-replay` (gate_owner-replay).
owner_replay() {
    z3_library || return 1
    scripts/owner-replay-gate.sh 3600
}

# The gate `hunt` (gate_hunt), its budget recorded, not judged: the judgments of the fixed run.
hunt() {
    z3_library && product || return 1
    z3=$HOME/.cache/una/hosted-z3-standalone
    evidence=$(mktemp -d)/hunt
    if [ ! -x "$z3/bin/z3" ]; then scripts/install-z3.sh "$z3" || return 1; fi
    # The pinned standalone z3 first on PATH, as the gate machine's run has it.
    PATH="$z3/bin:$PATH"
    export PATH
    scripts/check-solver.sh || return 1
    # scripts/lean-env.sh reads `root`, and is sourced in a subshell of its own.
    (
        . scripts/lean-env.sh || exit 1
        (cd formal && lake build una-core-check) || exit 1
        core_check=$root/formal/.lake/build/bin/una-core-check
        [ -x "$core_check" ] || { echo "no una-core-check at $core_check"; exit 1; }
        cd scripts/security-hunt && PYTHONDONTWRITEBYTECODE=1 python3 -B -m hunt gate \
            --una "$UNA_PRODUCT" --out "$evidence" --tip "$commit" --core-check "$core_check" \
            --z3 "$z3/bin/z3" --budget record
    )
    status=$?
    [ -f "$evidence/summary.json" ] && cp "$evidence/summary.json" "$out/hunt-summary.json"
    return "$status"
}

limits_linux_arm64() {
    scripts/local-ci.sh --linux-arm64 --limits
}

# The archive of aarch64-unknown-linux-gnu, as scripts/hosted-x86-64.sh's `archive` builds
# x86_64's: the release image, volumes of its own from cold, the commit's time.
archive_linux_arm64() {
    target=aarch64-unknown-linux-gnu
    image="una-local-ci-release:$toolchain-arm64"
    docker build --platform linux/arm64 --build-arg "TOOLCHAIN=$toolchain" \
        --file scripts/local-ci/Dockerfile.release --tag "$image" scripts/local-ci || return 1
    name=una-$version-$target.tar.gz
    chmod a+rwx "$out" || return 1
    scripts/container-volumes.sh linux/arm64 "$image" una-hosted-target:/work/target \
        una-hosted-registry:/opt/cargo/registry una-hosted-z3-cache:/opt/z3-cache || return 1
    docker run --rm --platform linux/arm64 --user 1000:1000 \
        --volume "$root:/work" \
        --volume una-hosted-target:/work/target \
        --env "SOURCE_DATE_EPOCH=$(git log -1 --format=%ct HEAD)" \
        --volume una-hosted-registry:/opt/cargo/registry \
        --volume una-hosted-z3-cache:/opt/z3-cache --env UNA_Z3_CACHE=/opt/z3-cache \
        --volume "$out:/out" \
        "$image" sh -c "set -e
            scripts/z3-library.sh > /dev/null
            scripts/release.sh $target
            cp target/release-archives/$name target/release-archives/$name.sha256 /out/
            cp target/release-remapped/una.link-trace /out/una.link-trace
            chmod 644 /out/$name /out/$name.sha256 /out/una.link-trace
            echo \"packed: \$(cat target/release-archives/$name.sha256)\"
            scripts/check-release.sh $target" || return 1
    (cd "$out" && sha256sum --check "$name.sha256") || return 1
    unpacked=$(mktemp -d)
    tar -xzf "$out/$name" -C "$unpacked" || return 1
    scripts/toolchain-free.sh "$unpacked/una-$version-$target/una" examples/events --linux-arm64 || return 1
}

# The archive of aarch64-apple-darwin, natively, as scripts/local-release.sh's mac_archive builds
# it; only with the lock's Z3 library, since scripts/release.sh embeds no other. Another library
# is a toolchain mismatch, recorded (exit 3), not a failure of the archive.
archive_macos() {
    target=aarch64-apple-darwin
    z3_library || return 1
    if [ "$z3_lock" != yes ]; then
        echo "== MISMATCH: this runner's toolchain gives the Z3 library $z3_sha, not the lock's $(lock_digest $target); no archive is built (#2692)"
        return 3
    fi
    name=una-$version-$target.tar.gz
    SOURCE_DATE_EPOCH=$(git log -1 --format=%ct HEAD)
    export SOURCE_DATE_EPOCH
    scripts/release.sh "$target" && scripts/check-release.sh "$target" || return 1
    cp "target/release-archives/$name" "target/release-archives/$name.sha256" "$out/" || return 1
    (cd "$out" && shasum -a 256 -c "$name.sha256") || return 1
}

result=FAIL
if [ -n "$machine_fail" ]; then
    say "hosted class F: FAIL ($machine_fail)"
else
    step=$(echo "$leg" | tr '-' '_')
    rm -f "$out/status"
    { "$step" 2>&1; echo "$?" > "$out/status"; } | tee -a "$log"
    status=$(cat "$out/status" 2>/dev/null)
    rm -f "$out/status"
    # The step ran in the pipeline's subshell: what it set is read back from the log.
    z3_sha=$(sed -n 's/^== the Z3 library \([0-9a-f]\{64\}\) (the lock.*/\1/p' "$log" | head -n 1)
    case $status in
        0) result=PASS ;;
        3) [ "$leg" = archive-macos ] && result=MISMATCH ;;
    esac
    case $leg in
        archive-linux-arm64 | archive-macos)
            target=$( [ "$leg" = archive-macos ] && echo aarch64-apple-darwin || echo aarch64-unknown-linux-gnu)
            name=una-$version-$target.tar.gz
            if [ "$result" = PASS ]; then
                if [ -f "$out/$name" ] && [ -r "$out/$name" ]; then
                    extra="target=$target
archive=$name
archive_sha256=$(digest "$out/$name")"
                else
                    result=FAIL
                fi
            elif [ "$result" = MISMATCH ]; then
                extra="target=$target
lock_library_sha256=$(lock_digest "$target")
cxx=$(c++ --version 2>/dev/null | head -n 1)"
            fi
            ;;
    esac
    if [ -n "$z3_sha" ]; then
        lock=no
        for triple in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu aarch64-apple-darwin; do
            [ "$z3_sha" = "$(lock_digest "$triple")" ] && lock=yes
        done
        extra="${extra:+$extra$nl}z3_library_sha256=$z3_sha
z3_library_is_lock=$lock"
    fi
    if checkout_writable; then
        say "hosted class F: after the leg, the checkout or a directory above it can be written by others"
        result=FAIL
    fi
    say "hosted class F: $result ($leg on $commit)"
fi

{
    echo "leg=$leg"
    echo "commit=$commit"
    echo "result=$result"
    echo "image=${ImageOS:-unknown} ${ImageVersion:-unknown}"
    echo "kernel=$(uname -srvm)"
    echo "cpu=${cpu:-unknown}"
    echo "cpus=${cpus:-unknown}"
    echo "emulation=$emulation"
    echo "docker_architecture=${engine:-none}"
    echo "run=${GITHUB_SERVER_URL:-}/${GITHUB_REPOSITORY:-}/actions/runs/${GITHUB_RUN_ID:-} attempt ${GITHUB_RUN_ATTEMPT:-}"
    echo "log_sha256=$(digest "$log")"
    [ -n "$extra" ] && printf '%s\n' "$extra"
} > "$manifest"
rm -f "$out/sums.status"
(cd "$out" && find . -maxdepth 1 -type f ! -name SHA256SUMS ! -name sums.status ! -name '*.tar.gz' ! -name '*.tar.gz.sha256' \
    | sed 's|^\./||' | LC_ALL=C sort | { xargs shasum -a 256 > SHA256SUMS; echo "$?" > sums.status; })
sums=$(cat "$out/sums.status" 2>/dev/null)
rm -f "$out/sums.status"
cat "$manifest"
if [ "$sums" != 0 ]; then
    echo "hosted class F: FAIL (the digests of $out: shasum exited ${sums:-without a status})"
    exit 1
fi
# A recorded mismatch of the macOS toolchain is the record the card asks for, not a failure.
[ "$result" = PASS ] || [ "$result" = MISMATCH ]
