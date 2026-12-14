# The wait for the hosted x86-64 run at each gate that reads it (#2775, docs/release-gates.md §2
# "The hosted x86-64 evidence"), sourced by scripts/release-gates.sh after
# scripts/release-gates-quiet.sh, whose clock (quiet_clock), pause (quiet_sleep) and run deadline
# (QUIET_DEADLINE) it uses.
#
# On the gate machine the gates linux and limits-linux, and the x86-64 legs of release,
# reproducible and toolchain-free, read the evidence of a dispatched run of
# .github/workflows/linux-x86-64.yml on exactly the gated commit (scripts/hosted-evidence.sh,
# which never waits). That run takes over two hours. Before the command of such a gate, the run
# waits here for it to end, so the gates of this machine run while the hosted run does, and only
# the gates that read it wait, each at its own turn:
#   - it lists the commit's runs through the REST API (never GraphQL), as
#     scripts/hosted-evidence.sh does: event workflow_dispatch, head_sha the gated commit;
#   - a successful run: the wait ends and the gate's command reads the evidence, which alone
#     decides whether it passes;
#   - an unfinished run (queued, in progress), or a listing that cannot be read (a call that takes
#     over HOSTED_CALL_LIMIT seconds is stopped and counts as one): it lists again
#     every HOSTED_POLL seconds and prints `release gates: waiting for hosted run N (workflow,
#     job, status), elapsed X` into the gate's log and the run's output at most HOSTED_PROGRESS
#     seconds apart, so a watcher can tell a wait from a hang;
#   - HOSTED_AUTH_LIMIT consecutive listings refused for authentication: could not run, without
#     waiting out the bound;
#   - only failed runs: the gate FAILs with `hosted evidence: FAIL (...)`, without its command;
#   - no run at all: a run dispatched just before (the nightly's readiness check dispatches a
#     missing one) may take minutes to be listed, so it waits HOSTED_APPEAR seconds from the
#     run's first wait; still none then: the gate FAILs the same way;
#   - the bound: one for the whole run, set at its first wait, UNA_GATES_HOSTED_MINUTES (default
#     360, from 5 to 720; any other value is a usage error) later, and never past
#     UNA_GATES_QUIET_DEADLINE when that is set. A gate whose run has not ended by then could not
#     run: no row, so the verdict is INCOMPLETE (exit code 3), never PASS. A later reader lists
#     once more and, when the run is still unfinished, could not run at once.
# Nothing here can pass a gate: a wait that ends lets the gate's own reader judge the evidence;
# every other outcome is a FAIL or a gate that could not run. There is no value that skips the
# wait and reads unfinished evidence. UNA_HOSTED_GH (default gh) and UNA_HOSTED_REPOSITORY
# (default una-lang/una) are scripts/hosted-evidence.sh's, for the tests.

HOSTED_WORKFLOW=linux-x86-64.yml
HOSTED_POLL=60
HOSTED_PROGRESS=300
HOSTED_APPEAR=600
# Each call to GitHub ends within HOSTED_CALL_LIMIT seconds, or is stopped with its process group
# and read as a listing that cannot be read (#2775, review 1 M2): a stalled call must not hold the
# wait past its bound. HOSTED_AUTH_LIMIT consecutive listings refused for authentication (HTTP 401
# or 403 other than a rate limit, or gh logged out) end the wait at once, as could not run: waiting
# out the bound would change nothing (review 1 L4).
HOSTED_CALL_LIMIT=60
HOSTED_AUTH_LIMIT=3
# The default bound (#2777): a leg of the hosted run took up to 189 minutes on 2026-12-06 (an AMD
# EPYC runner, 3 h 10 min with its queueing) and may take up to its job's timeout-minutes of the
# workflow, 350; with HOSTED_APPEAR for the run to be listed, 360 lets every run that GitHub does
# not stop itself end inside the bound. A test keeps it at least that timeout plus HOSTED_APPEAR.
HOSTED_MINUTES_DEFAULT=360
HOSTED_MINUTES_MIN=5
HOSTED_MINUTES_MAX=720

# The limit of the wait in seconds into HOSTED_LIMIT, from UNA_GATES_HOSTED_MINUTES; another value
# is refused (status 1, the reason on stderr). The run's bound is set at its first wait.
hosted_limit() {
    local minutes=${UNA_GATES_HOSTED_MINUTES-$HOSTED_MINUTES_DEFAULT}
    if ! [[ $minutes =~ ^[1-9][0-9]{0,3}$ ]] || [ "$minutes" -lt $HOSTED_MINUTES_MIN ] \
        || [ "$minutes" -gt $HOSTED_MINUTES_MAX ]; then
        echo "release gates: UNA_GATES_HOSTED_MINUTES is the limit of the wait for the hosted x86-64 run, for the whole run, a whole number of minutes from $HOSTED_MINUTES_MIN to $HOSTED_MINUTES_MAX (default $HOSTED_MINUTES_DEFAULT), not '$minutes' (#2775)" >&2
        return 1
    fi
    HOSTED_LIMIT=$((minutes * 60))
    HOSTED_DEADLINE="" HOSTED_FIRST="" HOSTED_ENDED="" HOSTED_STATUS=""
}

# Runs `gh` (UNA_HOSTED_GH) with the arguments, its output on stdout, its errors on stderr, in a
# process group of its own that is killed after HOSTED_CALL_LIMIT seconds (status 124). macOS has
# no `timeout`; perl is on every gate machine.
hosted_gh() {
    perl -e '
        my $limit = shift;
        my $pid = fork;
        die "fork: $!" unless defined $pid;
        if ($pid == 0) { setpgrp(0, 0); exec @ARGV or exit 127; }
        local $SIG{ALRM} = sub { kill "KILL", -$pid; kill "KILL", $pid; exit 124; };
        alarm $limit;
        waitpid($pid, 0);
        exit($? & 127 ? 128 + ($? & 127) : $? >> 8);
    ' "$HOSTED_CALL_LIMIT" "${UNA_HOSTED_GH:-gh}" "$@"
}

# The state of the dispatched runs of the workflow on the commit $1, one line `STATE ID STATUS`:
# success (the newest successful run), running (the newest unfinished run, with its status),
# failed (the newest run, with its conclusion), missing, auth (the listing was refused for
# authentication), or unknown (the listing cannot be read, or took longer than HOSTED_CALL_LIMIT).
hosted_state() {
    local listing errors
    errors=$(mktemp "${TMPDIR:-/tmp}/release-gates-hosted.XXXXXX") || { echo unknown; return 0; }
    if ! listing=$(hosted_gh api "repos/${UNA_HOSTED_REPOSITORY:-una-lang/una}/actions/workflows/$HOSTED_WORKFLOW/runs?head_sha=$1&event=workflow_dispatch&per_page=100" 2> "$errors"); then
        if grep -Eqi 'HTTP 40[13]|Bad credentials|gh auth login|not logged in' "$errors" \
            && ! grep -Eqi 'rate limit' "$errors"; then
            echo auth
        else
            echo unknown
        fi
        rm -f "$errors"
        return 0
    fi
    rm -f "$errors"
    printf '%s' "$listing" | python3 -I -c '
import json, sys
sha = sys.argv[1]
try:
    runs = json.load(sys.stdin)["workflow_runs"]
    runs = [r for r in runs if isinstance(r, dict) and r.get("event") == "workflow_dispatch"
            and r.get("head_sha") == sha and isinstance(r.get("id"), int)]
except (ValueError, KeyError, TypeError):
    sys.exit(3)
def word(value):
    value = str(value or "none")
    return value if value.replace("_", "").isalnum() else "other"
newest = lambda rs: max(rs, key=lambda r: r["id"])
ok = [r for r in runs if r.get("status") == "completed" and r.get("conclusion") == "success"]
live = [r for r in runs if r.get("status") != "completed"]
if ok:
    print("success", newest(ok)["id"], "success")
elif live:
    run = newest(live)
    print("running", run["id"], word(run.get("status")))
elif runs:
    run = newest(runs)
    print("failed", run["id"], word(run.get("conclusion")))
else:
    print("missing")
' "$1" 2> /dev/null || echo unknown
}

# The job of the run $1 that has not ended yet (the first listed), else `-`: for the progress line.
hosted_job() {
    hosted_gh api "repos/${UNA_HOSTED_REPOSITORY:-una-lang/una}/actions/runs/$1/jobs?per_page=100" 2> /dev/null \
        | python3 -I -c '
import json, sys
try:
    jobs = [j for j in json.load(sys.stdin)["jobs"] if isinstance(j, dict) and j.get("status") != "completed"]
except (ValueError, KeyError, TypeError):
    jobs = []
name = " ".join(str(jobs[0].get("name") or "-").split())[:60] if jobs else "-"
print(name.replace("(", "[").replace(")", "]").replace(",", ";"))
' 2> /dev/null || echo -
}

# Seconds as `XhYYmZZs`, or `YmZZs` under an hour.
hosted_elapsed() {
    if [ "$1" -ge 3600 ]; then
        printf '%dh%02dm%02ds' $(($1 / 3600)) $(($1 % 3600 / 60)) $(($1 % 60))
    else
        printf '%dm%02ds' $(($1 / 60)) $(($1 % 60))
    fi
}

# Waits, before gate $1, for the hosted run of SHA to end, appending each line to the log $2 and
# printing it. Status 0: the run succeeded, the gate's command reads the evidence; 1: it had not
# ended by the run's bound, the gate could not run; 2: no successful run can come (only failed
# runs, or none appeared), the gate FAILs. HOSTED_RESULT holds the last line.
hosted_wait() {
    local gate=$1 log=$2 start now state id status last="" line auth=0 pause
    if [ -n "$HOSTED_ENDED" ]; then
        HOSTED_RESULT="release gates: the hosted run $HOSTED_ENDED of $SHA has ended with success; $gate reads its evidence (#2775)"
        printf '%s\n' "$HOSTED_RESULT" | tee -a "$log"
        HOSTED_STATUS=0
        return 0
    fi
    start=$(quiet_clock)
    if [ -z "$HOSTED_DEADLINE" ]; then
        HOSTED_FIRST=$start
        HOSTED_DEADLINE=$((start + HOSTED_LIMIT))
        if [ -n "${QUIET_DEADLINE:-}" ] && [ "$QUIET_DEADLINE" -lt "$HOSTED_DEADLINE" ]; then
            HOSTED_DEADLINE=$QUIET_DEADLINE
        fi
    fi
    while :; do
        read -r state id status <<< "$(hosted_state "$SHA")"
        now=$(quiet_clock)
        if [ "$state" = auth ]; then
            auth=$((auth + 1))
            if [ $auth -ge $HOSTED_AUTH_LIMIT ]; then
                HOSTED_RESULT="release gates: could not run $gate: GitHub refused $auth consecutive listings of the hosted runs for authentication (HTTP 401 or 403, or gh logged out), after $(hosted_elapsed $((now - start))) of waiting; log gh in again and run the gate (#2775); not a PASS"
                printf '%s\n' "$HOSTED_RESULT" | tee -a "$log"
                HOSTED_STATUS=1
                return 1
            fi
        else
            auth=0
        fi
        case $state in
            success)
                HOSTED_ENDED=$id
                HOSTED_RESULT="release gates: the hosted run $id of $SHA ($HOSTED_WORKFLOW) has ended with success, after $(hosted_elapsed $((now - start))) of waiting before $gate; $gate reads its evidence (#2775)"
                printf '%s\n' "$HOSTED_RESULT" | tee -a "$log"
                HOSTED_STATUS=0
                return 0
                ;;
            failed)
                HOSTED_RESULT="hosted evidence: FAIL ($gate of $SHA: the dispatched run $id of $HOSTED_WORKFLOW ended $status, and no run of the commit succeeded or is still running; after a fix, dispatch it again, #2775)"
                printf '%s\n' "$HOSTED_RESULT" | tee -a "$log"
                HOSTED_STATUS=2
                return 2
                ;;
            missing)
                if [ $((now - HOSTED_FIRST)) -ge $HOSTED_APPEAR ]; then
                    HOSTED_RESULT="hosted evidence: FAIL ($gate of $SHA: no dispatched run of $HOSTED_WORKFLOW on this commit, none appeared within ${HOSTED_APPEAR}s of the run's first wait; dispatch it on the branch whose head is $SHA, #2775)"
                    printf '%s\n' "$HOSTED_RESULT" | tee -a "$log"
                    HOSTED_STATUS=2
                    return 2
                fi
                ;;
        esac
        if [ "$now" -ge "$HOSTED_DEADLINE" ]; then
            HOSTED_RESULT="release gates: could not run $gate: the hosted run ${id:-of $SHA} ($HOSTED_WORKFLOW) is still ${status:-$state} at the run's bound, after $(hosted_elapsed $((now - start))) of waiting (UNA_GATES_HOSTED_MINUTES, UNA_GATES_QUIET_DEADLINE, #2775); not a PASS"
            printf '%s\n' "$HOSTED_RESULT" | tee -a "$log"
            HOSTED_STATUS=1
            return 1
        fi
        # The progress line: at the first listing, then whenever HOSTED_PROGRESS seconds have passed
        # since the last; the pause below never sleeps past the time the next one is due (review 1
        # L1), so a slow listing delays a line by that listing's time at most (HOSTED_CALL_LIMIT).
        if [ -z "$last" ] || [ $((now - last)) -ge $HOSTED_PROGRESS ]; then
            case $state in
                running) line="release gates: waiting for hosted run $id ($HOSTED_WORKFLOW, $(hosted_job "$id"), $status), elapsed $(hosted_elapsed $((now - start))), before $gate (#2775)" ;;
                missing) line="release gates: waiting for hosted run (none listed yet) ($HOSTED_WORKFLOW, -, missing), elapsed $(hosted_elapsed $((now - start))), before $gate (#2775)" ;;
                auth) line="release gates: waiting for hosted run (the listing was refused for authentication) ($HOSTED_WORKFLOW, -, auth), elapsed $(hosted_elapsed $((now - start))), before $gate (#2775)" ;;
                *) line="release gates: waiting for hosted run (the listing cannot be read) ($HOSTED_WORKFLOW, -, unknown), elapsed $(hosted_elapsed $((now - start))), before $gate (#2775)" ;;
            esac
            printf '%s\n' "$line" | tee -a "$log"
            last=$now
        fi
        # The pause: HOSTED_POLL, cut to the bound and to the next progress line's due time.
        pause=$HOSTED_POLL
        [ $((HOSTED_DEADLINE - now)) -ge $pause ] || pause=$((HOSTED_DEADLINE - now))
        [ $((last + HOSTED_PROGRESS - now)) -ge $pause ] || pause=$((last + HOSTED_PROGRESS - now))
        [ $pause -ge 1 ] || pause=1
        quiet_sleep $pause
    done
}
