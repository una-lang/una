#!/bin/bash
# The gates of a night of the daily train (#2694; docs/release-gates.md §4, "The daily train"),
# for scripts/release-gates.sh SHA OUT $(scripts/night-gates.sh).
#
# The night runs the class Q gates on the gate machine, and every class F gate whose verdict does
# not yet come from a hosted workflow under §1 rule 4: each gate of scripts/gate-classes.txt whose
# source is `mac`. A gate kept for the night keeps what it needs from another gate: hunt keeps
# formal, whose pinned Lean it uses (§2, "The order").
#
# Output, on stdout, one line: the gates of the night in the order of the list ALL of
# scripts/release-gates.sh, or an empty line when the night is every required gate, which
# scripts/release-gates.sh runs when no gate is named. On stderr, one line that says which.
#   - With --stable (the cut of Friday, the stable candidate): always the empty line. The stable
#     candidate runs every gate, with no carry (§1 rule 2).
#   - Otherwise: the empty line while no gate is hosted, as on 2026-12-14 (every class F gate
#     still runs on the gate machine, §2: "until then the nightly run runs every gate on the
#     Mac"). A night that names only some gates ends INCOMPLETE in scripts/release-gates.sh's
#     verdict; it is the record of its class Q gates, and a release still needs every required gate
#     on its gated commit (rule 2): the carry of #2085 is what lets a hosted verdict stand there.
# Exit code: 0, or 2 for a usage error or a list that does not match ALL (fail closed: a gate
# missing from the list, unknown, repeated, out of order, of an unknown class or source, or hosted
# where it may not be).
#
# Usage: scripts/night-gates.sh [--stable]
set -u
export LC_ALL=C
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
LIST=${UNA_GATE_CLASSES:-$here/gate-classes.txt}
GATES_SCRIPT=${UNA_RELEASE_GATES_SCRIPT:-$here/release-gates.sh}

stable=0
case $# in
    0) ;;
    1) [ "$1" = --stable ] || { echo "usage: scripts/night-gates.sh [--stable]" >&2; exit 2; }; stable=1 ;;
    *) echo "usage: scripts/night-gates.sh [--stable]" >&2; exit 2 ;;
esac

fail() { echo "night gates: $*" >&2; exit 2; }

# ALL, from its one line in scripts/release-gates.sh.
all_line=$(grep -E '^ALL=\(' "$GATES_SCRIPT" 2> /dev/null) || fail "no line ALL=(...) in $GATES_SCRIPT"
[ "$(printf '%s\n' "$all_line" | wc -l | tr -d ' ')" = 1 ] || fail "more than one line ALL=(...) in $GATES_SCRIPT"
all_line=${all_line#ALL=(}
all_line=${all_line%)}
read -r -a ALL <<< "$all_line"
[ ${#ALL[@]} -gt 0 ] || fail "ALL lists no gate in $GATES_SCRIPT"

# The list, checked against ALL line by line.
[ -f "$LIST" ] || fail "no list $LIST"
NEVER_HOSTED=" clone deps build release reproducible toolchain-free "
names=() sources=()
i=0
while read -r gate class source extra; do
    case $gate in '' | '#'*) continue ;; esac
    [ -z "$extra" ] && [ -n "$source" ] || fail "$LIST: the line of $gate is not: gate class source"
    [ $i -lt ${#ALL[@]} ] || fail "$LIST: $gate is not a gate of ALL, or comes after its last"
    [ "$gate" = "${ALL[$i]}" ] || fail "$LIST: $gate where ALL has ${ALL[$i]} (the list follows ALL, in order)"
    case $class in F | Q | FQ | setup) ;; *) fail "$LIST: $gate has the class $class, not F, Q, FQ or setup" ;; esac
    [ "$class" != setup ] || [ "$gate" = clone ] || fail "$LIST: only clone has the class setup"
    case $source in
        mac) ;;
        hosted)
            [ "$class" = F ] || fail "$LIST: $gate is of class $class; only a class F gate may be hosted (its class Q part stays on the Mac)"
            case $NEVER_HOSTED in *" $gate "*) fail "$LIST: $gate always runs on the gate machine, never hosted (docs/release-gates.md §1 rule 2)" ;; esac
            ;;
        *) fail "$LIST: $gate has the source $source, not mac or hosted" ;;
    esac
    names+=("$gate") sources+=("$source")
    i=$((i + 1))
done < "$LIST"
[ $i = ${#ALL[@]} ] || fail "$LIST: ${ALL[$i]} of ALL is missing"

if [ $stable = 1 ]; then
    echo "night gates: the stable candidate runs every required gate, with no carry" >&2
    echo
    exit 0
fi

night=() hosted=()
keep_formal=0
for k in "${!names[@]}"; do
    if [ "${sources[$k]}" = mac ]; then
        night+=("${names[$k]}")
        [ "${names[$k]}" = hunt ] && keep_formal=1
    else
        hosted+=("${names[$k]}")
    fi
done
if [ ${#hosted[@]} = 0 ]; then
    echo "night gates: no gate is hosted yet; the night runs every required gate" >&2
    echo
    exit 0
fi
# hunt keeps formal, whose pinned Lean it uses.
if [ $keep_formal = 1 ]; then
    out=() kept=""
    for gate in "${ALL[@]}"; do
        case " ${night[*]} " in
            *" $gate "*) out+=("$gate") ;;
            *) if [ "$gate" = formal ]; then out+=(formal); kept=" (formal kept for hunt)"; fi ;;
        esac
    done
    night=("${out[@]}")
else
    kept=""
fi
left=()
for gate in "${hosted[@]}"; do
    case " ${night[*]} " in *" $gate "*) ;; *) left+=("$gate") ;; esac
done
echo "night gates: ${#night[@]} of ${#ALL[@]} gates; hosted, so not run tonight: ${left[*]:-none}$kept" >&2
echo "${night[*]}"
