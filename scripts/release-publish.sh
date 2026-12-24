#!/bin/sh
# Writes the page of a release, OUT/release-notes.md, in the place of the file that
# scripts/release-gates.sh wrote under that name, and prints the command that publishes it
# (#717, #3531, docs/release-gates.md §4). The page holds, in this order:
#   1. the user's notes of the version, BUILT/user-notes.md, with their relative links made links
#      to the files of the tag;
#   2. the version's CHANGELOG section, BUILT/notes.md;
#   3. the validation summary, OUT/summary.md;
#   4. one line that names the commit the archives were built from.
# GitHub takes at most 125,000 characters: on a page of more bytes than that, a link to the
# CHANGELOG of the tag stands in the place of the section, and nothing else is left out. A missing
# or empty part stops the script. The assets are the archives in BUILT with their .sha256 files,
# then the summary as una-<version>-validation.md. A pre-release, a version with a `-` suffix such
# as 0.4.0-alpha.1, is published with --prerelease --latest=false. It publishes nothing.
#
# Usage: scripts/release-publish.sh VERSION OUT BUILT
set -eu

[ $# -eq 3 ] || {
    echo "usage: scripts/release-publish.sh VERSION OUT BUILT" >&2
    exit 2
}
version=$1
out=$2
built=$3
fail() {
    echo "release publish: FAIL ($1)" >&2
    exit 1
}
page="$out/release-notes.md"
rm -f "$page"
trap 'rm -f "$page.part" "$page.link"' EXIT
for part in "$built/user-notes.md" "$built/notes.md" "$out/summary.md"; do
    [ -s "$part" ] || fail "no $part"
done
commit=$(sed -n 's/^- Commit: `\([0-9a-f]\{40\}\)`$/\1/p' "$out/summary.md")
[ "${#commit}" -eq 40 ] || fail "$out/summary.md names no single commit"

files="https://github.com/una-lang/una/blob/v$version"
# The user's notes, with their relative links made links to the tag. They stand in
# docs/release-notes/. A relative link of a form that is not rewritten stops the script.
linked_notes() {
    sed -e "s|](\.\./\.\./|]($files/|g" -e "s|](\.\./|]($files/docs/|g" "$built/user-notes.md"
}
left=$(linked_notes | awk '/^ *```/ { code = !code; next } !code' \
    | sed -E -e 's/`[^`]*`//g' -e 's/\]\((https?:\/\/|#)[^)]*\)//g' \
    | grep -E '\]\(|^ *\[[^]]+\]: *[^h ]|(href|src)="?\.' | head -n 1 || true)
[ -z "$left" ] || fail "a relative link of the user's notes is not of the form ](../: $left"

# The page with the text of the file $1 as its changelog.
write_page() {
    linked_notes
    printf '\n## Changelog\n\n'
    cat "$1"
    echo
    cat "$out/summary.md"
    printf '\nThe archives were built locally from commit %s with `scripts/local-release.sh`.\n' "$commit"
}
write_page "$built/notes.md" > "$page.part"
if [ "$(wc -c < "$page.part")" -gt 125000 ]; then
    echo "Every change of this version, with its issue: [CHANGELOG.md]($files/CHANGELOG.md)." > "$page.link"
    write_page "$page.link" > "$page.part"
    rm -f "$page.link"
    [ "$(wc -c < "$page.part")" -le 125000 ] || fail "the page is over 125,000 bytes"
fi
mv "$page.part" "$page"

prerelease=""
case "$version" in
    *-*) prerelease=" --prerelease --latest=false" ;;
esac
echo "publish, once the record commit is tagged v$version (docs/release-gates.md §4):"
echo "  gh release create v$version --verify-tag --title \"Una v$version\" --notes-file $page$prerelease \\"
for archive in "$built"/*.tar.gz; do
    echo "    $archive $archive.sha256 \\"
done
echo "    $out/una-$version-validation.md"
