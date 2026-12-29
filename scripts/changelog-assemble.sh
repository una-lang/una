#!/bin/sh
# Assembles the changelog fragments into CHANGELOG.md (#744, CONTRIBUTING.md, docs/release-gates.md
# §4). A pull request never edits CHANGELOG.md's `## Unreleased` section: it adds one fragment,
# changelog.d/<issue>-<slug>.md. Two pull requests then never change the same lines, so merging
# one never makes the other conflict.
#
# A fragment is exactly three lines (ADR 0144 G9, #2888):
#   - **Title** (#<issue>…). Details.          one bullet, which names its issue first
#   editions: <editions it changes, or none>  such as `0.4, 0.5`: each `0.N` once, ascending
#   kind: <kinds of the change, or none>      one or more of the kinds below, comma separated
# The kinds are those of ADR 0144 G9 ("What counts as a change"): U7007, unsettled point,
# soundness fix, security fix, conformance fix, solver, stricter, looser, report or Core export
# (a key or value of the report or the Core export). A fragment with an edition and `kind: none`
# is refused, and so is one with a kind and `editions: none`.
#
# The release pull request runs this script. It checks every fragment, writes their bullets under
# `## Unreleased` in a fixed order (the issue number, then the file name) and under the heading
# that their fields name, and removes the fragments; the release then renames `## Unreleased` to
# `## v<version>` as before. A fragment that names editions goes under the heading of each:
# "### Stable editions `0.1` and `0.2`: changes that may need edits" for `0.1` or `0.2`, and
# "### Edition `0.N` preview: changes that may need edits" for any other; one with
# `editions: none` goes under "### Other changes". The headings come in that order, editions
# ascending, and a heading with no bullet is not written. The order depends only on the file
# names and the fields, so two runs on the same fragments give the same bytes.
#
# The commit that makes `0.3`, `0.4` and `0.5` stable (ADR 0144) must also change this script, so that
# their fragments go under a heading "### Stable editions ...": the preview gate reads the evidence
# of a stable edition under that heading alone (docs/release-gates.md, "The stable mode").
#
#   --check   checks the fragments and that `## Unreleased` is empty, and changes nothing
#
# Exit code: 0 done, 1 a fragment out of shape or a non-empty `## Unreleased`, 2 a usage error.
#
# Usage: scripts/changelog-assemble.sh [--check] [ROOT]
set -eu

check=no
if [ "${1:-}" = --check ]; then
    check=yes
    shift
fi
[ $# -le 1 ] || {
    echo "usage: scripts/changelog-assemble.sh [--check] [ROOT]" >&2
    exit 2
}
root=${1:-$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)}
changelog=$root/CHANGELOG.md
fragments=$root/changelog.d

fail() {
    echo "changelog: FAIL ($1)" >&2
    exit 1
}

# The fields of fragment $1 (ADR 0144 G9): prints its editions, one per line (none for none),
# or prints why it is out of shape on standard error and returns 1.
fields() {
    awk '
        function bad(why) { print why > "/dev/stderr"; failed = 1; exit 1 }
        NR == 2 {
            if ($0 !~ /^editions: /) bad("the second line is editions: <the editions it changes, or none>")
            value = substr($0, 11)
            if (value == "none") { editions = "none"; next }
            n = split(value, list, ", ")
            last = ""
            for (i = 1; i <= n; i++) {
                if (list[i] !~ /^0\.[0-9]+$/) bad("editions: lists editions 0.N separated by \", \", or says none")
                split(list[i], part, ".")
                if (last != "" && part[2] + 0 <= last + 0) bad("editions: names each edition once, ascending")
                last = part[2]
            }
            editions = value
        }
        NR == 3 {
            if ($0 !~ /^kind: /) bad("the third line is kind: <the kinds of the change, or none>")
            value = substr($0, 7)
            if (value == "none") { kind = "none"; next }
            n = split(value, list, ", ")
            for (i = 1; i <= n; i++) {
                k = list[i]
                if (k != "U7007" && k != "unsettled point" && k != "soundness fix" && k != "security fix" \
                    && k != "conformance fix" && k != "solver" && k != "stricter" && k != "looser" \
                    && k != "report or Core export")
                    bad("kind: is none, or kinds of ADR 0144 G9 separated by \", \": U7007, unsettled point, soundness fix, security fix, conformance fix, solver, stricter, looser, report or Core export; not " k)
            }
            kind = value
        }
        END {
            if (failed) exit 1
            if (editions != "none" && kind == "none") bad("a fragment that names an edition says its kind, not kind: none (ADR 0144 G9)")
            if (editions == "none" && kind != "none") bad("a fragment with a kind names the editions it changes, not editions: none")
            n = split(editions, list, ", ")
            for (i = 1; i <= n; i++) print list[i]
        }' "$1"
}

[ -f "$changelog" ] || fail "no CHANGELOG.md in $root"
grep -qx '## Unreleased' "$changelog" || fail "CHANGELOG.md has no ## Unreleased heading"

# The `## Unreleased` section holds no entry: entries live in fragments until a release.
entries=$(awk '/^## Unreleased$/ { inside = 1; next } inside && /^## / { exit } inside && NF { print }' "$changelog")
[ -z "$entries" ] || fail "## Unreleased has entries; a pull request adds a fragment in changelog.d/ instead"

# The fragments, in their fixed order: the issue number as a number, then the whole name.
list=""
if [ -d "$fragments" ]; then
    list=$(cd "$fragments" && for f in *; do [ -e "$f" ] && printf '%s\n' "$f"; done | LC_ALL=C sort -t- -k1,1n -k1)
fi
for name in $list; do
    case $name in
        *[!a-z0-9.-]* | .* ) fail "changelog.d/$name: a name is <issue>-<slug>.md, in lower case" ;;
    esac
    issue=${name%%-*}
    slug=${name#*-}
    case $issue in '' | *[!0-9]*) fail "changelog.d/$name: the name starts with the issue number" ;; esac
    case $slug in *.md) ;; *) fail "changelog.d/$name: the name ends in .md" ;; esac
    [ "$slug" != ".md" ] || fail "changelog.d/$name: the name has a slug after the issue number"
    file=$fragments/$name
    [ -f "$file" ] || fail "changelog.d/$name is not a file"
    lines=$(wc -l < "$file" | tr -d ' ')
    [ "$lines" = 3 ] && [ "$(tail -c 1 "$file" | od -An -c | tr -d ' ')" = '\n' ] \
        || fail "changelog.d/$name: a fragment is exactly three lines, the bullet, editions: and kind:, ending in a newline"
    sed -n 1p "$file" | grep -q '^- \*\*[^*].*\*\* (' || fail "changelog.d/$name: the first line is one bullet, - **Title** (#${issue}…"
    sed -n 1p "$file" | grep -q "(#$issue[,)]" || fail "changelog.d/$name: the bullet names its issue first, (#${issue}"
    fields "$file" > /dev/null 2>&1 || fail "changelog.d/$name: $(fields "$file" 2>&1 >/dev/null)"
done
[ "$check" = no ] || exit 0
[ -n "$list" ] || {
    echo "changelog: no fragment to assemble"
    exit 0
}

# The bullets under `## Unreleased`, each under the heading of its fields, then the fragments
# removed. awk reads the bullets from a file, since a -v value cannot hold a newline in every awk.
bullets=$changelog.bullets
tmp=$changelog.tmp
editions=$(for name in $list; do fields "$fragments/$name"; done | grep -v '^none$' | LC_ALL=C sort -u -t. -k1,1n -k2,2n)
{
    stable=""
    for edition in $editions; do
        case $edition in 0.1 | 0.2) stable=yes ;; esac
    done
    if [ -n "$stable" ]; then
        printf '### Stable editions `0.1` and `0.2`: changes that may need edits\n\n'
        for name in $list; do
            if fields "$fragments/$name" | grep -qx '0\.[12]'; then sed -n 1p "$fragments/$name"; fi
        done
        echo
    fi
    for edition in $editions; do
        case $edition in 0.1 | 0.2) continue ;; esac
        printf '### Edition `%s` preview: changes that may need edits\n\n' "$edition"
        for name in $list; do
            if fields "$fragments/$name" | grep -qxF "$edition"; then sed -n 1p "$fragments/$name"; fi
        done
        echo
    done
    other=""
    for name in $list; do
        if [ "$(fields "$fragments/$name")" = none ]; then other="$other $name"; fi
    done
    if [ -n "$other" ]; then
        printf '### Other changes\n\n'
        for name in $other; do sed -n 1p "$fragments/$name"; done
        echo
    fi
} > "$bullets"
awk -v bullets="$bullets" '
    { print }
    /^## Unreleased$/ && !done {
        print ""
        # Every line of the headings and bullets but the last, a blank line: the blank line
        # of the section follows.
        n = 0
        while ((getline line < bullets) > 0) { if (n++) print held; held = line }
        done = 1
    }
' "$changelog" > "$tmp"
mv "$tmp" "$changelog"
rm -f "$bullets"
for name in $list; do
    rm -- "${fragments:?}/$name"
done
echo "changelog: $(printf '%s\n' "$list" | wc -l | tr -d ' ') fragments assembled under ## Unreleased"
