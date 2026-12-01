#!/bin/sh
# The linker that scripts/release.sh gives rustc on Linux (`-C linker`, #1953): it runs the C
# compiler driver (`cc`, or UNA_LINK_TRACE_CC) with rustc's arguments, unchanged, and asks GNU ld
# to trace every name of scripts/no-libm.txt (`-Wl,--trace-symbol=NAME`), which changes no byte
# of the output. ld writes, on its standard error, one line for each input file of the link that
# refers to or defines a traced name; a linked archive member is named `archive(member)`. Those
# lines go to a new file in UNA_LINK_TRACE_DIR, the link trace, which scripts/no-libm.sh
# --link-trace reads: its first line is `output: PATH`, the file the link wrote (rustc's `-o`,
# made absolute), its second `traced: NAME...`, the names traced (those of the list, then their
# versioned names, scripts/libm-versioned.sh), then one line per traced input, `reference NAME
# FILE` or `definition NAME FILE`, FILE made absolute against the link's directory, and last
# `end: N`, the number of lines before it. Every other line of ld's standard
# error is passed on to rustc's, so that its warnings stay what they were. The exit status is
# the driver's.
#
# It fails closed: no UNA_LINK_TRACE_DIR, or no name to trace, stops the link (exit 2).
set -u

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
dir=${UNA_LINK_TRACE_DIR:-}
if [ -z "$dir" ] || [ ! -d "$dir" ]; then
    echo "link-trace: UNA_LINK_TRACE_DIR names no directory for the link trace" >&2
    exit 2
fi
names=$(sed 's/#.*//' "$root/scripts/no-libm.txt" 2> /dev/null | awk 'NF { print $1 }')
if [ -z "$names" ]; then
    echo "link-trace: no name to trace in $root/scripts/no-libm.txt" >&2
    exit 2
fi

# The output file: the argument after `-o`, given directly or in a response file (`@FILE`, one
# argument per line, which rustc writes when the command line is too long).
out=""
prev=""
for arg in "$@"; do
    if [ "$prev" = -o ]; then out=$arg; fi
    case $arg in
    @*)
        if [ -z "$out" ] && [ -f "${arg#@}" ]; then
            out=$(awk 'prev == "-o" { print; exit } { prev = $0 }' "${arg#@}")
        fi
        ;;
    esac
    prev=$arg
done
case $out in
'' | /*) ;;
*) out=$(pwd)/$out ;;
esac

# The trace is GNU ld's (#2340, #2353). rust-lld, which rustc uses by default for
# x86_64-unknown-linux-gnu, and gold write their --trace-symbol lines in other shapes or places,
# so a link through them would leave an empty trace. Any `-fuse-ld=` but `bfd`, and rustc's
# directory of its lld wrapper (`-B.../gcc-ld`), given directly or in a response file, are
# refused here; callers pass `-C linker-features=-lld`. Then, after the link, an executable's
# trace must hold GNU ld's line for `__libc_start_main`, which the start-up object of every glibc
# executable refers to: a trace without it was not written by GNU ld, and is refused whatever
# linker wrote it. A shared object (`-shared`, such as a proc macro) has no such reference.
refuse_linker() {
    case $1 in
    -fuse-ld=bfd) ;;
    -fuse-ld=*)
        echo "link-trace: the link would use ${1#-fuse-ld=}, whose trace this script cannot read; link with GNU ld (rustc -C linker-features=-lld)" >&2
        exit 2
        ;;
    -B*/gcc-ld | -B*/gcc-ld/)
        echo "link-trace: the link would use rustc's lld wrapper ($1), whose trace this script cannot read; link with GNU ld (rustc -C linker-features=-lld)" >&2
        exit 2
        ;;
    esac
}
shared=0
for arg in "$@"; do
    refuse_linker "$arg"
    [ "$arg" = -shared ] && shared=1
    case $arg in
    @*)
        if [ -f "${arg#@}" ]; then
            while IFS= read -r line || [ -n "$line" ]; do
                # rustc quotes an argument of a response file when it needs to.
                line=${line#\"}
                line=${line%\"}
                refuse_linker "$line"
                [ "$line" = -shared ] && shared=1
            done < "${arg#@}"
        fi
        ;;
    esac
done
sentinel=__libc_start_main

trace=$(mktemp "$dir/link.XXXXXX") || {
    echo "link-trace: cannot make a file in $dir" >&2
    exit 2
}
# The versioned names of the list that the host's libm.so.6 and libc.so.6 define (#2239, review
# 1 of #2552, M1): an object may refer to `sin@GLIBC_2.17` by that name, and GNU ld reports
# such a reference only to --trace-symbol=sin@GLIBC_2.17. They are traced too, and the
# `traced:` line holds them after the bare names.
versioned=$("$root/scripts/libm-versioned.sh") || {
    echo "link-trace: no versioned names of the C math library to trace (scripts/libm-versioned.sh)" >&2
    exit 2
}
for name in $names $versioned; do
    set -- "$@" "-Wl,--trace-symbol=$name"
done
set -- "$@" "-Wl,--trace-symbol=$sentinel"
# The directory the link runs in: GNU ld names the inputs it was given by a relative path (the
# crate's own objects) relative to it, and the trace makes every path absolute against it, so
# that scripts/no-libm.sh never reads a file of its own directory in its place (review 1 of
# #2552, L3).
cwd=$(pwd -P) || {
    echo "link-trace: cannot name the directory of the link" >&2
    exit 2
}
"${UNA_LINK_TRACE_CC:-cc}" "$@" 2> "$trace.err"
status=$?
# The trace is written whole or the link fails (review 1 of #2552, L1): each step's status is
# checked, and the last line, `end: N`, counts the N lines before it, so that a trace cut short
# (a full disk) is refused by scripts/no-libm.sh.
written=1
# A line of this script's own after ld's: when it cannot be written, or is not the last line,
# what ld wrote may be cut short too (a full disk).
printf 'link-trace: end of the trace\n' >> "$trace.err" || written=0
[ "$(tail -n 1 "$trace.err")" = "link-trace: end of the trace" ] || written=0
# ld's lines, picked in a step of their own so that a failure of sed is seen (review 2 of
# #2552, L2), then made absolute.
sed -n -e 's/^[^ :]*: \(.*\): reference to \([^ ]*\)$/reference \2 \1/p' \
    -e 's/^[^ :]*: \(.*\): definition of \([^ ]*\)$/definition \2 \1/p' "$trace.err" > "$trace.lines" || written=0
[ "$written" = 1 ] && {
    printf 'output: %s\n' "$out" \
        && printf 'traced: %s\n' "$(printf '%s\n' $names $versioned | tr '\n' ' ' | sed 's/ $//')" \
        && awk -v cwd="$cwd" '{
            file = substr($0, length($1) + length($2) + 3)
            if (substr(file, 1, 1) != "/") file = cwd "/" file
            print $1 " " $2 " " file
        }' "$trace.lines"
} > "$trace.body" || written=0
if [ "$written" = 1 ]; then
    lines=$(wc -l < "$trace.body" | tr -d ' ') && [ -n "$lines" ] \
        && { cat "$trace.body" && printf 'end: %s\n' "$lines"; } > "$trace" || written=0
fi
grep -v -e '^[^ :]*: .*: reference to [^ ]*$' -e '^[^ :]*: .*: definition of [^ ]*$' \
    -e '^link-trace: end of the trace$' "$trace.err" >&2
rm -f "$trace.err" "$trace.lines" "$trace.body"
if [ "$written" = 0 ]; then
    echo "link-trace: the trace of $out could not be written whole to $trace" >&2
    rm -f "$trace"
    exit 2
fi
if [ "$status" = 0 ] && [ "$shared" = 0 ] && ! grep -q "^reference $sentinel " "$trace"; then
    echo "link-trace: the trace of $out holds no reference to $sentinel, which GNU ld writes for every glibc executable; the link was not traced by GNU ld (#2353)" >&2
    exit 2
fi
exit "$status"
