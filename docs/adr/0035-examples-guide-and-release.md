# 0035. Examples, guide and release for Gate 1

- Status: Accepted
- Date: 2026-09-29
- Deciders: Owner (accepted on 2026-09-29), on a proposal by Owner (overnight run)
- Amended by: the owner's closure instruction of 2026-09-30 ("the macOS release archive must build in CI on the closure pull request"): rule 3's archives are also packed and checked by `ci.yml` on each runner, Linux on every push and macOS on pull requests and pushes to `main` (R-035); ADR 0059 (rule 3: the archive also ships `lib/libuna_rt.a`, and its check builds `examples/hello` natively), on 2026-10-02

## Context

M10 (`plan/milestones-v0.1.md`) prepares Gate 1 (`plan/roadmap.md §3`): at least five more example packages "covering every construct in the charter scope", a guide for agents whose every snippet is tested, and release binaries for Linux and macOS with the tag `v0.1.0`. The plan names neither the examples nor how coverage and snippets are checked, nor the targets and contents of the release. D-083 runs macOS jobs only on pull requests and pushes to `main`, and `docs/history/v0.1/OVERNIGHT.md` C.5 forbids pushing to `main`, where the owner merges after review.

Decision log entries: D-127 to D-130 (`docs/history/v0.1/open-decisions.md`).

## Decision

1. **Example packages.** Five packages join `examples/`: `toolshelf`, `pantry`, `journal`, `greenhouse` and `shortlinks`, small programs in domain-neutral settings. Every package under `examples/` MUST pass `una fmt --check`, check at tier 1 with every obligation proven, pass `una test`, and report no trivial `ensures`; a package with a `[run]` table MUST run with its grants. Taken together, the examples MUST contain every construct of the language list of charter §5, each recognized by a source pattern that the example test lists: modules, imports and `pub`; aliases, records, sums with payloads, generic kinds and functions, `where` refinements and range sugar; reflect and opaque predicates; `requires`, `ensures`, `uses`, `fails` and `derived from`; labeled arguments, method calls and lambdas; `Int`, `Nat`, `Bool`, `Text`, `Unit`, `List`, `Option`, `Result` and `Hashed`; capability declarations, `with` rebinding and handler instances, handlers with and without `uses`, and the five host capabilities; `fail`, the five handling clauses, `attempt` and `checked`; label levels and categories, `accepts` and a policy in a trusted module; requirements from each source, and examples with `given`, `do`, `expect`, `expect fails` and `expect performed`.
2. **The guide's snippets.** In `docs/guide/una-for-agents.md`, every `una` fence is a whole module. It MUST check clean at tier 1, unless its first line is `-- fails with U####`, in which case it MUST yield exactly that code. Every `json` fence MUST parse, and its `schema` MUST be one the CLI prints. Every line of a `sh` fence that starts with `una ` is run from the repository root, or from the directory of a trailing `# in <dir>` comment, and MUST exit with 0, or with the code of a trailing `# exit N` comment. Fences introduced by a file path on the line before form a package, which MUST check clean, with a default `una.toml` unless one of its files is one; a fence of another language outside a package is an error of the guide.
3. **Release artifacts.** `scripts/release.sh <target>` builds `una` with `--release --locked` and writes `una-<version>-<target>.tar.gz`, holding `una`, `LICENSE` and `README.md` in a directory of the same name, and its `.sha256` file; `<version>` is the workspace version, and each target builds natively. `scripts/check-release.sh <target>` checks an archive: its digest, its contents, and the packed binary on the examples. `.github/workflows/release.yml` runs it for `x86_64-unknown-linux-gnu` and `aarch64-apple-darwin` when a tag `v*` is pushed and attaches the archives to a draft release. The CI workflow packs and checks the Linux archive on every push; macOS archives build in the release workflow only (D-083), and locally.
4. **The tag.** The run does not create or push `v0.1.0`. The owner tags the reviewed commit on `main`, which starts the release workflow.

### Changes to other documents on acceptance (made on 2026-09-29)

- `plan/milestones-v0.1.md` M10 names the five packages and the targets; `compiler/testing.md` describes the example and guide tests.

## Consequences

- An agent reading the guide copies modules that check, and the codes the guide shows are the codes it will meet.
- A new construct in a later version needs an example and a pattern before the coverage test passes.
- The first release waits for the owner's review, and a macOS archive is first built in CI by that release.

## Alternatives considered

- **One package per charter bullet:** eleven fragments rather than programs an evaluation task can start from.
- **Coverage by a table in the plan only:** true on the day it is written, and silently false after the next edit of an example.
- **Guide fragments completed by a template:** shorter, but an agent that copies a fragment gets code that does not check on its own.
- **Both archives on every push:** the macOS runner quota of D-083.
- **Tagging `dev/v0.1` during the run:** a release would name history the owner has not reviewed or merged.

## Amendment (2026-10-02)

Rule 3's note on CI follows the runner rule of ADR 0030, which changes to spare the Actions minutes of the private repository (#151, the owner, 2026-10-02):
- `push` triggers CI only on `main` and on release tags, and a branch is tested by the run of its pull request, so no change runs twice.
- Linux runs every time.
- macOS runs on pushes to `main`, on release tags and on manual runs. On a pull request, it runs only when the pull request touches what differs between the targets: the native backend (`crates/una-codegen`, `crates/una-rt`, `una build`), the release scripts, the workflows or `Cargo.lock`.
- Compiled dependencies and the Z3 install are cached.

`.github/workflows/ci.yml` states the rule. D-083, in `docs/history/v0.1/`, keeps the rule of v0.1.

## Amendment (2026-10-02): local CI and releases

While GitHub Actions is unavailable (owner, 2026-10-02, #156), a Mac runs the checks and builds the releases:
- **Checks.** `scripts/local-ci.sh` runs `ci.yml`'s steps on the host, and with `--linux` in a `linux/amd64` container of CI's Ubuntu image. A full local run on the merged tree, with fmt, clippy with warnings denied and `cargo test --workspace --locked`, is the check before a merge.
- **Releases.** `scripts/local-release.sh <tag>` builds rule 3's two archives from a clean checkout of the tag's commit: `aarch64-apple-darwin` natively, and `x86_64-unknown-linux-gnu` in that container. Each is built with `scripts/release.sh` and checked with `scripts/check-release.sh`. The script prints the `gh release create` command, and the release notes say that the archives were built locally and from which commit.

The release workflow stays, for when Actions returns.

## Amendment (2026-12-13): hosted evidence for the functional gates; the gate machine builds the releases (Owner decision 40, #2693)

- Status: records Owner decision 40 of 2026-12-05 (process v6, epic #2684), items 1 and 3. Written on 2026-12-13 for #2693; Accepted (2026-12-14) by the Owner, decision 108. The accepted text of this record above this amendment, and its earlier amendments, are unchanged; where they differ, this amendment governs.
- Issue: #2693.

**Why.** The amendment of 2026-10-02, "local CI and releases", says that a Mac runs the checks and builds the releases "while GitHub Actions is unavailable", and that "the release workflow stays, for when Actions returns". The repository is public and its hosted runners are available again, but the project did not return to the earlier workflows: `ci.yml` was removed on 2026-11-17 (#2052) and there is no `release.yml`. Owner decision 40 sets what the hosted runners do instead.

**The change.**

1. **Checks.** The checks are those of `docs/release-gates.md`: the check before a merge is its rule 1, and the release gates are its §2. GitHub-hosted runners give the evidence of the class F gates on Linux x86-64, Linux arm64 and macOS arm64 (decision 40, item 1), each gate only once that document names its workflow (§1 rule 4); the gate machine keeps the class Q gates and stays able to run every gate, as the fallback. Rule 3's note on CI, and the amendment of 2026-10-02 on CI runners, describe workflows that no longer exist and bind nothing.
2. **Releases.** Rule 3's archives are built from a clean checkout of the gated commit by `scripts/local-release.sh`, in the `release` gate on the gate machine, and checked by `scripts/check-release.sh`, as the amendment of 2026-10-02 states. A hosted build is a second builder: its archive must equal the gate machine's byte for byte, or the gate fails (the x86-64 archive since #2106; every Linux archive, with build attestations, under #2692). No workflow builds or publishes the shipped archives, and "the release workflow stays, for when Actions returns" no longer holds.
3. **Rule 4, the tag.** It holds for every release: tags, releases and publication are the Owner's alone, with no exception (Owner decision 49, 2026-12-06). For the nightly channel of decision 40 (item 3), whose version form ADR 0139's amendment of 2026-12-13 reserves, the rule is plain. No nightly is tagged or published by a delegated key. Every tag and publication is the Owner's (decision 49). A nightly channel needs a new Owner decision under #2695.

**What holds on 2026-12-13.** The hosted runners give the x86-64 evidence that the gates read (#2106) and the workspace tests of `.github/workflows/validate.yml` (#2690), which no gate reads yet. Every other gate runs on the gate machine.

**What does not change.** Rules 1, 2 and 3's archive contents (as ADR 0059 and its amendments read them), and every guarantee and check.

**Cost.** Not applicable: no algorithm and no run-time or check-time work.

## Amendment (2026-12-24): one script prints the publish command

- Status: Accepted (2026-12-25)
- Issue: #3531

The amendment of 2026-10-02, "local CI and releases", says of `scripts/local-release.sh`: "The script prints the `gh release create` command, and the release notes say that the archives were built locally and from which commit." `scripts/release-publish.sh` prints the command instead, after it has written the release page, so that a release has one command and one page. The page still says that the archives were built locally and from which commit.
