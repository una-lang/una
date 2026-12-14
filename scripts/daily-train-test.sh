#!/bin/bash
# Tests of the daily train's scripts (#2694; docs/release-gates.md §4): the build stamp of
# scripts/build-stamp.sh (its form, its commit, the channel nightly refused), the night's gates of
# scripts/night-gates.sh on copies of scripts/gate-classes.txt (in order with ALL, fail closed,
# the stable candidate runs every gate, a hosted class F gate leaves the night and hunt keeps
# formal), and the refusals of a stamp by scripts/release-gates.sh, which stop it with exit code 2
# before it writes anything. Builds nothing and runs no gate; every file it writes is in a fresh
# temporary directory.
#
# Usage: scripts/daily-train-test.sh
set -u
export LC_ALL=C
# A stamp of the caller never reaches the runs below; each stamped run sets its own.
unset UNA_BUILD_STAMP

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/daily-train-test.XXXXXX") || exit 1
trap 'rm -rf "${work:?}"' EXIT

status=0 count=0
check() { # name, then a command that must succeed
    local name=$1
    shift
    count=$((count + 1))
    if ! "$@"; then
        echo "error: $name" >&2
        status=1
    fi
}

SHA=0123456789abcdef0123456789abcdef01234567
OTHER=89abcdef0123456789abcdef0123456789abcdef
stamp=$root/scripts/build-stamp.sh
night=$root/scripts/night-gates.sh

# --- The build stamp.
check "make prints the stamp of a channel, a commit and a date" \
    test "$("$stamp" make candidate "$SHA" 20261214)" = "candidate.20261214.$SHA"
check "make takes today's date in UTC by default" \
    test "$("$stamp" make stable "$SHA")" = "stable.$(date -u +%Y%m%d).$SHA"
check "make refuses the channel nightly" bash -c '! "$1" make nightly "$2" 20261214 2> /dev/null' sh "$stamp" "$SHA"
check "the refusal of nightly names #2695" bash -c '"$1" check "nightly.20261214.$2" 2>&1 | grep -q "#2695"' sh "$stamp" "$SHA"
check "check accepts the stamp of its commit" "$stamp" check "candidate.20261214.$SHA" "$SHA"
check "check refuses the stamp of another commit" bash -c '! "$1" check "candidate.20261214.$2" "$3" 2> /dev/null' sh "$stamp" "$SHA" "$OTHER"
check "check exits 2 on a stamp out of its form" bash -c '"$1" check candidate.2026.x 2> /dev/null; [ $? = 2 ]' sh "$stamp"
check "a usage error exits 2" bash -c '"$1" 2> /dev/null; [ $? = 2 ]' sh "$stamp"
check "sourced, it defines its functions and runs nothing" \
    bash -c '. "$1" > "$2/sourced.out" 2>&1 && declare -F build_stamp_check > /dev/null && declare -F build_stamp_make > /dev/null && [ ! -s "$2/sourced.out" ]' sh "$stamp" "$work"
# The full list of cases is held against the build's own parser by
# crates/una-cli/src/build_stamp.rs; these are the boundaries.
for bad in "candidate.20260229.$SHA" "candidate.20261131.$SHA" "candidate.19991231.$SHA" \
    "Candidate.20261214.$SHA" "candidate.20261214.${SHA:0:39}" "candidate.20261214.$SHA." \
    "candidate.20261214.$SHA.x" "candidate..20261214.$SHA" "candidate.20261214.$(printf '%s' "$SHA" | tr a-f A-F)"; do
    check "check refuses $bad" bash -c '! "$1" check "$2" 2> /dev/null' sh "$stamp" "$bad"
done
for good in "candidate.20240229.$SHA" "stable.20000229.$SHA" "candidate.20261231.$SHA"; do
    check "check accepts $good" "$stamp" check "$good"
done

# --- The night's gates.
list=$root/scripts/gate-classes.txt
check "the list follows ALL, and no gate is hosted yet: the night is every required gate" \
    bash -c 'out=$("$1" 2> /dev/null) && [ -z "$out" ]' sh "$night"
check "the stable candidate runs every required gate" bash -c 'out=$("$1" --stable 2> /dev/null) && [ -z "$out" ]' sh "$night"
check "an unknown option is a usage error" bash -c '"$1" --all 2> /dev/null; [ $? = 2 ]' sh "$night"
# A copy of the list with the source of the gates named set to hosted.
hosted() {
    local file=$work/classes.$1
    shift
    cp "$list" "$file"
    for gate in "$@"; do
        sed -i.bak -E "s/^($gate +[A-Za-z]+ +)mac\$/\\1hosted/" "$file"
    done
    printf '%s\n' "$file"
}
night_of() { UNA_GATE_CLASSES=$1 "$night" "${@:2}" 2> /dev/null; }
f=$(hosted a sanitize native docs)
check "a hosted class F gate leaves the night" \
    test "$(night_of "$f")" = "clone formal limits solver-identity deps build hunt determinism timing-channels mac owner-replay linux limits-linux release reproducible toolchain-free limits-linux-arm64 hunt-linux-arm64 linux-arm64"
check "the stable candidate runs every gate, hosted or not" bash -c 'out=$(UNA_GATE_CLASSES=$1 "$2" --stable 2> /dev/null) && [ -z "$out" ]' sh "$f" "$night"
f=$(hosted b formal)
check "hunt keeps formal, whose pinned Lean it uses" bash -c '"$1" 2>&1 >/dev/null | grep -q "formal kept for hunt"; set -- $(UNA_GATE_CLASSES=$2 "$3" 2>/dev/null); case " $* " in *" formal "*) ;; *) exit 1 ;; esac' sh "UNA_GATE_CLASSES=$f $night" "$f" "$night"
for gate in build deps release reproducible toolchain-free; do
    f=$(hosted "never-$gate" "$gate")
    check "$gate is never hosted" bash -c 'UNA_GATE_CLASSES=$1 "$2" > /dev/null 2>&1; [ $? = 2 ]' sh "$f" "$night"
done
for gate in hunt mac limits timing-channels; do
    f=$(hosted "q-$gate" "$gate")
    check "the class Q gate $gate is never hosted" bash -c 'UNA_GATE_CLASSES=$1 "$2" > /dev/null 2>&1; [ $? = 2 ]' sh "$f" "$night"
done
refused() { # name, then the text of a list that must be refused
    printf '%s\n' "$2" > "$work/classes.bad"
    check "$1" bash -c 'UNA_GATE_CLASSES=$1 "$2" > /dev/null 2>&1; [ $? = 2 ]' sh "$work/classes.bad" "$night"
}
refused "a list missing a gate is refused" "$(grep -v '^linux-arm64 ' "$list")"
refused "a list out of order is refused" "$(sed -E 's/^formal /XX /; s/^limits /formal /; s/^XX /limits /' "$list")"
refused "a gate named twice is refused" "$(cat "$list"; echo 'linux-arm64 FQ mac')"
refused "an unknown class is refused" "$(sed -E 's/^(formal +)F /\1X /' "$list")"
refused "an unknown source is refused" "$(sed -E 's/^(formal +F +)mac$/\1cloud/' "$list")"
refused "a line with a fourth field is refused" "$(sed -E 's/^(formal +F +mac)$/\1 extra/' "$list")"

# --- The stamp in scripts/release-gates.sh: each refusal stops the run with exit code 2 before
# the preflight, and OUT is never made.
gates=$root/scripts/release-gates.sh
refuses_run() { # name, stamp, gate...
    local name=$1 value=$2 out=$work/out.$count
    shift 2
    check "$name" bash -c 'UNA_BUILD_STAMP=$1 "$2" "$3" "$4" "${@:5}" > "$4.txt" 2>&1; rc=$?; [ $rc = 2 ] && [ ! -e "$4" ] && grep -q "#2694\|build stamp" "$4.txt"' \
        sh "$value" "$gates" "$SHA" "$out" "$@"
}
refuses_run "a stamp out of its form stops the run" "candidate.2026.$SHA" formal
refuses_run "a stamp of another commit stops the run" "candidate.20261214.$OTHER" formal
refuses_run "a stamp of the channel nightly stops the run" "nightly.20261214.$SHA" formal
if grep -qx x86_64-unknown-linux-gnu "$root/scripts/release-targets.txt"; then
    refuses_run "a stamped run of release stops while x86-64 ships" "candidate.20261214.$SHA" formal release
    refuses_run "a stamped run of every gate stops while x86-64 ships" "candidate.20261214.$SHA"
fi

# The stamp reaches the product's builds only (review 1 of #2694, M1): scripts/release-gates.sh never exports it, unsets
# it for every other step, gives it to the build gate's release build of una, and never to a cargo test.
check "release-gates.sh never exports the stamp" bash -c '! grep -nE "export +UNA_BUILD_STAMP|export .*UNA_BUILD_STAMP=" "$1"' sh "$gates"
check "release-gates.sh unsets the caller's stamp" grep -qx 'unset UNA_BUILD_STAMP' "$gates"
check "the stamp reaches the build gate's release build of una" \
    grep -q 'UNA_BUILD_STAMP=$STAMP cargo build --locked --release -p una-cli -p una-rt' "$gates"
check "no cargo test of the gates is given the stamp" bash -c '! grep -nE "UNA_BUILD_STAMP=[^ ]* +cargo test" "$1"' sh "$gates"

if [ $status != 0 ]; then
    echo "daily-train-test: FAIL" >&2
    exit 1
fi
echo "daily-train-test: PASS ($count checks)"
