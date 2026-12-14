#!/bin/sh
# Moves a built Z3 library between a cache directory of scripts/build-z3.sh and a directory kept
# from an earlier run (#2777): the hosted x86-64 legs keep the libraries their containers built
# in the GitHub Actions cache, and start the next run from them instead of two builds from
# source. Nothing here builds, downloads or trusts a name: an entry is taken only under the key
# that scripts/build-z3.sh --key gives on this machine (the pinned tarball's digest, each patch's,
# the recipe's, the build script's and the toolchain's), and only when its bytes check:
#   - lib/libz3shell.a, bin/z3, build-record.txt and library.sha256 are regular files, and the
#     entry holds nothing but regular files and directories (no link, device or pipe);
#   - library.sha256 is one SHA-256, the library's own digest;
#   - build-record.txt names that digest (z3_library_sha256), bin/z3's (z3_standalone_sha256) and
#     the tarball's digest that supply-chain/z3.lock pins (z3_source_sha256);
#   - with --target TRIPLE, the library's digest is the one supply-chain/z3.lock records for
#     TRIPLE in its [library] table, the library that ships; a target the lock has no digest for
#     is refused.
# The entry is copied first and the copy is checked, then moved into place in one step, so a
# change of the source after the check reaches nothing. Any failure refuses the whole entry and
# the caller builds from source as before; scripts/z3-library.sh checks library.sha256 again
# before each use, and the release build checks the shipped digest once more (una-z3's build).
#
# Usage: scripts/z3-seed.sh install FROM CACHE [--target TRIPLE]
#          the entry FROM/<key> into CACHE/<key>, unless CACHE already holds a sound one
#        scripts/z3-seed.sh export CACHE TO [--target TRIPLE]
#          the entry CACHE/<key> into TO/<key>, when TO holds no entry of that key yet
#        scripts/z3-seed.sh check ENTRY [--target TRIPLE]
#          the checks alone, on the directory ENTRY, whatever its name
# Exit status: 0 done (or, for check, sound), 1 refused (the reason on stderr), 2 usage, 3 no
# entry of this key to take (nothing was changed). O(size of the entry).
set -u

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
lock="$root/supply-chain/z3.lock"

usage() {
    echo "usage: scripts/z3-seed.sh install FROM CACHE [--target TRIPLE] | export CACHE TO [--target TRIPLE] | check ENTRY [--target TRIPLE]" >&2
    exit 2
}

mode=${1:-}
case $mode in
    install | export) [ "$#" -eq 3 ] || [ "$#" -eq 5 ] || usage; from=$2 to=$3; shift 3 ;;
    check) [ "$#" -eq 2 ] || [ "$#" -eq 4 ] || usage; from=$2 to=""; shift 2 ;;
    *) usage ;;
esac
target=""
if [ "$#" -eq 2 ]; then
    [ "$1" = --target ] && [ -n "$2" ] || usage
    target=$2
fi
case $target in
    *[!A-Za-z0-9_.-]*) usage ;;
esac

refuse() {
    echo "z3-seed: refused: $*" >&2
    exit 1
}
digest() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d ' ' -f 1
    else shasum -a 256 "$1" | cut -d ' ' -f 1; fi
}
is_sha256() {
    case $1 in
        "" | *[!0-9a-f]*) return 1 ;;
    esac
    [ "${#1}" -eq 64 ]
}
# The value of the key $2 of build-record.txt in the entry $1, when exactly one line holds it.
record() {
    [ "$(grep -c "^$2 " "$1/build-record.txt")" = 1 ] || return 1
    sed -n "s/^$2 //p" "$1/build-record.txt"
}

source_sha256=$(sed -n 's/^source_sha256 *= *"\([0-9a-f]*\)"$/\1/p' "$lock")
is_sha256 "$source_sha256" || refuse "supply-chain/z3.lock pins no source_sha256"
shipped=""
if [ -n "$target" ]; then
    shipped=$(sed -n '/^\[library\]$/,/^\[/s/^"'"$target"'" *= *"\([0-9a-f]*\)"$/\1/p' "$lock")
    is_sha256 "$shipped" || refuse "supply-chain/z3.lock records no library digest for $target"
fi

# The checks of the entry $1; prints the library's digest. Status 1 with the reason on stderr.
check_entry() {
    entry=$1
    [ -d "$entry" ] && [ ! -L "$entry" ] || { echo "$entry is not a directory" >&2; return 1; }
    odd=$(find "$entry" ! -type f ! -type d -print 2>/dev/null) || { echo "$entry cannot be read whole" >&2; return 1; }
    [ -z "$odd" ] || { echo "$entry holds an entry that is neither a file nor a directory: $(printf '%s' "$odd" | head -n 1)" >&2; return 1; }
    for file in lib/libz3shell.a bin/z3 build-record.txt library.sha256; do
        [ -f "$entry/$file" ] || { echo "$entry has no $file" >&2; return 1; }
    done
    recorded=$(cat "$entry/library.sha256")
    is_sha256 "$recorded" || { echo "$entry/library.sha256 is not one SHA-256" >&2; return 1; }
    library=$(digest "$entry/lib/libz3shell.a")
    [ "$library" = "$recorded" ] \
        || { echo "lib/libz3shell.a is $library, its library.sha256 says $recorded" >&2; return 1; }
    [ "$(record "$entry" z3_library_sha256)" = "$library" ] \
        || { echo "build-record.txt does not name the library $library once" >&2; return 1; }
    standalone=$(digest "$entry/bin/z3")
    [ "$(record "$entry" z3_standalone_sha256)" = "$standalone" ] \
        || { echo "build-record.txt does not name bin/z3 $standalone once" >&2; return 1; }
    [ "$(record "$entry" z3_source_sha256)" = "$source_sha256" ] \
        || { echo "build-record.txt does not name the source $source_sha256 that supply-chain/z3.lock pins" >&2; return 1; }
    if [ -n "$shipped" ]; then
        [ "$library" = "$shipped" ] \
            || { echo "the library is $library, supply-chain/z3.lock records $shipped for $target" >&2; return 1; }
    fi
    printf '%s\n' "$library"
}

if [ "$mode" = check ]; then
    library=$(check_entry "$from") || refuse "$from"
    echo "z3-seed: $from is sound ($library${target:+, the library of supply-chain/z3.lock for $target})"
    exit 0
fi

key=$("$root/scripts/build-z3.sh" --key) || refuse "scripts/build-z3.sh --key failed"
is_sha256 "$key" || refuse "scripts/build-z3.sh --key gave '$key', not a key"

if [ ! -e "$from/$key" ]; then
    echo "z3-seed: no entry $key in $from; nothing to $mode"
    exit 3
fi
if [ -e "$to/$key" ]; then
    if library=$(check_entry "$to/$key" 2>/dev/null); then
        echo "z3-seed: $to/$key is already in place and sound ($library); kept"
        exit 0
    fi
    [ "$mode" = install ] \
        || refuse "$to/$key is there and does not check; it is not replaced by an export"
fi
mkdir -p "$to" || refuse "cannot create $to"
staged="$to/.seed.$$.$key"
rm -rf "${staged:?}"
trap 'rm -rf "${staged:?}"' EXIT
cp -R "$from/$key" "$staged" || refuse "cannot copy $from/$key"
library=$(check_entry "$staged") || refuse "the entry $key of $from"
if [ -e "$to/$key" ]; then
    # Only install reaches here with an entry in place: one that does not check, which
    # scripts/z3-library.sh would refuse and build again anyway.
    rm -rf "${to:?}/$key" || refuse "cannot set aside $to/$key, which does not check"
fi
mv "$staged" "$to/$key" || refuse "cannot move the checked entry into $to/$key"
trap - EXIT
echo "z3-seed: ${mode}ed $key ($library${target:+, the library of supply-chain/z3.lock for $target}) into $to"
