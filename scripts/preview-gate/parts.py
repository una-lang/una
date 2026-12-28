"""The self-test of the preview gate in parts, each in a process of its own.

The tests are in groups, and the tests of a group in an order that never changes. A group is divided
into shares: share i of n makes the tests whose place is i modulo n, in temporary repositories of its
own, and passes over the others. Each test starts from a tag of its repository, so none needs another.
At most `at_once` parts run at once. The rows come in the order of the groups and of the places, whatever
part ends first, so the output is the same for any number of parts at once.

Every part names all the tests of its group, those that it passes over too. The names are the same in
every share, and the shares together have a result for each once; otherwise the self-test fails. So does
a part that ends with another exit code than 0, does not end in its time, or leaves no result, and a
test that fails in a part that has no say on it. Nothing runs again. A failure names its part and the
command that runs that part alone.

No process outlives the run. Each part is a process group of its own, led by a small process (`lead`)
that starts the part and tells its exit code. The run kills the whole group when the part ends, when its
time is over, and when the run itself stops, by an error, SIGINT or SIGTERM too. The leader also holds a
pipe that only the run keeps open: when the run is gone, by SIGKILL too, the pipe ends and a process that
the leader starts outside the group kills it. One signal to a group is not enough on macOS, where a
process that is being started then escapes it, so the signal is sent until no process is left (`kill_group`).

`parts.py --self-test` tests this module; a test of crates/una-cli/tests/release_gates.rs runs it.

Cost: each part makes the base repository of its group again (about a second), and runs the group's
tests that need no repository only where they fall to it, or in a few milliseconds in every part."""

import ast
import collections
import contextlib
import fcntl
import importlib.util
import io
import json
import os
import select
import shlex
import signal
import subprocess
import sys
import tempfile
import threading
import time
import tomllib

# Parts at once, and no more than half the cores. The override of the self-test in .config/nextest.toml
# reserves as many slots (`threads-required`); the tests below hold the two together. A part's own
# comparison runs up to two programs at once.
MOST = 4
SECONDS = 1200  # for one part: many times what one takes on a loaded machine
TOTAL = 3300  # for all of them: less than nextest gives the test, so that a part that hangs is named


class Share:
    """The results of one share of a group: (name, ok, detail) by place. `strays` has the failures of
    tests that another share answers for: a test that needs no repository runs in every part."""

    def __init__(self, share=0, of=1, log=None):
        self.share, self.of, self.names, self.found, self.strays, self.log = share, of, [], [], [], log

    def __len__(self):
        return len(self.names)

    def skips(self, name):
        """Whether the next test, of this name, is another share's, which then has its place."""
        if len(self) % self.of == self.share:
            if self.log:
                print(f"starts: {name}", file=self.log, flush=True)  # the last one is where a part hangs
            return False
        self.names.append(name)
        return True

    def add(self, name, rows):
        item = [len(self), name, [[row, bool(ok), str(detail)] for row, ok, detail in rows]]
        if len(self) % self.of == self.share:
            self.found.append(item)
        elif not all(ok for _, ok, _ in item[2]):
            self.strays.append(item)
        self.names.append(name)

    def append(self, row):
        self.add(row[0], [row])

    def whole(self, name, test, *args):
        """Runs a test function that fills a list, in one share alone: its rows have one place."""
        if not self.skips(name):
            rows = []
            test(rows, *args)
            self.add(name, rows)


def skips(results, name):
    """Whether the next test, of this name, is another share's. A plain list has every test."""
    return isinstance(results, Share) and results.skips(name)


def jobs():
    """How many parts run at once when nobody says."""
    return max(1, min(MOST, (os.cpu_count() or 1) // 2))


def write(path, results):
    with open(path, "w", encoding="utf-8") as f:
        json.dump({"names": results.names, "found": results.found, "strays": results.strays}, f)


def kill_group(group, seconds=10):
    """Kills every process of a group. On macOS, one signal misses a process that a member is starting, so it is
    sent again until the system says that no process but ended ones (EPERM), or none (ESRCH), is left. The
    caller keeps the number from another use: it has not waited for the leader, or is started by it."""
    last = time.monotonic() + seconds
    with contextlib.suppress(ProcessLookupError, PermissionError):
        os.killpg(group, signal.SIGKILL)
        while sys.platform == "darwin" and time.monotonic() < last:
            time.sleep(0.002)
            os.killpg(group, signal.SIGKILL)


def lead(command):
    """The leader of a part's process group: starts the part, tells its exit code on standard output, and
    waits for the run to kill the group. Has it killed when standard input, the run's pipe, ends."""
    if os.getpgrp() != os.getpid():
        sys.exit("parts.py --lead kills its process group, so it runs only as the leader of one")

    def watch():
        while os.read(0, 1):
            pass
        group = os.getpid()
        try:
            killer = os.fork()
        except OSError:  # no process more: one signal, which ends the leader too
            os.killpg(0, signal.SIGKILL)
        if killer == 0:  # outside the group, to outlive the leader until no other process of it is left
            try:
                os.setsid()
                kill_group(group)
            finally:
                os._exit(0)
    watcher = threading.Thread(target=watch)
    watcher.start()
    try:
        code = subprocess.run(command, stdin=subprocess.DEVNULL, stdout=2, stderr=2).returncode
    except OSError as error:
        print(f"could not start: {error}", file=sys.stderr, flush=True)
        code = 127
    os.write(1, str(code).encode())
    watcher.join()


def start(command, out, log, work):
    with open(log, "wb") as f:
        return subprocess.Popen([sys.executable, "-I", "-B", os.path.abspath(__file__), "--lead", *command,
                                 "--self-test-result", out], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=f,
                                env={**os.environ, "TMPDIR": work}, start_new_session=True)


def end(leader):
    """Kills the group of a part, unless its leader was waited for: only until then is the number its own."""
    if leader.returncode is None:
        kill_group(leader.pid)
    leader.stdin.close()
    leader.stdout.close()
    leader.wait()


def read_part(out, log, code, seconds):
    """(the document of one part, why there is none). `code` is None for a part whose time was over."""
    with open(log, encoding="utf-8", errors="replace") as f:
        said = " ".join(f.read()[-1500:].split())
    if code is None:
        return None, f"did not end in {seconds:.0f} s: {said}"
    if code != "0":
        return None, f"ended with exit code {code or 'unknown'}: {said}"
    try:
        with open(out, encoding="utf-8") as f:
            doc = json.load(f)
        found, strays = ([(int(place), name, [(row, ok, detail) for row, ok, detail in rows])
                          for place, name, rows in doc[key]] for key in ("found", "strays"))
        return {"names": list(doc["names"]), "found": found, "strays": strays}, None
    except (OSError, ValueError, KeyError, TypeError) as error:
        return None, f"left no result ({type(error).__name__}): {said}"


@contextlib.contextmanager
def sigterm_unwinds():
    """SIGTERM ends the run as SIGINT does, by an exception, so that its parts end before it."""
    if threading.current_thread() is not threading.main_thread():
        yield
        return
    before = signal.signal(signal.SIGTERM, lambda *_: sys.exit(128 + signal.SIGTERM))
    try:
        yield
    finally:
        signal.signal(signal.SIGTERM, before)


def run_parts(commands, at_once, seconds, total):
    """What `read_part` gives for each command, in their order."""
    ends, running, last = [None] * len(commands), {}, time.monotonic() + total
    with sigterm_unwinds(), tempfile.TemporaryDirectory(prefix="preview-gate-parts-", ignore_cleanup_errors=True) as work:
        waiting = [(n, os.path.join(work, f"{n}.json"), os.path.join(work, f"{n}.log")) for n in range(len(commands))]
        try:
            while waiting or running:
                while waiting and len(running) < at_once and time.monotonic() < last:
                    part, began = waiting.pop(0), time.monotonic()
                    running[start(commands[part[0]], *part[1:], work)] = (*part, began, min(began + seconds, last))
                if not running:
                    for n, _, _ in waiting:
                        ends[n] = None, f"did not start: the parts together have {total} s"
                    break
                wait = min(until for *_, until in running.values()) - time.monotonic()
                told, _, _ = select.select([leader.stdout for leader in running], [], [], max(0, wait))
                for leader, (n, out, log, began, until) in list(running.items()):
                    if leader.stdout in told or time.monotonic() >= until:
                        code = os.read(leader.stdout.fileno(), 20).decode() if leader.stdout in told else None
                        end(leader)
                        del running[leader]
                        ends[n] = read_part(out, log, code, until - began)
        finally:
            for leader in running:
                end(leader)
    return ends


def run(command, groups, at_once, seconds=SECONDS, total=TOTAL):
    """Runs the parts of the groups, pairs (name, shares), by `command(name, share, of)`, to which
    `--self-test-result` and the path of the result are added; without them it is the command for a
    person. Returns (rows in their order, problems)."""
    def which(name, share, of):
        return f"part {share + 1} of {of} of `{name}`"

    def alone(*part):
        return f"[{which(*part)}, alone: {shlex.join(command(*part))}]"
    todo = [(name, share, of) for name, of in groups for share in range(of)]
    ends = dict(zip(todo, run_parts([command(*part) for part in todo], at_once, seconds, total)))
    rows, problems = [], []
    for name, of in groups:
        docs = [ends[(name, share, of)] for share in range(of)]
        problems += [f"{which(name, share, of)} {why} {alone(name, share, of)}"
                     for share, (_, why) in enumerate(docs) if why]
        docs = [doc for doc, _ in docs if doc]
        found = sorted((item for doc in docs for item in doc["found"]), key=lambda item: item[0])
        failed = {place for place, _, some in found if not all(ok for _, ok, _ in some)}
        for share in range(of):  # a failure that the test's own part has too is a row below
            doc, _ = ends[(name, share, of)]
            problems += [f"`{row}` fails in {which(name, share, of)} alone: {detail} {alone(name, share, of)}"
                         for place, _, some in (doc["strays"] if doc else []) if place not in failed
                         for row, ok, detail in some if not ok]
        if len(docs) == of:
            names = docs[0]["names"]
            if not names or any(doc["names"] != names for doc in docs):
                problems.append(f"the parts of `{name}` do not name the same tests: {[len(doc['names']) for doc in docs]}")
            elif [(place, test) for place, test, _ in found] != list(enumerate(names)):
                got = collections.Counter(test for _, test, _ in found)
                problems.append(f"the parts of `{name}` do not hold each of its tests once: "
                                f"{[test for test in names if got[test] != names.count(test)][:3] or 'another order'}")
        rows += [(row, ok, detail if ok else f"{detail} {alone(name, place % of, of)}")
                 for place, _, some in found for row, ok, detail in some]
    return rows, problems


def sources(gate):
    """The text of preview-gate.py, at `gate`, and that of its modules by name."""
    def read(path):
        with open(path, encoding="utf-8") as f:
            return f.read()
    folder = os.path.splitext(gate)[0]
    return read(gate), {name[:-3]: read(os.path.join(folder, name)) for name in sorted(os.listdir(folder)) if name.endswith(".py")}


def left_out(gate, modules):
    """A problem for each test that no group runs: a function at the top of preview-gate.py or of a module whose
    name ends in `_test`, to which no chain of names leads from `GROUPS`. Not this module's, which run on their
    own, nor the gate's `self_test`, which runs the groups. A test with another name is not seen."""
    trees = {"": ast.parse(gate), **{name: ast.parse(text) for name, text in modules.items() if name != "parts"}}
    known = {(name, item.name): item for name, tree in trees.items() for item in tree.body if isinstance(item, ast.FunctionDef)}
    alias = {name: {some.asname or some.name: some.name for item in ast.walk(tree) if isinstance(item, ast.Import) for some in item.names}
             for name, tree in trees.items()}
    seen = set()
    todo = [("", item.value) for item in trees[""].body if isinstance(item, ast.Assign) and ast.unparse(item.targets[0]) == "GROUPS"]
    while todo:
        name, tree = todo.pop()
        for node in ast.walk(tree):
            if isinstance(node, ast.Name):
                key = (name, node.id)
            elif isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name):
                key = (alias[name].get(node.value.id), node.attr)
            else:
                continue
            if key in known and key not in seen:
                seen.add(key)
                todo.append((key[0], known[key]))
    return [f"no group of `GROUPS` runs `{name or 'preview-gate'}.{test}`" for name, test in known
            if test.endswith("_test") and (name, test) not in seen | {("", "self_test")}]


def self_test(results):
    """The conformance of this module, on small programs in the place of the gate."""
    def part(code):
        return [sys.executable, "-I", "-c", "import json, sys, time\n"
                "def leave(names, *found, strays=()):\n    found, strays = ([[at, names[at], [[row, row != 'x', 'why'] for row in rows]]\n"
                "        for at, rows in some] for some in (found, strays))\n"
                "    json.dump({'names': list(names), 'found': found, 'strays': strays}, open(sys.argv[2], 'w'))\n"
                + code]

    def ends(*codes, at_once=2, seconds=60, total=120):
        return run(lambda _, share, of: part(codes[share]), [("g", len(codes))], at_once, seconds, total)
    first, second = "leave('abc', [0, 'a'], [2, 'cx'])", "leave('abc', [1, 'b'])"
    want = [("a", True, "why"), ("b", True, "why"), ("c", True, "why")]
    for name, codes, at_once in (("one at a time", (first, second), 1),
                                 ("two at once, and the first ends last", ("time.sleep(1)\n" + first, second), 2)):
        got = ends(*codes, at_once=at_once)
        red = f"why [part 1 of 2 of `g`, alone: {shlex.join(part(codes[0]))}]"
        results.append((f"the rows of two parts keep their order, {name}", got == ([*want, ("x", False, red)], []), got))
    once, same = "do not hold each of its tests once", "do not name the same tests"
    for name, code, seconds, why in (
            ("crashes", "raise KeyError('a fault')", 60, "ended with exit code 1: Traceback"),
            ("is killed", "import os\nos.kill(os.getpid(), 9)", 60, "ended with exit code -9"),
            ("hangs", "print('starts: b', flush=True)\ntime.sleep(60)", 5, "did not end in 5 s: starts: b [part 2 of 2 of `g`, alone: "),
            ("leaves no result", "pass", 60, "left no result (FileNotFoundError)"),
            ("leaves a result cut short", "open(sys.argv[2], 'w').write('{\"names\": [')", 60, "left no result"),
            ("writes its result and then fails", second + "\nsys.exit(3)", 60, "ended with exit code 3"),
            ("has a test more", "leave('abcd', [1, 'b'], [3, 'd'])", 60, same),
            ("has another test in the place of one", "leave('abd', [1, 'b'])", 60, same),
            ("misses a test", "leave('abc')", 60, once),
            ("has a test of another part too", "leave('abc', [1, 'b'], [2, 'c'])", 60, once),
            ("has a failure of a test that passes in its own part", "leave('abc', [1, 'b'], strays=[[0, 'x']])", 60,
             "`x` fails in part 2 of 2 of `g` alone: why [part 2 of 2 of `g`, alone: ")):
        rows, problems = ends(first, code, seconds=seconds)
        results.append((f"a part that {name} fails the self-test",
                        len(problems) == 1 and why in problems[0] and rows[:1] == want[:1], problems))
    rows, problems = ends("leave('')")
    results.append(("a group with no test fails the self-test", len(problems) == 1, problems))
    rows, problems = ends("leave('ab', [0, 'x'])", "leave('ab', [1, 'b'], strays=[[0, 'x']])")
    results.append(("a failure that every part has is told once", (len(rows), problems) == (2, []), (rows, problems)))
    rows, problems = ends("time.sleep(60)", second, at_once=1, total=5)
    results.append(("the parts that do not end in the time of all fail the self-test, and each is named",
                    rows == [] and len(problems) == 2 and problems[0].startswith("part 1 of 2 of `g` did not end in 5 s")
                    and problems[1].startswith("part 2 of 2 of `g` did not start: the parts together have 5 s"), problems))

    ran = []

    def group(results):
        """Seven tests, one of them of a function with two rows. `ran` has each that runs."""
        def two(rows):
            ran.append("e")
            rows.extend([("e1", True, ""), ("e2", True, "")])
        for name in "abcd":
            if not skips(results, name):
                ran.append(name)
                results.append((name, True, ""))
        if isinstance(results, Share):
            results.whole("e", two)
        else:
            two(results)
        results.append(("f", True, ""))
        results.append(("g", True, ""))
    whole = []
    group(whole)
    for of in (1, 2, 3, 9):
        shares = [Share(i, of) for i in range(of)]
        ran.clear()
        for share in shares:
            group(share)
        found = sorted(item for share in shares for item in share.found)
        results.append((f"{of} shares together are the whole, none missing and none twice",
                        [row for _, _, rows in found for row in rows] == [list(row) for row in whole]
                        and all(share.names == list("abcdefg") for share in shares) and sorted(ran) == list("abcde"),
                        (found, ran)))
    red = [Share(i, 2) for i in range(2)]
    for share in red:
        share.append(("a", share.share == 0, "why"))
    results.append(("a part keeps the failure of a test that is another's", (red[0].strays, red[1].strays, red[1].found)
                    == ([], [[0, "a", [["a", False, "why"]]]], []), [share.strays for share in red]))
    counted, cores = os.cpu_count, {None: 1, 1: 1, 2: 1, 3: 1, 4: 2, 7: 3, 8: 4, 10: 4, 64: 4}
    try:
        got = {}
        for n in cores:
            os.cpu_count = lambda n=n: n
            got[n] = jobs()
    finally:
        os.cpu_count = counted
    results.append(("no more parts at once than 4 or half the cores", got == cores, got))


# A program that holds a lock on its file as long as it lives, by kind: `child` sleeps, `hang` starts a
# child and sleeps, `leave` starts a child, leaves the result of its share and ends, `storm` starts
# processes all the time, each of which ends soon, or in 30 s when its parent is gone.
HOLD = """import fcntl, json, os, subprocess, sys, time
path, kind, share = sys.argv[1:4]
held = open(path, "w")
fcntl.flock(held, fcntl.LOCK_EX)
if kind != "child":
    subprocess.Popen([sys.executable, "-I", __file__, path + ".child", "child", share])
if kind == "leave":
    while not os.path.exists(path + ".child") or not os.path.exists(path + ".go"):
        time.sleep(0.05)
    json.dump({"names": ["a", "b"], "found": [[int(share), "ab"[int(share)], [["row", True, ""]]]], "strays": []},
              open(sys.argv[-1], "w"))
elif kind == "storm":
    me, last = os.getpid(), time.monotonic() + 60
    while time.monotonic() < last:
        if os.fork() == 0:  # it shares the lock
            time.sleep(0.2)
            time.sleep(30 if os.getppid() != me else 0)
            os._exit(0)
        time.sleep(0.004)
        while os.waitpid(-1, os.WNOHANG)[0]:
            pass
else:
    time.sleep(90)
"""
# A run of two such parts, as the gate's self-test has them.
RUN = """import os, signal, sys
sys.path.insert(0, sys.argv[1])
import parts
signal.signal(signal.SIGINT, signal.default_int_handler)  # a shell's background job ignores it
work, kind, seconds = sys.argv[2:5]
rows, problems = parts.run(lambda _, share, of: [sys.executable, "-I", os.path.join(work, "hold.py"),
                           os.path.join(work, str(share)), kind, str(share)], [("g", 2)], 2, int(seconds))
print(len(rows), sum("did not end in" in problem for problem in problems))
"""


def is_held(path):
    """Whether the program of this file lives. The system drops the lock with it, and no number is used again."""
    with open(path, "a") as f:
        try:
            fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return False
        except BlockingIOError:
            return True


def until(true, seconds):
    last = time.monotonic() + seconds
    while not true() and time.monotonic() < last:
        time.sleep(0.05)
    return true()


def survivors_test(results):
    """No process of a part outlives the run, whatever ends it. What a fault here leaves ends in 90 s."""
    cases = (("a part's time is over", "hang", 15, None, 0, "0 2\n"),
             ("a part ends and leaves a child", "leave", 60, None, 0, "2 0\n"),
             ("SIGTERM ends the run", "hang", 60, signal.SIGTERM, 128 + signal.SIGTERM, ""),
             ("SIGINT ends the run", "hang", 60, signal.SIGINT, -signal.SIGINT, ""),
             ("SIGKILL ends the run", "hang", 60, signal.SIGKILL, -signal.SIGKILL, ""),
             ("SIGTERM ends the run and its parts start processes all the time", "storm", 60, signal.SIGTERM, 128 + signal.SIGTERM, ""),
             ("SIGKILL ends the run and its parts start processes all the time", "storm", 60, signal.SIGKILL, -signal.SIGKILL, ""))
    with tempfile.TemporaryDirectory(prefix="preview-gate-survivors-", ignore_cleanup_errors=True) as home:
        started = []
        try:
            for n, (_, kind, seconds, *_) in enumerate(cases):
                work = os.path.join(home, str(n))
                os.mkdir(work)
                with open(os.path.join(work, "hold.py"), "w", encoding="utf-8") as f:
                    f.write(HOLD)
                started.append((work, subprocess.Popen(
                    [sys.executable, "-I", "-B", "-c", RUN, os.path.dirname(os.path.abspath(__file__)), work, kind, str(seconds)],
                    stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, start_new_session=True)))
            for (work, parent), (name, kind, _, sign, code, says) in zip(started, cases):
                files = [os.path.join(work, end) for end in ("0", "0.child", "1", "1.child")]
                live = until(lambda f=files: all(os.path.exists(x) and is_held(x) for x in f), 14)
                for share in "01":
                    open(os.path.join(work, share + ".go"), "w").close()
                if sign:
                    parent.send_signal(sign)
                try:
                    said = parent.communicate(timeout=20)[0]
                except subprocess.TimeoutExpired:
                    said = "did not end in 20 s"
                until(lambda f=files: not any(os.path.exists(x) and is_held(x) for x in f), 10)
                left = [os.path.basename(x) for x in files if os.path.exists(x) and is_held(x)]
                results.append((f"no process of a part is left when {name}", live and not left
                                and (parent.returncode, said) == (code, says), (live, left, parent.returncode, said)))
        finally:
            for _, parent in started:
                if parent.poll() is None:
                    os.killpg(parent.pid, signal.SIGKILL)
                    parent.wait()
                parent.stdout.close()


def leader_test(results):
    """The leader of a part's group, and the end of that group."""
    rows, problems = run(lambda *_: [os.path.join(os.sep, "no", "such", "program")], [("g", 1)], 1, 60, 60)
    results.append(("a part that cannot start fails at once", rows == [] and len(problems) == 1 and
                    "ended with exit code 127: could not start: " in problems[0], problems))
    leader = subprocess.Popen([sys.executable, "-I", "-c", "input()"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              start_new_session=True)
    kill, asked = os.killpg, []
    try:
        os.killpg = lambda *to: (asked.append(to), kill(*to))
        end(leader)
        first = len(asked)
        end(leader)
    finally:
        os.killpg = kill
    results.append(("the group of a leader that was waited for is not killed again",
                    first == len(asked) > 0 and set(asked) == {(leader.pid, signal.SIGKILL)}, asked))
    left, sent = [None, None, PermissionError()], []

    def missed(*to):
        """Two signals after which a process is left, and one that finds none."""
        sent.append(to)
        if left and (error := left.pop(0)):
            raise error
    platform = sys.platform
    try:
        os.killpg, sys.platform = missed, "darwin"
        kill_group(12345)
    finally:
        os.killpg, sys.platform = kill, platform
    results.append(("a group is killed until no process of it is left", sent == [(12345, signal.SIGKILL)] * 3, sent))
    # In a group of its own, which a fault here kills: a caller that is not the leader's own group.
    caller = ("import subprocess, sys\nprint(subprocess.run(sys.argv[1:], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,"
              " stderr=subprocess.DEVNULL).returncode)")
    got = subprocess.run([sys.executable, "-I", "-c", caller, sys.executable, "-I", "-B", os.path.abspath(__file__), "--lead",
                          sys.executable, "-c", "pass"], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=60,
                         start_new_session=True)
    results.append(("--lead refuses to run in the group of its caller", (got.returncode, got.stdout) == (0, "1\n"),
                    (got.returncode, got.stdout)))


def gate_self_test(results):
    """What the self-test of the gate does with its parts, on parts that end at once."""
    path = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "preview-gate.py")
    spec = importlib.util.spec_from_file_location("preview_gate", path)
    gate = sys.modules["preview_gate"] = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(gate)
    every, ends = [(name, shares) for name, (shares, _) in gate.GROUPS.items()], []
    for problems in ([], ["part 2 of 2 of `g` did not end in 1 s"]):
        asked, out = [], io.StringIO()
        gate.parts.run = lambda _, groups, at_once, p=problems: asked.append((groups, at_once)) or ([("a", True, "")], p)
        with contextlib.redirect_stdout(out):
            ends.append((gate.main(["--self-test", "--self-test-jobs", "1"]), asked, out.getvalue()))
    results.append(("the gate runs every group, by as many parts at once as the option says",
                    ends[0][:2] == (0, [(every, 1)]) and "self-test: 1 of 1 passed\n" in ends[0][2], ends[0]))
    results.append(("a part that gives no result makes the gate's self-test a FAIL that names it",
                    ends[1][0] == 1 and "preview gate: FAIL (its self-test: problems with its parts: 1, the first: "
                    "part 2 of 2 of `g` did not end in 1 s)" in ends[1][2], ends[1]))
    text, modules = sources(path)
    lines = text.splitlines(keepends=True)
    without = {name: left_out("".join(line for line in lines if not line.startswith(f'    "{name}": (')), modules) for name in gate.GROUPS}
    more = left_out(text, dict(modules, new="def self_test(fixture):\n    pass\n"))
    gate.parts.run, gate.parts.left_out, out = lambda *_: ([("a", True, "")], []), lambda *_: more, io.StringIO()
    with contextlib.redirect_stdout(out):
        end = gate.main(["--self-test"])
    results.append(("a test that no group runs fails the self-test, for each group that is taken out and for a new module",
                    left_out(text, modules) == [] and all(without.values()) and "no group of `GROUPS` runs `stable.self_test`" in without["stable"]
                    and more == ["no group of `GROUPS` runs `new.self_test`"] and end == 1 and more[0] in out.getvalue(),
                    (left_out(text, modules), without, more, end, out.getvalue())))

    def group(results):
        for name in "ab":
            if not gate.parts.skips(results, name):
                results.append((name, name == "a", "why"))
    gate.GROUPS, ends = {"g": (2, group)}, []
    with tempfile.TemporaryDirectory(prefix="preview-gate-parts-") as work:
        for share, result in (("0", ()), ("1", ()), ("1", ("--self-test-result", os.path.join(work, "out")))):
            out, log = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(log):
                ends.append((gate.main(["--self-test-part", "g", share, "2", *result]), out.getvalue(), log.getvalue()))
        with open(os.path.join(work, "out"), encoding="utf-8") as f:
            ends.append(json.load(f)["found"])
    row, begins = "preview gate self-test: FAIL b: why\n", "starts: b\n"
    results.append(("one part alone prints its rows and exits 1 on a failure; with a result file the file tells it",
                    ends == [(0, "preview gate self-test: ok   a\n", "starts: a\n"), (1, row, begins), (0, row, begins), [[1, "b", [["b", False, "why"]]]]], ends))

    test = "the_preview_gate_passes_its_self_test"
    with open(os.path.join(os.path.dirname(os.path.dirname(path)), ".config", "nextest.toml"), "rb") as f:
        profile = tomllib.load(f)["profile"]["default"]
    own = [some for some in profile["overrides"] if test in some["filter"]]
    limit = profile["slow-timeout"]
    results.append(("nextest reserves a slot for each part that may run at once, and gives them their time",
                    [(some["threads-required"], "slow-timeout" in some) for some in own] == [(MOST, False)]
                    and int(limit["period"].removesuffix("s")) * limit["terminate-after"] > TOTAL > SECONDS, (own, limit)))


def self_test_main():
    results = []
    self_test(results)
    survivors_test(results)
    leader_test(results)
    gate_self_test(results)
    for name, ok, detail in results:
        print(f"parts self-test: {'ok  ' if ok else 'FAIL'} {name}" + ("" if ok else f": {detail}"))
    print(f"parts self-test: {sum(ok for _, ok, _ in results)} of {len(results)} passed")
    return 0 if all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    if sys.argv[1:2] == ["--lead"]:
        lead(sys.argv[2:])
    if sys.argv[1:] != ["--self-test"]:
        sys.exit("usage: parts.py --self-test")
    sys.exit(self_test_main())
