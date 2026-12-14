#!/bin/bash
# The build stamp of the daily train (#2694; ADR 0139, amendment of 2026-12-13, rule 2;
# docs/release-gates.md §4): `<channel>.<YYYYMMDD>.<sha>`, given at build time in UNA_BUILD_STAMP,
# so that main gets no daily commit. The channel is `candidate` (the daily cut) or `stable` (the
# cut of Friday); `nightly` is refused until the Owner decides on a nightly channel (#2695,
# decision 49). The date is the cut's, in UTC, a calendar date from 2000; the sha is the full
# 40-digit lowercase commit. crates/una-cli/src/build_stamp.rs applies the same rules to the build,
# and its test holds this script to the same cases.
#
# Usage:
#   scripts/build-stamp.sh make CHANNEL SHA [YYYYMMDD]   prints the stamp (the date: today, UTC)
#   scripts/build-stamp.sh check STAMP [SHA]             exit 0 when STAMP is in its form and, with
#                                                        SHA, names that commit; else 2, the cause
#                                                        on stderr
# Sourced (scripts/release-gates.sh, scripts/local-release.sh), it defines build_stamp_check and
# build_stamp_make and runs nothing.

# build_stamp_check STAMP [SHA]: 0 when STAMP is a stamp (of SHA, when given), else 1 with the
# cause on stderr. Runs no program.
build_stamp_check() {
    local stamp=$1 want=${2:-} form channel date sha rest year month day days
    form='the form is <channel>.<YYYYMMDD>.<sha>, as candidate.20261214.<40 hex digits>'
    case $stamp in
        *[!abcdefghijklmnopqrstuvwxyz0123456789.]* | '')
            echo "build stamp: '$stamp' is not in its form: $form" >&2
            return 1
            ;;
    esac
    IFS=. read -r channel date sha rest <<< "$stamp"
    if [ -n "$rest" ] || [ -z "$sha" ] || [ "$stamp" != "$channel.$date.$sha" ]; then
        echo "build stamp: '$stamp' has not 3 fields: $form" >&2
        return 1
    fi
    case $channel in
        candidate | stable) ;;
        nightly)
            echo "build stamp: the channel nightly is carried by no build until the Owner decides on a nightly channel (#2695, ADR 0139 amendment of 2026-12-13)" >&2
            return 1
            ;;
        *)
            echo "build stamp: the channel '$channel' is not candidate or stable: $form" >&2
            return 1
            ;;
    esac
    days=0
    if [[ $date =~ ^[0123456789]{8}$ ]]; then
        year=$((10#${date:0:4})) month=$((10#${date:4:2})) day=$((10#${date:6:2}))
        case $month in
            1 | 3 | 5 | 7 | 8 | 10 | 12) days=31 ;;
            4 | 6 | 9 | 11) days=30 ;;
            2)
                days=28
                if { [ $((year % 4)) = 0 ] && [ $((year % 100)) != 0 ]; } || [ $((year % 400)) = 0 ]; then
                    days=29
                fi
                ;;
        esac
        [ "$year" -ge 2000 ] || days=0
    fi
    if [ "$days" = 0 ] || [ "$day" -lt 1 ] || [ "$day" -gt "$days" ]; then
        echo "build stamp: the date '$date' is not a calendar date YYYYMMDD: $form" >&2
        return 1
    fi
    if ! [[ $sha =~ ^[0123456789abcdef]{40}$ ]]; then
        echo "build stamp: the commit '$sha' is not 40 lowercase hexadecimal digits: $form" >&2
        return 1
    fi
    if [ -n "$want" ] && [ "$sha" != "$want" ]; then
        echo "build stamp: '$stamp' names the commit $sha, not $want" >&2
        return 1
    fi
    return 0
}

# build_stamp_make CHANNEL SHA [YYYYMMDD]: prints the stamp, checked; 1 when it is not one.
build_stamp_make() {
    local stamp
    stamp="$1.${3:-$(date -u +%Y%m%d)}.$2"
    build_stamp_check "$stamp" || return 1
    printf '%s\n' "$stamp"
}

if [ "${BASH_SOURCE[0]}" = "$0" ]; then
    set -u
    case ${1:-} in
        make)
            [ $# -ge 3 ] && [ $# -le 4 ] || { echo "usage: scripts/build-stamp.sh make CHANNEL SHA [YYYYMMDD]" >&2; exit 2; }
            build_stamp_make "$2" "$3" ${4+"$4"} || exit 2
            ;;
        check)
            [ $# -ge 2 ] && [ $# -le 3 ] || { echo "usage: scripts/build-stamp.sh check STAMP [SHA]" >&2; exit 2; }
            build_stamp_check "$2" ${3+"$3"} || exit 2
            ;;
        *)
            echo "usage: scripts/build-stamp.sh make CHANNEL SHA [YYYYMMDD] | check STAMP [SHA]" >&2
            exit 2
            ;;
    esac
fi
