#!/bin/sh
# Writes the page of a release, OUT/release-page.md, and prints the command that publishes it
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
page="$out/release-page.md"
rm -f "$page"
for part in "$built/user-notes.md" "$built/notes.md" "$out/summary.md"; do
    [ -s "$part" ] || fail "no $part"
done
commit=$(sed -n 's/^- Commit: `\([0-9a-f]\{40\}\)`$/\1/p' "$out/summary.md")
[ "${#commit}" -eq 40 ] || fail "$out/summary.md names no single commit"

files="https://github.com/una-lang/una/blob/v$version"
# The page with the text of the file $1 as its changelog. The notes stand in docs/release-notes/.
write_page() {
    sed -e "s|](\.\./\.\./|]($files/|g" -e "s|](\.\./|]($files/docs/|g" "$built/user-notes.md"
    printf '\n## Changelog\n\n'
    cat "$1"
    echo
    cat "$out/summary.md"
    printf '\nThe archives were built from commit %s.\n' "$commit"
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
