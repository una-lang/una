- **Opt-in git hooks run the quick repository rules before a commit or a push** (#2708). `git config core.hooksPath .githooks` checks the format of staged Rust sources, the issue reference of each commit message and, before a push, the changelog fragments, document links, ADR classification, released changelog sections and test time policy; a direct push to `main` is refused, every other rule warns until `git config una.hooks block`, and a hook already in the git directory still runs first (`CONTRIBUTING.md`, `scripts/git-hooks-test.sh`).
editions: none
kind: none
