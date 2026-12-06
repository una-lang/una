#!/usr/bin/env python3
"""Deflake on entry (#2687, process v6 phase 0): the concurrency and timing tests a pull request
adds or changes run many times under load before they can merge, and no new wall-clock bound
enters a test that runs in a pull request's check.

The PR check (`ops/pr-check.sh`, outside this repository) runs the copy of this script and of
scripts/deflake.txt that origin/main holds, as it does for scripts/gate-tier.sh and
scripts/parity.sh, so a pull request cannot weaken its own check. docs/compiler/testing.md §9
describes the step.

  select   Prints the test functions the change adds or changes (any added or removed line
           between the first attribute and the closing brace, or a new name) in the areas of
           scripts/deflake.txt, with the nextest filter that names them.
  bounds   Fails when an added line asserts an upper bound on wall time (an `assert!` whose
           condition holds `x < bound`, `x <= bound`, `bound > x` or `bound >= x`, where x is
           read from `Instant::now()`, `.elapsed()`, `duration_since`, `SystemTime::now()`, the
           timing helpers `timed` and `best_of_three`, a variable or helper of the same file
           that holds one, or a time-named variable compared with a `Duration`), or passes
           wall times to `assert_growth`, in a test outside class Q. Class Q: a quiet file of
           the list, an `#[ignore]`d test (the night runs it with --ignored) or a test of the
           exclusive groups of .config/nextest.toml (the PR check never runs them). A lower
           bound (`took >= deadline`) is load-safe and allowed; a hang guard that is not an
           assertion (a loop to a deadline, `recv_timeout`, `if ... { panic!(...) }`) is not
           read. A line that compares a duration that is not wall time (virtual time, a
           computed backoff) carries the comment `// deflake: not wall time` to say so.
  run      Runs the selected tests (less those of class Q) `--count` times with
           `cargo nextest run --stress-count`, under a load generator of about the night's
           level: one busy loop per processor but two, and one writer that writes, syncs,
           reads and deletes 32 MiB in a loop (DEFLAKE_LOAD_CPU and DEFLAKE_LOAD_IO change
           them). The load processes stop at the end of the run, on any signal, when this
           script dies (each checks its parent) and at the time box plus 30 s in any case.
           A failure in any repetition fails the step and names the test and the repetition.
           The run is time-boxed at `--budget` seconds (default 180) from the script's start:
           the repetitions that do not fit are reported, never failed; phase 1 (the cloud
           run) takes the rest. The repetition the box ends is cut: a test the box interrupted
           (SIGINT, SIGKILL or SIGTERM after the cut, which nextest counts as failed) is not a
           failure, and the repetition is not counted as done; a FAIL line, or more failed
           tests than the box interrupted, still fails the step (#2725).

Usage: scripts/deflake.py [--list FILE] [--base REV] select | bounds | run [--count N] [--budget S]
"""

import os
import re
import signal
import subprocess
import sys
import time

START = time.monotonic()

# ---------------------------------------------------------------------------------------------
# A Rust lexer, enough to find items, braces and the tokens of an assertion: comments, strings,
# raw strings, byte strings, characters and lifetimes never break the brace count.

PUNCT3 = ("<<=", ">>=", "...", "..=")
PUNCT2 = ("::", "->", "=>", "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=", "<<", ">>", "..")


class Tok:
    __slots__ = ("kind", "text", "line")

    def __init__(self, kind, text, line):
        self.kind, self.text, self.line = kind, text, line

    def __repr__(self):
        return f"{self.kind}:{self.text}@{self.line}"


def lex(src):
    """Returns the tokens and, by line, the line comments (for the `deflake:` marker)."""
    toks, comments = [], {}
    i, n, line = 0, len(src), 1
    while i < n:
        c = src[i]
        if c == "\n":
            line += 1
            i += 1
        elif c.isspace():
            i += 1
        elif src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            comments.setdefault(line, []).append(src[i:j])
            i = j
        elif src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif src.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            line += src.count("\n", i, j)
            i = j
        elif re.match(r'(b|c)?r#*"', src[i:i + 260]) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            m = re.match(r'(b|c)?r(#*)"', src[i:])
            close = '"' + m.group(2)
            j = src.find(close, i + m.end())
            j = n if j < 0 else j + len(close)
            toks.append(Tok("str", src[i:j], line))
            line += src.count("\n", i, j)
            i = j
        elif c == '"' or (c in "bc" and src.startswith('"', i + 1) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_"))):
            j = i + (1 if c == '"' else 2)
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            j += 1
            toks.append(Tok("str", src[i:j], line))
            line += src.count("\n", i, j)
            i = j
        elif c == "'":
            m = re.match(r"'(\\(x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^\\'\n])'", src[i:i + 16])
            if m:
                toks.append(Tok("char", m.group(0), line))
                i += m.end()
            else:
                m = re.match(r"'[A-Za-z_][A-Za-z0-9_]*", src[i:])
                toks.append(Tok("lifetime", m.group(0) if m else "'", line))
                i += m.end() if m else 1
        elif c.isalpha() or c == "_":
            m = re.match(r"[A-Za-z_][A-Za-z0-9_]*", src[i:])
            toks.append(Tok("ident", m.group(0), line))
            i += m.end()
        elif c.isdigit():
            m = re.match(r"[0-9][0-9A-Za-z_]*(\.[0-9][0-9A-Za-z_]*)?", src[i:])
            toks.append(Tok("num", m.group(0), line))
            i += m.end()
        else:
            for p in PUNCT3 + PUNCT2:
                if src.startswith(p, i):
                    toks.append(Tok("punct", p, line))
                    i += len(p)
                    break
            else:
                toks.append(Tok("punct", c, line))
                i += 1
    return toks, comments


OPEN = {"(": ")", "[": "]", "{": "}"}


def matching(toks, i):
    """The index of the bracket that closes toks[i]."""
    stack = [OPEN[toks[i].text]]
    j = i + 1
    while j < len(toks) and stack:
        t = toks[j].text if toks[j].kind == "punct" else None
        if t in OPEN:
            stack.append(OPEN[t])
        elif t is not None and stack and t == stack[-1]:
            stack.pop()
        j += 1
    return j - 1


class Fn:
    def __init__(self, name, mods, attrs, first, last, body):
        self.name, self.mods, self.attrs = name, mods, attrs
        self.first, self.last, self.body = first, last, body  # lines; body = (open, close) token indices

    @property
    def is_test(self):
        return any(re.match(r"#\[\s*(\w+\s*::\s*)?test\b", a) for a in self.attrs)

    @property
    def ignored(self):
        return any(re.match(r"#\[\s*ignore\b", a) for a in self.attrs)

    @property
    def path(self):
        return "::".join(self.mods + [self.name])


def items(toks, lo=0, hi=None, mods=None, out=None):
    """The functions of an item list (a file or a `mod { }` block), with the modules they sit in.
    The bodies of other items (impl, trait, macro_rules, ...) are skipped."""
    hi = len(toks) if hi is None else hi
    mods = mods or []
    out = [] if out is None else out
    attrs, first = [], None
    i = lo
    while i < hi:
        t = toks[i]
        if t.text == "#" and i + 1 < hi and toks[i + 1].text in ("[", "!"):
            k = i + 1 if toks[i + 1].text == "[" else i + 2
            if k < hi and toks[k].text == "[":
                e = matching(toks, k)
                if toks[i + 1].text == "[":
                    attrs.append("#[" + " ".join(x.text for x in toks[k + 1:e]) + "]")
                    first = t.line if first is None else first
                i = e + 1
                continue
        if t.kind == "ident" and t.text == "mod" and i + 2 < hi and toks[i + 1].kind == "ident" and toks[i + 2].text == "{":
            e = matching(toks, i + 2)
            items(toks, i + 3, e, mods + [toks[i + 1].text], out)
            attrs, first, i = [], None, e + 1
            continue
        if t.kind == "ident" and t.text == "fn" and i + 1 < hi and toks[i + 1].kind == "ident":
            j = i + 2
            while j < hi and toks[j].text not in ("{", ";"):
                if toks[j].text in ("(", "["):
                    j = matching(toks, j)
                j += 1
            if j < hi and toks[j].text == "{":
                e = matching(toks, j)
                out.append(Fn(toks[i + 1].text, mods, attrs, first if first is not None else t.line, toks[e].line, (j, e)))
                i = e + 1
            else:
                i = j + 1
            attrs, first = [], None
            continue
        if t.text == "{":
            i = matching(toks, i) + 1
            attrs, first = [], None
            continue
        if t.text in (";", "}"):
            attrs, first = [], None
        i += 1
    return out


# ---------------------------------------------------------------------------------------------
# The repository: the list, the change, the nextest identity of a test.

def root():
    r = os.environ.get("UNA_GATE_ROOT") or subprocess.run(
        ["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True).stdout.strip()
    if not r:
        die("no repository root")
    return r


def die(msg, code=1):
    print(f"deflake: FAIL ({msg})", flush=True)
    sys.exit(code)


def read_list(path):
    rules = {"path": [], "name": [], "body": [], "quiet": []}
    try:
        text = open(path, encoding="utf-8").read()
    except OSError as e:
        die(f"cannot read the list {path}: {e}")
    for n, raw in enumerate(text.splitlines(), 1):
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        kind, _, rx = s.partition(" ")
        if kind not in rules or not rx.strip():
            die(f"{path}:{n}: a rule is `path|name|body|quiet REGEX`")
        try:
            rules[kind].append(re.compile(rx.strip()))
        except re.error as e:
            die(f"{path}:{n}: {e}")
    if not rules["path"] or not rules["name"]:
        die(f"{path} has no path or name rule")
    return rules


def changed_lines(base):
    """For each Rust file the change adds or modifies: the new-side lines it adds, and the lines
    around each removal (a removal inside a function changes it too)."""
    p = subprocess.run(["git", "diff", "-U0", "--no-renames", "--no-color", f"{base}...HEAD", "--", "*.rs"],
                       capture_output=True, text=True)
    if p.returncode != 0:
        die(f"git diff against {base}: {p.stderr.strip()}")
    files, cur = {}, None
    for ln in p.stdout.splitlines():
        if ln.startswith("+++ "):
            cur = None if ln[4:] == "/dev/null" else ln[6:]
            if cur is not None:
                files[cur] = (set(), set())
        elif ln.startswith("@@") and cur is not None:
            m = re.match(r"@@ -\d+(?:,(\d+))? \+(\d+)(?:,(\d+))? @@", ln)
            old_n = int(m.group(1)) if m.group(1) is not None else 1
            start = int(m.group(2))
            new_n = int(m.group(3)) if m.group(3) is not None else 1
            files[cur][0].update(range(start, start + new_n))
            if old_n and not new_n:
                # a pure removal sits between new lines start and start + 1
                files[cur][1].update({start, start + 1})
    return files


_pkg_names = {}


def package_of(r, crate_dir):
    if crate_dir not in _pkg_names:
        name = crate_dir.split("/")[-1]
        try:
            text = open(os.path.join(r, crate_dir, "Cargo.toml"), encoding="utf-8").read()
            m = re.search(r'^\[package\][^\[]*?^name\s*=\s*"([^"]+)"', text, re.M | re.S)
            name = m.group(1) if m else name
        except OSError:
            pass
        _pkg_names[crate_dir] = name
    return _pkg_names[crate_dir]


def identity(r, path):
    """(package, binary_id or None, kind, module prefix) of a test file, or None outside crates."""
    m = re.match(r"(crates/[^/]+)/(src|tests)/(.+)\.rs$", path)
    if not m:
        return None
    crate, where, rest = m.groups()
    pkg = package_of(r, crate)
    parts = rest.split("/")
    if where == "tests":
        if len(parts) == 1:
            return pkg, f"{pkg}::{parts[0]}", "test", []
        if os.path.exists(os.path.join(r, crate, "tests", parts[0], "main.rs")):
            mods = [] if parts[1:] == ["main"] else [p for p in parts[1:] if p != "mod"]
            return pkg, f"{pkg}::{parts[0]}", "test", mods
        # a module shared by several test binaries (tests/common/...): its tests run in each
        return pkg, None, "test", None
    if parts[0] == "bin":
        return pkg, f"{pkg}::bin/{parts[1]}" if len(parts) == 2 else None, "bin", [] if len(parts) == 2 else None
    if parts in (["lib"], ["main"]):
        return pkg, None, "lib", []
    mods = [p for p in parts if p != "mod"]
    return pkg, None, "lib", mods


def nextest_filter(ident, fn):
    pkg, binary, kind, prefix = ident
    if prefix is None:
        name = f"test(/(^|::){re.escape(fn.name)}$/)"
    else:
        name = "test(=" + "::".join(prefix + fn.mods + [fn.name]) + ")"
    scope = f"binary_id({binary})" if binary else f"package({pkg}) & " + ("kind(test)" if kind == "test" else "!kind(test) & !kind(bench)")
    return f"({scope} & {name})"


def exclusive_expr(r):
    """The exclusive groups of .config/nextest.toml (threads-required = num-cpus), as pr-check reads them."""
    try:
        import tomllib
        cfg = tomllib.load(open(os.path.join(r, ".config/nextest.toml"), "rb"))
    except Exception as e:  # noqa: BLE001 - any failure to read it fails closed
        die(f"cannot read .config/nextest.toml: {e}")
    fs = [o["filter"] for o in cfg.get("profile", {}).get("default", {}).get("overrides", [])
          if o.get("threads-required") == "num-cpus" and o.get("filter")]
    return " | ".join("(" + x + ")" for x in fs) if fs else "none()"


def changed_tests(r, base):
    """(path, identity, Fn, tokens, comments, added lines) for each test function the change touches,
    and the parsed files."""
    out, parsed = [], {}
    for path, (added, around) in sorted(changed_lines(base).items()):
        ident = identity(r, path)
        if ident is None:
            continue
        try:
            src = open(os.path.join(r, path), encoding="utf-8").read()
        except OSError:
            continue
        toks, comments = lex(src)
        fns = items(toks)
        parsed[path] = (toks, comments, fns, added)
        touched = added | around
        for fn in fns:
            if fn.is_test and any(fn.first <= x <= fn.last for x in touched):
                out.append((path, ident, fn, toks, comments, added))
    return out, parsed


def in_area(rules, path, fn, toks):
    why = []
    if any(rx.search(path) for rx in rules["path"]):
        why.append("path")
    if any(rx.search(fn.name) for rx in rules["name"]):
        why.append("name")
    a, b = fn.body
    body = " ".join(t.text for t in toks[a:b + 1])
    body_nospace = "".join(t.text for t in toks[a:b + 1])
    if any(rx.search(body) or rx.search(body_nospace) for rx in rules["body"]):
        why.append("body")
    return why


def quiet_file(rules, path):
    return any(rx.search(path) for rx in rules["quiet"])


# ---------------------------------------------------------------------------------------------
# The bounds rule.

SOURCES = re.compile(r"Instant::now\(\)|\.elapsed\(\)|duration_since\(|SystemTime::now\(\)|(^|[^A-Za-z0-9_])(timing::)?timed\(")
TIME_NAME = re.compile(r"^(took|took_\w+|\w+_took|elapsed|\w+_elapsed|elapsed_\w+|spent|\w+_spent|wall|\w+_wall|wall_\w+|waited|\w+_waited|latency|\w+_latency|duration|dur|lateness|\w+_lateness|late)$")
DURATION = re.compile(r"Duration::|\.as_(secs|millis|micros|nanos|secs_f64|secs_f32)\(\)")
MARKER = re.compile(r"//\s*deflake:\s*not wall time")
# A constant upper bound of at least this many seconds stops a hang; it does not claim a speed.
HANG_GUARD_SECONDS = 30


def constant_seconds(big, small):
    """The bound in seconds when `big` is one constant (`Duration::from_secs(60)`, or `240` against
    `x.as_secs()`), else None."""
    s = re.sub(r"(?<=[0-9])_(?=[0-9])", "", text_of(big).replace("std::time::", ""))
    m = re.fullmatch(r"Duration::from_(secs|millis|micros|secs_f64|secs_f32)\(([0-9.]+)\)", s)
    if m:
        v = float(m.group(2))
        return v / {"secs": 1, "millis": 1e3, "micros": 1e6, "secs_f64": 1, "secs_f32": 1}[m.group(1)]
    m = re.fullmatch(r"([0-9.]+)(u64|u128|u32|f64)?", s)
    if m:
        unit = re.search(r"\.as_(secs|millis|micros|nanos|secs_f64|secs_f32)\(\)$", text_of(small))
        if unit:
            return float(m.group(1)) / {"secs": 1, "millis": 1e3, "micros": 1e6, "nanos": 1e9, "secs_f64": 1, "secs_f32": 1}[unit.group(1)]
    return None


def loop_ranges(toks, a, b):
    """The token ranges of the `loop` and `while` bodies of a function: an assertion in one polls to a deadline."""
    out = []
    for k in range(a, b):
        t = toks[k]
        if t.kind == "ident" and t.text in ("loop", "while"):
            j = k + 1
            while j < b and toks[j].text != "{":
                if toks[j].text in ("(", "["):
                    j = matching(toks, j)
                j += 1
            if j < b:
                out.append((j, matching(toks, j)))
    return out


def text_of(toks):
    return "".join(t.text for t in toks)


def wall_helpers(toks, fns):
    """The functions of a file that read a clock and return a duration or a number: their calls are sources."""
    names = set()
    for fn in fns:
        a, b = fn.body
        sig_start = a
        while sig_start > 0 and not (toks[sig_start].kind == "ident" and toks[sig_start].text == fn.name):
            sig_start -= 1
        sig = text_of(toks[sig_start:a])
        if "->" in sig and re.search(r"Duration|f64|f32|u128|u64", sig.split("->", 1)[1]) and SOURCES.search(text_of(toks[a:b + 1])):
            names.add(fn.name)
    return names


def tainted_names(toks, fn, helpers):
    """The bindings of a function that hold a wall-clock reading, by `let` and assignment, to a fixpoint."""
    a, b = fn.body
    stmts, cur = [], []
    depth = 0
    for t in toks[a + 1:b]:
        cur.append(t)
        if t.text in ("(", "[", "{"):
            depth += 1
        elif t.text in (")", "]", "}"):
            depth -= 1
            if depth == 0 and t.text == "}":
                stmts.append(cur)
                cur = []
        elif t.text == ";":
            stmts.append(cur)
            cur = []
    stmts.append(cur)
    tainted = set()
    hx = re.compile(r"(^|[^A-Za-z0-9_])(" + "|".join(map(re.escape, helpers)) + r")\(") if helpers else None

    def hot(ts):
        s = text_of(ts)
        return bool(SOURCES.search(s) or (hx and hx.search(s)) or any(t.kind == "ident" and t.text in tainted for t in ts))

    changed = True
    while changed:
        changed = False
        for s in stmts:
            # nested statements (closures, blocks) are scanned flat: `let x = ... ;` anywhere
            for k, t in enumerate(s):
                if t.kind == "ident" and t.text == "let":
                    eq = next((m for m in range(k + 1, len(s)) if s[m].text == "="), None)
                    if eq is None:
                        continue
                    end = next((m for m in range(eq + 1, len(s)) if s[m].text == ";"), len(s))
                    if hot(s[eq + 1:end]):
                        for p in s[k + 1:eq]:
                            if p.kind == "ident" and p.text not in ("mut", "ref") and p.text not in tainted and not p.text[0].isupper():
                                tainted.add(p.text)
                                changed = True
                elif t.text == "=" and k > 0 and s[k - 1].kind == "ident" and (k < 2 or s[k - 2].text not in (".", "let")):
                    end = next((m for m in range(k + 1, len(s)) if s[m].text == ";"), len(s))
                    if s[k - 1].text not in tainted and hot(s[k + 1:end]):
                        tainted.add(s[k - 1].text)
                        changed = True
    return tainted, hot


def split_top(ts, seps):
    parts, cur, depth = [], [], 0
    k = 0
    while k < len(ts):
        t = ts[k]
        if t.text in ("(", "[", "{"):
            depth += 1
        elif t.text in (")", "]", "}"):
            depth -= 1
        if depth == 0 and t.kind == "punct" and t.text in seps:
            parts.append((cur, t.text))
            cur = []
        else:
            cur.append(t)
        k += 1
    parts.append((cur, None))
    return parts


def upper_bound(cond, tainted, hot):
    """True when a conjunct of `cond` bounds a wall-clock reading from above."""
    for conj, _ in split_top(cond, ("&&", "||")):
        # strip a leading `!` or surrounding parentheses
        while conj and conj[0].text == "(" and matching(conj, 0) == len(conj) - 1:
            conj = conj[1:-1]
        # a turbofish `::<...>` is not a comparison: drop it
        flat, k = [], 0
        while k < len(conj):
            if conj[k].text == "::" and k + 1 < len(conj) and conj[k + 1].text == "<":
                d, k = 1, k + 2
                while k < len(conj) and d:
                    d += {"<": 1, ">": -1}.get(conj[k].text, 0)
                    k += 1
                continue
            flat.append(conj[k])
            k += 1
        sides = split_top(flat, ("<", "<=", ">", ">="))
        if len(sides) != 2:
            continue
        (left, op), (right, _) = sides
        small = left if op in ("<", "<=") else right
        big = right if op in ("<", "<=") else left
        bound = constant_seconds(big, small)
        if bound is not None and bound >= HANG_GUARD_SECONDS:
            continue
        if hot(small):
            return True
        names = [t.text for t in small if t.kind == "ident"]
        if any(TIME_NAME.match(x) for x in names) and (DURATION.search(text_of(big)) or DURATION.search(text_of(small))):
            return True
    return False


def bound_findings(toks, comments, fn, added, helpers):
    tainted, hot = tainted_names(toks, fn, helpers)
    a, b = fn.body
    loops = loop_ranges(toks, a, b)
    found = []
    k = a
    while k < b:
        t = toks[k]
        if t.kind == "ident" and k + 2 < b and toks[k + 1].text == "!" and toks[k + 2].text in OPEN and \
                t.text in ("assert", "debug_assert", "prop_assert"):
            e = matching(toks, k + 2)
            args = split_top(toks[k + 3:e], (",",))
            lines = set(range(t.line, toks[e].line + 1))
            if lines & added and not any(MARKER.search(c) for x in lines for c in comments.get(x, [])) \
                    and not any(lo < k < hi for lo, hi in loops) and upper_bound(args[0][0], tainted, hot):
                found.append((t.line, "an upper bound on wall time"))
            k = e + 1
            continue
        if t.kind == "ident" and t.text == "assert_growth" and k + 1 < b and toks[k + 1].text == "(":
            e = matching(toks, k + 1)
            lines = set(range(t.line, toks[e].line + 1))
            if lines & added and not any(MARKER.search(c) for x in lines for c in comments.get(x, [])) \
                    and hot(toks[k + 2:e]):
                found.append((t.line, "a growth of wall times"))
            k = e + 1
            continue
        k += 1
    return found


def nextest_list(expr):
    p = subprocess.run(["cargo", "nextest", "list", "--workspace", "--locked", "--message-format", "oneline", "-E", expr],
                       capture_output=True, text=True)
    if p.returncode != 0:
        sys.stdout.write(p.stderr[-3000:])
        die("cargo nextest list failed")
    return {ln.strip() for ln in p.stdout.splitlines() if ln.strip()}


# ---------------------------------------------------------------------------------------------
# Commands.

def cmd_select(r, rules, base, quiet=False):
    tests, _ = changed_tests(r, base)
    chosen = []
    for path, ident, fn, toks, _, _ in tests:
        why = in_area(rules, path, fn, toks)
        if not why:
            continue
        q = "quiet file" if quiet_file(rules, path) else "ignored" if fn.ignored else None
        chosen.append((path, ident, fn, why, q))
        if not quiet:
            print(f"{path}:{fn.first} {fn.path} [{', '.join(why)}]" + (f" (class Q: {q}, not repeated)" if q else ""))
    return chosen


def cmd_bounds(r, rules, base):
    tests, parsed = changed_tests(r, base)
    findings = []
    helpers_of = {}
    for path, ident, fn, toks, comments, added in tests:
        if quiet_file(rules, path) or fn.ignored:
            continue
        if path not in helpers_of:
            helpers_of[path] = wall_helpers(toks, parsed[path][2])
        for line, what in bound_findings(toks, comments, fn, added, helpers_of[path]):
            findings.append((path, line, ident, fn, what))
    if findings:
        # the exclusive groups are class Q too: ask nextest which of the tests are in one
        cands = " | ".join(sorted({nextest_filter(i, f) for _, _, i, f, _ in findings}))
        if os.environ.get("DEFLAKE_EXCLUSIVE_TESTS"):  # the self-test's stand-in for nextest's list
            q = {ln.strip() for ln in open(os.environ["DEFLAKE_EXCLUSIVE_TESTS"], encoding="utf-8") if ln.strip()}
        else:
            q = nextest_list(f"({cands}) & ({exclusive_expr(r)})")
        qnames = {ln.split(" ", 1)[1] for ln in q if " " in ln}
        findings = [x for x in findings if not any(n == x[3].path or n.endswith("::" + x[3].path) for n in qnames)]
    if not findings:
        print("deflake: PASS (bounds: no new wall-clock bound in a test outside class Q)")
        return 0
    for path, line, _, fn, what in findings:
        print(f"{path}:{line}: {fn.path} adds {what}")
    print("""deflake: a test that runs in a pull request's check asserts a new upper bound on wall time.
  ADR 0132 (rules 17 and 18): the per-PR form of a time or scaling claim is a deterministic count of
  steps (copies, object steps, calls, host calls) with no tolerance for noise; a check that measures
  time belongs to the class Q set the night runs on a quiet machine (process v6, #2558), because load
  makes it fail where the code is right (#2161: 450.457 ms against a 450 ms bound). Count steps
  instead, or move the check to class Q: `#[ignore = "... run by the nightly release gates"]` and a
  line in scripts/release-gates.sh, or an exclusive group of .config/nextest.toml. A lower bound
  (took >= deadline) is allowed; a duration that is not wall time takes `// deflake: not wall time`.""")
    die("bounds: new wall-clock bound outside class Q")


LOADER_CPU = """
import os, sys, time
end, parent = time.time() + float(sys.argv[1]), os.getppid()
while time.time() < end and os.getppid() == parent:
    x = 0
    for i in range(200000):
        x += i * i
"""

LOADER_IO = """
import os, sys, time
end, parent, d = time.time() + float(sys.argv[1]), os.getppid(), sys.argv[2]
p = os.path.join(d, "deflake-io.bin")
block = os.urandom(1 << 20)
try:
    while time.time() < end and os.getppid() == parent:
        with open(p, "wb") as f:
            for _ in range(32):
                f.write(block)
            f.flush()
            os.fsync(f.fileno())
        with open(p, "rb") as f:
            while f.read(1 << 20):
                pass
        os.unlink(p)
finally:
    try:
        os.unlink(p)
    except OSError:
        pass
"""


class Load:
    def __init__(self, seconds, tmp):
        ncpu = os.cpu_count() or 4
        self.cpu = int(os.environ.get("DEFLAKE_LOAD_CPU", max(1, ncpu - 2)))
        self.io = int(os.environ.get("DEFLAKE_LOAD_IO", 1))
        self.procs = []
        for _ in range(self.cpu):
            self.procs.append(subprocess.Popen([sys.executable, "-I", "-c", LOADER_CPU, str(seconds)],
                                               stdin=subprocess.DEVNULL, start_new_session=True))
        for _ in range(self.io):
            self.procs.append(subprocess.Popen([sys.executable, "-I", "-c", LOADER_IO, str(seconds), tmp],
                                               stdin=subprocess.DEVNULL, start_new_session=True))

    def stop(self):
        for p in self.procs:
            if p.poll() is None:
                try:
                    os.killpg(p.pid, signal.SIGKILL)
                except OSError:
                    pass
        for p in self.procs:
            try:
                p.wait(timeout=10)
            except subprocess.TimeoutExpired:
                pass
        self.procs = []


STATUS = re.compile(r"^\s*(PASS|FAIL|TIMEOUT|SIGSEGV|SIGABRT|SIGBUS|SIGILL|SIGKILL|SIGTERM|SIGINT|SIGHUP|LEAK-FAIL|LEAK|ABORT|CANCEL\w*|SLOW|TRY \d+ \w+)\s+\[\s*[0-9.]+s\]\s+\[\s*(\d+)/(\d+)\]\s+(?:\(\s*\d+/\d+\)\s+)?(\S+)\s+(\S+)")
ITERATION = re.compile(r"Stress test \[\s*[0-9.]+s\] iteration (\d+)/(\d+):(.*)$")
def completed(summary):
    """Whether the end line of an iteration says it ran all its tests (a cut one reads `0/2 tests run`)."""
    return bool(re.match(r"\s*\d+ tests? run:", summary))


BAD = ("FAIL", "TIMEOUT", "SIGSEGV", "SIGABRT", "SIGBUS", "SIGILL", "LEAK-FAIL", "ABORT")
# the signals the time box sends (SIGINT, then SIGKILL after 15 s), and SIGTERM
CUT_SIGNALS = ("SIGINT", "SIGKILL", "SIGTERM")


class Tally:
    """Reads nextest's stress output line by line (#2687, #2725). `after_cut` is true once the time box
    has sent its SIGINT. A repetition that ends after the cut with a test that the box interrupted
    (a SIGINT, SIGKILL or SIGTERM line of that repetition after the cut), or with fewer tests run than
    selected (`0/2 tests run`), is cut: not completed and not a failure, unless it counts more failed
    tests than the box interrupted. A failing status line (FAIL, TIMEOUT, ...) is a failure whenever
    it comes, before or after the cut: a genuine failure is never hidden."""

    def __init__(self):
        self.done, self.failures, self.failed_iterations, self.cut_iterations = 0, [], [], []
        self.interrupted = {}

    def feed(self, ln, after_cut):
        m = ITERATION.search(ln)
        if m:
            k, summary = int(m.group(1)), m.group(3)
            nfail = sum(int(n) for n in re.findall(r"\b(\d+) (?:failed|timed out)", summary))
            hit = self.interrupted.get(k, 0)
            if after_cut and (hit > 0 or not completed(summary)):
                self.cut_iterations.append(k)
                if nfail > hit:
                    self.failed_iterations.append(k)
                return
            if completed(summary):
                self.done = max(self.done, k)
            if nfail:
                self.failed_iterations.append(k)
            return
        m = STATUS.match(ln)
        if not m:
            return
        if m.group(1) in BAD:
            self.failures.append((m.group(4), m.group(5), int(m.group(2)), int(m.group(3)), m.group(1)))
        elif after_cut and m.group(1) in CUT_SIGNALS:
            k = int(m.group(2))
            self.interrupted[k] = self.interrupted.get(k, 0) + 1


def cmd_run(r, rules, base, count, budget):
    chosen = cmd_select(r, rules, base)
    run = [(p, i, f) for p, i, f, _, q in chosen if q is None]
    if not run:
        print("deflake: PASS (no added or changed test in the concurrency and timing areas outside class Q)")
        return 0
    expr = "(" + " | ".join(sorted({nextest_filter(i, f) for _, i, f in run})) + f") - ({exclusive_expr(r)})"
    print(f"deflake: {len(run)} test function(s), {count} repetitions each, under load; time box {budget} s")
    print(f"deflake: filter {expr}", flush=True)
    import tempfile
    tmp = tempfile.mkdtemp(prefix="deflake.")
    remaining = budget - (time.monotonic() - START)
    load = Load(max(30, remaining) + 30, tmp)
    print(f"deflake: load: {load.cpu} busy loop(s) and {load.io} writer(s) of 32 MiB, as the night's level", flush=True)
    proc = None
    stopped = [False]

    def on_signal(signum, _frame):
        stopped[0] = True
        if proc is not None and proc.poll() is None:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except OSError:
                pass
        load.stop()
        sys.exit(128 + signum)

    for s in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(s, on_signal)
    tally, cut, other = Tally(), False, None
    try:
        import selectors
        proc = subprocess.Popen(["cargo", "nextest", "run", "--workspace", "--locked", "--no-fail-fast", "--no-tests=warn",
                                 "--stress-count", str(count), "--failure-output", "final", "-E", expr],
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                                text=True, bufsize=1, start_new_session=True)
        sel = selectors.DefaultSelector()
        sel.register(proc.stdout, selectors.EVENT_READ)
        deadline = START + budget
        killed_at = None
        while True:
            now = time.monotonic()
            if killed_at is None and now >= deadline:
                cut, killed_at = True, now
                print(f"deflake: time box of {budget} s reached: stopping the run", flush=True)
                try:
                    os.killpg(proc.pid, signal.SIGINT)
                except OSError:
                    pass
            if killed_at is not None and now - killed_at > 15 and proc.poll() is None:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except OSError:
                    pass
            if not sel.select(timeout=1.0):
                if proc.poll() is not None:
                    break
                continue
            ln = proc.stdout.readline()
            if not ln:
                break
            sys.stdout.write(ln)
            tally.feed(ln, killed_at is not None)
        rc = proc.wait()
        if not cut and rc != 0 and not tally.failures and not tally.failed_iterations:
            other = rc
    finally:
        load.stop()
        try:
            os.rmdir(tmp)
        except OSError:
            pass
    done, failures, failed_iterations = tally.done, tally.failures, tally.failed_iterations
    for k in tally.cut_iterations:
        if k not in failed_iterations:
            print(f"deflake: repetition {k} of {count} was cut by the time box: not counted, not a failure")
    seen = set()
    for binary, test, k, n, status in failures:
        if (binary, test, k) in seen:
            continue
        seen.add((binary, test, k))
        print(f"deflake: {status} {binary} {test} in repetition {k} of {n} under load")
    if failed_iterations and not failures:
        die(f"run: repetition(s) {', '.join(map(str, failed_iterations))} of {count} failed (above)")
    if failures:
        die(f"run: {len(seen)} failing repetition(s); a test that fails under load must not enter main")
    if other is not None:
        die(f"run: cargo nextest exited {other} with no failing test (a build or filter error, above)")
    if cut:
        print(f"deflake: {done} of {count} repetitions fit in the time box of {budget} s; the rest are not run here"
              " (phase 1 of process v6, the cloud run, takes them)")
    print(f"deflake: PASS (run: {done if cut else count} repetition(s) of {len(run)} test function(s) under load)")
    return 0


def main(argv):
    lst, base, count, budget = None, "origin/main", 20, 180
    args = []
    k = 0
    while k < len(argv):
        a = argv[k]
        if a in ("--list", "--base", "--count", "--budget") and k + 1 < len(argv):
            v = argv[k + 1]
            if a == "--list":
                lst = v
            elif a == "--base":
                base = v
            elif a == "--count":
                count = int(v)
            else:
                budget = int(v)
            k += 2
            continue
        args.append(a)
        k += 1
    if len(args) != 1 or args[0] not in ("select", "bounds", "run"):
        print(__doc__.split("Usage: ", 1)[1].strip(), file=sys.stderr)
        return 2
    r = root()
    os.chdir(r)
    rules = read_list(lst or os.path.join(os.path.dirname(os.path.abspath(__file__)), "deflake.txt"))
    if args[0] == "select":
        cmd_select(r, rules, base)
        return 0
    if args[0] == "bounds":
        return cmd_bounds(r, rules, base)
    return cmd_run(r, rules, base, count, budget)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
