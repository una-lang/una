#!/usr/bin/env bash
# Installs the git hooks of a commit, by default origin/main, into <git directory>/una-hooks and
# points core.hooksPath there (CONTRIBUTING.md, "Git hooks"). Every worktree of the clone then runs
# these copies, whatever its checkout holds. Run it again to update them.
#
# Every file is written beside its place, checked against the commit's blob, and only then moved
# over the installed one, and checked again: a hook is never empty or half written.
#
# Usage: scripts/install-git-hooks.sh [COMMIT]
set -eu

die() {
    echo "install-git-hooks: $1; nothing was changed" >&2
    exit 1
}
rev=$(git rev-parse -q --verify "${1:-refs/remotes/origin/main}^{commit}") || die "no such commit (git fetch origin)"
common=$(cd "$(git rev-parse --git-common-dir)" && pwd)
dir=$common/una-hooks
names="lib.sh pre-commit commit-msg pre-push"

current=$(git config --get core.hooksPath || true)
case $current in
    '' | "$dir") ;;
    # The installation of this clone before it moved: that directory is gone.
    */una-hooks) [ ! -e "$current" ] || die "core.hooksPath is already $current" ;;
    *) die "core.hooksPath is already $current" ;;
esac
# The hooks of the git directory with another name would stop running.
for hook in "$common"/hooks/*; do
    [ -f "$hook" ] && [ -x "$hook" ] || continue
    case ${hook##*/} in
        *.sample | pre-commit | commit-msg | pre-push) ;;
        *) die "$hook would no longer run" ;;
    esac
done
for name in $names; do
    git rev-parse -q --verify "$rev:.githooks/$name" >/dev/null || die "$rev has no .githooks/$name"
done

# Each run writes to files of its own, so two installers at once cannot empty each other's.
made="" temps=()
cleanup() {
    local temp
    for temp in ${temps[@]+"${temps[@]}"}; do rm -f "${temp:?}"; done
    [ -z "$made" ] || rmdir "$dir" 2>/dev/null || true
}
trap cleanup EXIT
[ -d "$dir" ] || made=1
mkdir -p "$dir"
# Whether the file $1 holds the commit's .githooks/$2.
same() { [ "$(git hash-object --no-filters "$1")" = "$(git rev-parse "$rev:.githooks/$2")" ]; }
for name in $names; do
    new=$(mktemp "$dir/.$name.XXXXXX") || die "no temporary file in $dir"
    temps+=("$new")
    git show "$rev:.githooks/$name" >"$new" || die "cannot read .githooks/$name of $rev"
    [ -s "$new" ] || die ".githooks/$name is empty"
    bash -n "$new" || die ".githooks/$name does not parse"
    same "$new" "$name" || die "the copy of .githooks/$name differs from the commit's"
    chmod 755 "$new"
done
i=0
for name in $names; do
    mv -f "${temps[$i]}" "$dir/$name"
    i=$((i + 1))
done
made=""
# Another installer may have moved its own files in meanwhile.
for name in $names; do
    [ -s "$dir/$name" ] && [ -x "$dir/$name" ] && same "$dir/$name" "$name" || {
        echo "install-git-hooks: $dir/$name is not the commit's; core.hooksPath was not set; run it again" >&2
        exit 1
    }
done
git config core.hooksPath "$dir"
echo "install-git-hooks: installed $(git rev-parse --short "$rev") in $dir"
