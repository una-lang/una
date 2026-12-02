#!/bin/sh
# The versioned names of the C math library's functions on this Linux host (#2239, review 1 of
# #2552, M1): every `NAME@VERSION` that glibc's libm.so.6 or libc.so.6, as the C compiler driver
# (`cc`, or UNA_LINK_TRACE_CC) resolves them, defines for a NAME of scripts/no-libm.txt, one per
# line, sorted, a default version (`NAME@@VERSION`) written with one `@`. An object can refer to
# such a version by name (Rust's `#[link_name = "sin@GLIBC_2.17"]`, an assembler's `.symver`),
# and GNU ld's --trace-symbol=NAME does not report that reference, while
# --trace-symbol=NAME@VERSION does. scripts/link-trace.sh traces these names too, and
# scripts/no-libm.sh --link-trace requires that every one of them was traced.
#
# Only glibc's versions are listed: a foreign shared library's own tag (`sin@FOO_1`) is not
# traced. Such a library is in the link only if something names it, and scripts/check-release.sh
# holds the packed `una`'s NEEDED entries to scripts/load-commands.txt and
# scripts/load-commands-una.txt (scripts/load-commands.sh), so it cannot be loaded by what ships
# (review 2 of #2552, L1).
#
# It fails closed (exit 2): a library the driver does not resolve to a file, a `readelf` that
# fails, or a libm.so.6 that defines no versioned name of the list.
#
# Usage: scripts/libm-versioned.sh
set -u

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
names=$(sed 's/#.*//' "$root/scripts/no-libm.txt" 2> /dev/null | awk 'NF { print $1 }')
if [ -z "$names" ]; then
    echo "libm-versioned: no name in $root/scripts/no-libm.txt" >&2
    exit 2
fi
tmp=$(mktemp -d "${TMPDIR:-/tmp}/libm-versioned.XXXXXX") || exit 2
trap 'rm -rf "${tmp:?}"' EXIT
printf '%s\n' "$names" > "$tmp/names"
: > "$tmp/versioned"
for library in libm.so.6 libc.so.6; do
    file=$("${UNA_LINK_TRACE_CC:-cc}" "-print-file-name=$library" 2> /dev/null) || file=""
    case $file in
    /*) ;;
    *)
        echo "libm-versioned: the C compiler driver resolves no file for $library" >&2
        exit 2
        ;;
    esac
    if [ ! -f "$file" ]; then
        echo "libm-versioned: $file, the driver's $library, is not a file" >&2
        exit 2
    fi
    readelf --dyn-syms -W -- "$file" > "$tmp/syms" 2> "$tmp/err" || {
        echo "libm-versioned: readelf cannot read the dynamic symbols of $file:" >&2
        cat "$tmp/err" >&2
        exit 2
    }
    # `Num: Value Size Type Bind Vis Ndx Name`: the defined ones (Ndx not UND) with a version.
    awk -v namesfile="$tmp/names" -v lib="$library" '
        BEGIN { while ((getline line < namesfile) > 0) listed[line] = 1 }
        $1 ~ /^[0-9]+:$/ && NF >= 8 && $7 != "UND" {
            s = $8
            if (index(s, "@") == 0) next
            base = substr(s, 1, index(s, "@") - 1)
            version = substr(s, index(s, "@") + 1)
            sub(/^@/, "", version)
            if ((base in listed) && version != "") { print base "@" version; if (lib == "libm.so.6") m = 1 }
        }
        END { if (lib == "libm.so.6" && !m) exit 1 }
    ' "$tmp/syms" >> "$tmp/versioned" || {
        echo "libm-versioned: $file defines no versioned name of scripts/no-libm.txt" >&2
        exit 2
    }
done
LC_ALL=C sort -u "$tmp/versioned"
