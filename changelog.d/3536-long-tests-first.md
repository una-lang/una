- **The longest tests start first** (#3536). The preview gate's self-test and the examples of the release notes start as soon as the exclusive timing tests have run (`priority = 90` in `.config/nextest.toml`), so that neither ends a run of the workspace's tests alone. Every test, assertion and timeout stays.
editions: none
kind: none
