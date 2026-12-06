#!/bin/sh
# The host-path scan of the Linux hunt gate's evidence (scripts/hunt-linux.sh, #793, #2580).
#
# The gate's container can read its mounts' host paths, so the evidence it leaves in OUT must
# not hold any PATH given (the checkout's path and the caller's home): no personal path is
# published with it. The evidence is written by the gate's runs, hostile programs among them,
# so the scan refuses, before it reads anything, any entry of OUT that is neither a regular
# file, a directory nor a symbolic link: a FIFO, a socket or a device. A confined run can make
# a FIFO in its own directory, and `grep -r` on macOS reads one and blocks forever (#2580); the
# gate fails on it, naming it, rather than hang or skip it. The scan itself also skips such
# files (`-D skip`, in BSD and GNU grep alike), so one made after the check cannot hang it
# either. Symbolic links are not followed: neither grep follows them in a recursive scan.
#
# Exit status: 0 when the evidence is clean; 1 when it is not, or cannot be read, with the
# reason on standard output, one line; 2 on a usage error. Every failure fails closed.
#
# Usage: scripts/hunt-evidence-scan.sh OUT PATH...
set -eu

[ "$#" -ge 2 ] || {
    echo "usage: scripts/hunt-evidence-scan.sh OUT PATH..." >&2
    exit 2
}
out=$1
shift
[ -d "$out" ] && [ ! -L "$out" ] || {
    echo "the evidence $out is not a directory"
    exit 1
}

# The special files, by lstat only: find opens none of them.
special=$(find "$out" ! -type f ! -type d ! -type l -print) || {
    echo "the evidence in $out could not be listed for special files"
    exit 1
}
if [ -n "$special" ]; then
    first=$(printf '%s\n' "$special" | sed -n 1p)
    echo "the evidence in $out holds a special file (a FIFO, a socket or a device): $first"
    exit 1
fi

for path in "$@"; do
    [ -n "$path" ] || {
        echo "an empty host path to scan for"
        exit 1
    }
    status=0
    LC_ALL=C grep -r -q -F -D skip -- "$path" "$out" || status=$?
    case $status in
        0)
            echo "the evidence in $out holds the host path $path"
            exit 1
            ;;
        1) ;;
        *)
            echo "the scan of the evidence in $out for host paths failed (grep status $status)"
            exit 1
            ;;
    esac
done
