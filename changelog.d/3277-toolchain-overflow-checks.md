- **Security hardening: the shipped `una` is built with integer overflow checks on** (#3277). `scripts/release.sh` builds una-cli with the new Cargo profile `release-toolchain`, the release profile with `overflow-checks = true`, so arithmetic of the checker and the verifier that overflows stops with a panic instead of wrapping, as it does under test, and refuses build flags or profile settings that would turn the checks off. The runtime built into `una` keeps the release profile, so compiled programs keep their semantics and speed.
editions: none
kind: none
