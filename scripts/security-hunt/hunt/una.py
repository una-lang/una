"""Builders for Una packages, in the canonical layout of `spec/15`.

The generators assemble programs from these pieces, so that each one parses by
construction. Varied literals are written through `Varied`, which records where each one
lands, for the two-run oracle (docs/plan/security-hunt-oracle.md §2).
"""

import json
import re

from .itaty import lock_text
from .program import LOCK

# Labels a policy's `from` and `to` take, lowest first.
LEVELS = ["public", "internal", "confidential", "secret", "restricted"]


def label_prefix(level, cats=()):
    """The label written before a type: `secret[PII] `, `internal `, or nothing for public."""
    if level == "public" and not cats:
        return ""
    cat = f"[{', '.join(cats)}]" if cats else ""
    return f"{level}{cat} "


def module_file(module):
    return "src/" + module.replace(".", "/") + ".una"


def toml(name, edition, categories=(), trusted=None, entry=None, grants=(), tables=()):
    """`una.toml`. `trusted` is the raw list of module names written under `[trusted]`,
    so that operator T3 can write any spelling; `None` leaves the section out. `tables` adds
    edition 0.3's tables, each a (table, entries) pair whose entries map a module or a
    function to its list of strings: `[boundaries]` (ADR 0093) and `[contracts]` (ADR 0092)."""
    lines = ["[package]", f'name = "{name}"', 'version = "0.1.0"', f'edition = "{edition}"']
    if categories:
        lines += ["", "[labels]", "categories = " + json.dumps(list(categories))]
    if trusted is not None:
        lines += ["", "[trusted]", "modules = " + json.dumps(list(trusted), ensure_ascii=False)]
    for table, entries in tables:
        lines += ["", f"[{table}]"]
        lines += [json.dumps(key) + " = " + json.dumps(list(value), ensure_ascii=False)
                  for key, value in entries]
    if entry is not None:
        lines += ["", "[run]", f'entry = "{entry}"']
        if grants:
            lines.append("grants = " + json.dumps(list(grants)))
    return "\n".join(lines) + "\n"


def policy(name, frm, to, via, purpose="hunt", owner="hunt", pub=True):
    head = "pub policy" if pub else "policy"
    return (
        f"{head} {name}\n  from {frm}\n  to {to}\n  via {via}\n"
        f'  purpose "{purpose}"\n  owner {owner}\n'
    )


def header(module, trusted=False, imports=()):
    lines = [("trusted module " if trusted else "module ") + module]
    if imports:
        lines.append("")
        lines += [f"import {m} ({', '.join(names)})" for m, names in imports]
    return "\n".join(lines) + "\n"


def join_decls(*decls):
    """One module's text: its header and declarations, separated by blank lines."""
    return "\n".join(d.rstrip("\n") + "\n" for d in decls if d)


class Varied:
    """Collects the literals the oracle may vary, and where they land in each file.

    A generator writes `v.lit("Text", "secret[PII]", '"abc"')` where a literal goes and
    gets back a marker; `place(files)` swaps every marker for its literal and returns the
    positions: file, 1-based line and column, the literal's text, its type and label.
    """

    def __init__(self):
        self.items = []

    def lit(self, ty, label, text):
        marker = f"⟦V{len(self.items)}⟧"
        self.items.append({"marker": marker, "type": ty, "label": label, "literal": text})
        return marker

    def place(self, files):
        out = {}
        positions = []
        for rel, text in files.items():
            for item in self.items:
                while item["marker"] in text:
                    i = text.index(item["marker"])
                    line = text.count("\n", 0, i) + 1
                    col = i - (text.rfind("\n", 0, i) + 1) + 1
                    positions.append(
                        {"file": rel, "line": line, "col": col, "literal": item["literal"],
                         "type": item["type"], "label": item["label"]}
                    )
                    text = text[:i] + item["literal"] + text[i + len(item["marker"]):]
            out[rel] = text
        return out, positions


def ita_grant(spec):
    """A grant of `una.toml` (`spec/13 §5`) as its line of `ita.una` (`spec/30 §2`): `console`,
    and `keys "<file>"` for `keys:<file>`. The families grant no other."""
    kind, _, file = spec.partition(":")
    if spec == "console":
        return spec
    if kind == "keys" and file:
        return f"keys {json.dumps(file)}"
    raise ValueError(f"no `ita.una` line is written for the grant {spec!r}")


def ita_una(name, edition, categories=(), trusted=None, entry=None, grants=(), tables=()):
    """`ita.una`, the manifest from edition 0.4 on, of what `toml` writes for 0.3, its sections in
    the canonical order (`spec/30 §2` rule 2)."""
    tables = dict(tables)
    blocks = [[f"ita {name}", "  version 0.1.0", f"  edition {edition}"]]
    if categories:
        blocks.append(["labels"] + ["  " + c for c in categories])
    if trusted:
        blocks.append(["trusted"] + ["  " + m for m in trusted])
    if tables.get("boundaries"):
        block = ["boundaries"]
        for module, ceiling in tables["boundaries"]:
            block.append("  " + module)
            if ceiling:
                block.append("    may " + ", ".join(ceiling))
        blocks.append(block)
    if tables.get("contracts"):
        block = ["contracts"]
        for function, clauses in tables["contracts"]:
            block += ["  " + function] + ["    " + c for c in clauses]
        blocks.append(block)
    if entry is not None:
        block = ["run", f"  entry {entry}"]
        if grants:
            block += ["  grants"] + ["    " + ita_grant(g) for g in grants]
        blocks.append(block)
    return "\n\n".join("\n".join(b) for b in blocks) + "\n"


def binding_words(text):
    """A module in edition 0.5's binding words (`spec/02 §6`): `const` for `let` and `var` for `let
    edit`, where a line binds a name. The generators write the words of 0.3 and 0.4."""
    text = re.sub(r"(?m)^(\s*)let edit\b", r"\1var", text)
    return re.sub(r"(?m)^(\s*)let\b", r"\1const", text)


def package(name, edition, modules, categories=(), trusted=None, entry=None, grants=(),
            tables=()):
    """The files of a package: its manifest, its lock and each module. Editions 0.1 to 0.3 are
    described by `una.toml` and `verification.lock`; from 0.4 on it is `ita.una` and `ita.lock`,
    and 0.5 has its own binding words. The gate runs these families in 0.3 (and its section of 0.1
    and 0.2) alone; the exploratory run (#2907) runs them in 0.4 and 0.5 too."""
    if edition not in ("0.1", "0.2", "0.3"):
        files = {"ita.una": ita_una(name, edition, categories, trusted, entry, grants, tables),
                 "ita.lock": lock_text()}
        for module, text in modules.items():
            files[module_file(module)] = text if edition == "0.4" else binding_words(text)
        return files
    files = {
        "una.toml": toml(name, edition, categories, trusted, entry, grants, tables),
        "verification.lock": LOCK,
    }
    for module, text in modules.items():
        files[module_file(module)] = text
    return files
