- **The clashes between editions are checked against the compiler's own tables** (#2901, ADR 0121 rule 11). For the pairs 0.3 to 0.4 and 0.4 to 0.5, the edition test derives each new word, prelude name, built-in method and variant of a closed kind from the compiler, requires it in the edition ledger, and checks a generated program for each in both editions.
editions: none
kind: none
