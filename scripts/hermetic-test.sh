#!/bin/bash
# Tests of the hermetic gate runs (#2707), with no network: the readers of scripts/hermetic.sh
# (lock_value; hermetic_fetch, which returns a cached file by its digest, removes a cached file
# whose digest differs, refuses a pin that is no digest, and refuses any download offline,
# naming the input); scripts/lake-packages.sh in a scratch repository whose lock pins a local
# commit (the mirror's commit given to formal/ with its tree checked and its remote set to the
# manifest's URL, nothing changed when the package is in place, a mirror whose tree differs
# refused, an offline run without the mirror refused, a manifest that disagrees with the lock
# refused); scripts/install-check-toolchain.sh --verify with a stand-in rustc (a toolchain
# whose manifest names a hash the pinned manifest lacks refused, another commit refused, a hash
# key the check does not read refused, Miri's sysroot not ready offline refused);
# scripts/install-build-toolchain.sh --verify with stand-in rustc and rustup (a missing
# toolchain or target named and refused, with nothing installed); the advisory database's
# freshness offline (24 hours since its fetch); scripts/hermetic-fetch.sh refusing a partial
# revert of #2707;
# scripts/build-z3.sh refusing to download offline; and scripts/hermetic-fetch.sh --dry-run,
# which names every input and changes nothing.
#
# Usage: scripts/hermetic-test.sh
set -u

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/hermetic-test.XXXXXX") || exit 1
trap 'rm -rf "${work:?}"' EXIT
. "$root/scripts/hermetic.sh"

status=0 count=0
check() { # name, then a command that must succeed
    local name=$1
    shift
    count=$((count + 1))
    if ! "$@"; then
        echo "error: $name" >&2
        status=1
    fi
}
# same, has and fails are called through check.
# shellcheck disable=SC2329
same() { [ "$1" = "$2" ] || { echo "  got '$1', want '$2'" >&2; return 1; }; }
# shellcheck disable=SC2329
has() { grep -q -F -- "$2" "$1" || { echo "  no '$2' in $1:" >&2; cat "$1" >&2; return 1; }; }
# shellcheck disable=SC2329
fails() { ! "$@" > "$work/out" 2>&1; }

# lock_value: a table's quoted keys and plain keys, the lines before any table, no match outside.
cat > "$work/lock" << 'EOF'
top = "1"
[a]
# key = "commented"
key = "in-a"
"quoted.key" = "q"
[a.b]
key = "in-a-b"
EOF
check "a key before any table" same "$(lock_value "$work/lock" "" top)" 1
check "a key of [a]" same "$(lock_value "$work/lock" a key)" in-a
check "a quoted key" same "$(lock_value "$work/lock" a quoted.key)" q
check "a key of [a.b]" same "$(lock_value "$work/lock" a.b key)" in-a-b
check "no key outside its table" fails lock_value "$work/lock" a top
check "the repository's locks read" same "$(lock_value "$root/supply-chain/z3.lock" standalone z3-5.1.0-arm64-osx-13.3)" \
    81d29e934fd863079a74af35eecaeaef8047e0e12414d33ca322b358d68383db

# hermetic_fetch on a cache of its own; the URL is never reached: offline, or cached.
export UNA_FETCH_CACHE=$work/cache
printf 'the bytes\n' > "$work/file"
digest=$(hermetic_sha256 "$work/file")
mkdir -p "$UNA_FETCH_CACHE/sha256"
cp "$work/file" "$UNA_FETCH_CACHE/sha256/$digest"
check "a cached file by its digest" same "$(UNA_OFFLINE=1 hermetic_fetch https://invalid.invalid/x "$digest" x)" \
    "$UNA_FETCH_CACHE/sha256/$digest"
check "no pin, no fetch" fails hermetic_fetch https://invalid.invalid/x 1234 x
check "an upper-case digest is no pin" fails hermetic_fetch https://invalid.invalid/x "$(echo "$digest" | tr a-f A-F)" x
printf 'other bytes\n' > "$UNA_FETCH_CACHE/sha256/$digest"
check "a cached file whose digest differs fails offline" fails env UNA_OFFLINE=1 sh -c \
    '. "$1/scripts/hermetic.sh"; hermetic_fetch https://invalid.invalid/x "$2" x' sh "$root" "$digest"
check "  and is removed" test ! -e "$UNA_FETCH_CACHE/sha256/$digest"
check "  naming the input and readiness" has "$work/out" "offline run (UNA_OFFLINE=1), and x (https://invalid.invalid/x, SHA-256 $digest)"

# scripts/lake-packages.sh in a scratch root: a local repository stands for Batteries.
fake=$work/root
mkdir -p "$fake/scripts" "$fake/supply-chain" "$fake/formal"
cp "$root/scripts/hermetic.sh" "$root/scripts/lake-packages.sh" "$fake/scripts/"
upstream=$work/batteries
git init --quiet "$upstream"
echo 'theorem t : True := trivial' > "$upstream/Batteries.lean"
git -C "$upstream" add -A
git -C "$upstream" -c user.name=t -c user.email=t@invalid commit --quiet -m one
rev=$(git -C "$upstream" rev-parse HEAD)
tree=$(git -C "$upstream" rev-parse 'HEAD^{tree}')
url=https://example.invalid/batteries
write_lock() { # rev, tree
    printf '[lake.batteries]\nurl = "%s"\nrev = "%s"\ntree = "%s"\n' "$url" "$1" "$2" > "$fake/supply-chain/tools.lock"
}
write_manifest() { # rev
    printf '{"packages":\n [{"url": "%s",\n   "rev": "%s",\n   "name": "batteries"}]}\n' "$url" "$1" > "$fake/formal/lake-manifest.json"
}
write_lock "$rev" "$tree"
write_manifest "$rev"
check "offline, no mirror: refused" fails env UNA_OFFLINE=1 "$fake/scripts/lake-packages.sh"
check "  naming the commit" has "$work/out" "lacks Batteries $rev"
git clone --quiet --bare "$upstream" "$UNA_FETCH_CACHE/git/batteries.git"
check "offline, the mirror: the package from it" env UNA_OFFLINE=1 "$fake/scripts/lake-packages.sh"
package=$fake/formal/.lake/packages/batteries
check "  at the commit" same "$(git -C "$package" rev-parse HEAD)" "$rev"
check "  with the manifest's URL as its remote" same "$(git -C "$package" remote get-url origin)" "$url"
check "in place: nothing changes" sh -c 'UNA_OFFLINE=1 "$1" | grep -q "already in place"' sh "$fake/scripts/lake-packages.sh"
check "the mirror only" sh -c 'UNA_OFFLINE=1 "$1" --mirror | grep -q "the mirror .* holds Batteries"' sh "$fake/scripts/lake-packages.sh"
write_lock "$rev" 0000000000000000000000000000000000000000
rm -rf "$package"
check "a tree that differs: refused" fails env UNA_OFFLINE=1 "$fake/scripts/lake-packages.sh"
check "  naming both trees" has "$work/out" "has the tree $tree, not 0000000000000000000000000000000000000000"
check "  and nothing given to lake" test ! -e "$package"
write_lock "$rev" "$tree"
write_manifest 1111111111111111111111111111111111111111
check "a manifest that disagrees with the lock: refused" fails env UNA_OFFLINE=1 "$fake/scripts/lake-packages.sh"
check "  naming both" has "$work/out" "pins Batteries at 1111111111111111111111111111111111111111, supply-chain/tools.lock at $rev"

# scripts/install-check-toolchain.sh --verify with a stand-in rustc and a pinned manifest of ours.
fake=$work/nightly
mkdir -p "$fake/scripts" "$fake/supply-chain" "$fake/bin" "$fake/sysroot/lib/rustlib"
cp "$root/scripts/hermetic.sh" "$root/scripts/install-check-toolchain.sh" "$fake/scripts/"
printf 'channel = "nightly-2000-01-01"\ncommit = "abc"\n' > "$fake/scripts/check-toolchain.toml"
hash_a=$(printf a | hermetic_sha256 /dev/stdin)
hash_b=$(printf b | hermetic_sha256 /dev/stdin)
hash_c=$(printf c | hermetic_sha256 /dev/stdin)
printf '[pkg.rustc]\nhash = "%s"\nxz_hash = "%s"\n' "$hash_a" "$hash_b" > "$work/manifest"
manifest_digest=$(hermetic_sha256 "$work/manifest")
cp "$work/manifest" "$UNA_FETCH_CACHE/sha256/$manifest_digest"
printf '[checking-nightly]\nchannel = "nightly-2000-01-01"\nurl = "https://invalid.invalid/m"\nmanifest_sha256 = "%s"\n' \
    "$manifest_digest" > "$fake/supply-chain/tools.lock"
cat > "$fake/bin/rustc" << EOF
#!/bin/sh
case "\$*" in
    *-vV*) echo "commit-hash: \${STUB_COMMIT:-abc}" ;;
    *--print\ sysroot*) echo "$fake/sysroot" ;;
esac
EOF
cat > "$fake/bin/cargo" << 'STUB'
#!/bin/sh
[ -z "${STUB_MIRI_FAIL:-}" ]
STUB
chmod 755 "$fake/bin/rustc" "$fake/bin/cargo"
installed=$fake/sysroot/lib/rustlib/multirust-channel-manifest.toml
printf 'xz_hash = "%s"\n' "$hash_b" > "$installed"
check "a toolchain of the pinned manifest" env UNA_OFFLINE=1 PATH="$fake/bin:$PATH" "$fake/scripts/install-check-toolchain.sh" --verify
printf 'xz_hash = "%s"\nhash = "%s"\n' "$hash_b" "$hash_c" > "$installed"
check "a component hash the pinned manifest lacks: refused" fails env UNA_OFFLINE=1 PATH="$fake/bin:$PATH" \
    "$fake/scripts/install-check-toolchain.sh" --verify
check "  naming the hash" has "$work/out" "hashes not in it: $hash_c"
printf 'xz_hash = "%s"\n' "$hash_b" > "$installed"
check "another commit: refused" fails env UNA_OFFLINE=1 STUB_COMMIT=def PATH="$fake/bin:$PATH" \
    "$fake/scripts/install-check-toolchain.sh" --verify
check "  naming it" has "$work/out" "is commit def, not abc"
rm "$UNA_FETCH_CACHE/sha256/$manifest_digest"
check "the pinned manifest not cached, offline: refused" fails env UNA_OFFLINE=1 PATH="$fake/bin:$PATH" \
    "$fake/scripts/install-check-toolchain.sh" --verify
check "  naming it" has "$work/out" "the channel manifest of nightly-2000-01-01"
cp "$work/manifest" "$UNA_FETCH_CACHE/sha256/$manifest_digest"
printf 'xz_hash = "%s"\nhash-sha512 = "%s"\n' "$hash_b" "$hash_c$hash_c" > "$installed"
check "a hash key the check does not read: refused" fails env UNA_OFFLINE=1 PATH="$fake/bin:$PATH" \
    "$fake/scripts/install-check-toolchain.sh" --verify
check "  naming it" has "$work/out" "names a hash this check does not read: hash-sha512"
printf 'xz_hash = "%s"\n' "$hash_b" > "$installed"
check "Miri's sysroot not ready offline: refused" fails env UNA_OFFLINE=1 STUB_MIRI_FAIL=1 PATH="$fake/bin:$PATH" \
    "$fake/scripts/install-check-toolchain.sh" --verify
check "  naming it" has "$work/out" "Miri's sysroot of nightly-2000-01-01 is not ready offline"
rm "$UNA_FETCH_CACHE/sha256/$manifest_digest"

# scripts/install-build-toolchain.sh --verify with stand-in rustc and rustup, which log every
# call and the RUSTUP_AUTO_INSTALL each saw: the toolchain of rust-toolchain.toml with its
# components and targets passes; a missing toolchain, component or target is named and fails,
# and nothing is installed (no `rustup toolchain install`, automatic install off).
fake=$work/build
mkdir -p "$fake/scripts" "$fake/supply-chain" "$fake/bin" "$fake/sysroot/lib/rustlib"
cp "$root/scripts/hermetic.sh" "$root/scripts/install-build-toolchain.sh" "$fake/scripts/"
printf '[toolchain]\nchannel = "9.9.9"\ncomponents = ["clippy", "rustfmt"]\ntargets = ["x86_64-unknown-linux-musl"]\n' \
    > "$fake/rust-toolchain.toml"
cp "$work/manifest" "$UNA_FETCH_CACHE/sha256/$manifest_digest"
printf '[build-toolchain]\nchannel = "9.9.9"\nurl = "https://invalid.invalid/b"\nmanifest_sha256 = "%s"\n' \
    "$manifest_digest" > "$fake/supply-chain/tools.lock"
printf 'xz_hash = "%s"\n' "$hash_b" > "$fake/sysroot/lib/rustlib/multirust-channel-manifest.toml"
cat > "$fake/bin/rustc" << STUB
#!/bin/sh
echo "rustc \$* RUSTUP_AUTO_INSTALL=\${RUSTUP_AUTO_INSTALL:-unset}" >> "$fake/calls"
[ -z "\${STUB_MISSING:-}" ] || { echo "error: toolchain '9.9.9-x' is not installed" >&2; exit 1; }
case "\$*" in
    *-vV*) echo "host: aarch64-apple-darwin" ;;
    *--print\ sysroot*) echo "$fake/sysroot" ;;
esac
STUB
cat > "$fake/bin/rustup" << STUB
#!/bin/sh
echo "rustup \$* RUSTUP_AUTO_INSTALL=\${RUSTUP_AUTO_INSTALL:-unset}" >> "$fake/calls"
case "\$*" in
    component\ list*)
        printf 'cargo-aarch64-apple-darwin\nclippy-aarch64-apple-darwin\nrustfmt-aarch64-apple-darwin\nrust-std-aarch64-apple-darwin\n'
        [ -n "\${STUB_NO_TARGET:-}" ] || echo rust-std-x86_64-unknown-linux-musl
        ;;
    *) exit 1 ;;
esac
STUB
chmod 755 "$fake/bin/rustc" "$fake/bin/rustup"
check "the build toolchain of the pinned manifest" env UNA_OFFLINE=1 PATH="$fake/bin:$PATH" \
    "$fake/scripts/install-build-toolchain.sh" --verify
check "  with automatic install off" sh -c '! grep -q "RUSTUP_AUTO_INSTALL=unset" "$1"' sh "$fake/calls"
rm -f "$fake/calls"
check "the build toolchain missing: refused" fails env UNA_OFFLINE=1 STUB_MISSING=1 PATH="$fake/bin:$PATH" \
    "$fake/scripts/install-build-toolchain.sh" --verify
check "  naming it" has "$work/out" "the toolchain 9.9.9 is not installed"
check "  installing nothing" sh -c '! grep -q "toolchain install" "$1" && ! grep -q "RUSTUP_AUTO_INSTALL=unset" "$1"' sh "$fake/calls"
check "a target missing: refused" fails env UNA_OFFLINE=1 STUB_NO_TARGET=1 PATH="$fake/bin:$PATH" \
    "$fake/scripts/install-build-toolchain.sh" --verify
check "  naming it" has "$work/out" "lacks what rust-toolchain.toml lists: x86_64-unknown-linux-musl"
printf 'channel = "9.9.8"\n' > "$fake/rust-toolchain.toml"
check "a channel the lock does not pin: refused" fails env UNA_OFFLINE=1 PATH="$fake/bin:$PATH" \
    "$fake/scripts/install-build-toolchain.sh" --verify
check "  naming both" has "$work/out" "names 9.9.8, and the [build-toolchain] table of supply-chain/tools.lock 9.9.9"
rm "$UNA_FETCH_CACHE/sha256/$manifest_digest"

# The advisory database's freshness offline (hermetic_advisory_fresh): a stamp of its current
# commit within 24 hours passes; one 25 hours old, of another commit, or none fails.
db=$work/advisory-db
git init -q "$db" && git -C "$db" -c user.name=t -c user.email=t@t commit -q --allow-empty -m db
db_commit=$(git -C "$db" rev-parse HEAD)
now=$(date -u +%s)
check "no fetch stamp: refused" fails hermetic_advisory_fresh "$db"
printf '%s %s\n' "$now" "$db_commit" > "$UNA_FETCH_CACHE/advisory-db.fetched"
check "a fetch stamp of now" sh -c '. "$1"; hermetic_advisory_fresh "$2" > /dev/null' sh "$root/scripts/hermetic.sh" "$db"
printf '%s %s\n' "$((now - 25 * 3600))" "$db_commit" > "$UNA_FETCH_CACHE/advisory-db.fetched"
check "a fetch 25 hours old: refused" fails hermetic_advisory_fresh "$db"
check "  naming its age" has "$work/out" "fetched 25 hours ago, over 24"
printf '%s %s\n' "$now" 0000000000000000000000000000000000000000 > "$UNA_FETCH_CACHE/advisory-db.fetched"
check "a stamp of another commit: refused" fails hermetic_advisory_fresh "$db"
rm -f "$UNA_FETCH_CACHE/advisory-db.fetched"

# scripts/build-z3.sh never downloads the Z3 source offline.
check "build-z3 offline without a local copy: refused" fails env UNA_OFFLINE=1 "$root/scripts/build-z3.sh" --out "$work/z3"
check "  naming UNA_Z3_SOURCE" has "$work/out" "UNA_Z3_SOURCE names it"

# scripts/hermetic-fetch.sh refuses a partial revert of #2707: in a tree whose files lack their
# offline contract (here: only the two hermetic scripts and a deps-audit.sh from before), it
# names them and checks no input.
fake=$work/partial
mkdir -p "$fake/scripts"
cp "$root/scripts/hermetic.sh" "$root/scripts/hermetic-fetch.sh" "$fake/scripts/"
printf '#!/bin/sh\ncargo deny fetch db\n' > "$fake/scripts/deps-audit.sh"
check "a partial revert: refused" fails env PATH="$PATH" bash "$fake/scripts/hermetic-fetch.sh" --verify
check "  naming the files" has "$work/out" "predate the hermetic runs (a partial revert of #2707): supply-chain/tools.lock scripts/local-ci/Dockerfile"
check "  and deps-audit.sh" has "$work/out" "scripts/deps-audit.sh"
check "  checking no input" sh -c '! grep -q "crates:" "$1"' sh "$work/out"
rm "$fake/scripts/hermetic.sh"
check "no scripts/hermetic.sh: refused" fails env PATH="$PATH" bash "$fake/scripts/hermetic-fetch.sh" --verify
check "  naming it" has "$work/out" "no scripts/hermetic.sh (a partial revert of #2707)"

# scripts/hermetic-fetch.sh --dry-run: every input named, nothing written.
check "the dry run" sh -c '"$1" --dry-run --docker > "$2" 2>&1' sh "$root/scripts/hermetic-fetch.sh" "$work/dry"
for input in "build toolchain 1.98.1" "the crates of Cargo.lock" "advisory database" "nightly-" "lean archive" "Batteries" \
    "z3-standalone archive" "Z3 source tarball" "cargo-nextest" "shellcheck" "ubuntu:24.04@sha256:" "apt snapshot"; do
    check "the dry run names $input" has "$work/dry" "$input"
done
check "  and fetched nothing" test ! -e "$UNA_FETCH_CACHE/tools"

if [ "$status" = 0 ]; then
    echo "hermetic-test: PASS ($count checks)"
fi
exit "$status"
