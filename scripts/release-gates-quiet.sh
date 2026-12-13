# The quiet machine before each class Q gate (#2780, docs/release-gates.md §2 "The quiet
# machine"), sourced by scripts/release-gates.sh and scripts/release-gates-quiet-test.sh.
#
# A class Q gate is one whose verdict depends on an unloaded machine: it measures the wall clock,
# a statistic of timings, or a limit of time, memory or CPU, or judges a run against a timeout
# (QUIET_GATES in scripts/release-gates.sh). Before such a gate starts its command, the run waits
# until two consecutive readings, QUIET_INTERVAL seconds apart, each find the machine quiet: a
# stricter form of what the nightly run checks once before its first gate (it reads idle time and
# our processes 5 minutes apart, and no load average):
#   - the CPU at least QUIET_IDLE_MIN percent idle (`top` on macOS, /proc/stat on Linux);
#   - the 1-minute load average under half the CPUs;
#   - no build or check of ours outside this run's own processes, judged by what a process runs,
#     never by a word among its arguments (quiet_ours_awk): cargo, rustc, cargo-nextest, a `una`
#     of a target/ or targets/ directory, una-bench, or a shell or Python running pr-check.sh,
#     ops/merge.sh, scripts/check.py, release-gates.sh or the una-bench harness. A pr-check queued
#     in ops/tools/sem.py waits for a slot and runs nothing, so it is not counted; once it holds the
#     slot its pr-check.sh is.
# A reading that cannot be read is not quiet. Each reading is printed (the nightly run copies the
# script's output into its operator/run.log) and appended to the gate's log, one line per check,
# so at most QUIET_INTERVAL seconds apart. When the machine is not quiet within the limit,
# UNA_GATES_QUIET_MINUTES minutes (default 60, from 5 to 720), quiet_wait fails and the gate
# could not run: it gets no row, so the verdict is INCOMPLETE, never PASS. There is no value that
# skips the wait. UNA_GATES_QUIET_DEADLINE, when set, bounds the whole run: an absolute time in
# seconds since the epoch after which no class Q gate waits any more; each one left could not run
# at once (the nightly run sets it to 08:00 of the next morning).
#
# The readers (quiet_idle, quiet_load1, quiet_cpus, quiet_ours), the clock (quiet_clock) and the
# pause (quiet_sleep) are functions, so that the self-test can stand in for the machine; nothing
# in the environment replaces them.

QUIET_INTERVAL=120
QUIET_IDLE_MIN=60
QUIET_MINUTES_DEFAULT=60
QUIET_MINUTES_MIN=5
QUIET_MINUTES_MAX=720

# The limit of the wait in seconds into QUIET_LIMIT, from UNA_GATES_QUIET_MINUTES; a value that is
# not a whole number of minutes from QUIET_MINUTES_MIN to QUIET_MINUTES_MAX is refused (status 1,
# the reason on stderr).
quiet_limit() {
    local minutes=${UNA_GATES_QUIET_MINUTES-$QUIET_MINUTES_DEFAULT}
    if ! [[ $minutes =~ ^[1-9][0-9]{0,3}$ ]] || [ "$minutes" -lt $QUIET_MINUTES_MIN ] \
        || [ "$minutes" -gt $QUIET_MINUTES_MAX ]; then
        echo "release gates: UNA_GATES_QUIET_MINUTES is the limit of the wait for a quiet machine before each class Q gate, a whole number of minutes from $QUIET_MINUTES_MIN to $QUIET_MINUTES_MAX (default $QUIET_MINUTES_DEFAULT), not '$minutes' (#2780)" >&2
        return 1
    fi
    QUIET_LIMIT=$((minutes * 60))
    # The run's deadline: unset, or seconds since the epoch, 9 to 11 digits.
    QUIET_DEADLINE=""
    if [ -n "${UNA_GATES_QUIET_DEADLINE+set}" ]; then
        if ! [[ $UNA_GATES_QUIET_DEADLINE =~ ^[1-9][0-9]{8,10}$ ]]; then
            echo "release gates: UNA_GATES_QUIET_DEADLINE is the time after which no class Q gate waits for a quiet machine, in whole seconds since the epoch (such as \$(date -j -v+1d -v8H -v0M -v0S +%s)), not '$UNA_GATES_QUIET_DEADLINE' (#2780)" >&2
            return 1
        fi
        QUIET_DEADLINE=$UNA_GATES_QUIET_DEADLINE
    fi
}

# The percentage of CPU time idle, over about a second.
quiet_idle() {
    case $(uname -s) in
        Darwin)
            LC_ALL=C top -l 2 -n 0 -s 1 2> /dev/null \
                | sed -n -E 's/^CPU usage:.* ([0-9]+(\.[0-9]+)?)% idle.*$/\1/p' | tail -n 1
            ;;
        Linux)
            local a b
            a=$(head -n 1 /proc/stat 2> /dev/null) || return 1
            sleep 1
            b=$(head -n 1 /proc/stat 2> /dev/null) || return 1
            printf '%s\n%s\n' "$a" "$b" | awk '
                $1 == "cpu" { t = 0; for (i = 2; i <= NF; i++) t += $i; idle = $5 + $6
                    if (NR == 1) { t0 = t; i0 = idle } else if (t > t0) printf "%.1f\n", 100 * (idle - i0) / (t - t0) }'
            ;;
    esac
}

# The 1-minute load average.
quiet_load1() {
    case $(uname -s) in
        Darwin) LC_ALL=C sysctl -n vm.loadavg 2> /dev/null | awk '{ print $2 }' ;;
        Linux) awk '{ print $1 }' /proc/loadavg 2> /dev/null ;;
    esac
}

# The number of CPUs.
quiet_cpus() {
    case $(uname -s) in
        Darwin) sysctl -n hw.ncpu 2> /dev/null ;;
        *) getconf _NPROCESSORS_ONLN 2> /dev/null ;;
    esac
}

# The builds and checks of ours that run outside this run's own process tree (the shell $$, its
# ancestors, such as the nightly run that started it, and its descendants), one per line, cut to
# 120 characters; a status other than 0 when the process list cannot be read.
quiet_ours() {
    local list
    list=$(LC_ALL=C ps -axo pid=,ppid=,command= 2> /dev/null) && [ -n "$list" ] || return 1
    printf '%s\n' "$list" | awk -v self=$$ "$(quiet_ours_awk)"'
        {
            pid[NR] = $1; parent[$1] = $2
            line = $0; sub(/^ *[0-9]+ +[0-9]+ /, "", line); command[NR] = line
        }
        END {
            # The ancestors of this run, and the run itself.
            p = self
            for (n = 0; n < 256 && p != "" && p > 1; n++) { own[p] = 1; p = parent[p] }
            for (i = 1; i <= NR; i++) {
                # The run or an ancestor of it, or a descendant: its chain of parents reaches
                # the run.
                mine = (pid[i] in own)
                q = pid[i]
                for (n = 0; !mine && n < 256 && q != "" && q > 1; n++) {
                    if (q == self) mine = 1
                    q = parent[q]
                }
                if (mine) continue
                if (ours(command[i])) print substr(command[i], 1, 120)
            }
        }'
}

# The awk function ours(command): whether a command line is a build or check of ours, by its
# executable, or, for a shell, Python or Perl, by the script or module it runs (the first word
# after its options; `-c` runs inline code, which is not ours). Words are split on blanks; a command whose arguments only name one of
# these (a waiting sem.py, an editor, a grep) is not ours.
quiet_ours_awk() {
    cat << 'AWK'
function base(path,    b) { b = path; sub(/.*\//, "", b); return b }
function ours(command,    w, n, exe, i, script) {
    n = split(command, w, /[ \t]+/)
    if (n == 0) return 0
    exe = w[1]
    if (base(exe) ~ /^(cargo|rustc|cargo-nextest|una-bench)$/) return 1
    if (base(exe) == "una" && exe ~ /(^|\/)targets?\/([^\/]+\/)*(debug|release)\/una$/) return 1
    # Python from a framework build shows as .../Python.app/Contents/MacOS/Python.
    if (tolower(base(exe)) !~ /^(bash|sh|zsh|dash|perl|python|python3(\.[0-9]+)?)$/) return 0
    for (i = 2; i <= n; i++) {
        if (w[i] == "-c") return 0
        # The una-bench harness: `-m harness` or a module under it (`-m harness.bench.run`).
        if (w[i] == "-m") return (i < n && w[i + 1] ~ /^harness(\.|$)/)
        if (w[i] !~ /^-/) break
    }
    if (i > n) return 0
    script = w[i]
    return script ~ /(^|\/)ops\/(pr-check|merge)\.sh$/ || script ~ /(^|\/)scripts\/check\.py$/ \
        || base(script) ~ /^(pr-check\.sh|release-gates\.sh)$/ \
        || script ~ /(^|\/)(benchmarks\/compute\/)?levenshtein\/(run|weekly)\.py$/
}
AWK
}

quiet_clock() { date +%s; }
quiet_sleep() { sleep "$1"; }

# Whether one reading is quiet: idle, load1 and cpus are numbers, idle >= QUIET_IDLE_MIN,
# 2 * load1 < cpus, and ours (its status in ours_status) was read and is empty. Prints the reason
# when it is not.
quiet_judge() { # idle load1 cpus ours_status ours
    local idle=$1 load1=$2 cpus=$3 ours_status=$4 ours=$5 number='^[0-9]+(\.[0-9]+)?$'
    if ! [[ $idle =~ $number ]]; then
        echo "the idle time cannot be read"
    elif ! [[ $load1 =~ $number ]]; then
        echo "the load average cannot be read"
    elif ! [[ $cpus =~ ^[1-9][0-9]*$ ]]; then
        echo "the number of CPUs cannot be read"
    elif [ "$ours_status" != 0 ]; then
        echo "the process list cannot be read"
    elif ! awk -v x="$idle" -v m=$QUIET_IDLE_MIN 'BEGIN { exit !(x + 0 >= m) }'; then
        echo "idle under ${QUIET_IDLE_MIN}%"
    elif ! awk -v l="$load1" -v c="$cpus" 'BEGIN { exit !(2 * l < c) }'; then
        echo "load1 not under half the CPUs"
    elif [ -n "$ours" ]; then
        echo "a build or check of ours runs"
    else
        return 0
    fi
    return 1
}

# Waits until the machine is quiet before gate $1, appending each reading to the log $2 and
# printing it. Status 0 when two consecutive readings were quiet; 1 when the limit passed first
# (QUIET_LIMIT, from quiet_limit, which the caller ran). QUIET_RESULT holds the last line.
quiet_wait() {
    local gate=$1 log=$2 start now idle load1 cpus ours ours_status why line ok=0 check=0
    start=$(quiet_clock)
    while :; do
        if [ -n "${QUIET_DEADLINE:-}" ] && [ "$(quiet_clock)" -ge "$QUIET_DEADLINE" ]; then
            QUIET_RESULT="release gates: could not run $gate: the run's deadline for a quiet machine has passed ($check checks, UNA_GATES_QUIET_DEADLINE $QUIET_DEADLINE, #2780); not a PASS"
            printf '%s\n' "$QUIET_RESULT" | tee -a "$log"
            return 1
        fi
        check=$((check + 1))
        idle=$(quiet_idle)
        load1=$(quiet_load1)
        cpus=$(quiet_cpus)
        ours=$(quiet_ours)
        ours_status=$?
        ours=$(printf '%s' "$ours" | tr '\n' ';')
        now=$(quiet_clock)
        if why=$(quiet_judge "$idle" "$load1" "$cpus" "$ours_status" "$ours"); then
            ok=$((ok + 1))
            why=quiet
        else
            ok=0
            why="not quiet: $why"
        fi
        line="release gates: quiet machine before $gate (#2780): check $check at $(date -u +%Y-%m-%dT%H:%M:%SZ), $((now - start))s of ${QUIET_LIMIT}s: idle=${idle:-?}% load1=${load1:-?} cpus=${cpus:-?} ours=[${ours}]: $why; consecutive $ok of 2"
        printf '%s\n' "$line" | tee -a "$log"
        if [ $ok -ge 2 ]; then
            QUIET_RESULT="release gates: the machine is quiet before $gate after $((now - start))s ($check checks, #2780)"
            printf '%s\n' "$QUIET_RESULT" | tee -a "$log"
            return 0
        fi
        if [ $((now - start + QUIET_INTERVAL)) -gt "$QUIET_LIMIT" ]; then
            QUIET_RESULT="release gates: could not run $gate: the machine was not quiet within $((QUIET_LIMIT / 60)) minutes ($check checks, UNA_GATES_QUIET_MINUTES, #2780); not a PASS"
            printf '%s\n' "$QUIET_RESULT" | tee -a "$log"
            return 1
        fi
        quiet_sleep $QUIET_INTERVAL
    done
}
