#!/bin/bash
# The dependency audit (#770): the deps gate of scripts/release-gates.sh (docs/release-gates.md).
# Run from the repository root. It fails closed: a missing or mismatched tool, an advisory
# database it cannot fetch, or any finding is a failure, never a skip.
#
# 1. cargo-deny at the version of supply-chain/tools.lock.
# 2. The RustSec advisory database, fetched now, or in an offline run (UNA_OFFLINE=1, #2707) the
#    one scripts/hermetic-fetch.sh fetched, taken only when that fetch is at most 24 hours old;
#    its commit and date are printed for the record.
#    A fetch can succeed and leave an old database (a cached clone, a stalled mirror), so the
#    database's last commit must be at most MAX_AGE_DAYS old by the current UTC time.
# 3. The crates that Cargo.lock and fuzz/Cargo.lock name, fetched with `cargo fetch --locked`
#    (every platform's, as deny.toml's graph has every feature), so that the offline audit reads
#    every package even on a cold cargo cache (#2480). `--locked` cannot change either lock; a
#    failed fetch fails the gate.
#    Then cargo deny, against that database with no further fetch: advisories (deny.toml has no
#    ignore without a ruling), licenses, bans and sources (crates.io only), with Cargo.lock as is;
#    then the same for the fuzz targets' crate (fuzz/, #766), with fuzz/Cargo.lock as is.
# 4. The supply-chain review record: crates/una-cli/tests/dependencies.rs, which checks that
#    supply-chain/crates.tsv lists exactly the crates.io packages of Cargo.lock, and
#    supply-chain/fuzz-crates.tsv those of fuzz/Cargo.lock that Cargo.lock does not have.
#
# Usage: scripts/deps-audit.sh
set -u

MAX_AGE_DAYS=7

fail() {
    echo "deps: FAIL: $1" >&2
    exit 1
}

want=$(sed -n 's/^cargo-deny = "\(.*\)"$/\1/p' supply-chain/tools.lock)
[ -n "$want" ] || fail "supply-chain/tools.lock names no cargo-deny version"
have=$(cargo deny --version 2> /dev/null) \
    || fail "cargo-deny is missing: cargo install --locked cargo-deny@$want"
[ "$have" = "cargo-deny $want" ] \
    || fail "$have, but supply-chain/tools.lock pins $want: cargo install --locked cargo-deny@$want"
tool=$(command -v cargo-deny)
echo "tool: $have, sha256 $(shasum -a 256 "$tool" | cut -d' ' -f1)"

dbs=${CARGO_HOME:-$HOME/.cargo}/advisory-dbs
# An offline run (UNA_OFFLINE=1, #2707, set by scripts/release-gates.sh) audits against the
# database that scripts/hermetic-fetch.sh fetched, with no fetch here, and only when that fetch
# is at most 24 hours old and is the database's current commit (scripts/hermetic.sh,
# hermetic_advisory_fresh): a database readiness did not refresh within a day fails the gate.
if [ "${UNA_OFFLINE:-}" != 1 ]; then
    cargo deny fetch db || fail "the advisory database could not be fetched"
fi
found=()
for db in "$dbs"/advisory-db-*/; do
    [ -d "$db/.git" ] && found+=("$db")
done
[ ${#found[@]} -eq 1 ] || fail "expected one advisory database in $dbs, found ${#found[@]}"
if [ "${UNA_OFFLINE:-}" = 1 ]; then
    # shellcheck source=scripts/hermetic.sh
    . "$(dirname -- "$0")/hermetic.sh"
    fresh=$(hermetic_advisory_fresh "${found[0]}") \
        || fail "offline run, and the advisory database is not one fetched within $HERMETIC_ADVISORY_HOURS hours (above)"
    echo "advisory-db: offline run, the database scripts/hermetic-fetch.sh fetched (no fetch now): ${fresh#* }"
fi
commit=$(git -C "${found[0]}" log -1 --format='%H %cI') || fail "the advisory database has no commit"
echo "advisory-db: $commit"
committed=$(git -C "${found[0]}" log -1 --format=%ct) || fail "the advisory database has no commit time"
age=$(($(date -u +%s) - committed))
echo "advisory-db age: $((age / 86400)) days $((age % 86400 / 3600)) hours (at most $MAX_AGE_DAYS days)"
[ "$age" -le $((MAX_AGE_DAYS * 86400)) ] \
    || fail "the advisory database's last commit is older than $MAX_AGE_DAYS days: a stale fetch"

echo "== cargo fetch (the locked crates, so the offline audit reads every package)"
# Offline (CARGO_NET_OFFLINE=true in an offline run), the fetch only checks that the cargo cache
# holds every locked crate, and fails naming one it lacks.
cargo fetch --locked || fail "cargo fetch of Cargo.lock"
cargo fetch --locked --manifest-path fuzz/Cargo.toml || fail "cargo fetch of fuzz/Cargo.lock"

echo "== cargo deny"
cargo deny --locked --offline check advisories bans licenses sources || fail "cargo deny"
echo "== cargo deny, the fuzz targets"
cargo deny --manifest-path fuzz/Cargo.toml --config deny.toml --locked --offline check \
    advisories bans licenses sources || fail "cargo deny, the fuzz targets"

echo "== the supply-chain review record"
cargo test --locked -p una-cli --test dependencies || fail "the supply-chain review record"

echo "deps: PASS"
