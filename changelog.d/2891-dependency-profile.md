- **A dependency is checked under its own profile** (#2891, lane S; a change of the editions `0.4` and `0.5` previews, for the heading "Edition `0.N` preview: changes that may need edits" of ADR 0121 rule 6 in each; kind: soundness fix, U5001): a `systems` dependency under an `app` root was checked as `app`, so its `Int` operations had no `overflow` obligations; each package's modules are now checked and verified under the profile its `ita.una` declares (ADR 0122 rule 50), and `spec/30 §12` rule 4 states it.
editions: 0.4, 0.5
kind: soundness fix
