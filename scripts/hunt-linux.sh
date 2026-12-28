#!/bin/sh
# The security hunt's gate on Linux (#793, docs/release-gates.md "The hunt gate"): the same
# fixed run as `python3 -m hunt gate` on macOS, in the image of scripts/local-ci.sh, where the
# container is the sandbox of the gate as a whole and Landlock confines each of its runs
# (scripts/security-hunt/hunt/landlock.py).
#
# Two containers, one after the other:
# 1. The build, as scripts/local-ci.sh runs its own: the release `una`, with the Z3 library of
#    supply-chain/z3.lock built in (UNA_Z3_LIB, from the cache volume), the pinned Z3 and Lean in
#    their volumes, the native runtime that `una build` links (`libuna_rt.a`, next to `una`), the
#    re-check's executable (`lake build una-core-check`), and a debug test build of `una`
#    (`--features test-hooks`, target/debug/una), the one whose scripted engine serves, for the
#    gate's server stage alone (#2884); every other run of the gate uses the release `una`.
# 2. The gate, hardened: no network (`--network none`, loopback only), a read-only root with a
#    `tmpfs` for /tmp, the checkout and the tools mounted read-only, OUT the only writable mount,
#    the caller's user (never root), no capability (`--cap-drop ALL`), no-new-privileges, an init
#    process that reaps orphans (`--init`), limits
#    on processes and memory (`PIDS_LIMIT`, `MEMORY`) and on time (`TIMEOUT` seconds), and a
#    clean environment (`env -i`) with the marker that the gate's sandbox checks, among the
#    container's own conditions, before any run (`sandbox.container_problems`).
#
# OUT must be missing or empty; the gate writes its evidence there, summary.json included. The
# gate itself writes into a fresh named volume, a native Linux file system in the Docker VM, and
# the evidence is copied to OUT once it ends, passed or failed (#2576): Landlock does not confine
# runs reliably on a directory the host shares into the VM (Docker Desktop's `fakeowner` mount,
# where it denied every run the reads and writes of its own directory and the execution of a
# tool kept there), and the runs' own directories lie under the gate's output. For the same
# reason the re-check is copied into the target volume beside `una`, and every tool a run
# executes lies in a volume. The gate checks that a confined run can use its own directory and
# read its tools before any run (`sandbox.own_dir_problem`). The evidence is checked afterwards for
# this checkout's path and the caller's home, which fail the gate: no personal path is published
# with it. A FIFO, socket or device in the evidence fails the gate too, before the scan reads it
# (scripts/hunt-evidence-scan.sh, #2580).
# Docker is reached through the caller's environment (DOCKER_CONTEXT=desktop-linux on a Mac).
#
# Usage: scripts/hunt-linux.sh --linux-arm64|--linux OUT TIP
set -eu

usage() {
    echo "usage: scripts/hunt-linux.sh --linux-arm64|--linux OUT TIP" >&2
    exit 2
}
fail() {
    echo "hunt (Linux): FAIL ($1)" >&2
    exit 1
}

case ${1:-} in
    --linux-arm64) arch=arm64 suffix=-arm64 ;;
    --linux) arch=amd64 suffix="" ;;
    *) usage ;;
esac
[ "$#" -eq 3 ] || usage
out=$2
tip=$3
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
# The gate container's limits: the full gate takes about 4 minutes on macOS.
PIDS_LIMIT=1024
MEMORY=6g
TIMEOUT=1800

command -v docker >/dev/null 2>&1 || fail "docker not found"
if [ -e "$out" ] && [ -n "$(ls -A "$out")" ]; then
    fail "$out is not empty; the gate writes a fresh directory"
fi
mkdir -p "$out"
out=$(CDPATH='' cd -- "$out" && pwd)

toolchain=$(sed -n 's/^channel *= *"\([^"]*\)"$/\1/p' rust-toolchain.toml)
image="una-local-ci:$toolchain$suffix"
echo "== building the image $image (linux/$arch)"
docker build --platform "linux/$arch" --build-arg "TOOLCHAIN=$toolchain" \
    --tag "$image" scripts/local-ci || fail "the container image did not build"
memory=$(docker info --format '{{.MemTotal}}' 2>/dev/null)
cpus=$(docker info --format '{{.NCPU}}' 2>/dev/null)
jobs=$(scripts/container-jobs.sh "$memory" "$cpus" "${CARGO_BUILD_JOBS:-}" | sed -n 1p) \
    || fail "the container's job count"
# The volumes of scripts/local-ci.sh for this checkout and architecture, so that the two share
# their builds.
checkout=$(printf '%s' "$root" | (shasum -a 256 2>/dev/null || sha256sum) | cut -c1-12)
volume="una-local-ci-target-$checkout$suffix"
# The gate's output while it runs (#2576), made fresh for this run and removed when it ends.
outvol="una-hunt-out-$checkout$suffix-$$"

# The image runs as an unprivileged user, uid 1000 (#1394); the volumes are handed to it first.
scripts/container-volumes.sh "linux/$arch" "$image" "$volume:/work/target" \
    una-local-ci-registry:/opt/cargo/registry "una-local-ci-z3$suffix:/opt/z3" \
    "una-local-ci-z3-cache$suffix:/opt/z3-cache" \
    "una-local-ci-lean$suffix:/opt/lean" || fail "handing the container's volumes to its user"
# The Z3 library built into una (ADR 0124 rules 1 and 19, #1902): the build container takes it
# as scripts/local-ci.sh does, from the cache volume of this architecture through
# scripts/z3-library.sh, which builds it once on a cold volume (from the local copy that
# UNA_Z3_SOURCE names on the host, mounted read-only, else from the lock's mirror), and every
# cargo step gets it by UNA_Z3_LIB. When no library can be had, the build fails: a una without
# the solver would fail every check of the gate with U5003. The standalone z3 in /opt/z3 serves
# the gate's residual rows (`--z3`), as on macOS.
z3_source=$(scripts/z3-source.sh) || fail "the Z3 source that UNA_Z3_SOURCE names"
set --
if [ -n "$z3_source" ]; then
    set -- --volume "$z3_source:/z3-src/z3-source.tar.gz:ro" \
        --env UNA_Z3_SOURCE=/z3-src/z3-source.tar.gz
fi
echo "== building the release una and the re-check in $image, with the target directory in $volume"
docker run --rm --platform "linux/$arch" \
    --volume "$root:/work" \
    --volume "$volume:/work/target" \
    --volume una-local-ci-registry:/opt/cargo/registry \
    --volume "una-local-ci-z3$suffix:/opt/z3" \
    --volume "una-local-ci-z3-cache$suffix:/opt/z3-cache" \
    --env UNA_Z3_CACHE=/opt/z3-cache \
    "$@" \
    --volume "una-local-ci-lean$suffix:/opt/lean" \
    --env UNA_FORMAL_LEAN=/opt/lean \
    --env "CARGO_BUILD_JOBS=$jobs" \
    "$image" sh -c '
        set -e
        [ -x /opt/z3/bin/z3 ] || scripts/install-z3.sh /opt/z3
        PATH=/opt/z3/bin:$PATH scripts/check-solver.sh
        UNA_Z3_LIB=$(scripts/z3-library.sh) || exit 1
        export UNA_Z3_LIB
        cargo build --locked --release -p una-cli -p una-rt
        # The release build without test features (#2254): a test build of this volume relinks
        # it with the test features, and the build above relinks it without them; refuse it
        # otherwise. A read error of grep (status 2) fails too, never passes as clean (#2256).
        status=0
        LC_ALL=C grep -a -q -E "UNA_(CLI|HASH|HTTP)_TEST_HOOKS_MARKER|UNA_TEST_[A-Z0-9_]+" target/release/una || status=$?
        case $status in
            1) ;;
            0) echo "target/release/una was built with test features (#2254)" >&2; exit 1 ;;
            *) echo "target/release/una could not be read for the test features (grep status $status, #2256)" >&2; exit 1 ;;
        esac
        # The server stage'"'"'s test build (#2884), refused unless it holds the test build'"'"'s marker.
        cargo build --locked -p una-cli --features test-hooks
        LC_ALL=C grep -a -q UNA_CLI_TEST_HOOKS_MARKER target/debug/una \
            || { echo "target/debug/una is not a test build of una-cli (#2884)" >&2; exit 1; }
        root=/work
        . scripts/lean-env.sh
        (cd formal && lake build una-core-check)
        [ -x formal/.lake/build/bin/una-core-check ]
        # The re-check, beside the release una in the target volume (#2576).
        mkdir -p target/hunt
        cp formal/.lake/build/bin/una-core-check target/hunt/una-core-check.new
        mv -f target/hunt/una-core-check.new target/hunt/una-core-check' \
    || fail "the build of the release una or of the re-check"

echo "== making the gate's output volume $outvol"
trap 'docker volume rm -f "$outvol" >/dev/null 2>&1 || true' EXIT
docker volume create "$outvol" >/dev/null || fail "the gate's output volume $outvol"
# Its root is made for the gate's user, as the bind mount of OUT was; nothing else is in it.
docker run --rm --platform "linux/$arch" --network none --user 0:0 \
    --volume "$outvol:/out" --entrypoint /bin/sh "$image" \
    -c 'chown "$1" /out && chmod 0700 /out' sh "$(id -u):$(id -g)" \
    || fail "handing the gate's output volume to user $(id -u)"
echo "== running the hunt gate in $image, hardened (no network, read-only, user $(id -u))"
status=0
docker run --rm --platform "linux/$arch" \
    --init \
    --network none \
    --read-only \
    --tmpfs /tmp:rw,nosuid,nodev,noexec,size=64m \
    --cap-drop ALL \
    --security-opt no-new-privileges \
    --pids-limit "$PIDS_LIMIT" \
    --memory "$MEMORY" \
    --user "$(id -u):$(id -g)" \
    --volume "$root:/work:ro" \
    --volume "$volume:/work/target:ro" \
    --volume "una-local-ci-z3$suffix:/opt/z3:ro" \
    --volume "una-local-ci-lean$suffix:/opt/lean:ro" \
    --volume "$outvol:/out" \
    --workdir /work/scripts/security-hunt \
    "$image" timeout -k 30 "$TIMEOUT" env -i PATH=/usr/bin:/bin HOME=/tmp LANG=C.UTF-8 \
        UNA_HUNT_SANDBOX=container UNA_HUNT_READ=/opt/z3:/opt/lean \
        python3 -B -E -s -m hunt gate \
        --una /work/target/release/una --out /out --tip "$tip" \
        --core-check /work/target/hunt/una-core-check --z3 /opt/z3/bin/z3 \
        --serve-una /work/target/debug/una \
    || status=$?
# The evidence, passed or failed, from the volume to OUT, links kept as links.
docker run --rm --platform "linux/$arch" --network none --read-only --cap-drop ALL \
    --security-opt no-new-privileges --user "$(id -u):$(id -g)" \
    --volume "$outvol:/from:ro" --volume "$out:/out" --entrypoint /bin/cp "$image" \
    -a /from/. /out/ || fail "copying the gate's evidence from $outvol to $out"
[ "$status" -eq 0 ] || fail "the gate failed; its output is above, and its evidence is in $out"
# The host paths, by scripts/hunt-evidence-scan.sh, which first refuses any FIFO, socket or
# device in the evidence: a run can make a FIFO, and a scan that read it would hang (#2580).
problem=$(scripts/hunt-evidence-scan.sh "$out" "$root" "$HOME") \
    || fail "${problem:-the scan of the evidence in $out for host paths failed}"
echo "hunt (Linux): PASS (linux/$arch)"
