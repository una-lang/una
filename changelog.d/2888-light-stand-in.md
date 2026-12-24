- **Release gate `preview`: its self-test starts Python less often** (#2888). The two programs that stand in for `una` in the self-test of `scripts/preview-gate.py` have a front in `sh`, which gives the answer of a program that no test names. Every other call goes to the same Python program as before. The tests, their count and their results stay the same. No language rule, check of a program or behavior of `una` changes.
editions: none
kind: none
