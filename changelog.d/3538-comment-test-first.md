- **The formatter's comment property test starts first** (#3538). It takes about 5 minutes and was the last test to finish in most runs that included it. It now starts as soon as the exclusive timing tests have run (`priority = 90` in `.config/nextest.toml`). The test, its cases, assertions and timeout stay.
editions: none
kind: none
