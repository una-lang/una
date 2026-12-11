#!/usr/bin/env python3
"""The cost of each item of the standard library reference, from the cost table of `spec/14 §5`.

ADR 0132 rule 23 makes the tables of `spec/14 §5` headed `| Operation | Cost | Space |` the one
copy of each cost. This script writes the `cost` of every entry of `docs/std/reference.json`
whose operation has a row there (una#1350): its `time` is the row's Cost cell with the backticks
of its code spans removed, its `source` is `spec/14 §5`, its `on` the first receiver of a method
with several, and its `terms` define each symbol inside its `O(...)` (other than `log`), with
the meanings of `TERMS` below, which review keeps. `crates/una-cli/tests/std_listing.rs` checks
the same rule in `cargo test`; this script needs no build.

Usage (from the repository root):
    python3 -I scripts/std-reference-costs.py            # check: exit 1 if the reference is stale
    python3 -I scripts/std-reference-costs.py --write    # rewrite the costs of the reference
    python3 -I scripts/std-reference-costs.py --gaps     # entries and operations the costs miss
    python3 -I scripts/std-reference-costs.py --self-test

Time: O(R + E) for R rows and E entries, plus O(size of the files) to read and write them.
"""

import json
import re
import sys
from pathlib import Path

SOURCE = "spec/14 §5"
COST_TABLE = ["Operation", "Cost", "Space"]
BOUNDS = ("expected amortized O(", "expected O(", "amortized O(", "O(")
# A term's symbol, as the website's reader of the reference accepts it: lowercase words, or one
# capital letter that names a function of the cost (`M` in `O(M(d) log d)`).
SYMBOL = re.compile(r"^([A-Z]|[a-z][a-z0-9_]*( [a-z][a-z0-9_]*)*)$")

# The receiver's name in each receiver type's signature line of `builtins.json`.
RECEIVER_NAME = {
    "Map": "m",
    "HashMap": "m",
    "Set": "s",
    "HashSet": "s",
    "Stack": "s",
    "Queue": "q",
    "PriorityQueue": "q",
    "BitSet": "b",
}
ENTRIES = {"Map", "HashMap"}

TEXT_B = "the length of `t` in UTF-8 bytes"
RESULT = "the length of the result in UTF-8 bytes"
LIST_N = "the length of `xs`"
SIZE = (
    "`size(xs)` is the length of `xs` plus the sizes of its elements, the size of a value being 1 "
    "for a value of a fixed size, its 64-bit limbs for an `Int`, its UTF-8 bytes for a `Text`, "
    "and one plus the sizes of its parts for a value with parts"
)
XS = "the list"
K = "`|k|` is the size of a key or an item of the hash table (`spec/28 §1`)"


def limbs(of):
    return f"the number of 64-bit limbs of {of}, 1 for one that fits a machine word"


def text_m(param):
    return f"the length of `{param}` in UTF-8 bytes"


# The meaning of each symbol of a row, by operation, where the default of `default_term` does
# not fit. Review keeps these in step with the row's own words and the model of `spec/14 §5`.
TERMS = {
    "starts_with": {"m": text_m("prefix")},
    "ends_with": {"m": text_m("suffix")},
    "split": {"m": text_m("on")},
    "contains_text": {"m": text_m("part")},
    "find": {"m": text_m("text")},
    "replace": {"m": text_m("pattern")},
    "trim_start": {"trimmed": "the length in UTF-8 bytes of the white space removed"},
    "trim_end": {"trimmed": "the length in UTF-8 bytes of the white space removed"},
    "abs": {"d": limbs("`x`")},
    "parse_json": {
        "n": "the number of scalar values of `t`",
        "k": "the number of keys of one object; `Σ` sums `k log k` over the objects of `t`",
    },
    "to_json": {
        "n": "the number of scalar values of the result, beyond its numbers",
        "d": "the number of digits of a `Number`",
        "M": "M(d) is the cost of a product of two integers of d digits",
    },
    "std.testing.fake_hash": {"d": limbs("`seed`")},
    "as_f64": {
        "d": "the number of 64-bit limbs of a `Number`",
        "b": "the length in bytes of a `Decimal`",
    },
    "parse_decimal": {"d": "the number of 64-bit limbs of the coefficient"},
    "as_decimal": {
        "d": "the number of 64-bit limbs of the coefficient",
        "b": "the length in bytes of a `Decimal`",
    },
    "json_decimal": {"d": "the number of 64-bit limbs of the coefficient of `x`"},
    "array": {"n": LIST_N},
    "array_filled": {"n": "the `length`"},
    "matrix": {"r": "the number of `rows`", "c": "the number of `columns`"},
    "matrix_filled": {"r": "the number of `rows`", "c": "the number of `columns`"},
    "matrix_diagonal": {"n": "the length of `values`"},
    "tensor": {"r": "the rank, the length of `shape`", "n": "the number of elements"},
    "tensor_filled": {"r": "the rank, the length of `shape`", "n": "the number of elements"},
    "std.testing.test_request": {"t": text_m("target"), "b": text_m("body")},
    "Int.to_int": {"d": limbs("`x`")},
    "Set.between": {"l": "the number of items listed"},
    "Set.union": {"m": "the number of items of `other`"},
    "Set.intersection": {"m": "the number of items of `other`"},
    "Set.difference": {"m": "the number of items of `other`"},
    "Set.is_subset": {"m": "the number of items of `of`"},
}


def default_term(operation, symbol):
    """The meaning of `symbol` in the row of `operation` that `TERMS` does not override."""
    receiver = operation.split(".")[0] if "." in operation else None
    if symbol == "n" and receiver in RECEIVER_NAME:
        what = "entries" if receiver in ENTRIES else "items"
        return f"the number of {what} of `{RECEIVER_NAME[receiver]}`"
    return {
        "b": TEXT_B,
        "result": RESULT,
        "n": LIST_N,
        "size": SIZE,
        "xs": XS,
        "k": K,
    }.get(symbol)


def cells(line):
    """The cells of a table row, split at each `|` that is not escaped as `\\|`."""
    out = [""]
    body = line.strip()
    if body.startswith("|"):
        body = body[1:]
    i = 0
    while i < len(body):
        c = body[i]
        if c == "\\" and body[i + 1 : i + 2] == "|":
            out[-1] += "|"
            i += 2
            continue
        if c == "|":
            out.append("")
        else:
            out[-1] += c
        i += 1
    if out and not out[-1].strip():
        out.pop()
    return [cell.strip() for cell in out]


def section(text, number):
    """The text of `## <number>. ...` up to the next `## ` heading."""
    lines = text.splitlines()
    out, inside = [], False
    for line in lines:
        if line.startswith("## "):
            inside = line.startswith(f"## {number}. ")
            continue
        if inside:
            out.append(line)
    return "\n".join(out)


def starts_with_a_bound(clause):
    prefix = next((p for p in BOUNDS if clause.startswith(p)), None)
    if prefix is None:
        return False
    depth = 1
    for c in clause[len(prefix) :]:
        if c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
            if depth == 0:
                return True
    return False


def cost_rows(text):
    """The rows of the fixed-form cost tables of `text`: {operation: (cost, space)}, and problems."""
    rows, problems = {}, []
    lines = text.splitlines()
    at = 0
    while at < len(lines):
        starts = lines[at].startswith("|") and (at == 0 or not lines[at - 1].startswith("|"))
        if not starts or cells(lines[at]) != COST_TABLE:
            at += 1
            continue
        at += 2
        while at < len(lines) and lines[at].startswith("|"):
            row = cells(lines[at])
            at += 1
            if len(row) != 3:
                problems.append(f"`{lines[at - 1]}`: not three cells")
                continue
            operation, cost, space = row
            name = operation[1:-1] if len(operation) > 2 and operation[0] == operation[-1] == "`" else ""
            if not re.fullmatch(r"[A-Za-z0-9_]+(\.[A-Za-z0-9_]+)*", name):
                problems.append(f"`{operation}`: the first cell is not one code span naming an operation")
                continue
            for what, cell in (("cost", cost), ("space", space)):
                if any(not starts_with_a_bound(c) for c in cell.split("; ")):
                    problems.append(f"`{name}`: its {what} `{cell}` has a clause that does not start with a bound")
            if name in rows:
                problems.append(f"`{name}`: more than one row")
            rows[name] = (cost, space)
    return rows, problems


def big_o(time):
    """The insides of each `O(...)` of `time`."""
    found = []
    for start in [m.start() for m in re.finditer(r"O\(", time)]:
        depth = 0
        for at, c in enumerate(time[start + 1 :]):
            if c == "(":
                depth += 1
            elif c == ")":
                depth -= 1
                if depth == 0:
                    found.append(time[start + 2 : start + 1 + at])
                    break
    return found


def symbols(time):
    """The symbols to define for `time`: each word inside its `O(...)` but `log`, in order."""
    out = []
    for inside in big_o(time):
        for word in re.split(r"[^A-Za-z]+", inside):
            if word and word != "log" and word not in out:
                out.append(word)
    return out


def base(receiver_type):
    """A receiver type without its type arguments (`Map[K, V]` is `Map`; `F, one of ...` is `F`)."""
    return re.split(r"[\[,]", receiver_type)[0].strip()


def receivers(entry):
    if isinstance(entry.get("by_receiver"), dict):
        return list(entry["by_receiver"])
    if isinstance(entry.get("receivers"), list):
        return [r["type"] for r in entry["receivers"]]
    if isinstance(entry.get("receiver"), dict):
        return [entry["receiver"]["type"]]
    return []


def operation_of(entry, kinds):
    """The row name of the entry's operation and the `on` its cost needs, or None for a value."""
    module, name = entry["module"], entry["name"]
    kind = kinds.get((module, name))
    if kind == "method":
        recs = receivers(entry)
        if not recs:
            return None
        return f"{base(recs[0])}.{name}", (recs[0] if len(recs) > 1 else None)
    if kind in ("function", "predicate"):
        return (name if module == "prelude" else f"{module}.{name}"), None
    return None


def cost_for(operation, on, rows, problems):
    """The reference's `cost` for `operation` from its row, with each symbol defined."""
    time = rows[operation][0].replace("`", "")
    terms = []
    for symbol in symbols(time):
        meaning = TERMS.get(operation, {}).get(symbol) or default_term(operation, symbol)
        if meaning is None:
            problems.append(f"`{operation}`: no meaning for `{symbol}` in `{time}`; add it to TERMS")
            continue
        if not SYMBOL.match(symbol):
            problems.append(f"`{operation}`: `{symbol}` is not a symbol the site accepts")
        terms.append({"symbol": symbol, "meaning": meaning})
    for symbol in TERMS.get(operation, {}):
        if symbol not in symbols(time):
            problems.append(f"`{operation}`: TERMS defines `{symbol}`, which `{time}` does not use")
    cost = {"time": time, "source": SOURCE, "terms": terms}
    if on is not None:
        cost["on"] = on
    return cost


def with_cost(entry, cost):
    """`entry` with `cost` in place of its own, at its place or before `example`."""
    if "cost" in entry:
        return {k: (cost if k == "cost" else v) for k, v in entry.items()}
    out = {}
    for k, v in entry.items():
        if k == "example":
            out["cost"] = cost
        out[k] = v
    if "cost" not in out:
        out["cost"] = cost
    return out


def kinds_of(listing, builtins):
    kinds = {(i["module"], i["name"]): i["kind"] for i in listing["items"]}
    kinds.update({(i["module"], i["name"]): i["kind"] for i in builtins["items"]})
    return kinds


def generate(spec14, reference, listing, builtins):
    """The reference with every cost written from `spec/14 §5`, the problems, and the gaps."""
    rows, problems = cost_rows(section(spec14, "5"))
    if not rows:
        problems.append("spec/14 §5 has no table headed `| Operation | Cost | Space |`")
    kinds = kinds_of(listing, builtins)
    entries, gaps, used = [], [], set()
    for entry in reference["entries"]:
        found = operation_of(entry, kinds)
        if found is None:
            entries.append(entry)
            continue
        operation, on = found
        if operation not in rows:
            gaps.append(f"{entry['module']} {entry['name']}: no row `{operation}` in spec/14 §5")
            entries.append(entry)
            continue
        used.add(operation)
        entries.append(with_cost(entry, cost_for(operation, on, rows, problems)))
    for operation in TERMS:
        if operation not in used:
            problems.append(f"TERMS names `{operation}`, which no entry's cost uses")
    out = dict(reference)
    out["entries"] = entries
    return out, problems, gaps, rows, used


def dump(value):
    return json.dumps(value, indent=1, ensure_ascii=True) + "\n"


def run(root, mode):
    spec14 = (root / "docs/spec/14-standard-library.md").read_text(encoding="utf-8")
    path = root / "docs/std/reference.json"
    text = path.read_text(encoding="utf-8")
    reference = json.loads(text)
    listing = json.loads((root / "docs/std/listing.json").read_text(encoding="utf-8"))
    builtins = json.loads((root / "docs/std/builtins.json").read_text(encoding="utf-8"))
    out, problems, gaps, rows, used = generate(spec14, reference, listing, builtins)
    if problems:
        print("\n".join(f"std-reference-costs: {p}" for p in problems), file=sys.stderr)
        return 1
    if mode == "--gaps":
        for gap in gaps:
            print(f"entry without a row: {gap}")
        for operation in sorted(set(rows) - used):
            print(f"row the reference has no `cost` place for: {operation}")
        return 0
    if mode == "--write":
        path.write_text(dump(out), encoding="utf-8")
        print(f"std-reference-costs: wrote {len(used)} costs to docs/std/reference.json")
        return 0
    if dump(out) != text:
        stale = [
            f"{a['module']} {a['name']}"
            for a, b in zip(reference["entries"], out["entries"])
            if a != b
        ]
        print(
            "std-reference-costs: docs/std/reference.json is not in step with spec/14 §5 for: "
            + ", ".join(stale)
            + "; run `python3 -I scripts/std-reference-costs.py --write`",
            file=sys.stderr,
        )
        return 1
    print(f"std-reference-costs: OK, {len(used)} costs in step with spec/14 §5")
    return 0


def self_test():
    """Each rule on a small table: a cost is read verbatim, its terms are defined, `on` is the
    first receiver, an entry is updated in place, a stale reference is found, and each malformed
    row and undefined symbol is refused."""
    spec = """## 5. Costs

| Operation | Cost | Space |
| --- | --- | --- |
| `trim` | O(b) | O(b) |
| `contains` | O(size(xs)), stopping at the first element equal to `item` | O(1) |
| `Map.has` | O(log n) comparisons | O(1) |
| `HashMap.has` | expected O(\\|k\\|) | O(1) |
| `std.testing.elapse` | O(1) | O(1) |

| Operation | Time | Space |
| --- | --- | --- |
| `ignored` | O(z) | O(1) |

## 6. Next
"""
    listing = {
        "items": [
            {"module": "prelude", "name": "trim", "kind": "function"},
            {"module": "prelude", "name": "contains", "kind": "function"},
            {"module": "std.testing", "name": "elapse", "kind": "function"},
            {"module": "prelude", "name": "Nat", "kind": "kind"},
        ]
    }
    builtins = {"items": [{"module": "builtin", "name": "has", "kind": "method"}]}
    reference = {
        "schema": "una.std-reference/1",
        "entries": [
            {"module": "prelude", "name": "trim", "cost": {"time": "old"}, "example": "x"},
            {"module": "prelude", "name": "contains", "example": "x"},
            {"module": "std.testing", "name": "elapse", "example": "x"},
            {"module": "prelude", "name": "Nat", "example": "x"},
            {"module": "builtin", "name": "has", "by_receiver": {"Map[K, V]": {}, "HashMap[K, V]": {}}, "example": "x"},
        ],
    }
    saved = dict(TERMS)
    TERMS.clear()
    try:
        out, problems, gaps, rows, used = generate(spec, reference, listing, builtins)
        assert problems == [], problems
        assert gaps == [], gaps
        assert "ignored" not in rows, rows
        e = {x["name"]: x for x in out["entries"]}
        assert e["trim"]["cost"] == {"time": "O(b)", "source": SOURCE, "terms": [{"symbol": "b", "meaning": TEXT_B}]}
        assert list(e["contains"]) == ["module", "name", "cost", "example"], list(e["contains"])
        assert e["contains"]["cost"]["time"] == "O(size(xs)), stopping at the first element equal to item"
        assert [t["symbol"] for t in e["contains"]["cost"]["terms"]] == ["size", "xs"]
        assert e["elapse"]["cost"]["time"] == "O(1)" and e["elapse"]["cost"]["terms"] == []
        assert "cost" not in e["Nat"]
        assert e["has"]["cost"]["on"] == "Map[K, V]"
        assert e["has"]["cost"]["terms"] == [{"symbol": "n", "meaning": "the number of entries of `m`"}]
        assert rows["HashMap.has"][0] == "expected O(|k|)"
        # In step with itself, and stale once the spec's cell changes.
        again, problems, *_ = generate(spec, out, listing, builtins)
        assert again == out and problems == []
        changed, *_ = generate(spec.replace("| `trim` | O(b) |", "| `trim` | O(b + 1) |"), out, listing, builtins)
        assert changed != out
        # An entry whose operation has no row is a gap, not a guess.
        no_row, problems, gaps, *_ = generate(spec.replace("| `trim` | O(b) | O(b) |\n", ""), reference, listing, builtins)
        assert gaps == ["prelude trim: no row `trim` in spec/14 §5"], gaps
        assert no_row["entries"][0]["cost"] == {"time": "old"}
        # An undefined symbol, a malformed row and a stale TERMS entry are refused.
        _, problems, *_ = generate(spec.replace("O(log n)", "O(log w)"), reference, listing, builtins)
        assert any("no meaning for `w`" in p for p in problems), problems
        bad = spec.replace("| `trim` | O(b) | O(b) |", "| trim | linear | O(b) |\n| `chars` | O(b) |")
        _, problems, *_ = generate(bad, reference, listing, builtins)
        assert any("not one code span" in p for p in problems), problems
        assert any("not three cells" in p for p in problems), problems
        TERMS["trim"] = {"m": "unused"}
        _, problems, *_ = generate(spec, reference, listing, builtins)
        assert any("does not use" in p for p in problems), problems
        TERMS.clear()
        TERMS["nothing"] = {"b": "x"}
        _, problems, *_ = generate(spec, reference, listing, builtins)
        assert any("no entry's cost uses" in p for p in problems), problems
    finally:
        TERMS.clear()
        TERMS.update(saved)
    print("std-reference-costs: self-test OK")
    return 0


def main(argv):
    modes = {"--check", "--write", "--gaps", "--self-test"}
    mode = argv[1] if len(argv) > 1 else "--check"
    if len(argv) > 2 or mode not in modes:
        print(__doc__, file=sys.stderr)
        return 2
    if mode == "--self-test":
        return self_test()
    return run(Path(__file__).resolve().parent.parent, mode)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
