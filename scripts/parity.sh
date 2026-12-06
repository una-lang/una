#!/bin/sh
# The per-PR predictors of the release gates (#2686, process v6 phase 0): cheap checks that fail a
# pull request's check for the reason a release gate would fail it at night. Each one runs only
# when its inputs change; docs/compiler/testing.md §9 tabulates every release gate with its
# predictor, or the reason it has none. The PR check (`ops/pr-check.sh`, outside this repository)
# runs `plan` on the changed paths and then the commands it prints; it runs the copy of this
# script that origin/main holds, as it does for scripts/gate-tier.sh, so a pull request cannot
# weaken its own predictors.
#
#   plan              reads the changed paths on stdin, one per line, and prints one line per
#                     predictor they trigger:
#                       counts-miri       the una-rt test lists of the `sanitize` gate's Miri step
#                       counts-limits     the case counts of scripts/limits.sh
#                       shared-process    the unit tests of una-rt in one process, as cargo test runs them
#                       release-suites    the long suites release_gates and http join the nextest selection
#                       fuzz T...         a time-boxed run of each fuzz target T whose crate changed
#   counts-miri       Without Miri: the count of `miri` mentions in crates/una-rt outside the
#                     ignore attributes against the count scripts/sanitize.sh states; the tests a
#                     build of una-rt's unit tests with `--cfg miri` ignores against
#                     scripts/sanitize-miri-ignored.txt; and the tests that build lists against
#                     those of the ordinary build (a test compiled out under Miri).
#   counts-limits     The test of crates/una-cli/tests/release_gates.rs that holds the counts of
#                     scripts/limits.sh to the test files.
#   shared-process    The unit tests of una-rt in one process, libtest's threads, as `cargo test
#                     -p una-rt --lib` runs them in the `build` and `mac` gates (nextest runs one
#                     process per test), and from a fresh temporary directory, as the `sanitize`
#                     gate runs the binary from outside the package. One run does both: a second
#                     one from the package directory would add about 160 s for what nextest
#                     already runs there.
#   fuzz T...         The fuzz targets as the `sanitize` gate builds them (scripts/fuzz-targets.sh,
#                     the checking toolchain), the listing and instrumentation checks and the
#                     canary, then each target T for PARITY_FUZZ_SECONDS seconds (default 60)
#                     from its committed seeds with the gate's fixed seed; when the targets
#                     would take more than PARITY_FUZZ_BUDGET seconds (default 360) in all, each
#                     gets an equal share of it, at least 10 s. It fails on a crash, a timeout,
#                     an out-of-memory, or coverage below the smoke floors of
#                     scripts/fuzz-smoke.sh (a quarter of the gate's).
#
# Every predictor fails closed: a tool, a toolchain or a list it cannot read is a FAIL, never a
# skip. Output under ${CARGO_TARGET_DIR:-target}/parity-miri and .../fuzz-smoke.
#
# Usage: scripts/parity.sh plan < changed-paths
#        scripts/parity.sh counts-miri | counts-limits | shared-process | fuzz TARGET...
set -u

root=${UNA_GATE_ROOT:-$(git rev-parse --show-toplevel 2>/dev/null)}
[ -n "$root" ] && cd "$root" || { echo "parity: FAIL (no repository root)" >&2; exit 1; }
target_dir=${CARGO_TARGET_DIR:-$root/target}
case $target_dir in /*) ;; *) target_dir=$root/$target_dir ;; esac

fail() {
    echo "parity: FAIL ($1)" >&2
    exit 1
}

# The crates each fuzz target fuzzes: the workspace crates its source names (una_core, ...).
# A target whose own source changed, or a change to how all of them build or run, selects it too.
fuzz_targets_of() {
    paths=$1
    all=$(sed -n '/^\[\[bin\]\]$/{n;s/^name = "\(.*\)"$/\1/p;}' fuzz/Cargo.toml | grep -vx canary)
    [ -n "$all" ] || fail "fuzz/Cargo.toml lists no fuzz target"
    if printf '%s\n' "$paths" | grep -qE '^(fuzz/Cargo\.(toml|lock)|scripts/fuzz-targets\.sh|scripts/check-toolchain\.toml|fuzz/fuzz_targets/canary\.rs)$'; then
        echo "$all"
        return 0
    fi
    for t in $all; do
        src=fuzz/fuzz_targets/$t.rs
        hit=0
        printf '%s\n' "$paths" | grep -qxE "$src|fuzz/seeds/$t/.*" && hit=1
        for c in $(grep -oE '\buna_[a-z0-9]+\b' "$src" | sort -u); do
            dir=crates/$(echo "$c" | tr _ -)
            [ -f "$dir/Cargo.toml" ] || continue
            printf '%s\n' "$paths" | grep -q "^$dir/" && hit=1
        done
        [ "$hit" = 1 ] && echo "$t"
    done
    return 0
}

plan() {
    paths=$(cat)
    has() { printf '%s\n' "$paths" | grep -qE "$1"; }
    has '^(crates/una-rt/|scripts/sanitize\.sh$|scripts/sanitize-miri-ignored\.txt$|docs/release-gates\.md$)' && echo counts-miri
    has '^(scripts/limits\.sh|crates/una-cli/tests/(solver_limits|release_gates)\.rs|crates/una-sys/tests/solver_confinement\.rs)$' \
        && echo counts-limits
    has '^crates/una-rt/' && echo shared-process
    # The runtimes (una-rt, una-interp, una-http), the confinement (una-sys), the gate scripts and
    # what they read (supply-chain locks, the hosted workflows), and the test files release_gates.rs
    # reads.
    has '^(crates/(una-rt|una-interp|una-http|una-sys)/|scripts/|supply-chain/(tools|z3)\.lock$|\.github/workflows/|crates/una-cli/tests/(release_gates|http|timing_channels|solver_limits|core_depth)\.rs$|crates/una-crypto/tests/(timing|perf)\.rs$)' \
        && echo release-suites
    targets=$(fuzz_targets_of "$paths" | tr '\n' ' ' | sed 's/ *$//')
    [ -n "$targets" ] && echo "fuzz $targets"
    return 0
}

counts_miri() {
    # 1. The mentions, counted as scripts/sanitize.sh counts them.
    stated=$(sed -n 's/^\[ "\$reduced" = \([0-9][0-9]*\) \].*/\1/p' scripts/sanitize.sh)
    [ -n "$stated" ] || fail "scripts/sanitize.sh states no count of miri mentions"
    reduced=$(grep -rn 'miri' crates/una-rt | grep -vc 'cfg_attr(miri, ignore')
    [ "$reduced" = "$stated" ] \
        || fail "sanitize: una-rt mentions miri $reduced times outside its ignore attributes, and scripts/sanitize.sh states $stated"
    # docs/release-gates.md states the same count (#2575 added two mentions and left it at 26).
    documented=$(sed -n 's/.*the script counts (\([0-9][0-9]*\) outside the ignore attributes.*/\1/p' docs/release-gates.md)
    [ "$documented" = "$stated" ] \
        || fail "sanitize: docs/release-gates.md states ${documented:-no} miri mentions, scripts/sanitize.sh $stated"
    echo "== miri mentions: $reduced, as scripts/sanitize.sh and docs/release-gates.md state"
    # 2. The test lists. una-rt's unit tests built with `--cfg miri` on the ordinary toolchain, in a
    # target directory of their own (the flag is the test unit's only; its dependencies are the
    # ordinary ones, whose cfg(miri) code no list of una-rt reads).
    out=$target_dir/parity-miri
    mkdir -p "$out" || fail "the directory $out"
    bins=$(cargo rustc --locked --quiet -p una-rt --lib --profile test --target-dir "$out" \
        --message-format=json -- --cfg miri 2>"$out/build.log" \
        | grep '"profile":{[^}]*"test":true' | sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
    [ "$(printf '%s\n' "$bins" | grep -c .)" = 1 ] && [ -x "$bins" ] \
        || { tail -30 "$out/build.log" >&2; fail "the unit tests of una-rt did not build with --cfg miri"; }
    "$bins" --list --ignored 2>/dev/null | sed -n 's/: test$//p' | sort > "$out/ignored.txt"
    grep -v '^#' scripts/sanitize-miri-ignored.txt | sort > "$out/expected.txt"
    diff "$out/expected.txt" "$out/ignored.txt" >&2 \
        || fail "sanitize: the tests ignored under cfg(miri) differ from scripts/sanitize-miri-ignored.txt (above: < expected, > ignored)"
    echo "== tests ignored under cfg(miri): $(wc -l < "$out/ignored.txt" | tr -d ' '), as scripts/sanitize-miri-ignored.txt lists"
    "$bins" --list 2>/dev/null | sed -n 's/: test$//p' | sort > "$out/miri-all.txt"
    cargo test --locked --quiet -p una-rt --lib -- --list 2>/dev/null | sed -n 's/: test$//p' | sort > "$out/all.txt"
    [ -s "$out/all.txt" ] || fail "the tests of una-rt could not be listed"
    diff "$out/all.txt" "$out/miri-all.txt" >&2 \
        || fail "sanitize: the tests of una-rt differ from those compiled under cfg(miri) (above: < all, > under cfg(miri))"
    echo "== every test of una-rt ($(wc -l < "$out/all.txt" | tr -d ' ')) is compiled under cfg(miri)"
}

counts_limits() {
    cargo test --locked --quiet -p una-cli --test release_gates -- --exact the_limits_counts_are_the_cases_of_the_test_files \
        || fail "limits: the counts of scripts/limits.sh differ from the test files"
}

shared_process() {
    bins=$(cargo test --locked --quiet -p una-rt --lib --no-run --message-format=json 2>/dev/null \
        | grep '"profile":{[^}]*"test":true' | sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
    [ "$(printf '%s\n' "$bins" | grep -c .)" = 1 ] && [ -x "$bins" ] || fail "the test binary of una-rt's unit tests"
    away=$(mktemp -d "${TMPDIR:-/tmp}/parity-cwd.XXXXXX") || fail "a temporary directory"
    echo "== the unit tests of una-rt in one process, from $away"
    (cd "$away" && "$bins")
    rc=$?
    rm -rf "${away:?}"
    [ "$rc" = 0 ] || fail "shared-process: the unit tests of una-rt in one process, from a directory outside the repository"
}

fuzz() {
    [ $# -ge 1 ] || fail "fuzz: no target named"
    channel=$(sed -n 's/^channel *= *"\(.*\)"$/\1/p' scripts/check-toolchain.toml)
    commit=$(sed -n 's/^commit *= *"\(.*\)"$/\1/p' scripts/check-toolchain.toml)
    [ -n "$channel" ] && [ -n "$commit" ] || fail "scripts/check-toolchain.toml names no channel and commit"
    have=$(rustc +"$channel" -vV 2>/dev/null | sed -n 's/^commit-hash: //p')
    [ "$have" = "$commit" ] \
        || fail "the checking toolchain $channel ($commit) is missing or differs; run scripts/install-check-toolchain.sh"
    host=$(rustc +"$channel" -vV | sed -n 's/^host: //p')
    [ "$(uname -s)" = Darwin ] || fail "fuzz: macOS only, like scripts/sanitize.sh"
    . "$root/scripts/fuzz-targets.sh"
    for t in "$@"; do
        case " $FUZZ_TARGETS " in *" $t:"*) ;; *) fail "fuzz: $t is not a target of scripts/fuzz-targets.sh" ;; esac
    done
    # The build and runs of scripts/fuzz-smoke.sh: same flags, so either reuses the other's build.
    fuzz_out=$target_dir/fuzz-smoke
    mkdir -p "$fuzz_out" && fuzz_out=$(CDPATH='' cd -- "$fuzz_out" && pwd) && [ -n "$fuzz_out" ] && [ "$fuzz_out" != / ] \
        || fail "the fuzz output directory"
    echo "== The fuzz targets, with libFuzzer and AddressSanitizer"
    fuzz_build || fail "fuzz: the build of the fuzz targets"
    fuzz_bin=$fuzz_out/build/$host/release
    FUZZ_CEILING=300
    fuzz_check_listed
    fuzz_check_instrumented
    fuzz_canary
    seconds=${PARITY_FUZZ_SECONDS:-60}
    budget=${PARITY_FUZZ_BUDGET:-360}
    n=$#
    [ $((seconds * n)) -le "$budget" ] || seconds=$((budget / n))
    [ "$seconds" -ge 10 ] || seconds=10
    FUZZ_CEILING=$seconds
    for t in "$@"; do
        echo "== The fuzz target $t, $seconds s"
        # -runs=-1: no count; the run ends at its time limit, which libFuzzer reports with status 0.
        fuzz_run "$t" -1
        if [ "$fuzz_rc" != 0 ] || [ -n "$fuzz_artifact" ]; then
            fuzz_report "$t"
            fail "sanitize: the fuzz target $t found a crash, a timeout or an out-of-memory"
        fi
        floors=$(for f in $FUZZ_FLOORS; do [ "${f%%:*}" = "$t" ] && echo "${f#*:}"; done)
        [ -n "$floors" ] || fail "fuzz: the target $t has no coverage floors"
        counters=$(sed -n 's/.*(\([0-9]*\) inline 8-bit counters).*/\1/p' "$fuzz_out/$t/log" | head -1)
        done_line=$(grep -E '^#[0-9]+[[:space:]]+DONE ' "$fuzz_out/$t/log" | tail -1)
        cov=$(echo "$done_line" | sed -n 's/.* cov: \([0-9]*\) .*/\1/p')
        ft=$(echo "$done_line" | sed -n 's/.* ft: \([0-9]*\) .*/\1/p')
        floor_counters=$(echo "$floors" | cut -d: -f1)
        floor_cov=$(( $(echo "$floors" | cut -d: -f2) / 4 ))
        floor_ft=$(( $(echo "$floors" | cut -d: -f3) / 4 ))
        [ "$floor_cov" -ge 1 ] || floor_cov=1
        [ "$floor_ft" -ge 1 ] || floor_ft=1
        [ -n "$counters" ] && [ -n "$cov" ] && [ -n "$ft" ] \
            && [ "$counters" -ge "$floor_counters" ] && [ "$cov" -ge "$floor_cov" ] && [ "$ft" -ge "$floor_ft" ] \
            || { tail -20 "$fuzz_out/$t/log" >&2; fail "sanitize: the fuzz target $t reached ${counters:-no} counters, cov ${cov:-none} and ft ${ft:-none}, below the smoke floors $floor_counters, $floor_cov and $floor_ft"; }
        grep -E '^Done [0-9]+ runs' "$fuzz_out/$t/log"
    done
}

cmd=${1:-}
[ $# -ge 1 ] && shift
case $cmd in
    plan) plan; exit 0 ;;
    counts-miri) counts_miri ;;
    counts-limits) counts_limits ;;
    shared-process) shared_process ;;
    fuzz) fuzz "$@" ;;
    *) echo "usage: scripts/parity.sh plan < paths | counts-miri | counts-limits | shared-process | fuzz TARGET..." >&2; exit 2 ;;
esac
echo "parity: PASS ($cmd)"
