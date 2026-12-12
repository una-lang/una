"""Writes formal/UnaFormal/F1/EditionImportTests.lean (#2914) from `una --json core --with-rejected`.

The package is `formal/gen/edition_import_tests/`, an edition-0.5 package with the module `m`, one
function for each construct of the edition ledger of editions 0.4 and 0.5
(`crates/una-project/src/ledger.rs`) that the formal coverage statement
(`docs/security/tcb.md` §7) classes by the re-check's verdict and that the other import tests do
not already pin. `una check` accepts the package, so the export is complete and its `rejected`
key is empty; the script checks both and writes the document unchanged.

Usage: una --json core --with-rejected formal/gen/edition_import_tests > export.json
       python3 formal/gen/edition_import_tests.py export.json formal/UnaFormal/F1/EditionImportTests.lean
"""
import json, sys

ORDER = ["plain", "clamped", "simd", "scaled", "cents", "halved", "unit_circle", "norm_like",
         "bounded", "raced", "noop", "started", "polled", "spin", "caller"]


def name(d):
    return d["value"]["name"] if d["kind"] == "fun" else d.get("name", d.get("value", {}).get("name"))


def main(src, out):
    doc = json.load(open(src, encoding="utf-8"))
    assert doc["edition"] == "0.5" and doc["complete"] is True, (doc["edition"], doc["complete"])
    assert doc.pop("rejected", []) == []
    (mod,) = [m for m in doc["modules"] if m["path"] == "m"]
    assert list(map(name, mod["decls"])) == ORDER, list(map(name, mod["decls"]))
    text = json.dumps(doc, separators=(",", ":"), ensure_ascii=False)
    assert '"#' not in text
    with open(out, "w", encoding="utf-8") as f:
        f.write(f'''/-
Tests of the re-check's verdicts on the constructs of editions 0.4 and 0.5 (#2914), checked when the
library builds. The document is written by `formal/gen/edition_import_tests.py` from `una`'s own
export of `formal/gen/edition_import_tests/`. Each verdict is one row of the formal coverage
statement of `docs/security/tcb.md` §7: a construct the model reads is accepted, as `una check`
accepts it; a construct F1 lacks is not re-checked, never accepted, and so is what reaches it.
The loops and exits of ADR 0116 are pinned by `LoopImportTests`, the collections by
`CollectionsImportTests` and the server by `ServerImportTests`.
-/
import UnaFormal.F1.ImportTests

namespace Una.F1.EditionImportTests

open Import ImportTests

/-- The reason of the verdict of `decl` in `doc`, empty for an outcome without one. -/
def reason (doc : String) (decl : String) : String :=
  match Lean.Json.parse doc with
  | .ok j =>
    match checkDocumentWith (fun rd σ t => t.lsubst rd σ) j {{}} with
    | .ok out =>
      match List.lookup decl out with
      | some (.notRechecked why) => why
      | _ => ""
    | .error e => s!"error: {{e}}"
  | .error e => s!"error: {{e}}"

/-- The module `m` of `formal/gen/edition_import_tests/`. -/
def eds : String := r#"{text}"#

-- The control: a function with no construct of edition 0.4 or 0.5 is accepted.
#guard run eds "m.plain" == "accepted"

-- Constructs that elaboration removes before Core, so the model reads the result: `const` and
-- `var` (ADR 0137), a module constant of type `Int` substituted at its reference (ADR 0126), and
-- `simd` as a name (ADR 0120). Accepted, as `una check` accepts them.
#guard run eds "m.clamped" == "accepted"
#guard run eds "m.simd" == "accepted"

-- `diverges` (ADR 0116) is not in Core: the function's flow is re-checked, and its `for ever` is
-- read (T-Ever). Termination is outside the model (`spec/07 §1`).
#guard run eds "m.spin" == "accepted"

-- The numeric types of ADR 0120, which F1 does not model: not re-checked, never accepted. A module
-- constant of type `F64` is refused at its reference by its type.
#guard run eds "m.scaled" == "not re-checked"
#guard reason eds "m.scaled" == "the type `f64`"
#guard run eds "m.cents" == "not re-checked"
#guard reason eds "m.cents" == "the type `decimal`"
#guard run eds "m.halved" == "not re-checked"
#guard reason eds "m.halved" == "the type `f32`"
#guard run eds "m.unit_circle" == "not re-checked"
#guard reason eds "m.unit_circle" == "the type `prelude.Complex_F64`"
#guard run eds "m.norm_like" == "not re-checked"
#guard reason eds "m.norm_like" == "the type `prelude.Array` with type arguments"

-- The concurrency of ADR 0117, which F1 does not model: not re-checked, never accepted. A task's
-- own body, with no such form, is read.
#guard run eds "m.bounded" == "not re-checked"
#guard reason eds "m.bounded" == "the form `within`"
#guard run eds "m.raced" == "not re-checked"
#guard reason eds "m.raced" == "the form `first_of`"
#guard run eds "m.started" == "not re-checked"
#guard reason eds "m.started" == "the form `tasks`"
#guard run eds "m.noop" == "accepted"

-- `for ever within d` (ADR 0116): a deadline is timing, outside the model, so a restriction.
#guard run eds "m.polled" == "not re-checked"
#guard reason eds "m.polled" == "F1 restriction (`for ever within`: a deadline is timing)"

-- What reaches a construct F1 lacks is not re-checked either.
#guard run eds "m.caller" == "not re-checked"
#guard (reason eds "m.caller").startsWith "reaches `m.raced`"

end Una.F1.EditionImportTests
''')


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
