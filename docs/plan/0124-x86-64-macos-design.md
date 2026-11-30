# ADR 0124: macOS on Intel, `x86_64-apple-darwin` (design note)

- Issue: #2107 (ADR 0124 rules 1, 7, 22 to 31; its amendment of 2026-11-27 on hosted evidence, #2106)
- Owner decision it rests on: #2104 (2026-11-19). A GitHub-hosted runner counts as native evidence for x86-64 Linux, Intel Mac and Windows.
- Record: ADR 0124's amendment of 2026-11-29, accepted by the Owner on 2026-11-29 with the answers of section 4. This note is the plan. The amendment holds the rules that change.
- Scope: no construct of the language changes. A fourth shipped target, `x86_64-apple-darwin`, built and checked the way `x86_64-unknown-linux-gnu` was in #2106.

## 1. Facts this plan starts from (checked 2026-11-29)

- **The targets today.** `scripts/release-targets.txt` lists `aarch64-apple-darwin`, `aarch64-unknown-linux-gnu` and `x86_64-unknown-linux-gnu`. `scripts/release-gates.sh` stops on a listed target that has no gates. `install.sh` refuses `Darwin x86_64`.
- **The internal linker.** `una-link` writes Mach-O for arm64 only (`crates/una-cli/src/build.rs`, `INTERNAL_TARGET`). Its ELF side already has x86-64 relocations (`crates/una-link/src/elf/x86_64.rs`). On macOS, `una build` has never needed a system linker.
- **`una-sys`.** The x86-64 System V context switch exists (`coroutine.rs`, used on Linux). The solver child's macOS confinement does not depend on the architecture: `sandbox.rs` (`sandbox_init` with the profile of rule 7) and `footprint.rs` (`proc_pid_rusage`).
- **The Rust target.** `x86_64-apple-darwin` is Tier 2 with host tools since Rust 1.90. The pinned toolchain 1.98.1 ships its standard library and `rustc`.
- **The gate machine.** An arm64 Mac on macOS 26.6.2, with Command Line Tools (Apple clang 21.0.0, clang-2100.1.1.101) and no Xcode. Rosetta 2 is installed.
- **GitHub-hosted Intel macOS runners** ([runner reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)). These are the standard labels for public repositories:
  - `macos-15-intel`: 4 x64 cores, 14 GB. GitHub stops supporting x86-64 on macOS when this image retires in **Fall 2027** ([changelog of 2025-09-19](https://github.blog/changelog/2025-09-19-github-actions-macos-13-runner-image-is-closing-down/), which also retired `macos-13` on 2025-12-04).
  - `macos-26-intel`: the same machine size, generally available since 2026-02-26 ([changelog](https://github.blog/changelog/2026-02-26-macos-26-is-now-generally-available-for-github-hosted-runners/)). No retirement date is announced. GitHub keeps two images plus a beta, so `macos-26-intel` is likely the last Intel image, and its end, probably in 2028, is the end of hosted Intel evidence.
  - No hosted image runs macOS 13 or 14 on Intel.
- **Apple's dates.** macOS 26 is the last release for Intel Macs. macOS 27 runs on Apple silicon only and is the last with full Rosetta 2. From macOS 28 (Fall 2027), Rosetta stays only for a subset of older games ([Apple developer news](https://developer.apple.com/news/?id=w5ngl9k2)).

What this means: hosted Intel evidence is available now and should last into 2028. The Rosetta fallback lasts only while the gate machine runs macOS 27 or earlier. When `macos-26-intel` retires and the Owner has no Intel Mac, the target leaves `scripts/release-targets.txt`, as `x86_64-unknown-linux-gnu` did after 0.3.17.

## 2. Decisions, part by part

### 2.1 The Z3 library

- **Recommended: build it across on the gate machine.** Apple clang is a cross compiler, and the macOS SDK has x86-64 slices. `scripts/build-z3.sh` gains a target argument:
  - `CMAKE_OSX_ARCHITECTURES=x86_64` and `MACOSX_DEPLOYMENT_TARGET=13.0`;
  - the cache key holds the target triple instead of `uname -m`, so the existing arm64 key and digest stay the same.
- **The lock line.** `[library] "x86_64-apple-darwin"` comes from two cold builds with equal digests (`--reproducible`, `ZERO_AR_DATE=1`). The toolchain is written in the line's comment, as for arm64.
- **Byte for byte on the runner.** The hosted leg `z3-library` builds the library twice from cold, natively, and must match the lock's digest. This works only if both machines use the same Apple clang. The image ships Xcode and not Command Line Tools, so the build numbers can differ.
  - Decided (the Owner, 2026-11-29, section 4): the gate machine installs one Xcode version that `macos-26-intel` carries, and both sides build through `DEVELOPER_DIR` with that Xcode.
  - The leg compares `clang --version`, `ld -v` and the SDK's `SDKSettings.json` version first. If they differ, it fails with "toolchain differs", which is never a pass.
  - The same rule covers `una` itself. The archive built on the gate machine must equal, byte for byte, the archive the runner checks, as in #2106.
- **What gets reviewed.** The source pin, the patch and the recipe are the same as on the other targets. Only the architecture flag and the target triple are new.

### 2.2 The native backend

- Cranelift already emits x86-64. `una-codegen` compiles for `Triple::host()`, and `musl()` leaves Darwin triples alone, so an x86-64 `una` emits x86-64 Mach-O objects through `cranelift-object` without a code change.
- The embedded runtime (`una-rt`, step 2) is built for `x86_64-apple-darwin` from the same commit.
- To check: whether Cranelift's x86-64 Mach-O objects carry `__compact_unwind` or only `__eh_frame`. The linker must handle whichever it is (2.3).
- Floating point: ADR 0120's x86-64 FMA rules apply as on Linux. `scripts/check-fma.sh` learns to read Mach-O x86-64 disassembly. The allowlist of the 2026-11-27 amendment (the four `compiler_builtins` symbols) applies with Mach-O's leading underscore.

### 2.3 The internal Mach-O linker

**Decision: extend `una-link` to x86-64 Mach-O. Do not link through the system linker.**

**Why not the system linker.** On macOS, `ld` and `cc` exist only with the Command Line Tools or Xcode. Users would need a 1 GB developer install to run `una build`. Rule 31's `toolchain-free` gate on macOS would also need an exception, and macOS has never had one. Linux still links with `cc` until step 4, but that is a step not yet taken; it is not a reason to go back on macOS.

**The cost of the decision.** About 600 to 900 lines of safe Rust plus tests. The target ships only when this part lands, so `una build` never stays behind on Intel Macs.

**The work:**
- `MH_EXECUTE` with `CPU_TYPE_X86_64` and `CPU_SUBTYPE_X86_64_ALL`.
- The relocations `X86_64_RELOC_UNSIGNED`, `SIGNED`, `SIGNED_1`, `SIGNED_2`, `SIGNED_4`, `BRANCH`, `GOT_LOAD`, `GOT`, `SUBTRACTOR` and `TLV`, with the same position-independence rules as arm64:
  - a 64-bit `UNSIGNED` only in `__DATA` or `__DATA_CONST`, 8-byte aligned;
  - a 32-bit absolute `UNSIGNED` is refused (U7015);
  - `SUBTRACTOR` pairs are resolved at link time;
  - `GOT_LOAD` to a local symbol is relaxed from `movq` to `leaq`.
- **Stubs.** `__TEXT,__stubs` entries of 6 bytes (`jmp *GOT(%rip)`) for calls into libSystem. GOT slots are bound by chained fixups (`DYLD_CHAINED_PTR_64_OFFSET`, which macOS 13 reads on x86-64). There are no lazy bindings.
- **Thread-local variables.** `__thread_vars` as on arm64. `TLV` is the `movq _v@TLVP(%rip), %rdi; call *(%rdi)` sequence.
- **Unwind.** `__unwind_info` from x86-64 compact encodings (`RBP_FRAME`, `STACK_IMMD`, `STACK_IND`, `DWARF`). The page and index structure is the same as on arm64. Only how an entry is classified (its DWARF mode) differs.
- **libSystem.** The export list is read from the `x86_64-macos` target of the same pinned macOS 13 `libSystem.tbd`.
- **Unchanged.** The signature (4 KiB page hashes, hardened runtime), 16 KiB segment alignment and determinism (rule 29).
- **Checks:**
  - The verifier of rule 34 reads every x86-64 output back.
  - Rule 33's oracle compares against Apple's `ld -arch x86_64` on the gate machine. The outputs run there under Rosetta and natively on the runner.
  - The readers and the whole link get fuzz targets.
- `INTERNAL_TARGET` becomes `macos` on either architecture, and `UNA_LINKER=internal` is accepted there.

### 2.4 `una-sys` and the solver's sandbox

- **The context switch.** The x86-64 `coroutine.rs` is used on Darwin. Its frame (MXCSR and the x87 control word, then the callee-saved registers) is System V, which Darwin follows. Tested natively by the coroutine and scheduler tests.
- **Signals and the memory backstop.** The `ucontext` paths are Linux-only. `footprint.rs` is the same on both architectures.
- **The sandbox profile.** It stays as it is (`(deny default)`, `sysctl-read` of `hw.ncpu` only). **Probe P7 runs again natively on the Intel runner** against the real front end.
  - An allowance that x86-64's `libc++` or Z3 needs and arm64 does not is added only by a dated amendment of rule 7. Z3 reads processor features with `cpuid`, which needs no allowance.
  - The confinement cases of the Conformance run natively (leg `limits-mac`). Solver `unknown` stays an error.

### 2.5 The installer

- `Darwin x86_64` maps to `x86_64-apple-darwin` from the first release that ships it. An earlier `UNA_VERSION` is refused there, as for Linux x86-64.
- **A shell under Rosetta on an Apple silicon Mac** reports `x86_64`. The installer reads `sysctl.proc_translated` (and `hw.optional.arm64`), installs the `aarch64-apple-darwin` archive and says why. The native build is faster and is the one the timing gates measured.
- macOS older than 13 (`sw_vers -productVersion`) is refused before any download, on both architectures.
- `crates/una-cli/tests/install.rs` already names `x86_64-apple-darwin` among the refused platforms. Those cases flip.

### 2.6 The oldest macOS

- **Decided (the Owner, 2026-11-29): keep macOS 13** (rule 22, `LC_BUILD_VERSION` minimum 13.0). That means one export list and one floor for both architectures.
- **The evidence:**
  - natively on macOS 26 (`macos-26-intel`) and macOS 15 (`macos-15-intel`, while it lasts);
  - for macOS 13 itself, the `macos-oldest` gate gains an x86-64 leg. The x86-64 corpus runs under Rosetta inside the gate machine's macOS 13 virtual machine. Apple silicon cannot virtualize Intel macOS, so this is emulated. It checks that the loader accepts the files and binds them against macOS 13's libSystem. It is not native evidence.
  - A probe confirms first that Rosetta installs in that guest.
- **The alternative, not chosen:** a floor of macOS 15 on Intel only, which is native evidence on every supported system but two floors.

### 2.7 The evidence

**A new workflow, `.github/workflows/macos-x86-64.yml`**, runs on `macos-26-intel`, under the same rules as `linux-x86-64.yml`:
- dispatched on the gated commit;
- read-only token, no secrets;
- actions pinned by commit hash;
- one artifact per leg, `macos-x86-64-<leg>-<commit>`, with a log, a manifest and `SHA256SUMS`.

**The legs, run by `scripts/hosted-x86-64.sh`** (generalized by platform):
- `z3-library`: two cold builds.
- `mac`: `scripts/local-ci.sh --mac`, natively. This includes the timing oracles, `timing_channels.rs` and `una-crypto`'s `timing.rs`.
- `limits-mac`: `scripts/limits.sh` with the sandbox installed.
- `archive`: the archive checked by `scripts/check-release.sh`, then `scripts/toolchain-free.sh --mac` under `sandbox-exec`.
- `native`: the `native` gate's corpus, built and run against the interpreter.

**The machine checks, before anything runs.** Any one that fails is FAIL:
- `uname -m` is `x86_64`;
- `sysctl.proc_translated` is absent or 0;
- `hw.optional.arm64` is absent or 0;
- `machdep.cpu.brand_string` names an Intel processor;
- `ImageOS` is `macos26` and `ImageVersion` is recorded;
- `sw_vers` is recorded.

The runner is a hardware-virtualized Intel machine, not emulated.

**The release gates.** `scripts/hosted-evidence.sh` takes a platform argument. `scripts/release-gates.sh` gets the target gates `mac-x86-64` and `limits-mac-x86-64`, plus the `x86_64-apple-darwin` leg of `release`, `reproducible` and `toolchain-free`, all from that evidence. The gate machine's own cross-built archive must have the runner's digest. The record's section "Hosted x86-64 evidence" lists the legs.

**Rosetta 2 on the gate machine** is an early warning every night and the stated fallback. It is never the release's primary evidence:
- `arch -x86_64` runs the test suite and the archive's functional checks. The record labels them "emulated (Rosetta 2)".
- `scripts/emulation.sh` already finds a translated process, so `scripts/limits.sh` refuses to run there.
- **Not valid under Rosetta** (timing, processor time or memory as Rosetta changes them):
  - the timing oracles `crates/una-cli/tests/timing_channels.rs` and `crates/una-crypto/tests/timing.rs`;
  - the processor-time and wall-clock cases of `scripts/limits.sh` (`cpu`, `SIGXCPU`, `wallclock`);
  - the memory backstop, whose `ri_phys_footprint` counts Rosetta's translation buffers;
  - the start-up targets of rule 30 (2 ms, 5 ms), which first-run translation dominates;
  - the handshake window's lateness cases;
  - the release performance benchmarks.
- Releasing on Rosetta-only evidence: never (the Owner, 2026-11-29; the amendment, Question 2). A release whose hosted Intel evidence is missing goes out without the Intel archive.

## 3. Parts, in order (proposed cards)

1. **macOS x86-64, part 1: the Z3 library across, its lock line and the hosted `z3-library` leg.** Covers: `build-z3.sh`'s target argument (arm64 key and digest unchanged); the Xcode both sides build with; two cold builds on the gate machine; the `[library]` line; the skeleton of `macos-x86-64.yml` with the machine checks and the `z3-library` leg, which must match the lock byte for byte on `macos-26-intel`.
2. **macOS x86-64, part 2: `una` for `x86_64-apple-darwin`, `una-sys` and the solver child.** Covers: `una` and `una-rt` built across on the gate machine; the context switch, footprint and handshake on x86-64; probe P7 run again natively on the runner; the sandbox profile (a dated amendment only if P7 needs an allowance); the `mac` and `limits-mac` legs natively, with `una build` refused there until part 3.
3. **macOS x86-64, part 3: the internal linker's x86-64 Mach-O output.** Covers: the relocations, stubs, thread-local variables and compact unwind of 2.3; the x86-64 export list from the pinned `libSystem.tbd`; the verifier, the oracle against Apple `ld -arch x86_64`, the fuzz targets; `INTERNAL_TARGET` on both macOS architectures; FMA and load-command checks reading Mach-O x86-64; the `native` leg on the runner and the oracle's outputs run under Rosetta on the gate machine.
4. **macOS x86-64, part 4: the hosted evidence in the release gates.** Covers: the `archive` leg (`check-release.sh`, `toolchain-free.sh --mac`); `hosted-x86-64.sh` and `hosted-evidence.sh` by platform; the `mac-x86-64` and `limits-mac-x86-64` gates, and the target's legs of `release`, `reproducible` and `toolchain-free` in `release-gates.sh`, with the archive digest equality and the record's section; the nightly Rosetta early-warning leg labelled emulated, with the invalid tests of 2.7 excluded by name; tests in `hosted_evidence.rs`.
5. **macOS x86-64, part 5: ship the target.** Covers: the line in `scripts/release-targets.txt`; the installer's case with the Rosetta redirect and the macOS 13 floor; the `macos-oldest` x86-64 leg (Rosetta in the macOS 13 virtual machine, after its probe); `docs/release-gates.md`, the README, the site's table of supported systems (brief to una-web) and the changelog; the planned end of the target when `macos-26-intel` retires.

Parts 1 and 2 can overlap. Part 3 needs part 2's x86-64 `una`. Parts 4 and 5 come last, each in its own increment.

## 4. The Owner's answers (2026-11-29)

The amendment's three questions for acceptance were answered by the Owner on 2026-11-29, each with the recommended option:

1. **The oldest macOS on Intel:** macOS 13, the same floor as arm64 (2.6).
2. **A release without the hosted runner:** no release ships the Intel archive on Rosetta-only evidence (2.7).
3. **The Xcode on the gate machine:** install the Xcode version that the hosted `macos-26-intel` image carries, and build every macOS artifact with it, so that the runner checks the bytes (2.1).

No question of this plan stays open. The five parts of section 3 become cards.
