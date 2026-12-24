#!/usr/bin/env bash
# Tests of .githooks/ (CONTRIBUTING.md, "Git hooks"). Each case runs git in a fresh repository
# under a new temporary directory, which is left there, with a local bare remote: no network, no
# build, and no configuration of the user or of this clone. rustfmt and python3 must be on PATH.
#
# Usage: scripts/git-hooks-test.sh
set -u

src=$(cd "$(dirname "$0")/.." && pwd)/.githooks
[ -d "$src" ] || { echo "git-hooks-test: no $src" >&2; exit 1; }
for tool in git rustfmt python3; do
    command -v "$tool" >/dev/null || { echo "git-hooks-test: no $tool on PATH" >&2; exit 1; }
done
unset $(git rev-parse --local-env-vars)
# rustup finds its toolchains under the real HOME, which the tests replace.
export RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup} CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}
toolchain=$(cd "$src/.." && command -v rustup >/dev/null && rustup show active-toolchain | cut -d' ' -f1)
[ -z "$toolchain" ] || export RUSTUP_TOOLCHAIN=$toolchain
work=$(mktemp -d "${TMPDIR:-/tmp}/git-hooks-test.XXXXXX") || exit 1
export HOME=$work GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.invalid
export GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.invalid
export UNA_NEUTRALITY_PATTERN=

# A stand-in for `cargo fmt` and no Keychain.
mkdir "$work/bin"
printf '#!/bin/sh\n[ ! -e fail-fmt ]\n' >"$work/bin/cargo"
printf '#!/bin/sh\nexit 44\n' >"$work/bin/security"
chmod +x "$work/bin/cargo" "$work/bin/security"
export PATH=$work/bin:$PATH

passed=0 failed=0
ok() { passed=$((passed + 1)); }
ko() {
    failed=$((failed + 1))
    echo "FAIL: $1" >&2
    sed 's/^/    /' "$work/output" >&2
}
# expect STATUS NAME COMMAND...: STATUS is `pass` or `refuse`; the output goes to $work/output.
expect() {
    local want=$1 name=$2 got=pass
    shift 2
    "$@" >"$work/output" 2>&1 || got=refuse
    if [ "$got" = "$want" ]; then ok; else ko "$name: want $want, got $got"; fi
}
says() { if grep -qF -- "$2" "$work/output"; then ok; else ko "$1: no '$2' in the output"; fi; }
silent() { if grep -qF -- "$2" "$work/output"; then ko "$1: '$2' in the output"; else ok; fi; }

# A repository with every rule's script as a stand-in that fails when fail-<rule> exists.
new_repo() {
    repo=$work/$1 origin=$work/$1.git
    git init -q --bare -b main "$origin"
    git init -q -b main "$repo"
    cd "$repo" || exit 1
    mkdir -p scripts crates/a/src docs
    cp -R "$src" .githooks
    : >Cargo.toml
    printf '[ ! -e fail-changelog ]\n' >scripts/changelog-assemble.sh
    printf '[ ! -e fail-released-sections ]\n' >scripts/check-released-sections.sh
    for rule in doc-links:doc-links adr-classification:adr-classification time-policy:time-policy deflake:deflake-bounds; do
        printf 'import os, sys\nsys.exit(os.path.exists("fail-%s"))\n' "${rule#*:}" >"scripts/${rule%:*}.py"
    done
    printf 'fn main() {}\n' >crates/a/src/lib.rs
    git add -A
    git commit -q -m 'seed (#1)'
    git remote add origin "$origin"
    git push -q origin main
    git fetch -q origin
    git config core.hooksPath .githooks
    git checkout -q -b dev/1-x
}
commit() { git add -A && git commit -q "$@"; }
block() { git config una.hooks block; }
warn() { git config --unset una.hooks; }

# --- commit-msg
new_repo msg
echo a >docs/a.txt
expect pass "a message with a reference" commit -m 'change (#2)'
silent "a message with a reference" issue-reference
echo b >docs/a.txt
expect pass "no reference, warn mode" commit -m 'change'
says "no reference, warn mode" 'issue-reference'
says "no reference, warn mode" 'repair:'
block
echo c >docs/a.txt
expect refuse "no reference, block mode" commit -m 'change'
expect pass "a reference at the start of a line" commit -m 'change' -m '#3'
echo d >docs/a.txt
expect pass "a fixup needs none" commit --fixup HEAD

# --- pre-commit: fmt
new_repo fmt
block
printf 'fn  main(){}\n' >crates/a/src/lib.rs
expect refuse "an unformatted source" commit -m 'x (#1)'
says "an unformatted source" 'pre-commit: fmt:'
printf 'fn main() {}\nfn other() {}\n' >crates/a/src/lib.rs
expect pass "a formatted source" commit -m 'x (#1)'
# the staged content counts, not the working tree
printf 'fn  main(){}\n' >crates/a/src/lib.rs
git add crates/a/src/lib.rs
printf 'fn main() {}\n' >crates/a/src/lib.rs
expect refuse "an unformatted staged content" git commit -q -m 'x (#1)'
git reset -q --hard
printf 'mod missing_elsewhere;\n' >crates/a/src/lib.rs
expect pass "a module is not followed" commit -m 'x (#1)'
printf 'fn  main(){}\n' >docs/fixture.rs
expect pass "a source outside the workspace" commit -m 'x (#1)'

# --- pre-commit: neutrality
new_repo neutral
block
echo 'the zebra is here' >docs/a.md
expect pass "no pattern, no check" commit -m 'x (#1)'
export UNA_NEUTRALITY_PATTERN='zebra|una-pattern-canary'
echo 'plain text' >>docs/a.md
expect pass "an added line that does not match" commit -m 'x (#1)'
echo 'a second zebra' >>docs/a.md
expect refuse "an added line that matches" commit -m 'x (#1)'
says "an added line that matches" 'neutrality: docs/a.md'
silent "the matched text is not printed" 'second zebra'
silent "the pattern is not printed" 'una-pattern-canary'
export UNA_NEUTRALITY_PATTERN='('
expect refuse "a pattern grep cannot apply" git commit -q -m 'x (#1)'
export UNA_NEUTRALITY_PATTERN=

# --- pre-push: main
new_repo main
echo a >docs/a.txt
commit -m 'x (#1)'
expect refuse "a push to main, warn mode" git push origin HEAD:main
says "a push to main" 'main-push'
expect refuse "a deletion of main" git push origin :main
expect pass "a push of a new branch" git push origin dev/1-x
silent "a clean push" 'repair:'
echo b >docs/a.txt
commit -m 'x (#1)'
expect refuse "several refs, one of them main" git push origin dev/1-x dev/1-x:main
expect pass "several refs, none of them main" git push origin dev/1-x dev/1-x:dev/1-y

# --- pre-push: each quick rule
new_repo quick
echo a >docs/a.txt
commit -m 'x (#1)'
n=0
for rule in fmt changelog doc-links adr-classification released-sections time-policy deflake-bounds; do
    n=$((n + 1))
    : >"fail-$rule"
    expect pass "$rule fails, warn mode" git push origin "HEAD:dev/warn-$n"
    says "$rule fails, warn mode" "pre-push: $rule:"
    says "$rule fails, warn mode" 'repair:'
    block
    expect refuse "$rule fails, block mode" git push origin "HEAD:dev/block-$n"
    rm "fail-$rule"
    expect pass "$rule passes, block mode" git push origin "HEAD:dev/block-$n"
    silent "$rule passes" 'repair:'
    warn
done

# --- pre-push: what is pushed
: >fail-changelog
block
expect pass "a deleted branch runs no check" git push origin :dev/warn-1
silent "a deleted branch" 'changelog'
git branch other main
expect pass "a ref that is not checked out" git push origin other
says "a ref that is not checked out" 'did not run'
git tag -a -m 'annotated' marker
expect refuse "an annotated tag of the checked out commit" git push origin marker
expect refuse "several refs, one of them checked out" git push origin other:dev/o2 HEAD:dev/o3
expect refuse "a new branch" git push origin HEAD:dev/new
rm fail-changelog

# --- a linked worktree
git worktree add -q "$work/linked" -b dev/1-linked
cd "$work/linked" || exit 1
echo w >docs/w.txt
expect refuse "a commit in a worktree without a reference" commit -m 'x'
expect pass "a commit in a worktree" commit -m 'x (#1)'
expect pass "a push from a worktree" git push origin dev/1-linked
: >fail-doc-links
expect refuse "a failing check in a worktree" git push origin HEAD:dev/linked-2
rm fail-doc-links

# --- the event log
new_repo log
git config una.hooksLog "$work/events.jsonl"
echo a >docs/a.txt
expect pass "a hit without a log file" commit -m 'x'
if [ ! -e "$work/events.jsonl" ]; then ok; else ko "the log file was created"; fi
: >"$work/events.jsonl"
echo b >docs/a.txt
expect pass "a hit with a log file" commit -m 'x'
if python3 -I -c 'import json,sys; r=[json.loads(l) for l in open(sys.argv[1])]; assert len(r)==1 and r[0]["event"]=="hook" and r[0]["rule"]=="issue-reference" and r[0]["mode"]=="warn" and r[0]["branch"]=="dev/1-x"' "$work/events.jsonl" 2>"$work/output"; then ok; else ko "the event line"; fi

# --- a hook already in the git directory
new_repo prior
printf '#!/bin/sh\ncat >"%s/seen"\n[ ! -e "%s/deny" ] || { echo prior says no; exit 7; }\n' "$work" "$work" >.git/hooks/pre-push
printf '#!/bin/sh\n[ ! -e "%s/deny" ]\n' "$work" >.git/hooks/pre-commit
chmod +x .git/hooks/pre-push .git/hooks/pre-commit
echo a >docs/a.txt
expect pass "the earlier pre-commit passes" commit -m 'x (#1)'
expect pass "the earlier pre-push passes" git push origin dev/1-x
if [ "$(wc -l <"$work/seen" | tr -d ' ')" = 1 ] && grep -q "^refs/heads/dev/1-x .* refs/heads/dev/1-x 0*$" "$work/seen"; then ok; else ko "the earlier hook's input"; fi
: >"$work/deny"
expect refuse "the earlier pre-push refuses in warn mode" git push origin HEAD:dev/denied
says "the earlier pre-push refuses" 'prior says no'
echo b >docs/a.txt
expect refuse "the earlier pre-commit refuses" commit -m 'x (#1)'

# --- the dispatcher, outside the worktrees
git reset -q --hard
mkdir .git/una-hooks
for name in pre-commit commit-msg pre-push; do cp .githooks/dispatch ".git/una-hooks/$name"; done
git config core.hooksPath "$repo/.git/una-hooks"
expect refuse "dispatch: the earlier pre-push refuses" git push origin HEAD:dev/denied
rm "$work/deny"
expect refuse "dispatch: the versioned hooks run" git push origin HEAD:main
git checkout -q -b bare-of-hooks
git rm -q -r .githooks
git commit -q -m 'no hooks here (#1)'
: >"$work/deny"
expect refuse "dispatch: a checkout without .githooks" git push origin HEAD:dev/denied
says "dispatch: a checkout without .githooks" 'prior says no'
rm "$work/deny"
expect pass "dispatch: a checkout without .githooks, allowed" git push origin HEAD:dev/allowed

echo "git-hooks-test: $passed passed, $failed failed (in $work)"
[ "$failed" = 0 ]
