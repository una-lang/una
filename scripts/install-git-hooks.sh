#!/usr/bin/env bash
# Installs the git hooks of a commit, by default origin/main, into <git directory>/una-hooks and
# points core.hooksPath there (CONTRIBUTING.md, "Git hooks"). Every worktree of the clone then runs
# these copies, whatever its checkout holds. Run it again to update them.
#
# Every file is written beside its place, checked against the commit's blob, and only then moved
# over the installed one: a hook is never empty or half written.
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
[ -z "$current" ] || [ "$current" = "$dir" ] || die "core.hooksPath is already $current"
# The hooks of the git directory with another name would stop running.
for hook in "$common"/hooks/*; do
    [ -f "$hook" ] && [ -x "$hook" ] || continue
    case ${hook##*/} in
        *.sample | pre-commit | commit-msg | pre-push) ;;
        *) die "$hook would no longer run" ;;
    esac
done

mkdir -p "$dir"
for name in $names; do
    new=$dir/.$name.new
    git show "$rev:.githooks/$name" >"$new" || die "$rev has no .githooks/$name"
    [ -s "$new" ] || die ".githooks/$name is empty"
    bash -n "$new" || die ".githooks/$name does not parse"
    [ "$(git hash-object --no-filters "$new")" = "$(git rev-parse "$rev:.githooks/$name")" ] ||
        die "the copy of .githooks/$name differs from the commit's"
    chmod +x "$new"
done
for name in $names; do
    mv -f "$dir/.$name.new" "$dir/$name"
done
for name in $names; do
    [ -s "$dir/$name" ] && [ -x "$dir/$name" ] || {
        echo "install-git-hooks: $dir/$name is not in place; core.hooksPath was not set" >&2
        exit 1
    }
done
git config core.hooksPath "$dir"
echo "install-git-hooks: installed $(git rev-parse --short "$rev") in $dir"
