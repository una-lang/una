# Family V canaries

The reproducers of #2858, #2814, #2855, #2862 and #2863, each the package that showed the finding,
and `<card>.json`, the verdicts that v0.5.5 gave them: the full check accepted each one, and its run
aborted with U8001 at a fault that a proof obligation excludes. `hunt/verified.py` judges each
fixture as a twin that the full check accepted (`canary_errors`); each must be a finding in its
check and in its run, and `control.json`, a proven program whose run ends `ok`, must not be.

The fixtures were written from the hunt's recorded human output (the paths in each `recorded`
field), not from `--json` documents. The first run with a built `una` re-records them from
`una --json check .` and `una --json run .` of v0.5.5 on these packages, and replaces each
document with the recorded one. #2863's package has no entry: its fault was seen through
`una test`.
