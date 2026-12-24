# Shared by the installed hooks (CONTRIBUTING.md, "Git hooks"). Source it; do not run it.
#
# A hit prints its rule and one line of repair. In warn mode, the default, the hook then lets git
# go on. `git config una.hooks block` turns every hit into a refusal; any value but `warn` blocks.
# Each hit is also appended, as one JSON line, to the file that `git config una.hooksLog` names,
# only when that file already exists.

HOOK=${0##*/}
HITS=0

hook_mode() {
    case $(git config --get una.hooks 2>/dev/null) in
        '' | warn) echo warn ;;
        *) echo block ;;
    esac
}

# log_hit RULE MODE
log_hit() {
    local file branch
    file=$(git config --path --get una.hooksLog 2>/dev/null) || return 0
    [ -f "$file" ] || return 0
    branch=$(git symbolic-ref -q --short HEAD | tr -d '"\\')
    printf '{"t":"%s","event":"hook","hook":"%s","rule":"%s","mode":"%s","branch":"%s"}\n' \
        "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$HOOK" "$1" "$2" "$branch" >>"$file" 2>/dev/null || true
}

# hit RULE WHAT REPAIR
hit() {
    HITS=$((HITS + 1))
    printf '%s: %s: %s\n  repair: %s\n' "$HOOK" "$1" "$2" "$3" >&2
    log_hit "$1" "$(hook_mode)"
}

# Ends the hook with the status that the mode gives the hits.
finish() {
    [ "$HITS" -gt 0 ] || exit 0
    if [ "$(hook_mode)" = block ]; then
        printf '%s: refused, %s rule(s) failed\n' "$HOOK" "$HITS" >&2
        exit 1
    fi
    printf '%s: warning only, %s rule(s) failed (to block: git config una.hooks block)\n' "$HOOK" "$HITS" >&2
    exit 0
}

# Pins the Rust toolchain to the one origin/main names, so that no file of the checkout chooses
# the programs that run, and keeps rustup from downloading one. Fails when origin/main names none
# and the checkout has a toolchain file.
pin_toolchain() {
    export RUSTUP_AUTO_INSTALL=0
    local channel
    channel=$(git show refs/remotes/origin/main:rust-toolchain.toml 2>/dev/null |
        sed -n 's/^channel *= *"\([^"]*\)".*/\1/p')
    if [ -n "$channel" ]; then
        export RUSTUP_TOOLCHAIN="$channel"
        return 0
    fi
    [ ! -e rust-toolchain ] && [ ! -e rust-toolchain.toml ]
}

# The last line: a hook that does not read it did not read all of this file.
LIB_OK=1
