# Your first program

You grow the `wordfreq` package of [Getting started](getting-started.md) into a program that counts the words of a text, prints the counts as JSON, runs with only the authority you grant it, and builds into a native executable.

Every code block here is tested against this release, except that the outputs shown in `text` blocks are not compared with a run, and the finished program is `examples/wordfreq`.

## 1. A program that runs

Turn the package of Getting started into a program. Three files:

- **`una.toml`** gains a `[run]` section: where `una run` starts, and what the program may use.
- **`verification.lock`** fixes the prover's version and settings, so a check that passes on your machine passes on every other. Copy it as it is.
- **`src/wordfreq.una`** gets the words of a line, and a `main` that prints how many there are.

`una.toml`
```toml
[package]
name = "wordfreq"
version = "0.1.0"
edition = "0.2"

[run]
entry = "wordfreq"
grants = ["console"]
```

`verification.lock`
```toml
encoding_version = "una-smt-1"
solver           = "z3"
solver_version   = "5.1.0"
logic            = "QF_UFLIA"
step_budget      = 5000000
random_seed      = 0
```

`src/wordfreq.una`
```una
module wordfreq

--- The words of a line: the parts between spaces, without the empty ones.
pub words(line: Text) -> List[Text]
=
  let space = " "
  line.split(on: space).filter(keep: fn(part) -> part.len > 0)

pub main() -> Unit
  uses @console: Console[print]
=
  let text = "the cat and the hat and the bat"
  @console.print("{words(text).len} words")
```

Three things to notice:

- **A function is an equation:** its header, then `=`, then its body.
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

`una.toml`
```toml
[package]
name = "wordfreq"
version = "0.1.0"
edition = "0.2"

[run]
entry = "wordfreq"
grants = ["console"]
```

`src/wordfreq.una`
```una
module wordfreq

--- The words of a line: the parts between spaces, without the empty ones.
pub words(line: Text) -> List[Text]
=
  let space = " "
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
  let edit counts: Map[Text, Int] = empty_map()
  for word in words
    let seen = counts.get(key: word)
      if none use 0
    edit counts.set(key: word, value: seen + 1)
  counts

--- The counts as one JSON object.
pub report(counts: Map[Text, Int]) -> Text
=
  let edit fields: Map[Text, Json] = empty_map()
  for entry in counts.entries()
    edit fields.set(key: entry.key, value: Number(entry.value))
  Object(fields).to_json()

pub main() -> Unit
  uses @console: Console[print]
=
  let text = "the cat and the hat and the bat"
  @console.print(report(counts(words(text))))

example "a word's first letter"
  do initial("una")
  expect result == "u"

example "each word is counted"
  do counts(words("a b a"))
  expect result == empty_map().with(key: "a", value: 2).with(key: "b", value: 1)
```

- **Values, not references.** `let edit` declares a binding that the code may change. `edit counts.set(...)` gives `counts` a new map, which is updated in place when nothing else holds it.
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

`main` uses `Console[print]` and nothing else, and `una run` gives it exactly what `[run] grants` lists in `una.toml`.

- **Without `"console"` there, the program does not start:** U3012 names the capability that is missing.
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

`una build` checks the package, then compiles `main` into a native executable, with the grants of `una.toml` built in:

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
> On Linux, `una build` links the executable through `cc`, against the system's C library: without `cc` it stops with "cannot run the system linker `cc`". The executable runs on the machine that built it and on systems with the same or a newer glibc, not on musl systems.

## 5. An editor

`una lsp` is a language server (LSP 3.17 over stdin and stdout) for any editor that speaks the protocol: it checks as you type, proves a file when it is opened or saved, formats on request, and never runs programs.

## 6. Edition 0.4

`wordfreq` is a package of edition `0.2`, a stable edition. Edition `0.4` is a preview: a later release may still change what it accepts. It adds:

- programs that run until they are stopped;
- tasks and time limits;
- HTTP servers;
- dependencies on other packages through Itá, the package manager (in this release, path dependencies and registry packages read from a mirror directory).

A package of edition `0.4` is described by `ita.una` and pinned by `ita.lock`, not by `una.toml` and `verification.lock`: `una.toml` naming `edition = "0.4"` is U7002, and `una migrate` is the repair.

To move a copy of `wordfreq` to edition `0.4`:

1. Its tests are written `example`, the form of editions `0.1` and `0.2`. From edition `0.3` on they are written `test`, and `una fix` rewrites them in a package of edition `0.3` only. So first set `edition = "0.3"` in `una.toml`, then run `una fix .`, which rewrites both tests.
2. Run `una migrate .`. It writes `ita.una` and `ita.lock`, removes `una.toml` and `verification.lock`, and prints every diagnostic that the change of edition causes, none here.
3. `una check .`, `una test .` and `una run .` then work as before, in edition `0.4`.

The `ita.una` it writes:

```text
ita wordfreq
  version 0.1.0
  edition 0.4

run
  entry wordfreq
  grants
    console
```

The pages on edition `0.4` are [Tasks and time](tasks-and-time.md), [Serving HTTP](serving-http.md), [Driven programs](driven-programs.md) and [the package manager](configure/ita/commands.md); [Known limits](known-limits.md) says what this release does not do yet.

## Where next

- **With an agent:** [Una, compact](una-compact.md) is the language in one page, and [the guide for agents](una-for-agents.md) is the full reference to edition `0.2`, with notes where editions `0.3` and `0.4` differ.
- **A construct:** [the syntax reference](syntax-reference.md) lists the constructs of edition `0.2`, and some of what editions `0.3` and `0.4` add.
- **A diagnostic:** `una explain <code>` explains any code, with examples.
- **The definition:** [the specification](https://github.com/una-lang/una/tree/main/docs/spec) is normative.
