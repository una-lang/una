#!/bin/sh
# The parts of the `sanitize` release gate (scripts/sanitize.sh, #766) on a hosted x86-64 Linux
# runner, one part per job of .github/workflows/sanitize-linux.yml (#2691, epic #2684). Each part
# runs the commands of scripts/sanitize.sh with the same checking toolchain
# (scripts/check-toolchain.toml), flags, options, counts and checks; only what differs between
# macOS and Linux differs, and each such difference is named where it is made:
#
# - AddressSanitizer's runtime is a static library on Linux (`librustc-nightly_rt.asan.a`), not
#   the dylib of macOS, so the shim links it whole into the executable, and its functions are
#   defined in the binary rather than imported. "The binary calls AddressSanitizer's checks" is
#   therefore read from the disassembly (a call to `__asan_report_*`) rather than from the
#   undefined symbols (`nm -u`), which on Linux never name them.
# - The fuzz targets' counters floors are measured on Linux: see `fuzz_setup` below.
# - The fuzz targets are built once (part `fuzz-build`) and each runs in a job of its own
#   (part `fuzz-target`), from the binaries the build job recorded by their SHA-256.
# - Miri refuses no isolated operation on Linux by ending the run: see `miriflags` below.
# - Miri runs the unit tests of `una-rt` in shards (part `miri-shard`), each a fixed slice of the
#   sorted list of the tests Miri compiles, and the few tests named in `miri_alone` each in a
#   last shard of its own; part `miri-summary` adds the shards up and applies the checks
#   scripts/sanitize.sh applies to its one run.
#
# Parts (each ends with PASS or FAIL and the step that failed):
#   miri-list                 the test lists, natively and under Miri, and the count of `miri` mentions
#   miri-shard K N            Miri on shard K of N of the unit tests of una-rt
#   miri-plan K N LIST        the tests of shard K of N of the sorted LIST, one per line
#   miri-summary DIR          the shards' results under DIR (one directory per shard, and `list`)
#   asan-units                the unit tests of una-rt under AddressSanitizer, at their full sizes
#   asan-native               the native equivalence test against una-rt built with AddressSanitizer
#   fuzz-build                the fuzz targets built, checked, and the canary
#   fuzz-target NAME          one fuzz target, at the gate's count, from the binaries of fuzz-build
#   seeded                    a seeded use after free in una-rt, which Miri and AddressSanitizer
#                             must both report; the checkout is changed, so it runs in a job of
#                             its own and never on a commit's evidence
#
# Everything is written under target/sanitize and target/fuzz, as by scripts/sanitize.sh.
#
# Parts miri-plan and miri-summary build and run nothing and run on any system, for their tests
# (scripts/sanitize-hosted-test.sh); every other part runs on Linux only.
#
# Usage: scripts/sanitize-hosted.sh PART [ARGS]
set -u

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
# As scripts/sanitize.sh: the release evidence keeps the unoptimized build.
export CARGO_PROFILE_DEV_OPT_LEVEL=0

fail() {
    echo "sanitize-hosted: FAIL ($1)" >&2
    exit 1
}

step() {
    name=$1
    shift
    echo "== $name"
    "$@" || fail "$name"
}

part=${1:-}
[ -n "$part" ] || fail "no part named; see the usage at the top of this script"
shift
case $part in
miri-plan | miri-summary) ;;
*) [ "$(uname -s)" = Linux ] || fail "Linux only: on macOS scripts/sanitize.sh runs the whole gate" ;;
esac

# The SHA-256 of the file $1, in hex.
sha256_of() {
    if command -v sha256sum > /dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    else
        shasum -a 256 "$1" | cut -d ' ' -f 1
    fi
}

out=$root/target/sanitize
mkdir -p "$out"
# Permissive provenance, as scripts/sanitize.sh. And one flag of Linux only: a file operation
# that Miri's isolation refuses returns an error to the program, with a warning, rather than
# ending the run. On Linux una-interp reads /proc/sys/vm/max_map_count for the cap on started
# tasks (`task_cap`, ADR 0117 rule 2), on every run's start; on macOS it reads nothing there,
# and under the flag the read fails and the cap is None, as on macOS. The tests that use the
# file system on purpose are ignored by name (scripts/sanitize-miri-ignored.txt) and never run.
miriflags="-Zmiri-permissive-provenance -Zmiri-isolation-error=warn"

# The tests that Miri runs each in a shard of its own, the last shards, in this order: each costs
# more under Miri than all the others of a shard together, so in a shared shard it would hold
# that shard past its time box. The workflow gives the last shards, as many as the tests named
# here (MIRI_ALONE_SHARDS there), a time box of their own; nothing here is skipped or reduced.
# - host::tests::the_measure_of_untraced_operations_finds_a_cost_in_the_size (#2382): renders an
#   `Int` of 19,085 digits into the trace a hundred times, which Miri interprets digit by digit;
#   in a shard of 18 tests it alone ran past that shard's 150 minutes (hosted run 49199199508).
# - values::tests::contains_stops_at_the_first_equal_item_at_every_size: 421 s of Miri's clock and
#   about 75 minutes of the wall clock, of the 87 its shard of 19 tests took (hosted run
#   49286240987), within three minutes of that shard's time box.
miri_alone="host::tests::the_measure_of_untraced_operations_finds_a_cost_in_the_size values::tests::contains_stops_at_the_first_equal_item_at_every_size"

# The tests of shard $1 of $2 of the sorted list $3, onto standard output. The tests of
# `miri_alone` take the last shards, one each; the others, shard K of the first L the tests at
# positions K, K+L, K+2L, ... of the list without them, so tests of one module, which tend to
# cost alike, spread over the shards. Every test of the list is in exactly one shard.
miri_plan() {
    plan_k=$1
    plan_n=$2
    plan_list=$3
    case "$plan_k:$plan_n" in
    *[!0-9:]* | :* | *:) fail "a shard is K of N, 1 <= K <= N" ;;
    esac
    [ "$plan_k" -ge 1 ] && [ "$plan_k" -le "$plan_n" ] || fail "a shard is K of N, 1 <= K <= N"
    [ -s "$plan_list" ] || fail "no list of tests at $plan_list"
    plan_alone=0
    for t in $miri_alone; do
        grep -qxF -- "$t" "$plan_list" || fail "$t, which Miri runs alone, is not a test of the list"
        plan_alone=$((plan_alone + 1))
    done
    plan_shared=$((plan_n - plan_alone))
    [ "$plan_shared" -ge 1 ] || fail "$plan_n shards leave none for the tests that do not run alone"
    if [ "$plan_k" -le "$plan_shared" ]; then
        printf '%s\n' $miri_alone | grep -vxF -f - "$plan_list" \
            | awk -v k="$plan_k" -v n="$plan_shared" '(NR - k) % n == 0'
    else
        printf '%s\n' $miri_alone | sed -n "$((plan_k - plan_shared))p"
    fi
}

# The checking toolchain, as scripts/sanitize.sh checks it: a missing or different one fails.
toolchain() {
    channel=$(sed -n 's/^channel *= *"\(.*\)"$/\1/p' scripts/check-toolchain.toml)
    commit=$(sed -n 's/^commit *= *"\(.*\)"$/\1/p' scripts/check-toolchain.toml)
    [ -n "$channel" ] && [ -n "$commit" ] || fail "scripts/check-toolchain.toml names no channel and commit"
    have=$(rustc +"$channel" -vV 2>/dev/null | sed -n 's/^commit-hash: //p')
    [ "$have" = "$commit" ] \
        || fail "the checking toolchain $channel ($commit) is missing or differs; run scripts/install-check-toolchain.sh"
    host=$(rustc +"$channel" -vV | sed -n 's/^host: //p')
    linker_var=CARGO_TARGET_$(echo "$host" | tr '[:lower:]-' '[:upper:]_')_LINKER
}

# Whether the binary $1 calls AddressSanitizer's checks: on Linux the runtime is linked in, so
# its report functions are defined in the binary, and the instrumented code's calls to them are
# what shows that the code is instrumented.
calls_asan() {
    objdump -d --no-show-raw-insn "$1" 2>/dev/null | grep -q -m 1 'call.*<__asan_report_'
}

# The list of the unit tests of una-rt that Miri compiles, sorted, into $1.
miri_list() {
    env MIRIFLAGS="$miriflags" cargo +"$channel" miri test -p una-rt --lib -- --list 2>/dev/null \
        | sed -n 's/: test$//p' | sort > "$1"
    [ -s "$1" ] || fail "the tests of una-rt could not be listed under Miri"
}

# una-rt built with AddressSanitizer into target/sanitize, as scripts/sanitize.sh builds it.
asan_runtime() {
    asan=$(rustc +"$channel" --print sysroot)/lib/rustlib/$host/lib/librustc-nightly_rt.asan.a
    [ -f "$asan" ] || fail "the checking toolchain has no AddressSanitizer runtime at $asan"
    step "una-rt with AddressSanitizer" \
        env RUSTFLAGS="-Zsanitizer=address --cfg una_asan" cargo +"$channel" build -p una-rt \
        --target "$host" --target-dir target/sanitize
}

# The test binary of una-rt's unit tests with AddressSanitizer, into $asan_tests_binary: exactly
# one artifact whose profile is a test's, as scripts/sanitize.sh requires.
asan_tests() {
    asan_tests_binaries=$(env RUSTFLAGS="-Zsanitizer=address --cfg una_asan" "$linker_var=/usr/bin/cc" CC=/usr/bin/cc \
        cargo +"$channel" test -p una-rt --lib --target "$host" --target-dir target/sanitize \
        --no-run --message-format=json 2>/dev/null \
        | grep '"profile":{[^}]*"test":true' | sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
    [ "$(printf '%s\n' "$asan_tests_binaries" | grep -c .)" = 1 ] \
        || fail "the unit tests of una-rt built as $(printf '%s\n' "$asan_tests_binaries" | grep -c .) test binaries, not one"
    asan_tests_binary=$asan_tests_binaries
    [ -n "$asan_tests_binary" ] && [ -x "$asan_tests_binary" ] \
        || fail "the unit tests of una-rt did not build with AddressSanitizer"
    calls_asan "$asan_tests_binary" \
        || fail "the unit tests of una-rt are not instrumented with AddressSanitizer"
    ASAN_OPTIONS="verbosity=1" "$asan_tests_binary" --list 2>&1 \
        | grep -q "AddressSanitizer: libc interceptors initialized" \
        || fail "AddressSanitizer is not active in the unit tests of una-rt"
}

# The fuzz targets' functions, with the check of instrumentation made for Linux (calls_asan).
fuzz_setup() {
    . "$root/scripts/fuzz-targets.sh"
    fuzz_out=$root/target/fuzz
    fuzz_bin=$fuzz_out/build/$host/release
    FUZZ_CEILING=600
    # The counters floor is the one floor that depends on the platform: it counts the
    # instrumented code libFuzzer loads, and GNU ld's `--gc-sections` keeps far less of it in an
    # x86-64 Linux binary than ld64 keeps on macOS (literal: 6,379 counters here, 472,193 on the
    # Mac). The Linux floors are nine tenths of the counters of hosted run 49197319887, as the
    # Mac's are of a Mac run; the `cov` and `ft` floors, which count what a run reached, are the
    # gate's own and unchanged. A target not named here keeps the gate's floor (1 for the
    # targets whose floors are placeholders).
    linux_counters="literal:5741 words:166626 json:43104 provenance:1645 archive:2956 ita_lock:16188"
    floors=""
    for f in $FUZZ_FLOORS; do
        name=${f%%:*}
        rest=${f#*:}
        for l in $linux_counters; do
            [ "${l%%:*}" = "$name" ] && rest=${l#*:}:${rest#*:}
        done
        floors="$floors $name:$rest"
    done
    for l in $linux_counters; do
        case " $floors " in *" ${l%%:*}:"*) ;; *) fail "the Linux counters floor of ${l%%:*} names no target of scripts/fuzz-targets.sh" ;; esac
    done
    FUZZ_FLOORS=$floors
}

fuzz_check_instrumented_linux() {
    for target in "$@"; do
        calls_asan "$fuzz_bin/$target" \
            || fail "the fuzz target $target is not instrumented with AddressSanitizer"
        mkdir -p "$fuzz_out/$target/check"
        ASAN_OPTIONS="verbosity=1:detect_leaks=0" "$fuzz_bin/$target" -runs=0 \
            -artifact_prefix="$fuzz_out/$target/check/" 2>&1 \
            | grep -q "AddressSanitizer: libc interceptors initialized" \
            || fail "AddressSanitizer is not active in the fuzz target $target"
    done
}

case $part in
miri-list)
    toolchain
    # The checks of scripts/sanitize.sh that need no Miri run of the tests: every test of una-rt
    # is one Miri compiles, by name, and the mentions of `miri` in una-rt are the 28 it states.
    cargo test -p una-rt --lib -- --list 2>/dev/null | sed -n 's/: test$//p' | sort > "$out/all.txt"
    [ -s "$out/all.txt" ] || fail "the tests of una-rt could not be listed"
    miri_list "$out/miri-all.txt"
    diff "$out/all.txt" "$out/miri-all.txt" >&2 \
        || fail "the tests of una-rt differ from those Miri compiles (above: < all, > under Miri)"
    grep -v '^#' scripts/sanitize-miri-ignored.txt | sort > "$out/expected.txt"
    reduced=$(grep -rn 'miri' crates/una-rt | grep -vc 'cfg_attr(miri, ignore')
    [ "$reduced" = 28 ] || fail "una-rt mentions miri $reduced times outside its ignore attributes, and scripts/sanitize.sh states 28"
    echo "the tests of una-rt: $(wc -l < "$out/all.txt" | tr -d ' '), all compiled by Miri; $(wc -l < "$out/expected.txt" | tr -d ' ') to be ignored"
    echo "sanitize-hosted: PASS (miri-list, $channel, $host)"
    ;;
miri-shard)
    k=${1:-}
    n=${2:-}
    case "$k:$n" in
    *[!0-9:]* | :* | *:) fail "miri-shard takes K and N, 1 <= K <= N" ;;
    esac
    [ "$k" -ge 1 ] && [ "$k" -le "$n" ] || fail "miri-shard takes K and N, 1 <= K <= N"
    # The workflow's count of the shards with the long time box, when it gives one, is the
    # count of the tests that run alone.
    alone=$(printf '%s\n' $miri_alone | grep -c .)
    [ -z "${MIRI_ALONE_SHARDS:-}" ] || [ "$MIRI_ALONE_SHARDS" = "$alone" ] \
        || fail "the workflow gives $MIRI_ALONE_SHARDS shards the long time box, and $alone tests run alone"
    toolchain
    step "The Miri sysroot" cargo +"$channel" miri setup
    miri_list "$out/miri-all.txt"
    miri_plan "$k" "$n" "$out/miri-all.txt" > "$out/shard.txt" || exit 1
    [ -s "$out/shard.txt" ] || fail "shard $k of $n holds no test"
    size=$(wc -l < "$out/shard.txt" | tr -d ' ')
    echo "== Miri on shard $k of $n of the unit tests of una-rt ($size tests)"
    start=$(date +%s)
    # `--exact` with the names: each runs exactly the named test. libtest's report of each
    # test's time (`--report-time`) is Miri's simulated clock; the wall clock at which each line
    # ends, in seconds since the start, goes to miri-times.log, so the wall time of each test is
    # the difference from the line before (Miri runs one test at a time). A shard stopped at its
    # time box still names in miri.log the test it was running, whose line has not ended.
    # shellcheck disable=SC2046
    { env MIRIFLAGS="$miriflags" cargo +"$channel" miri test -p una-rt --lib -- --exact \
        -Z unstable-options --report-time $(cat "$out/shard.txt") 2>&1
        echo $? > "$out/miri.rc"; } \
        | tee "$out/miri.log" \
        | while IFS= read -r line; do printf '%6d %s\n' "$(( $(date +%s) - start ))" "$line"; done \
            > "$out/miri-times.log"
    [ "$(cat "$out/miri.rc")" = 0 ] \
        || { cat "$out/miri.log"; fail "Miri on shard $k of $n of the unit tests of una-rt"; }
    grep -E '^ *[0-9]+ test ' "$out/miri-times.log" | grep -v ' ignored' || true
    seconds=$(( $(date +%s) - start ))
    grep -E '^test result' "$out/miri.log"
    sed -n 's/^test \([^ ]*\) \.\.\. ignored.*$/\1/p' "$out/miri.log" | sort > "$out/ignored.txt"
    summary=$(grep -E '^test result: ok\.' "$out/miri.log" | head -1)
    passed=$(echo "$summary" | sed -n 's/.* \([0-9]*\) passed.*/\1/p')
    ignored_count=$(echo "$summary" | sed -n 's/.* \([0-9]*\) ignored.*/\1/p')
    [ -n "$passed" ] && [ -n "$ignored_count" ] && [ $((passed + ignored_count)) = "$size" ] \
        || fail "Miri passed ${passed:-none} and ignored ${ignored_count:-none} of the $size tests of shard $k"
    [ "$(wc -l < "$out/ignored.txt" | tr -d ' ')" = "$ignored_count" ] \
        || fail "shard $k: the ignored lines of the log are not the $ignored_count of its summary"
    # The isolated operations that returned an error (see `miriflags`), counted for the record.
    isolation=$(grep -c 'due to isolation' "$out/miri.log")
    printf 'shard=%s\nshards=%s\nsize=%s\npassed=%s\nignored=%s\nseconds=%s\nisolation_warnings=%s\nlist_sha256=%s\n' \
        "$k" "$n" "$size" "$passed" "$ignored_count" "$seconds" "$isolation" \
        "$(sha256_of "$out/miri-all.txt")" > "$out/shard.result"
    cat "$out/shard.result"
    echo "sanitize-hosted: PASS (miri-shard $k of $n, $channel, $host)"
    ;;
miri-plan)
    miri_plan "${1:-}" "${2:-}" "${3:-}"
    ;;
miri-summary)
    dir=${1:-}
    [ -d "$dir" ] || fail "miri-summary takes the directory of the shards' results"
    list=$dir/list/miri-all.txt
    [ -s "$list" ] || fail "no list of the tests under $dir/list"
    [ -s "$dir/list/expected.txt" ] || fail "no list of the tests to ignore under $dir/list"
    list_sha=$(sha256_of "$list")
    total=$(wc -l < "$list" | tr -d ' ')
    results=$(find "$dir" -name shard.result -type f | sort)
    [ -n "$results" ] || fail "no shard results under $dir"
    n=$(sed -n 's/^shards=//p' $results | sort -u)
    [ "$(printf '%s\n' "$n" | grep -c .)" = 1 ] || fail "the shards disagree on their number: $n"
    case $n in '' | *[!0-9]*) fail "the shards' number is not a number: $n" ;; esac
    # The shards with no result (one cancelled or timed out uploads no shard.result) by number.
    missing=""
    i=1
    while [ "$i" -le "$n" ]; do
        grep -qx "shard=$i" $results || missing="$missing $i"
        i=$((i + 1))
    done
    [ -z "$missing" ] || fail "no result from shard$missing of $n"
    [ "$(printf '%s\n' "$results" | grep -c .)" = "$n" ] \
        || fail "$(printf '%s\n' "$results" | grep -c .) shard results, not $n"
    passed=0
    ignored=0
    : > "$out/summary-names.txt"
    : > "$out/summary-ignored.txt"
    for r in $results; do
        d=$(dirname "$r")
        [ "$(sed -n 's/^list_sha256=//p' "$r")" = "$list_sha" ] \
            || fail "$d listed other tests than the list job"
        cat "$d/shard.txt" >> "$out/summary-names.txt"
        cat "$d/ignored.txt" >> "$out/summary-ignored.txt"
        passed=$((passed + $(sed -n 's/^passed=//p' "$r")))
        ignored=$((ignored + $(sed -n 's/^ignored=//p' "$r")))
    done
    # Every test in exactly one shard.
    sort "$out/summary-names.txt" | diff "$list" - >&2 \
        || fail "the shards' tests are not each test of the list once (above: < list, > shards)"
    # The checks of scripts/sanitize.sh on the sum of the shards.
    sort "$out/summary-ignored.txt" | diff "$dir/list/expected.txt" - >&2 \
        || fail "the tests Miri ignores differ from scripts/sanitize-miri-ignored.txt (above: < expected, > ignored)"
    expected_ignored=$(wc -l < "$dir/list/expected.txt" | tr -d ' ')
    [ "$ignored" = "$expected_ignored" ] && [ $((passed + ignored)) = "$total" ] \
        || fail "Miri passed $passed and ignored $ignored of $total tests, where $expected_ignored are to be ignored"
    echo "test result: ok. $passed passed; 0 failed; $ignored ignored (Miri, $n shards, $total tests)"
    echo "sanitize-hosted: PASS (miri-summary)"
    ;;
asan-units)
    toolchain
    asan_runtime
    asan_tests
    # The options of scripts/sanitize.sh, with their reasons there (#778, #1700).
    step "The unit tests of una-rt with AddressSanitizer" \
        env ASAN_OPTIONS="abort_on_error=1:detect_leaks=0:allocator_may_return_null=1" "$asan_tests_binary"
    echo "sanitize-hosted: PASS (asan-units, $channel, $host)"
    ;;
asan-native)
    toolchain
    asan_runtime
    shim=$out/shim
    mkdir -p "$shim"
    # The static runtime linked whole, as rustc links it for a Rust executable on Linux; the
    # system libraries it needs are among those `una build` passes (crates/una-cli/src/build.rs).
    cat > "$shim/cc" <<EOF
#!/bin/sh
exec /usr/bin/cc -Wl,--whole-archive "$asan" -Wl,--no-whole-archive "\$@"
EOF
    chmod +x "$shim/cc"
    runtime=$out/$host/debug/libuna_rt.a
    step "una and its tests, linked by the system linker" \
        env "$linker_var=/usr/bin/cc" CC=/usr/bin/cc cargo build -p una-cli --tests
    canary=$out/canary
    mkdir -p "$canary/src"
    cp verification.lock "$canary/"
    printf '[package]\nname = "canary"\nversion = "0.1.0"\nedition = "0.3"\n\n[run]\nentry = "canary"\ngrants = ["console"]\n' \
        > "$canary/una.toml"
    printf 'module canary\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  @console.print("sanitized")\n' \
        > "$canary/src/canary.una"
    build_canary() {
        (cd "$canary" && env UNA_LINKER=cc UNA_RT_LIB="$runtime" PATH="$shim:$PATH" "$root/target/debug/una" build .)
    }
    step "The canary, linked through the shim" build_canary
    ASAN_OPTIONS="verbosity=1" "$canary/target/una/canary" 2>&1 \
        | grep -q "AddressSanitizer: libc interceptors initialized" \
        || fail "AddressSanitizer is not active in an executable linked through the shim"
    calls_asan "$canary/target/una/canary" \
        || fail "the runtime linked through the shim is not instrumented with AddressSanitizer"
    echo "== The native equivalence test against it"
    env "$linker_var=/usr/bin/cc" CC=/usr/bin/cc UNA_LINKER=cc UNA_RT_LIB="$runtime" PATH="$shim:$PATH" \
        ASAN_OPTIONS="abort_on_error=1:detect_leaks=0" \
        cargo test -p una-cli --test native -- interpreter:: the_generated_programs_are_the_runnable_programs_on_disk \
        the_native_lists_name_runnable_programs_only --test-threads=1 --nocapture 2>&1 | tee "$out/native.log"
    if ! grep -q '^test result: ok\.' "$out/native.log"; then
        # The test compares the exit status, the output and the trace, not the native run's
        # error output, where an AddressSanitizer report or a runtime diagnostic is. Each failed
        # program (up to five) is built and run again here, the same way, for that output only:
        # this changes no verdict, the step has failed.
        # The names come from libtest's closing list of failures (`    interpreter::<name>`):
        # with --nocapture a test's own output can split its `... FAILED` line.
        sed -n 's/^    interpreter::\([A-Za-z0-9_]*\)$/\1/p' "$out/native.log" | sort -u | head -5 \
            | while read -r test; do
                program=$(echo "$test" | sed 's/__/\//g')
                replay=$out/replay/$test
                rm -rf "${replay:?}"
                mkdir -p "$replay"
                cp -R "$program/." "$replay/" 2>/dev/null || cp "$program" "$replay/"
                echo "== Replay of $program (its error output)"
                (cd "$replay" && env UNA_LINKER=cc UNA_RT_LIB="$runtime" PATH="$shim:$PATH" \
                    "$root/target/debug/una" build . --out "$replay/exe" 2>&1 | tail -20)
                (cd "$replay" && ASAN_OPTIONS="abort_on_error=1:detect_leaks=0" ./exe --grant console \
                    > "$replay/run.log" 2>&1; echo "exit status: $?"; tail -40 "$replay/run.log")
            done
        fail "The native equivalence test against it"
    fi
    echo "sanitize-hosted: PASS (asan-native, $channel, $host)"
    ;;
fuzz-build)
    toolchain
    fuzz_setup
    step "The fuzz targets, with libFuzzer and AddressSanitizer" fuzz_build
    fuzz_check_listed
    targets=$(for entry in canary $FUZZ_TARGETS; do echo "${entry%%:*}"; done)
    # shellcheck disable=SC2086
    fuzz_check_instrumented_linux $targets
    fuzz_canary
    # The binaries the target jobs run, with their digests.
    # shellcheck disable=SC2086
    (cd "$fuzz_bin" && sha256sum $targets) > "$fuzz_out/SHA256SUMS"
    # shellcheck disable=SC2086
    tar -cf "$fuzz_out/targets.tar" -C "$fuzz_bin" $targets
    cp "$fuzz_out/SHA256SUMS" "$fuzz_out/targets.SHA256SUMS"
    echo "sanitize-hosted: PASS (fuzz-build, $channel, $host)"
    ;;
fuzz-target)
    target=${1:-}
    [ -n "$target" ] || fail "fuzz-target takes the target's name"
    # The binaries come from fuzz-build, under target/fuzz/bin with their SHA256SUMS; this
    # part builds nothing and needs no toolchain: the host's triple names the path only.
    host=$(uname -m)-unknown-linux-gnu
    fuzz_setup
    runs=$(for entry in $FUZZ_TARGETS; do [ "${entry%%:*}" = "$target" ] && echo "${entry#*:}"; done)
    [ -n "$runs" ] || fail "$target is not a fuzz target of scripts/fuzz-targets.sh"
    mkdir -p "$fuzz_bin"
    [ -f "$fuzz_out/bin/targets.tar" ] && [ -f "$fuzz_out/bin/targets.SHA256SUMS" ] \
        || fail "no binaries of fuzz-build under target/fuzz/bin"
    tar -xf "$fuzz_out/bin/targets.tar" -C "$fuzz_bin" "$target"
    (cd "$fuzz_bin" && grep "  $target\$" "$fuzz_out/bin/targets.SHA256SUMS" | sha256sum -c -) \
        || fail "the binary of $target is not the one fuzz-build recorded"
    fuzz_check_instrumented_linux "$target"
    fuzz_target "$target" "$runs" 1
    echo "sanitize-hosted: PASS (fuzz-target $target)"
    ;;
seeded)
    toolchain
    # A use after free in a test of una-rt, appended to this checkout only. Miri must report it
    # as undefined behavior, and AddressSanitizer as a heap use after free; either one missing
    # fails this part.
    cat >> crates/una-rt/src/lib.rs <<'EOF'

#[cfg(test)]
#[allow(unsafe_code)]
mod seeded_memory_error {
    #[test]
    fn a_read_after_free() {
        let boxed = Box::new(0x5eed_u64);
        let pointer: *const u64 = &*boxed;
        drop(boxed);
        // SAFETY: none. This is the seeded error that the sanitizers must report.
        let value = unsafe { *pointer };
        std::hint::black_box(value);
    }
}
EOF
    seeded=seeded_memory_error::a_read_after_free
    echo "== Miri on the seeded use after free"
    env MIRIFLAGS="$miriflags" cargo +"$channel" miri test -p una-rt --lib -- --exact "$seeded" \
        > "$out/seeded-miri.log" 2>&1
    miri_rc=$?
    grep -E 'Undefined Behavior' "$out/seeded-miri.log" | head -3
    [ "$miri_rc" != 0 ] && grep -q 'Undefined Behavior' "$out/seeded-miri.log" \
        || { cat "$out/seeded-miri.log"; fail "Miri did not report the seeded use after free"; }
    asan_runtime
    asan_tests
    echo "== AddressSanitizer on the seeded use after free"
    env ASAN_OPTIONS="abort_on_error=1:detect_leaks=0:allocator_may_return_null=1" "$asan_tests_binary" \
        --exact "$seeded" > "$out/seeded-asan.log" 2>&1
    asan_rc=$?
    grep -E 'ERROR: AddressSanitizer' "$out/seeded-asan.log" | head -3
    [ "$asan_rc" != 0 ] && grep -q 'ERROR: AddressSanitizer: heap-use-after-free' "$out/seeded-asan.log" \
        || { cat "$out/seeded-asan.log"; fail "AddressSanitizer did not report the seeded use after free"; }
    echo "sanitize-hosted: PASS (seeded: Miri and AddressSanitizer both reported the use after free)"
    ;;
*)
    fail "no part $part; see the usage at the top of this script"
    ;;
esac
