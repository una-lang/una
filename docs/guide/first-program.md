# Your first program

You grow the `wordfreq` package of [Getting started](getting-started.md) into a program that counts the words of a text, prints the counts as JSON, runs with only the authority you grant it, and builds into a native executable.

Every code block here is tested against this release, except that the outputs shown in `text` blocks are not compared with a run, and the finished program is `examples/wordfreq`.

## 1. A program that runs

Turn the package of Getting started into a program. Three files:

- **`ita.una`** gains a `run` section: where `una run` starts, and what the program may use.
- **`ita.lock`** stays as `una ita lock` wrote it: it pins the prover, and the package has no dependencies to pin.
- **`src/wordfreq.una`** gets the words of a line, and a `main` that prints how many there are.

`ita.una`
```una
ita wordfreq
  version 0.1.0
  edition 0.5

run
  entry wordfreq
  grants
    console
```
`ita.lock`
```una
-- Written by `una ita`; do not edit.
lock 1

solver
  encoding "una-smt-1"
  name "z3"
  version "5.1.0"
  logic "QF_UFLIA"
  steps 5000000
  seed 0
```
`src/wordfreq.una`
```una
module wordfreq

--- The words of a line: the parts between spaces, without the empty ones.
pub words(line: Text) -> List[Text]
=
  const space = " "
  line.split(on: space).filter(keep: fn(part) -> part.len > 0)

pub main() -> Unit
  uses @console: Console[print]
=
  const text = "the cat and the hat and the bat"
  @console.print("{words(text).len} words")
```

Three things to notice:

- **A function is an equation:** its header, then `=`, then its body. `const` names a value that does not change.
- **`split` and `filter` are prelude functions**, called with method syntax.
- **`main` says what it uses:** `@console`, with the operation `print`. A function that calls another performs its effects too, so the caller's `uses` must cover them. `una contract` prints a function's header, its `uses` included.

Check it and run it:

```sh
una check .   # copy examples/wordfreq
una run .
```

```text
8 words
```

`una check` runs every check, the proofs included, and prints nothing when all pass. The source must also be in canonical form; `una fmt .` rewrites it so.

## 2. Maps and JSON

Count the words with a `Map`, which keeps its keys in order, and write the counts as JSON. This is the whole program, with `initial` from Getting started back in:

`ita.una`
```una
ita wordfreq
  version 0.1.0
  edition 0.5

run
  entry wordfreq
  grants
    console
```
`ita.lock`
```una
-- Written by `una ita`; do not edit.
lock 1

solver
  encoding "una-smt-1"
  name "z3"
  version "5.1.0"
  logic "QF_UFLIA"
  steps 5000000
  seed 0
```
`src/wordfreq.una`
```una
module wordfreq

--- The words of a line: the parts between spaces, without the empty ones.
pub words(line: Text) -> List[Text]
=
  const space = " "
  line.split(on: space).filter(keep: fn(part) -> part.len > 0)

--- The first letter of a word.
pub initial(word: Text) -> Text
  requires word.len >= 1
  ensures result.len == 1
=
  word.slice(start: 0, end: 1)

--- How often each word occurs, in ascending order of the words.
pub counts(words: List[Text]) -> Map[Text, Int]
=
  var counts: Map[Text, Int] = empty_map()
  for word in words
    const seen = counts.get(key: word)
      if none use 0
    edit counts.set(key: word, value: seen + 1)
  counts

--- The counts as one JSON object.
pub report(counts: Map[Text, Int]) -> Text
=
  var fields: Map[Text, Json] = empty_map()
  for entry in counts.entries()
    edit fields.set(key: entry.key, value: Number(entry.value))
  Object(fields).to_json()

pub main() -> Unit
  uses @console: Console[print]
=
  const text = "the cat and the hat and the bat"
  @console.print(report(counts(words(text))))

test "a word's first letter"
  do initial("una")
  expect result == "u"

test "each word is counted"
  do counts(words("a b a"))
  expect result == empty_map().with(key: "a", value: 2).with(key: "b", value: 1)
```

- **Values, not references.** `var` declares a binding that the code may change. `edit counts.set(...)` gives `counts` a new map, which is updated in place when nothing else holds it.
- **Absence is a value.** `get` returns an `Option`: `if none use 0` handles a word not seen yet.
- **One effect per line.** Each line that can fail or act is handled on the lines below it, as `if none` here.

```sh
una test .   # copy examples/wordfreq
una run .
```

```text
{"and":2,"bat":1,"cat":1,"hat":1,"the":3}
```

## 3. Capabilities and grants

`main` uses `Console[print]` and nothing else, and `una run` gives it exactly what the `grants` of the `run` section list in `ita.una`.

- **Without `console` there, the program does not start:** U3012 names the capability that is missing.
- **A grant can also come from the command line:** `una run . --grant console`.

The host offers these capabilities, only to `main`, which passes them to the functions it calls:

| Capability | Since edition |
| --- | --- |
| `Console`, `Clock`, `Env`, `Files`, `Keys` | `0.1` |
| `Http` | `0.2` |
| `HttpServer`, for a program that serves HTTP | `0.4` |

Edition `0.4` offers them to the entry functions of a driven or served module too ([Serving HTTP](serving-http.md), [Driven programs](driven-programs.md)).

> [!NOTE]
> Information flow is checked too. Text that comes from the outside, as `Files.read` returns, is labeled `internal`, and printing it needs a declassification policy (§9 of [the guide for agents](una-for-agents.md)).

## 4. A native executable

`una build` checks the package, then compiles `main` into a native executable, with the grants of `ita.una` built in:

```sh
una build .   # copy examples/wordfreq
./target/una/wordfreq
```

```text
built target/una/wordfreq
{"and":2,"bat":1,"cat":1,"hat":1,"the":3}
```

The executable prints what `una run` prints, and traces the same events: the interpreter is the reference, and the test suite runs every example program in both.

> [!NOTE]
> On Linux (releases up to 0.5.6; Linux is not a shipped target from 0.5.7), `una build` links the executable through `cc`, against the system's C library: without `cc` it stops with "cannot run the system linker `cc`". The executable runs on the machine that built it and on systems with the same or a newer glibc, not on musl systems.

## 5. An editor

`una lsp` is a language server (LSP 3.17 over stdin and stdout) for any editor that speaks the protocol: it checks as you type, proves a file when it is opened or saved, formats on request, and never runs programs.

## 6. Editions

`wordfreq` is a package of edition `0.5`, the edition for new code. It is a preview: a later release may still change what it accepts, and its release notes then say what changed. Editions `0.1` and `0.2` are stable. Edition `0.4` added, and `0.5` keeps:

- programs that run until they are stopped;
- tasks and time limits;
- HTTP servers;
- dependencies on other packages through Itá, the package manager (in this release, path dependencies and registry packages read from a mirror directory), with the package described by `ita.una` and pinned by `ita.lock`.

Edition `0.5` adds collections, the numeric types after `F64`, module constants, and its binding words: `const` and `var`, where the earlier editions write `let` and `let edit`.

A package of edition `0.2`, with `una.toml` and `verification.lock`, moves to edition `0.5` in three steps:

1. Set `edition = "0.3"` in `una.toml` and run `una fix .`: it rewrites each `example` to `test`, the form of the later editions.
2. Run `una migrate .`. It writes `ita.una` and `ita.lock` of edition `0.4`, removes `una.toml` and `verification.lock`, and prints every diagnostic that the change of edition causes.
3. Change `edition 0.4` to `edition 0.5` in `ita.una` and run `una fix .` again: it rewrites each `let` to `const` and each `let edit` to `var`.

The pages on what edition `0.4` added are [Tasks and time](tasks-and-time.md), [Serving HTTP](serving-http.md), [Driven programs](driven-programs.md) and [the package manager](configure/ita/commands.md); [Known limits](known-limits.md) says what this release does not do yet.

## Where next

- **With an agent:** [Una, compact](una-compact.md) is the language in one page, and [the guide for agents](una-for-agents.md) is the full reference to edition `0.5`, with a map of the words of the earlier editions.
- **A construct:** [the syntax reference](syntax-reference.md) summarizes the syntax of edition `0.5`, and maps the words of the earlier editions to it.
- **A diagnostic:** `una explain <code>` explains any code, with examples.
- **The definition:** [the specification](../spec/) is normative.
