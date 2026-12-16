#!/bin/sh
# The self-test of the hosted class F evidence (#2692): scripts/hosted-evidence.sh reads each leg
# of .github/workflows/class-f.yml on its own machine and refuses one from another, and
# scripts/hosted-compare.sh sets the gate machine's results beside the hosted ones. A stand-in
# `gh` serves the runs, jobs and artifacts, so nothing is read from GitHub; the artifacts are
# written as scripts/hosted-class-f.sh writes them. crates/una-cli/tests/hosted_evidence.rs runs
# it in the ordinary test run.
#
# Usage: scripts/hosted-class-f-test.sh   (exit 0 when every case holds)
set -u

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
SHA=0123456789abcdef0123456789abcdef01234567
failed=0
sum() { shasum -a 256 "$@"; }

# artifact LEG KERNEL IMAGE DOCKER SAYS [TARGET] [MUTATE]: the served artifact of LEG.
artifact() {
    leg=$1 kernel=$2 image=$3 docker=$4 says=$5 target=${6:-} mutate=${7:-}
    dir=$work/served/$leg
    rm -rf "$dir"
    mkdir -p "$dir"
    (
        cd "$dir" || exit 1
        printf '== the leg\n%s: PASS (%s on %s)\n' "$says" "$leg" "$SHA" > "$leg.log"
        {
            echo "leg=$leg"
            echo "commit=$SHA"
            echo "result=PASS"
            echo "image=$image"
            echo "kernel=$kernel"
            echo "emulation=native"
            echo "docker_architecture=$docker"
            echo "run=https://github.com/una-lang/una/actions/runs/7 attempt 1"
            echo "log_sha256=$(sum "$leg.log" | cut -d ' ' -f 1)"
        } > "$leg.manifest"
        if [ -n "$target" ]; then
            name=una-9.9.9-$target.tar.gz
            printf 'archive' > "$name"
            sum "$name" > "$name.sha256"
            printf 'archive=%s\narchive_sha256=%s\n' "$name" "$(sum "$name" | cut -d ' ' -f 1)" >> "$leg.manifest"
            case $target in *-linux-*) echo 'output: una' > una.link-trace ;; esac
        fi
        [ -z "$mutate" ] || eval "$mutate"
        sum $(ls | grep -v '\.tar\.gz') > SHA256SUMS
    )
}

# The stand-in gh: a successful dispatched run 7 of every workflow on SHA whose jobs are the
# class F legs on their labels (LABEL_<leg> overrides one), and run 9 of validate.yml.
cat > "$work/gh" <<EOF
#!/bin/sh
case \$1:\$2 in
  api:repos/una-lang/una/actions/workflows/validate.yml/runs*)
    printf '{"workflow_runs":[{"id":9,"status":"completed","conclusion":"success","html_url":"https://github.com/una-lang/una/actions/runs/9"}]}' ;;
  api:repos/una-lang/una/actions/workflows/*/runs\?head_sha=$SHA\&*)
    printf '{"workflow_runs":[{"id":7,"event":"workflow_dispatch","head_sha":"$SHA","status":"completed","conclusion":"success","run_attempt":1,"html_url":"https://github.com/una-lang/una/actions/runs/7"}]}' ;;
  api:repos/una-lang/una/actions/runs/7/attempts/1/jobs*)
    printf '{"jobs":['
    i=0
    for pair in archive=ubuntu-24.04 determinism=ubuntu-24.04 docs=ubuntu-24.04 formal=ubuntu-24.04 owner-replay=ubuntu-24.04 \\
        limits-linux-arm64=ubuntu-24.04-arm archive-linux-arm64=ubuntu-24.04-arm hunt=macos-26 archive-macos=macos-26; do
      name=\${pair%%=*} label=\${pair#*=}
      [ "\$name" = "\${WRONG_LABEL_LEG:-}" ] && label=ubuntu-24.04
      [ \$i -gt 0 ] && printf ','
      printf '{"id":%s,"name":"%s","conclusion":"success","runner_group_name":"GitHub Actions","labels":["%s"],"runner_name":"GitHub Actions %s"}' \$i "\$name" "\$label" \$i
      i=\$((i + 1))
    done
    printf ']}' ;;
  run:download)
    while [ \$# -gt 0 ]; do [ "\$1" = --dir ] && dir=\$2; [ "\$1" = --name ] && name=\$2; shift; done
    leg=\${name%-$SHA}; leg=\${leg#class-f-}; leg=\${leg#linux-x86-64-}
    [ -d "$work/served/\$leg" ] || { echo "no artifact \$name" >&2; exit 1; }
    cp -R "$work/served/\$leg/." "\$dir"/ ;;
  attestation:verify)
    # Only an attestation bound to SHA and to hosted runners, by the archive's own workflow.
    case " \$* " in *" --source-digest $SHA "*) ;; *) exit 1 ;; esac
    case " \$* " in *" --deny-self-hosted-runners "*) ;; *) exit 1 ;; esac
    case " \$* " in *" --signer-workflow una-lang/una/.github/workflows/"*.yml" "*) ;; *) exit 1 ;; esac
    exit 0 ;;
  *) echo "unexpected: \$*" >&2; exit 9 ;;
esac
EOF
chmod 755 "$work/gh"
UNA_HOSTED_GH=$work/gh
export UNA_HOSTED_GH

X86='Linux 6.11.0-1018-azure #18~24.04.1-Ubuntu SMP x86_64'
ARM='Linux 6.11.0-1018-azure #18~24.04.1-Ubuntu SMP aarch64'
MAC='Darwin 25.1.0 Darwin Kernel Version 25.1.0 arm64'
UBUNTU='ubuntu24 20261117.1'
MACOS='macos26 20261201.1'

# expect WANT LEG WHY: the checker's verdict on LEG is WANT (PASS, or FAIL with WHY in its line).
expect() {
    want=$1 leg=$2 why=${3:-}
    got=$("$root/scripts/hosted-evidence.sh" "$SHA" "$leg" "$work/out" 2>&1)
    line=$(printf '%s\n' "$got" | grep '^hosted evidence: ' | tail -n 1)
    case $line in
        "hosted evidence: $want ("*"$why"*) echo "ok: $leg $want${why:+ ($why)}" ;;
        *) echo "FAILED: $leg: wanted $want${why:+ ($why)}, got: $line"; failed=1 ;;
    esac
}

# Every leg, on its own machine, passes.
for leg in determinism docs formal owner-replay; do
    artifact "$leg" "$X86" "$UBUNTU" none "hosted class F"
    expect PASS "$leg"
done
artifact limits-linux-arm64 "$ARM" "$UBUNTU" aarch64 "hosted class F"
expect PASS limits-linux-arm64
artifact archive-linux-arm64 "$ARM" "$UBUNTU" aarch64 "hosted class F" aarch64-unknown-linux-gnu
expect PASS archive-linux-arm64
artifact hunt "$MAC" "$MACOS" none "hosted class F"
expect PASS hunt
artifact archive-macos "$MAC" "$MACOS" none "hosted class F" aarch64-apple-darwin
expect PASS archive-macos
# The x86-64 legs are read as before.
artifact archive "$X86" "$UBUNTU" x86_64 "hosted x86-64" x86_64-unknown-linux-gnu
expect PASS archive

# Another machine, engine, image, label, log line, archive or result is refused.
artifact formal "$ARM" "$UBUNTU" none "hosted class F"
expect FAIL formal "the kernel was"
artifact hunt "$X86" "$UBUNTU" none "hosted class F"
expect FAIL hunt "the kernel was"
artifact hunt "$MAC" "$UBUNTU" none "hosted class F"
expect FAIL hunt "not GitHub's macos-26"
artifact limits-linux-arm64 "$ARM" "$UBUNTU" x86_64 "hosted class F"
expect FAIL limits-linux-arm64 "the Docker engine was x86_64"
artifact determinism "$X86" "$UBUNTU" none "hosted x86-64"
expect FAIL determinism "the log does not end the leg with PASS"
artifact archive-linux-arm64 "$ARM" "$UBUNTU" aarch64 "hosted class F" x86_64-unknown-linux-gnu
expect FAIL archive-linux-arm64 "no archive of aarch64-unknown-linux-gnu"
artifact archive-linux-arm64 "$ARM" "$UBUNTU" aarch64 "hosted class F" aarch64-unknown-linux-gnu 'rm una.link-trace'
expect FAIL archive-linux-arm64 "no una.link-trace"
artifact archive-macos "$MAC" "$MACOS" none "hosted class F" aarch64-apple-darwin \
    'sed -e s/result=PASS/result=MISMATCH/ archive-macos.manifest > m && mv m archive-macos.manifest'
expect FAIL archive-macos "the leg's result is MISMATCH"
# A job on another runner label than its leg's.
for leg in docs hunt; do
    case $leg in
        docs) artifact docs "$X86" "$UBUNTU" none "hosted class F"; label=ubuntu-24.04 ;;
        hunt) artifact hunt "$MAC" "$MACOS" none "hosted class F"; label=macos-26 ;;
    esac
    WRONG_LABEL_LEG=$leg
    export WRONG_LABEL_LEG
    # The stand-in gives the leg's job the label ubuntu-24.04: for docs that is its own (a pass),
    # for hunt another.
    if [ "$leg" = docs ]; then expect PASS docs; else expect FAIL hunt "did not pass on a GitHub-hosted $label runner"; fi
    unset WRONG_LABEL_LEG
done

# The comparison: every leg PASS and the archives equal, then one gate and one archive differ.
for leg in determinism docs formal owner-replay; do artifact "$leg" "$X86" "$UBUNTU" none "hosted class F"; done
artifact limits-linux-arm64 "$ARM" "$UBUNTU" aarch64 "hosted class F"
artifact archive-linux-arm64 "$ARM" "$UBUNTU" aarch64 "hosted class F" aarch64-unknown-linux-gnu
artifact hunt "$MAC" "$MACOS" none "hosted class F"
artifact archive-macos "$MAC" "$MACOS" none "hosted class F" aarch64-apple-darwin
artifact archive "$X86" "$UBUNTU" x86_64 "hosted x86-64" x86_64-unknown-linux-gnu
gates=$work/gates
built=$gates/clone/target/local-release/v9.9.9
mkdir -p "$built"
printf '[workspace.package]\nversion = "9.9.9"\n' > "$gates/clone/Cargo.toml"
for target in aarch64-apple-darwin aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu; do
    printf 'archive' > "$built/una-9.9.9-$target.tar.gz"
done
for gate in determinism docs formal owner-replay hunt limits-linux-arm64 native; do
    printf '%s\t%s\tPASS\t1\t0\n' "$gate" "$SHA" >> "$gates/results.tsv"
done
if out=$("$root/scripts/hosted-compare.sh" "$SHA" "$gates" "$work/compare" 2>&1) \
    && printf '%s\n' "$out" | grep -qx "hosted compare: MATCH ($SHA)" \
    && [ "$(grep -c '	yes$' "$work/compare/compare.tsv")" = 13 ] \
    && [ "$(grep -c "^attest:[a-z0-9_-]*	$SHA	PASS	PASS	yes$" "$work/compare/compare.tsv")" = 3 ]; then
    echo "ok: the comparison matches"
else
    echo "FAILED: the comparison of equal results:"; printf '%s\n' "$out"; failed=1
fi
printf 'determinism\t%s\tFAIL\t1\t0\n' "$SHA" >> "$gates/results.tsv"
printf 'other' > "$built/una-9.9.9-aarch64-unknown-linux-gnu.tar.gz"
if out=$("$root/scripts/hosted-compare.sh" "$SHA" "$gates" "$work/compare" 2>&1); then
    echo "FAILED: a differing comparison exited 0"; failed=1
elif grep -q "^determinism	$SHA	FAIL	PASS	no$" "$work/compare/compare.tsv" \
    && grep -q "^archive:aarch64-unknown-linux-gnu	$SHA	[0-9a-f]*	[0-9a-f]*	no$" "$work/compare/compare.tsv"; then
    echo "ok: the comparison names the differing gate and archive"
else
    echo "FAILED: the differing comparison:"; printf '%s\n' "$out"; failed=1
fi

[ "$failed" = 0 ] && echo "hosted class F self-test: PASS" || echo "hosted class F self-test: FAIL"
exit "$failed"
