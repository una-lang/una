#!/bin/bash
# Tests of the parts of scripts/sanitize-hosted.sh that build and run nothing (#2691): the plan
# of the Miri shards and the summary that adds the shards up.
#
# The plan: every test of a list is in exactly one shard, at any number of shards; the tests that
# Miri runs alone (`miri_alone`) take the last shards, one each, and no other shard holds them;
# the other tests spread over the first shards; a shard outside 1..N, a list without a test that
# runs alone, or too few shards are refused.
#
# The summary, on stand-in shard results: a complete set passes and states the counts; a missing
# shard (one that was cancelled or timed out uploads no result) fails and is named; so does a
# shard that listed other tests, a test in no shard or in two, other ignored tests than
# scripts/sanitize-miri-ignored.txt, a count that does not add up, and shards that disagree on
# their number.
#
# Usage: scripts/sanitize-hosted-test.sh
set -u

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
script=$root/scripts/sanitize-hosted.sh

work=$(mktemp -d "${TMPDIR:-/tmp}/sanitize-hosted-test.XXXXXX") || exit 1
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
has() { grep -q -F -- "$2" "$1" || { echo "  no '$2' in $1:" >&2; cat "$1" >&2; return 1; }; }
sha() { if command -v sha256sum > /dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1; }

# The tests that run alone, as the script names them.
alone=$(sed -n 's/^miri_alone="\(.*\)"$/\1/p' "$script")
[ -n "$alone" ] || { echo "sanitize-hosted-test: FAIL (no miri_alone in the script)" >&2; exit 1; }

# A sorted list of 40 tests with those that run alone among them.
list=$work/list.txt
{
    for t in $alone; do echo "$t"; done
    n_alone=$(printf '%s\n' $alone | grep -c .)
    for i in $(seq 1 $((40 - n_alone))); do echo "module$((i % 4))::tests::case_$(printf '%02d' "$i")"; done
} | LC_ALL=C sort > "$list"

plan() { "$script" miri-plan "$@"; }

# Every test in exactly one shard, at several numbers of shards.
covers() { # N
    local n=$1 k
    : > "$work/all-$n.txt"
    for k in $(seq 1 "$n"); do
        plan "$k" "$n" "$list" > "$work/shard-$n-$k.txt" || return 1
        [ -s "$work/shard-$n-$k.txt" ] || { echo "  shard $k of $n is empty" >&2; return 1; }
        cat "$work/shard-$n-$k.txt" >> "$work/all-$n.txt"
    done
    LC_ALL=C sort "$work/all-$n.txt" | diff "$list" - >&2
}
for n in 3 4 16 40; do
    check "at $n shards every test is in exactly one" covers "$n"
done
alone_count=$(printf '%s\n' $alone | grep -c .)
shared=$((16 - alone_count))
i=0
for t in $alone; do
    i=$((i + 1))
    check "test $i that runs alone is the only test of shard $((shared + i))" \
        eval '[ "$(cat "$work/shard-16-$((shared + i)).txt")" = "$t" ]'
    check "and in no other shard" eval '
        for k in $(seq 1 16); do
            [ "$k" = $((shared + i)) ] || ! grep -qxF -- "$t" "$work/shard-16-$k.txt" || exit 1
        done'
done
check "the other tests spread over the first shards, at most one apart" eval '
    sizes=$(for k in $(seq 1 "$shared"); do wc -l < "$work/shard-16-$k.txt"; done | sort -n | uniq)
    [ $(( $(echo "$sizes" | tail -1) - $(echo "$sizes" | head -1) )) -le 1 ]'

refused() { # message, then the arguments of miri-plan
    local message=$1
    shift
    ! plan "$@" > "$work/refused.out" 2> "$work/refused.err" && has "$work/refused.err" "$message"
}
check "shard 0 is refused" refused "1 <= K <= N" 0 16 "$list"
check "a shard past N is refused" refused "1 <= K <= N" 17 16 "$list"
check "a shard that is not a number is refused" refused "1 <= K <= N" x 16 "$list"
check "too few shards leave none for the shared tests" refused "leave none" 1 "$(printf '%s\n' $alone | grep -c .)" "$list"
grep -vxF -- "${alone%% *}" "$list" > "$work/without.txt"
check "a list without a test that runs alone is refused" refused "is not a test of the list" 1 16 "$work/without.txt"
check "a missing list is refused" refused "no list of tests" 1 16 "$work/none.txt"

# The summary, on stand-in results of N shards made from the plan.
n=16
shards() { # directory; writes the list job's files and a result per shard
    local dir=$1 k passed ignored size
    rm -rf "${dir:?}"
    mkdir -p "$dir/list"
    cp "$list" "$dir/list/miri-all.txt"
    # Two tests to ignore, in shards 1 and 2.
    head -1 "$work/shard-16-1.txt" > "$dir/list/expected.txt"
    head -1 "$work/shard-16-2.txt" >> "$dir/list/expected.txt"
    LC_ALL=C sort -o "$dir/list/expected.txt" "$dir/list/expected.txt"
    for k in $(seq 1 "$n"); do
        mkdir -p "$dir/sanitize-miri-$k"
        cp "$work/shard-16-$k.txt" "$dir/sanitize-miri-$k/shard.txt"
        grep -xF -f "$dir/list/expected.txt" "$dir/sanitize-miri-$k/shard.txt" > "$dir/sanitize-miri-$k/ignored.txt"
        size=$(wc -l < "$dir/sanitize-miri-$k/shard.txt" | tr -d ' ')
        ignored=$(grep -c . "$dir/sanitize-miri-$k/ignored.txt")
        passed=$((size - ignored))
        printf 'shard=%s\nshards=%s\nsize=%s\npassed=%s\nignored=%s\nseconds=1\nisolation_warnings=0\nlist_sha256=%s\n' \
            "$k" "$n" "$size" "$passed" "$ignored" "$(sha "$list")" > "$dir/sanitize-miri-$k/shard.result"
    done
}
summary() { (cd "$work" && "$script" miri-summary "$1") > "$work/summary.out" 2> "$work/summary.err"; }
fails() { # message, directory
    ! summary "$2" && has "$work/summary.err" "$1"
}

shards "$work/ok"
check "a complete set of shards passes" summary "$work/ok"
check "and states the counts" has "$work/summary.out" "38 passed; 0 failed; 2 ignored (Miri, 16 shards, 40 tests)"

shards "$work/missing"
rm -rf "${work:?}/missing/sanitize-miri-16"
check "a shard with no result fails, named" fails "no result from shard 16 of 16" "$work/missing"

shards "$work/two-missing"
rm -rf "${work:?}/two-missing/sanitize-miri-3" "${work:?}/two-missing/sanitize-miri-9"
check "two shards with no result fail, both named" fails "no result from shard 3 9 of 16" "$work/two-missing"

shards "$work/other-list"
sed -i.bak 's/^list_sha256=.*/list_sha256=0000/' "$work/other-list/sanitize-miri-5/shard.result"
check "a shard that listed other tests fails" fails "listed other tests than the list job" "$work/other-list"

shards "$work/dropped"
sed -i.bak '1d' "$work/dropped/sanitize-miri-4/shard.txt"
check "a test in no shard fails" fails "not each test of the list once" "$work/dropped"

shards "$work/twice"
cat "$work/shard-16-16.txt" >> "$work/twice/sanitize-miri-4/shard.txt"
check "a test in two shards fails" fails "not each test of the list once" "$work/twice"

shards "$work/ignored"
: > "$work/ignored/sanitize-miri-2/ignored.txt"
check "other ignored tests than the expected fail" fails "differ from scripts/sanitize-miri-ignored.txt" "$work/ignored"

shards "$work/count"
sed -i.bak 's/^passed=.*/passed=0/' "$work/count/sanitize-miri-7/shard.result"
check "a count that does not add up fails" fails "where 2 are to be ignored" "$work/count"

shards "$work/disagree"
sed -i.bak 's/^shards=.*/shards=15/' "$work/disagree/sanitize-miri-7/shard.result"
check "shards that disagree on their number fail" fails "disagree on their number" "$work/disagree"

check "no directory fails" fails "takes the directory" "$work/none"

if [ "$status" = 0 ]; then
    echo "sanitize-hosted-test: PASS ($count checks)"
else
    echo "sanitize-hosted-test: FAIL" >&2
fi
exit "$status"
