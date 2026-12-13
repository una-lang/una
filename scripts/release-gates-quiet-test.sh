#!/bin/bash
# Tests of scripts/release-gates-quiet.sh (#2780): the wait for a quiet machine before each class
# Q gate of scripts/release-gates.sh. A stand-in machine (its idle time, load, CPUs and builds of
# ours, one reading per check) and a stand-in clock, which the pause advances, replace the
# readers, so no case sleeps: a machine quiet at once starts after its two readings; one quiet
# after some checks waits for them, and a streak broken by one loud reading starts again; one
# never quiet ends at the limit as could-not-run; a reading that cannot be read is never quiet;
# a bad limit or deadline is refused; a passed deadline ends every wait at once; only what a
# process runs makes it a build of ours, not a word among its arguments. Then the real readers on this machine: numbers, and the process list
# without this test's own processes but with an orphan named like cargo.
#
# Usage: scripts/release-gates-quiet-test.sh
set -u

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
. "$root/scripts/release-gates-quiet.sh"

work=$(mktemp -d "${TMPDIR:-/tmp}/release-gates-quiet-test.XXXXXX") || exit 1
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
same() { [ "$1" = "$2" ] || { echo "  got '$1', want '$2'" >&2; return 1; }; }
has() { grep -q -F -- "$2" "$1" || { echo "  no '$2' in $1:" >&2; cat "$1" >&2; return 1; }; }
lacks() { ! grep -q -F -- "$2" "$1"; }

# The real readers, kept for the last cases.
eval "real_$(declare -f quiet_idle)"
eval "real_$(declare -f quiet_load1)"
eval "real_$(declare -f quiet_cpus)"
eval "real_$(declare -f quiet_ours)"

# The stand-in machine: READINGS is one word per check, read in order (the last one repeats):
#   q  quiet: 95% idle, load1 1.00 of 8 CPUs, nothing of ours
#   i  40% idle          l  load1 4.00 of 8 (not under half)   o  a cargo build of ours
#   u  idle unreadable   n  load1 "1,5" (a locale's comma)      p  the process list unreadable
# The clock starts at 1000 and only the pause moves it; SLEPT counts the pauses.
# Every reader runs in a subshell, so the index of the check is a file, which the last reader of a
# check, quiet_ours, moves on.
reading() {
    local i n
    i=$(cat "$work/index")
    n=$((i < ${#READINGS[@]} ? i : ${#READINGS[@]} - 1))
    printf '%s' "${READINGS[$n]}"
}
quiet_idle() {
    case $(reading) in i) echo 40.0 ;; u) echo "" ;; *) echo 95.5 ;; esac
}
quiet_load1() {
    case $(reading) in l) echo 4.00 ;; n) echo 1,5 ;; *) echo 1.00 ;; esac
}
quiet_cpus() { echo 8; }
quiet_ours() {
    local r
    r=$(reading)
    echo $(($(cat "$work/index") + 1)) > "$work/index"
    case $r in
        o) echo "/x/.cargo/bin/cargo build --release" ;;
        p) return 1 ;;
    esac
    return 0
}
NOW=1000 SLEPT=0
quiet_clock() { echo "$NOW"; }
quiet_sleep() { NOW=$((NOW + $1)); SLEPT=$((SLEPT + 1)); }

# Runs the wait for gate t with the readings $@, the limit UNA_GATES_QUIET_MINUTES of the caller;
# its status in WAIT_STATUS, its output in $work/out, its gate log in $work/log.
wait_with() {
    READINGS=("$@") NOW=1000 SLEPT=0
    echo 0 > "$work/index"
    : > "$work/log"
    quiet_limit || return 1
    quiet_wait t "$work/log" > "$work/out"
    WAIT_STATUS=$?
    return 0
}
checks() { grep -c '^release gates: quiet machine before t (#2780): check ' "$1"; }

# The interval prints a progress line at least every 5 minutes, and the criterion is the run
# start's.
check "a reading at least every 5 minutes" test "$QUIET_INTERVAL" -le 300
check "two readings minutes apart" test "$QUIET_INTERVAL" -ge 60
check "the idle floor is 60%" same "$QUIET_IDLE_MIN" 60

unset UNA_GATES_QUIET_MINUTES

# Quiet at once: two readings, one pause, then the gate starts.
wait_with q
check "quiet at once: started" same "$WAIT_STATUS" 0
check "quiet at once: two checks" same "$(checks "$work/log")" 2
check "quiet at once: one pause" same "$SLEPT" 1
check "quiet at once: the gate's log says so" has "$work/log" "the machine is quiet before t after ${QUIET_INTERVAL}s (2 checks"
check "quiet at once: each reading in the log" has "$work/log" "idle=95.5% load1=1.00 cpus=8 ours=[]: quiet; consecutive 1 of 2"
check "quiet at once: each reading printed" same "$(cat "$work/out")" "$(cat "$work/log")"

# Quiet after N checks: each loud kind holds the gate, and the gate starts at the second quiet
# reading in a row.
wait_with i l o q q
check "quiet after 3 loud checks: started" same "$WAIT_STATUS" 0
check "quiet after 3 loud checks: five checks" same "$(checks "$work/log")" 5
check "quiet after 3 loud checks: four pauses" same "$SLEPT" 4
check "idle under 60% is loud" has "$work/log" "check 1 at"
check "idle under 60% is named" has "$work/log" "idle=40.0% load1=1.00 cpus=8 ours=[]: not quiet: idle under 60%; consecutive 0 of 2"
check "load1 not under half the CPUs is named" has "$work/log" "load1=4.00 cpus=8 ours=[]: not quiet: load1 not under half the CPUs; consecutive 0 of 2"
check "a build of ours is named" has "$work/log" "ours=[/x/.cargo/bin/cargo build --release]: not quiet: a build or check of ours runs; consecutive 0 of 2"
# A streak broken by one loud reading starts again.
wait_with q l q q
check "a broken streak: started" same "$WAIT_STATUS" 0
check "a broken streak: four checks" same "$(checks "$work/log")" 4
check "a broken streak: counted from 0 again" has "$work/log" "check 3 at"

# Never quiet: the limit ends the wait, could not run, and nothing says quiet.
UNA_GATES_QUIET_MINUTES=10 wait_with l
check "never quiet: not started" same "$WAIT_STATUS" 1
# Checks at 0, 120, ..., 600 s: six, the last at the limit.
check "never quiet: a check every interval up to the limit" same "$(checks "$work/log")" 6
check "never quiet: no pause past the limit" test $((NOW - 1000)) -le 600
check "never quiet: could not run, in the log" has "$work/log" "could not run t: the machine was not quiet within 10 minutes (6 checks"
check "never quiet: not a PASS" has "$work/out" "not a PASS"
check "never quiet: never called quiet" lacks "$work/log" "the machine is quiet"
# The default limit, 60 minutes: 31 checks.
wait_with o
check "never quiet, default limit: not started" same "$WAIT_STATUS" 1
check "never quiet, default limit: 31 checks" same "$(checks "$work/log")" 31
# Quiet only at the last moment is still too late when one reading is left.
UNA_GATES_QUIET_MINUTES=10 wait_with l l l l l q
check "one quiet reading at the limit: not started" same "$WAIT_STATUS" 1

# A reading that cannot be read is not quiet, whatever the others say.
for kind in u n p; do
    wait_with "$kind" "$kind" q q
    check "unreadable ($kind): not quiet" same "$(grep -c 'not quiet: .* cannot be read; consecutive 0 of 2' "$work/log")" 2
    check "unreadable ($kind): then quiet" same "$WAIT_STATUS" 0
done
check "an empty CPU count is not quiet" eval '! quiet_judge 95 1.0 "" 0 "" > /dev/null'
check "a CPU count of 0 is not quiet" eval '! quiet_judge 95 0.0 0 0 "" > /dev/null'
check "a quiet reading is quiet" quiet_judge 60 3.99 8 0 ""
check "idle 59.9% is not" eval '! quiet_judge 59.9 1.0 8 0 "" > /dev/null'
check "load1 4.00 of 8 is not" eval '! quiet_judge 95 4.00 8 0 "" > /dev/null'

# The run's deadline (UNA_GATES_QUIET_DEADLINE): once passed, no wait and no reading at all; one
# that passes during a wait ends it at the next check; unset, the limit alone bounds the wait.
# Here the stand-in clock reads 1000000000 at the start of a wait: a deadline equal to it has
# passed, and one 300 s later ends a 60-minute wait after the check at 240 s.
quiet_clock() { echo $((NOW + 999999000)); }
UNA_GATES_QUIET_DEADLINE=1000000000 wait_with q
check "a passed deadline: not started" same "$WAIT_STATUS" 1
check "a passed deadline: no reading" same "$(checks "$work/log")" 0
check "a passed deadline: could not run, in the log" has "$work/log" "could not run t: the run's deadline for a quiet machine has passed (0 checks, UNA_GATES_QUIET_DEADLINE 1000000000"
check "a passed deadline: not a PASS" has "$work/out" "not a PASS"
UNA_GATES_QUIET_DEADLINE=1000000300 wait_with l
check "a deadline during the wait: not started" same "$WAIT_STATUS" 1
check "a deadline during the wait: three checks" same "$(checks "$work/log")" 3
check "a deadline during the wait: the deadline is named" has "$work/log" "the run's deadline for a quiet machine has passed (3 checks"
UNA_GATES_QUIET_DEADLINE=1000000300 wait_with q
check "quiet before the deadline: started" same "$WAIT_STATUS" 0
UNA_GATES_QUIET_DEADLINE=1000000120 wait_with q
check "quiet only past the deadline: not started" same "$WAIT_STATUS" 1
quiet_clock() { echo "$NOW"; }
deadline_of() { (UNA_GATES_QUIET_DEADLINE=$1 quiet_limit 2> /dev/null && echo "${QUIET_DEADLINE:-unset}") || echo refused; }
check "a deadline of 10 digits" same "$(deadline_of 1796000000)" 1796000000
check "no deadline" same "$( (unset UNA_GATES_QUIET_DEADLINE; quiet_limit && echo "${QUIET_DEADLINE:-unset}") )" unset
for bad in "" 0 12345678 123456789012 abc 1796000000.5 " 1796000000" "1796000000 " -1796000000 08:00 "1796000000;true" 0179600000; do
    check "the deadline '$bad' is refused" same "$(deadline_of "$bad")" refused
done
check "a refused deadline names the variable" sh -c 'UNA_GATES_QUIET_DEADLINE=08:00 bash -c ". \"\$1/scripts/release-gates-quiet.sh\"; quiet_limit" sh "$1" 2>&1 | grep -q "UNA_GATES_QUIET_DEADLINE is the time after which"' sh "$root"
unset UNA_GATES_QUIET_DEADLINE

# What counts as ours: what a process runs, never a word among its arguments. A pr-check queued
# in sem.py runs nothing; the pr-check it starts once it holds a slot does.
is_ours() { printf '%s\n' "$1" | awk "$(quiet_ours_awk)"'{ exit !ours($0) }'; }
for c in "cargo build --release" "/u/.rustup/toolchains/x/bin/rustc --crate-name a" \
    "/u/.cargo/bin/cargo-nextest nextest run" "/W/.una-harness/targets/2780/debug/una check x" \
    "/W/una/target/release/una run p" "target/debug/una test" "una-bench run" \
    "/bin/bash /W/ops/pr-check.sh --rebase /W/una/wt" "/bin/bash /W/ops/merge.sh 12" \
    "python3 -B scripts/check.py" "/bin/bash scripts/release-gates.sh 0123 out" \
    "/opt/x/Python.app/Contents/MacOS/Python -I -m harness.bench.run execute" \
    "python3.12 -I /W/una/scripts/check.py --all" \
    "python3 -m harness" "python3 -I -m harness.analysis.perf report" \
    "python3 levenshtein/run.py measure --runs 5" "python3 -I /W/una-bench/levenshtein/weekly.py" \
    "python3 /W/una-bench/benchmarks/compute/levenshtein/weekly.py" \
    "/opt/x/Python.app/Contents/MacOS/Python -B benchmarks/compute/levenshtein/run.py measure"; do
    check "ours: $c" is_ours "$c"
done
for c in "/opt/x/Python.app/Contents/MacOS/Python -I /W/ops/tools/sem.py 1 prcheck -- /W/ops/pr-check.sh --rebase /W/una/wt" \
    "python3 -I /W/ops/tools/sem.py 1 prcheck -- /W/ops/pr-check.sh /W/una/wt" \
    "/bin/zsh -c cargo build" "/bin/sh -c scripts/release-gates.sh 0123 out" "vim scripts/release-gates.sh" "grep -E cargo|pr-check.sh" \
    "/usr/local/bin/una lsp" "/u/.una/bin/una check x" "caffeinate -i scripts/release-gates.sh" \
    "python3 -m http.server" "tail -f /W/ops/merge.sh" "/bin/bash -x" \
    "python3 -m harnessfoo" "python3 -m harness_bench" "python3 -m" \
    "python3 -c import runpy; runpy.run_path('levenshtein/run.py')" "python3 -c levenshtein/run.py" \
    "vim levenshtein/run.py" "grep -n measure /W/una-bench/benchmarks/compute/levenshtein/run.py" \
    "python3 /W/una-bench/scripts/report.py levenshtein/run.py" "python3 levenshtein/runner.py" \
    "python3 /W/una-bench/levenshtein/run.pyc" ""; do
    check "not ours: '$c'" eval '! is_ours "$c"'
done

# The limit: whole minutes from 5 to 720, the default 60; anything else is refused, and no
# value skips the wait.
limit_of() { (UNA_GATES_QUIET_MINUTES=$1 quiet_limit 2> /dev/null && echo "$QUIET_LIMIT") || echo refused; }
check "the default limit is 60 minutes" bash -c 'unset UNA_GATES_QUIET_MINUTES; . "$1/scripts/release-gates-quiet.sh"; quiet_limit && [ "$QUIET_LIMIT" = 3600 ]' sh "$root"
check "5 minutes" same "$(limit_of 5)" 300
check "720 minutes" same "$(limit_of 720)" 43200
for bad in "" 0 4 721 -5 abc 60s " 60" "60 " 1e3 060 99999 "60;true"; do
    check "the limit '$bad' is refused" same "$(limit_of "$bad")" refused
done
check "a refusal names the variable" sh -c 'UNA_GATES_QUIET_MINUTES=0 bash -c ". \"\$1/scripts/release-gates-quiet.sh\"; quiet_limit" sh "$1" 2>&1 | grep -q "UNA_GATES_QUIET_MINUTES is the limit"' sh "$root"

# The real readers on this machine.
if [ "$(uname -s)" = Darwin ] || [ "$(uname -s)" = Linux ]; then
    number='^[0-9]+(\.[0-9]+)?$'
    v=$(real_quiet_idle)
    check "the idle time is a number ($v)" eval '[[ $v =~ $number ]]'
    v=$(LC_ALL=pt_BR.UTF-8 real_quiet_load1 2> /dev/null)
    check "the load average is a number under any locale ($v)" eval '[[ $v =~ $number ]]'
    v=$(real_quiet_cpus)
    check "the CPU count is a number ($v)" eval '[[ $v =~ ^[1-9][0-9]*$ ]]'
    # A process of ours outside this test's tree (an orphan) is seen; one inside it is not. Each
    # is a sleep whose command line names a cargo (`exec -a`), short enough not to be cut. A
    # pr-check queued in sem.py, outside the tree too, is not ours: it waits and runs nothing.
    orphan=/quiet-test-$$-orphan/cargo child=/quiet-test-$$-child/cargo
    queued="/quiet-test-$$-queued/python3 -I /W/ops/tools/sem.py 1 prcheck -- /W/ops/pr-check.sh"
    ( bash -c 'exec -a "$1" sleep 30' sh "$orphan" < /dev/null > /dev/null 2>&1 & )
    ( bash -c 'exec -a "$1" sleep 30' sh "$queued" < /dev/null > /dev/null 2>&1 & )
    bash -c 'exec -a "$1" sleep 30' sh "$child" < /dev/null > /dev/null 2>&1 &
    child_pid=$!
    sleep 1
    ours=$(real_quiet_ours)
    check "the process list is read" test $? = 0
    check "an orphan cargo is a build of ours" eval 'printf "%s\n" "$ours" | grep -q -F "$orphan 30"'
    check "this run's own cargo is not" eval '! printf "%s\n" "$ours" | grep -q -F "$child"'
    check "nor this run itself" eval '! printf "%s\n" "$ours" | grep -q -F "release-gates-quiet-test.sh"'
    check "the queued pr-check is seen by ps" eval 'ps -axo command= | grep -q -F "/quiet-test-$$-queued/"'
    check "nor a queued pr-check" eval '! printf "%s\n" "$ours" | grep -q -F "/quiet-test-$$-queued/"'
    pkill -f "^$orphan 30" 2> /dev/null
    pkill -f "^/quiet-test-$$-queued/" 2> /dev/null
    kill "$child_pid" 2> /dev/null
    wait "$child_pid" 2> /dev/null
else
    echo "release-gates-quiet-test: the real readers are not checked on $(uname -s)"
fi

if [ $status -ne 0 ]; then
    echo "release-gates-quiet-test: FAIL" >&2
    exit 1
fi
echo "release-gates-quiet-test: PASS ($count checks)"
