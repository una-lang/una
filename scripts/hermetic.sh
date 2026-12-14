# shellcheck shell=sh
# The hermetic gate runs (#2707, docs/release-gates.md §2 "Hermetic runs"): the functions that
# every script fetching a network input uses, sourced (POSIX sh). Every input is pinned by its
# SHA-256 and kept in a cache addressed by that digest, UNA_FETCH_CACHE, else
# ~/.cache/una/fetch (sha256/<digest>). scripts/hermetic-fetch.sh fills the cache at readiness;
# a gate run then sets UNA_OFFLINE=1, and hermetic_fetch refuses any download, naming the input
# that readiness did not fetch. A digest that differs fails closed, cached or downloaded.

# The cache's root.
hermetic_cache() {
    printf '%s\n' "${UNA_FETCH_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/una/fetch}"
}

# Whether this run is offline: UNA_OFFLINE=1, which scripts/release-gates.sh sets for the gates.
hermetic_offline() {
    [ "${UNA_OFFLINE:-}" = 1 ]
}

hermetic_sha256() {
    if command -v sha256sum > /dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    else
        shasum -a 256 "$1" | cut -d ' ' -f 1
    fi
}

# lock_value FILE SECTION KEY: the quoted value of KEY in the table [SECTION] of FILE, or of the
# lines before any table when SECTION is empty. KEY may be quoted in the file. Fails when absent.
lock_value() {
    awk -v section="$2" -v key="$3" '
        /^\[/ { current = substr($0, 2, length($0) - 2); next }
        current == section && /^[^#]/ {
            name = $0
            sub(/[ \t]*=.*$/, "", name)
            gsub(/"/, "", name)
            if (name == key && match($0, /=[ \t]*"[^"]*"[ \t]*$/)) {
                value = substr($0, RSTART, RLENGTH)
                sub(/^=[ \t]*"/, "", value)
                sub(/"[ \t]*$/, "", value)
                print value
                found = 1
                exit
            }
        }
        END { exit found ? 0 : 1 }' "$1"
}

# Whether $1 is a lowercase SHA-256 digest.
hermetic_is_digest() {
    case $1 in
        *[!0-9a-f]* | '') return 1 ;;
    esac
    [ "${#1}" -eq 64 ]
}

# hermetic_fetch URL SHA256 NAME: prints the path of the cached file whose SHA-256 is SHA256,
# downloading it from URL (https only) when the cache does not hold it, unless the run is
# offline. A cached file with another digest is removed; a download with another digest is
# removed and fails. Messages go to stderr; stdout is the path alone.
hermetic_fetch() {
    _hf_url=$1 _hf_want=$2 _hf_name=$3
    if ! hermetic_is_digest "$_hf_want"; then
        echo "hermetic: FAIL: $_hf_name has no SHA-256 pin (got '$_hf_want')" >&2
        return 1
    fi
    _hf_dir=$(hermetic_cache)/sha256
    _hf_path=$_hf_dir/$_hf_want
    if [ -f "$_hf_path" ]; then
        _hf_have=$(hermetic_sha256 "$_hf_path")
        if [ "$_hf_have" = "$_hf_want" ]; then
            printf '%s\n' "$_hf_path"
            return 0
        fi
        echo "hermetic: the cached $_hf_name ($_hf_path) has SHA-256 $_hf_have, not $_hf_want: removed" >&2
        rm -f "$_hf_path"
    fi
    if hermetic_offline; then
        echo "hermetic: FAIL: offline run (UNA_OFFLINE=1), and $_hf_name ($_hf_url, SHA-256 $_hf_want) is not in the cache $_hf_dir; readiness fetches it with scripts/hermetic-fetch.sh" >&2
        return 1
    fi
    mkdir -p "$_hf_dir" || return 1
    _hf_tmp=$(mktemp "$_hf_dir/.partial.XXXXXX") || return 1
    echo "hermetic: downloading $_hf_name from $_hf_url" >&2
    if ! curl --proto '=https' --tlsv1.2 --fail --location --silent --show-error --retry 3 \
        --output "$_hf_tmp" "$_hf_url"; then
        rm -f "$_hf_tmp"
        echo "hermetic: FAIL: cannot download $_hf_name from $_hf_url" >&2
        return 1
    fi
    _hf_have=$(hermetic_sha256 "$_hf_tmp")
    if [ "$_hf_have" != "$_hf_want" ]; then
        rm -f "$_hf_tmp"
        echo "hermetic: FAIL: SHA-256 mismatch for $_hf_name from $_hf_url: expected $_hf_want, found $_hf_have" >&2
        return 1
    fi
    mv -f "$_hf_tmp" "$_hf_path" || return 1
    printf '%s\n' "$_hf_path"
}

# hermetic_manifest_check INSTALLED PINNED: whether the toolchain whose channel manifest rustup
# kept (INSTALLED, lib/rustlib/multirust-channel-manifest.toml, re-serialized, so its own digest
# is not the pin's) was installed from PINNED, the channel manifest pinned by its SHA-256. rustup
# checked every component it downloaded against the hashes of the manifest it read: every `hash`
# and `xz_hash` of INSTALLED must be one of PINNED's. Any other key that names a hash fails, so a
# form this check does not read is never skipped unseen; `git_commit_hash`, a commit that rustup
# adds, is the one other key it accepts. The installed component files themselves are trusted
# from install time (assumed, not re-hashed). Prints the count of hashes compared; messages go
# to stderr.
hermetic_manifest_check() {
    _hm_tmp=$(mktemp -d) || return 1
    _hm_other=$(grep -E '^[A-Za-z0-9_-]*hash[A-Za-z0-9_-]* *=' "$1" \
        | grep -vE '^(xz_)?hash = "[0-9a-f]{64}"$' | grep -vE '^git_commit_hash = "[0-9a-f]{40}"$' | head -n 3)
    if [ -n "$_hm_other" ]; then
        echo "hermetic: the channel manifest $1 names a hash this check does not read: $_hm_other" >&2
        rm -rf "$_hm_tmp"
        return 1
    fi
    sed -n 's/^\(xz_\)\{0,1\}hash = "\([0-9a-f]\{64\}\)"$/\2/p' "$1" | sort -u > "$_hm_tmp/installed"
    grep -oE '"[0-9a-f]{64}"' "$2" | tr -d '"' | sort -u > "$_hm_tmp/pinned"
    if [ ! -s "$_hm_tmp/installed" ]; then
        echo "hermetic: the channel manifest $1 names no component hash" >&2
        rm -rf "$_hm_tmp"
        return 1
    fi
    _hm_foreign=$(comm -23 "$_hm_tmp/installed" "$_hm_tmp/pinned")
    if [ -n "$_hm_foreign" ]; then
        echo "hermetic: the toolchain was installed from another manifest than the pinned one: hashes not in it: $(echo "$_hm_foreign" | tr '\n' ' ')" >&2
        rm -rf "$_hm_tmp"
        return 1
    fi
    wc -l < "$_hm_tmp/installed" | tr -d ' '
    rm -rf "$_hm_tmp"
}

# The advisory database's freshness (#2707). Every fetch run refreshes it (`cargo deny fetch db`)
# and stamps the time and the commit it fetched, in the cache (advisory-db.fetched). An offline
# run takes the database only when that stamp is at most HERMETIC_ADVISORY_HOURS (24) hours old
# and names the database's current commit, and its last commit is at most 7 days old (the deps
# gate's rule since #770): a database that readiness did not refresh within a day fails closed.
HERMETIC_ADVISORY_HOURS=24

# hermetic_advisory_stamp DB: records that DB (an advisory database's clone) was fetched now.
hermetic_advisory_stamp() {
    _ha_commit=$(git -C "$1" log -1 --format=%H) || return 1
    mkdir -p "$(hermetic_cache)" || return 1
    printf '%s %s\n' "$(date -u +%s)" "$_ha_commit" > "$(hermetic_cache)/advisory-db.fetched"
}

# hermetic_advisory_fresh DB: whether DB may be audited against now; prints
# `<commit> <commit date> fetched <UTC time>, <hours> hours ago`, or the reason it may not on
# stderr.
hermetic_advisory_fresh() {
    _ha_stamp=$(hermetic_cache)/advisory-db.fetched
    if ! _ha_commit=$(git -C "$1" log -1 --format=%H 2> /dev/null) \
        || ! _ha_committed=$(git -C "$1" log -1 --format=%ct 2> /dev/null); then
        echo "hermetic: the advisory database in $1 has no commit" >&2
        return 1
    fi
    _ha_now=$(date -u +%s)
    if [ $((_ha_now - _ha_committed)) -gt $((7 * 86400)) ]; then
        echo "hermetic: the advisory database's last commit $_ha_commit is older than 7 days: a stale source" >&2
        return 1
    fi
    if [ ! -f "$_ha_stamp" ] || ! read -r _ha_at _ha_stamped < "$_ha_stamp"; then
        echo "hermetic: no record of when the advisory database was fetched ($_ha_stamp); readiness fetches it with scripts/hermetic-fetch.sh" >&2
        return 1
    fi
    if [ "$_ha_stamped" != "$_ha_commit" ]; then
        echo "hermetic: the advisory database is at $_ha_commit, not the commit $_ha_stamped that the last fetch recorded" >&2
        return 1
    fi
    case $_ha_at in *[!0-9]* | '') echo "hermetic: $_ha_stamp is out of shape" >&2; return 1 ;; esac
    if [ $((_ha_now - _ha_at)) -gt $((HERMETIC_ADVISORY_HOURS * 3600)) ] || [ "$_ha_at" -gt "$_ha_now" ]; then
        echo "hermetic: the advisory database was fetched $(((_ha_now - _ha_at) / 3600)) hours ago, over $HERMETIC_ADVISORY_HOURS: fetch it again (scripts/hermetic-fetch.sh)" >&2
        return 1
    fi
    printf '%s %s fetched %s, %s hours ago\n' "$_ha_commit" "$(git -C "$1" log -1 --format=%cI)" \
        "$(date -u -r "$_ha_at" +%Y-%m-%dT%H:%M:%SZ 2> /dev/null || date -u -d "@$_ha_at" +%Y-%m-%dT%H:%M:%SZ)" \
        "$(((_ha_now - _ha_at) / 3600))"
}
