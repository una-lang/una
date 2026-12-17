#!/bin/sh
# The comparison of the gate machine's class F gates with their hosted copies (#2692, process v6):
# for the commit SHA of a run of scripts/release-gates.sh into OUT, each moved gate's result in
# OUT/results.tsv beside the hosted leg's result, read by scripts/hosted-evidence.sh into DIR, and
# each release archive the `release` gate built beside the archive of the same target that a
# hosted runner built, by SHA-256, with the hosted archive's build-provenance attestation checked
# (`gh attestation verify`). It reads, never writes, but for DIR. The Mac's copy of a gate leaves
# the night set only after a week of nights where this comparison matches (#3207); nothing here
# changes a gate's verdict.
#
# Rows, written to DIR/compare.tsv (gate, sha, mac, hosted, match) and printed:
#   determinism, docs, formal, owner-replay, hunt
#                  the Mac's row against the hosted leg of .github/workflows/class-f.yml
#   native         the Mac's row against the conclusion of the newest completed run of
#                  .github/workflows/validate.yml on SHA, whose test partitions hold
#                  crates/una-cli/tests/native.rs (its `interpreter::` tests)
#   archive:TARGET the digest of the Mac's archive of each shipped target
#                  (scripts/release-targets.txt) against the hosted one: aarch64-apple-darwin
#                  from class-f.yml's archive-macos, where a toolchain mismatch that the leg
#                  recorded is the row's hosted value. The Linux targets are not shipped (ADR
#                  0124's amendment of 2026-12-17, #3263), and their hosted archive legs are
#                  removed; the rows below keep the legs they had, for when a target returns
#   attest:TARGET  `gh attestation verify` of the hosted archive, signed by its workflow on a
#                  GitHub-hosted runner, from SHA itself (--source-digest)
# A gate the Mac did not run, or a leg with no evidence, is `missing`, which does not match.
#
# Exit 0 when every row matches, 1 when one does not, 2 for a usage error.
#
# Usage: scripts/hosted-compare.sh SHA OUT DIR
set -u

usage() {
    echo "usage: scripts/hosted-compare.sh SHA OUT DIR" >&2
    exit 2
}
[ "$#" -eq 3 ] || usage
sha=$1 out=$2 dir=$3
printf '%s' "$sha" | grep -Eqx '[0-9a-f]{40}' || usage
[ -f "$out/results.tsv" ] || { echo "hosted compare: no $out/results.tsv" >&2; exit 2; }
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
repo=${UNA_HOSTED_REPOSITORY:-una-lang/una}
gh=${UNA_HOSTED_GH:-gh}
mkdir -p "$dir" || exit 2
table=$dir/compare.tsv
: > "$table"
status=0

digest() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
row() { # gate mac hosted
    match=no
    [ "$2" != missing ] && [ "$2" = "$3" ] && match=yes
    [ "$match" = yes ] || status=1
    printf '%s\t%s\t%s\t%s\t%s\n' "$1" "$sha" "$2" "$3" "$match" >> "$table"
}
# The Mac's result of GATE on SHA in results.tsv, or `missing`.
mac() {
    awk -F '\t' -v g="$1" -v s="$sha" '$1 == g && $2 == s { r = $3 } END { print (r == "" ? "missing" : r) }' "$out/results.tsv"
}
# The hosted leg's verdict, its whole output kept in DIR/LEG.txt.
hosted() {
    "$root/scripts/hosted-evidence.sh" "$sha" "$1" "$dir/evidence" > "$dir/$1.txt" 2>&1
    verdict=$(sed -n 's/^hosted evidence: \([A-Z]*\) (.*/\1/p' "$dir/$1.txt" | tail -n 1)
    echo "${verdict:-missing}"
}

for gate in determinism docs formal owner-replay hunt; do
    row "$gate" "$(mac "$gate")" "$(hosted "$gate")"
done

# native: the hosted test run of validate.yml on SHA.
conclusion=$("$gh" api "repos/$repo/actions/workflows/validate.yml/runs?head_sha=$sha&per_page=100" 2>/dev/null \
    | python3 -I -c '
import json, sys
try:
    runs = [r for r in json.load(sys.stdin)["workflow_runs"] if r.get("status") == "completed"]
except (ValueError, KeyError, TypeError):
    sys.exit(0)
if runs:
    run = max(runs, key=lambda r: r.get("id", 0))
    print("PASS" if run.get("conclusion") == "success" else "FAIL", run.get("html_url", ""))
')
echo "native: validate.yml on $sha: ${conclusion:-no completed run}" > "$dir/native.txt"
row native "$(mac native)" "$(printf '%s' "${conclusion:-missing}" | cut -d ' ' -f 1)"

# The archives: the release gate's, in the clone, against the hosted ones.
version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\([^"]*\)"$/\1/p' "$out/clone/Cargo.toml" 2>/dev/null)
built=$out/clone/target/local-release/v$version
. "$root/scripts/release-targets.sh"
targets=$(release_targets "$root/scripts/release-targets.txt") || { echo "hosted compare: the shipped targets" >&2; exit 2; }
for target in $targets; do
    case $target in
        x86_64-unknown-linux-gnu) leg=archive workflow=linux-x86-64.yml ;;
        aarch64-unknown-linux-gnu) leg=archive-linux-arm64 workflow=class-f.yml ;;
        aarch64-apple-darwin) leg=archive-macos workflow=class-f.yml ;;
        *) row "archive:$target" missing "no hosted leg"; continue ;;
    esac
    name=una-$version-$target.tar.gz
    ours=missing
    [ -n "$version" ] && [ -f "$built/$name" ] && ours=$(digest "$built/$name")
    verdict=$(hosted "$leg")
    theirs=$(sed -n "s/^hosted: archive $name sha256 \([0-9a-f]\{64\}\)$/\1/p" "$dir/$leg.txt" | tail -n 1)
    if [ -z "$theirs" ]; then
        # A toolchain mismatch that the macOS leg recorded is the record (#2692): its library's
        # digest against the lock's.
        if grep -q "the leg's result is MISMATCH" "$dir/$leg.txt"; then
            lib=$(sed -n 's/^z3_library_sha256=//p' "$dir/evidence/$leg/$leg.manifest" 2>/dev/null | head -n 1)
            theirs="toolchain-mismatch:z3-library-${lib:-unknown}"
        else
            theirs=$verdict
        fi
        row "archive:$target" "$ours" "$theirs"
        continue
    fi
    row "archive:$target" "$ours" "$theirs"
    # The hosted archive's provenance, signed by the workflow that built it.
    attest=FAIL
    # Bound to SHA and to GitHub-hosted runners: an attestation of the same bytes made by a run of
    # another commit or ref, or on a self-hosted runner, does not pass.
    "$gh" attestation verify "$dir/evidence/$leg/$name" --repo "$repo" \
        --signer-workflow "$repo/.github/workflows/$workflow" --source-digest "$sha" \
        --deny-self-hosted-runners > "$dir/attest-$target.txt" 2>&1 && attest=PASS
    row "attest:$target" PASS "$attest"
done

echo "== hosted compare of $sha (gate, sha, mac, hosted, match)"
cat "$table"
if [ "$status" = 0 ]; then
    echo "hosted compare: MATCH ($sha)"
else
    echo "hosted compare: DIFFER ($sha)"
fi
exit "$status"
