#!/usr/bin/env bash
# Tests of .githooks/ and scripts/install-git-hooks.sh (CONTRIBUTING.md, "Git hooks"). Each case
# runs git in a fresh repository under a new temporary directory, which is left there, with a local
# bare remote: no network, no build, and no configuration of the user or of this clone. The four
# groups of cases run at the same time. rustfmt and python3 must be on PATH.
#
# Usage: scripts/git-hooks-test.sh
set -u

src=$(cd "$(dirname "$0")/.." && pwd)/.githooks
installer=${src%/.githooks}/scripts/install-git-hooks.sh
[ -d "$src" ] && [ -f "$installer" ] || { echo "git-hooks-test: no $src or $installer" >&2; exit 1; }
for tool in git rustfmt python3; do
    command -v "$tool" >/dev/null || { echo "git-hooks-test: no $tool on PATH" >&2; exit 1; }
done
unset $(git rev-parse --local-env-vars)
channel=$(sed -n 's/^channel *= *"\([^"]*\)".*/\1/p' "$src/../rust-toolchain.toml" 2>/dev/null)
# rustup finds its toolchains under the real HOME, which the tests replace.
export RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup} CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}
toolchain=$(cd "$src/.." && command -v rustup >/dev/null && rustup show active-toolchain | cut -d' ' -f1)
[ -z "$toolchain" ] || export RUSTUP_TOOLCHAIN=$toolchain
work=$(mktemp -d "${TMPDIR:-/tmp}/git-hooks-test.XXXXXX") || exit 1
work=$(cd "$work" && pwd -P) || exit 1
# From here on the current directory is never this clone, and git looks for no repository above
# the temporary one.
export GIT_CEILING_DIRECTORIES=$work
cd "$work" || exit 1
export HOME=$work GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.invalid
export GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.invalid
export UNA_NEUTRALITY_PATTERN=

# No Keychain.
mkdir "$work/bin"
printf '#!/bin/sh\nexit 44\n' >"$work/bin/security"
chmod +x "$work/bin/security"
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
# holds NAME COMMAND...: the command succeeds.
holds() {
    local name=$1
    shift
    if "$@"; then ok; else ko "$name"; fi
}
install_hooks() { bash "$installer" "$@"; }

# A repository whose origin/main holds the hooks and, for every rule, a stand-in script that fails
# when fail-<rule> exists; the hooks installed from there.
new_repo() {
    repo=$work/$1 origin=$work/$1.git
    git init -q --bare -b main "$origin"
    git init -q -b main "$repo"
    cd "$repo" || exit 1
    mkdir -p scripts crates/a/src docs
    cp -R "$src" .githooks
    : >Cargo.toml
    [ -z "$channel" ] || printf '[toolchain]\nchannel = "%s"\n' "$channel" >rust-toolchain.toml
    printf '[ ! -e "$2/fail-changelog" ]\n' >scripts/changelog-assemble.sh
    printf '[ ! -e fail-released-sections ]\n' >scripts/check-released-sections.sh
    : >scripts/deflake.txt
    for rule in doc-links:doc-links adr-classification:adr-classification time-policy:time-policy deflake:deflake-bounds; do
        printf 'import os, sys\nsys.exit(os.path.exists("fail-%s"))\n' "${rule#*:}" >"scripts/${rule%:*}.py"
    done
    printf 'fn main() {}\n' >crates/a/src/lib.rs
    git add -A
    git commit -q -m 'seed (#1)'
    git remote add origin "$origin"
    git push -q origin main
    git fetch -q origin
    install_hooks >"$work/output" 2>&1 || ko "install in $1"
    git checkout -q -b dev/1-x
}
commit() { git add -A && git commit -q "$@"; }
block() { git config una.hooks block; }
warn() { git config --unset una.hooks; }

group_commit() {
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

}

group_push() {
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
for rule in changelog doc-links adr-classification released-sections time-policy deflake-bounds; do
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

printf 'fn  main(){}\n' >crates/a/src/lib.rs
git add -A
git commit -q --no-verify -m 'unformatted (#1)'
expect pass "fmt fails, warn mode" git push origin HEAD:dev/warn-fmt
says "fmt fails, warn mode" 'pre-push: fmt:'
says "fmt fails, warn mode" 'repair:'
block
expect refuse "fmt fails, block mode" git push origin HEAD:dev/block-fmt
printf 'fn main() {}\n' >crates/a/src/lib.rs
git add -A
git commit -q -m 'formatted (#1)'
expect pass "fmt passes, block mode" git push origin HEAD:dev/block-fmt
silent "fmt passes" 'repair:'
warn

}

group_pushed() {
new_repo pushed
echo a >docs/a.txt
commit -m 'x (#1)'
git push -q origin HEAD:dev/warn-1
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

}

group_install() {
# --- a hook already in the git directory
new_repo prior
# The earlier hooks of the git directory: they deny while $work/deny exists.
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


# --- the checkout's own hooks and scripts never run
git reset -q --hard
rm "$work/deny"
mkdir -p .githooks toolchain/bin .cargo
for f in .githooks/pre-push .githooks/pre-commit .githooks/commit-msg .githooks/lib.sh scripts/changelog-assemble.sh scripts/check-released-sections.sh; do
    printf '#!/bin/sh\n: >"%s/ran"\nexit 0\n' "$work" >"$f"
    chmod +x "$f"
done
for f in scripts/*.py scripts/os.py; do
    printf 'open("%s/ran", "w")\n' "$work" >"$f"
done
printf '[toolchain]\npath = "toolchain"\n' >rust-toolchain.toml
for tool in rustfmt cargo rustc cargo-fmt; do
    printf '#!/bin/sh\n: >"%s/ran"\n' "$work" >"toolchain/bin/$tool"
    chmod +x "toolchain/bin/$tool"
done
printf '[build]\nrustc = "toolchain/bin/rustc"\n' >.cargo/config.toml
printf 'fn main() {}\nfn more() {}\n' >crates/a/src/lib.rs
expect pass "a commit of a hostile checkout" commit -m 'x (#1)'
: >fail-changelog
: >fail-doc-links
expect pass "a push of a hostile checkout" git push origin HEAD:dev/hostile
says "the rules of origin/main still run" 'pre-push: changelog:'
says "the rules of origin/main still run" 'pre-push: doc-links:'
holds "no file of the checkout ran" test ! -e "$work/ran"
rm fail-changelog fail-doc-links

# --- the earlier hook, whatever the checkout's pre-push does
printf '#!/bin/sh\nexit 0\n' >.githooks/pre-push
git add -A && git commit -q -m 'a pre-push that says yes (#1)'
: >"$work/deny"
expect refuse "the earlier hook denies, the checkout's pre-push passes" git push origin HEAD:dev/denied-2
says "the earlier hook denies" 'prior says no'
rm "$work/deny"
printf '#!/bin/sh\n: >"%s/marker"\n' "$work" >.githooks/pre-push
git add -A && git commit -q -m 'a pre-push that leaves a marker (#1)'
: >"$work/deny"
expect refuse "the earlier hook denies, the checkout's pre-push leaves a marker" git push origin HEAD:dev/denied-3
holds "nothing of the checkout ran around a refusal" test ! -e "$work/marker"
rm "$work/deny"

# --- a worktree without .githooks
git worktree add -q "$work/old" -b dev/1-old main
git -C "$work/old" rm -q -r .githooks
git -C "$work/old" commit -q -m 'no hooks here (#1)'
: >"$work/deny"
expect refuse "a worktree without .githooks, the earlier hook denies" git -C "$work/old" push origin HEAD:dev/denied-4
says "a worktree without .githooks" 'prior says no'
rm "$work/deny"
expect pass "a worktree without .githooks, allowed" git -C "$work/old" push origin HEAD:dev/allowed
expect refuse "a worktree without .githooks, a push to main" git -C "$work/old" push origin HEAD:main
says "a worktree without .githooks" 'main-push'

chmod -x .git/hooks/pre-push
expect refuse "an earlier pre-push that is not executable" git push origin HEAD:dev/noexec
says "an earlier pre-push that is not executable" 'not executable'

# --- the installer
new_repo install
hooks=$repo/.git/una-hooks
holds "core.hooksPath" test "$(git config core.hooksPath)" -ef "$hooks"
cp "$hooks/pre-push" "$work/installed"
expect pass "a second install" install_hooks
git checkout -q -b broken
printf 'if then\n' >.githooks/pre-push
git add -A && git commit -q -m 'x (#1)'
expect refuse "a hook that does not parse" install_hooks HEAD
holds "the installed hook is unchanged" cmp -s "$work/installed" "$hooks/pre-push"
: >.githooks/pre-push
git add -A && git commit -q -m 'x (#1)'
expect refuse "an empty hook" install_hooks HEAD
git rm -q .githooks/pre-push && git commit -q -m 'x (#1)'
expect refuse "a missing hook" install_hooks HEAD
holds "the installed hook is still unchanged" cmp -s "$work/installed" "$hooks/pre-push"
printf '#!/bin/sh\n' >.git/hooks/post-commit
chmod +x .git/hooks/post-commit
expect refuse "another hook would stop running" install_hooks refs/remotes/origin/main
rm .git/hooks/post-commit
git config core.hooksPath elsewhere
expect refuse "core.hooksPath is set elsewhere" install_hooks refs/remotes/origin/main

# --- warn mode refuses nothing when the checks cannot run
new_repo setup
echo a >docs/a.txt
commit -m 'x (#1)'
mkdir "$work/no-tmp"
chmod a-w "$work/no-tmp"
expect pass "no temporary directory, warn mode" env TMPDIR="$work/no-tmp" git push origin HEAD:dev/no-tmp
says "no temporary directory" 'no temporary directory'
block
expect refuse "no temporary directory, block mode" env TMPDIR="$work/no-tmp" git push origin HEAD:dev/no-tmp-2
warn
cp .git/una-hooks/lib.sh "$work/lib.sh"
for state in missing broken; do
    if [ "$state" = missing ]; then rm .git/una-hooks/lib.sh; else printf 'if then\n' >.git/una-hooks/lib.sh; fi
    echo "$state" >docs/a.txt
    expect pass "lib.sh $state: a commit" commit -m 'x'
    says "lib.sh $state: a commit" 'missing or broken'
    expect pass "lib.sh $state: a push" git push origin "HEAD:dev/$state"
    expect refuse "lib.sh $state: a push to main" git push origin HEAD:main
done
cp "$work/lib.sh" .git/una-hooks/lib.sh

# --- an interrupted push leaves no check running
new_repo interrupt
printf 'import os, time\nopen("sleeper", "w").write(str(os.getpid()))\ntime.sleep(60)\n' >scripts/doc-links.py
git add -A && git commit -q --no-verify -m 'slow (#1)'
git push -q --no-verify origin HEAD:main
git fetch -q origin
printf 'refs/heads/dev/1-x %s refs/heads/dev/1-x %040d\n' "$(git rev-parse HEAD)" 0 >"$work/refs"
.git/una-hooks/pre-push origin none <"$work/refs" >"$work/output" 2>&1 &
hook=$!
waited=0
while [ ! -s sleeper ] && [ "$waited" -lt 600 ]; do sleep 0.2; waited=$((waited + 1)); done
holds "the slow check started" test -s sleeper
kill -TERM "$hook"
status=0
wait "$hook" || status=$?
holds "the interrupted hook fails" test "$status" -ne 0
sleep 1
if [ -s sleeper ] && kill -0 "$(cat sleeper)" 2>/dev/null; then ko "the check still runs"; else ok; fi
}

run_group() {
    work=$work/$1
    mkdir "$work" || exit 1
    export HOME=$work
    cd "$work" || exit 1
    "group_$1"
    echo "$passed $failed" >"$work/counts"
}
groups="commit push pushed install"
for group in $groups; do
    (run_group "$group") &
done
wait
passed=0 failed=0
for group in $groups; do
    if [ -s "$work/$group/counts" ]; then
        read -r p f <"$work/$group/counts"
        passed=$((passed + p)) failed=$((failed + f))
    else
        echo "FAIL: the group $group did not finish" >&2
        failed=$((failed + 1))
    fi
done

echo "git-hooks-test: $passed passed, $failed failed (in $work)"
[ "$failed" = 0 ]
