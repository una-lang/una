# Getting started with Una

In five minutes you install Una, write a function with a contract, watch `una check` find the input that breaks it, repair it, and see the proof pass.

Every code block here is tested against this release, except that the outputs shown in `text` blocks are not compared with a run.

> [!NOTE]
> Una runs on macOS on arm64, on Linux on arm64 and x86-64, and on Windows through WSL 2. [More about installing](#more-about-installing) lists the supported systems.

## 1. Install

Run the installer:

```sh
curl -fsSL https://raw.githubusercontent.com/una-lang/una/main/install.sh | sh
```

It puts the release in `~/.una` and changes nothing else. Put `~/.una/bin` on your `PATH`, and add the same line to `~/.zshrc` or `~/.bashrc` to keep it for new shells:

```sh
export PATH="$HOME/.una/bin:$PATH"
```

Check that it works:

```sh
una --version
```

It prints the release, the editions it serves and the version of the prover built into it. That is everything you need to check, test and run programs.

## 2. A contract, and a proof that fails

A contract says what a function needs and what it promises. Una proves it for every input, before the program runs.

Make a directory `wordfreq` and write two files in it: `ita.una` names the package and its edition, `0.5`, the newest (a preview), and `src/wordfreq.una` holds the module. Then, in the `wordfreq` directory, run `una ita lock`. It writes the third file, `ita.lock`, which pins the prover's version and settings, so a check that passes on your machine passes on every other. Without it, `una check` stops with U7009 and asks for it. The three files:

`ita.una`
```una
ita wordfreq
  version 0.1.0
  edition 0.5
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
-- fails with U5001
module wordfreq

--- The first letter of a word.
pub initial(word: Text) -> Text
  ensures result.len == 1
=
  word.slice(start: 0, end: 1)
```

The first line of the module is only a comment. The line `ensures result.len == 1` is the promise: the result is one character long. In the `wordfreq` directory, run `una check .`:

```text
[U5001] Error: precondition `0 <= 0 and 0 <= 1 and 1 <= word.len` of this call is refuted
   ╭─[ src/wordfreq.una:8:3 ]
   │
 8 │   word.slice(start: 0, end: 1)
   │   ──────────────┬─────────────
   │                 ╰─────────────── precondition `0 <= 0 and 0 <= 1 and 1 <= word.len` of this call is refuted
   │
   │ Note 2: counterexample: word = Text#0, word.len = 0
```

The output is shortened here: it also ranks repairs to try. Una found the input that breaks the function: an empty word, `word.len = 0`. The call of `slice` requires its positions to lie in the text, and an empty word has no first letter.

## 3. The repair, and the proof

Say what `initial` needs, with `requires`, and add a `test`. Only `src/wordfreq.una` changes; `ita.una` and `ita.lock` stay as they are:

`ita.una`
```una
ita wordfreq
  version 0.1.0
  edition 0.5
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

--- The first letter of a word.
pub initial(word: Text) -> Text
  requires word.len >= 1
  ensures result.len == 1
=
  word.slice(start: 0, end: 1)

test "a word's first letter"
  do initial("una")
  expect result == "u"
```

Run `una check .` again. It prints nothing: the contract is proven for every word of one letter or more.

- **Every caller now has to prove the `requires`**, and the body may assume it.
- **The `test` is executable evidence.** `una test .` runs it, and `una check` proves that `"una"` meets the `requires`.
- **`una explain U5001`** explains a diagnostic code, with a failing example and its fix.

## 4. Hand it to your agent

An agent runs the same loop: `una fmt .`, `una fix .`, then `una --json check .`, which prints each diagnostic as a JSON document with its code, its counterexample and the repairs to try. Give it [Una, compact](una-compact.md), the language in one page sized for its context, and [the guide for agents](una-for-agents.md) for the rest.

## Where next

- **A whole program:** [Your first program](https://github.com/una-lang/una/blob/main/docs/guide/first-program.md) grows `wordfreq` into a program that counts words, prints JSON, runs with only the authority you grant it and builds into a native executable.
- **A construct:** [the syntax reference](syntax-reference.md) lists the constructs of edition `0.2`, and some of what the later editions add.
- **A diagnostic:** `una explain <code>` explains any code, with examples.
- **What does not work yet:** [Known limits](https://github.com/una-lang/una/blob/main/docs/guide/known-limits.md).

## More about installing

### Supported systems

| System | Supported | What `una build` needs |
| --- | --- | --- |
| macOS on arm64 | Yes | Nothing: it links with the linker built into `una` |
| Linux on arm64, glibc 2.28 or later, from 0.5.2 (tested on Ubuntu 22.04, Debian 12 and AlmaLinux 8; Ubuntu 20.04, Debian 10 and 11 and RHEL 8 and later by the glibc symbol versions `una` needs) | Yes | A C compiler available as `cc`, such as gcc or clang with the C library's development files |
| Linux on arm64 with 0.4.0 to 0.5.1 | Yes, with glibc 2.39 or later (Ubuntu 24.04, for example) | The same |
| Linux with an older glibc (before 2.28) | No | |
| Linux with musl, such as Alpine | No | |
| Linux on x86-64, glibc 2.28 or later, from 0.5.3 (#2106) | Yes | The same as on arm64 |
| Linux on x86-64 with 0.4.0 to 0.5.2 | No | |
| Windows, natively | No (ADR 0143 plans a target) | |
| Windows through WSL 2 with Ubuntu 24.04 | Yes, with the Linux archive of the machine's architecture ([below](#windows-through-wsl-2)) | The same as on Linux |

`una check`, `una test` and `una run` need no other program. On Linux, `una` is a dynamic executable against the system's glibc, with the C++ runtime of the solver linked into it. The installer refuses an unsupported Linux before any download, a 32-bit userland on a 64-bit kernel included.

### Windows: through WSL 2

Una has no native Windows release yet; ADR 0143 plans one. On Windows, run Una in WSL 2, the Windows Subsystem for Linux, with Ubuntu 24.04. WSL 2 runs a real Linux kernel, so the Linux archive runs there unchanged, with the solver confined as on any Linux machine.

1. In PowerShell, install WSL with Ubuntu 24.04 (Windows 10 version 2004 or later, or Windows 11), then restart if asked:

   ```powershell
   wsl --install -d Ubuntu-24.04
   ```

2. Check that the distribution runs under WSL 2, not WSL 1: `wsl -l -v` lists it with `VERSION` 2. If it says 1, run `wsl --set-version Ubuntu-24.04 2`. WSL 1 runs no Linux kernel and does not provide the system call filter that confines the solver, so `una check` fails there with U5003 rather than run the solver unconfined.
3. Open the Ubuntu shell and follow [Install](#1-install) from the start: the installer picks the archive for the machine's architecture, x86-64 or arm64.
4. For `una build`, install a C compiler as on any Linux: `sudo apt install build-essential`.
5. Keep your packages in the Linux file system, under your home directory (`~/`), not under `/mnt/c`. The Windows drives are mounted with emulated permissions, where files and directories usually show as writable by every user; Una treats such a directory as one another user could change, so the search for a loose file's edition stops there ([spec/30 §1](../spec/30-packages.md)). Files there are also much slower to read from Linux.

What is tested: the Linux archives, on Linux machines (natively on arm64 and on a hosted x86-64 runner, [release gates](../release-gates.md)). The release gates do not yet run a WSL 2 leg; WSL 2 runs the same Linux kernel interfaces, and ADR 0143 plans a smoke test of this path.

### What the installer does

- It installs only an archive whose digest the release's validation record lists, or that `docs/validation/repacked.md` pairs with that listed digest (an archive packed again after its release).
- It changes nothing outside `~/.una`.
- To update, run it again: it replaces the release in `~/.una` with the current one, and prints the new version when it is done. It removes the files of the earlier installation that the new one does not hold, such as the `z3` and `lib/libuna_rt.a` of a release before 0.4.0, and names them.
- To uninstall, run `curl -fsSL https://raw.githubusercontent.com/una-lang/una/main/install.sh | sh -s -- --uninstall`. It removes the files the installer recorded and the key of the proof cache that `una` makes at run time, `~/.una/proof-cache.key`, and then `~/.una` when nothing else is in it. It removes no other file: what is left is named in its message, and a key file that `UNA_PROOF_KEY` names is kept.
- The README says more about the installer and the release archives.

### An archive downloaded by hand on macOS

The installer is the supported way to install. The `una` in the macOS archive of the releases page is ad hoc signed and is not notarized. A browser marks what it downloads with the `com.apple.quarantine` attribute, and the files unpacked from the archive carry it. macOS does not run that `una`: started from a terminal, the process is killed (exit code 137) and `una` prints nothing. Either use the installer, whose download carries no such attribute, or remove the attribute from the unpacked file with `xattr -d com.apple.quarantine <file>`, where `<file>` is the unpacked `una`. Compare the archive's SHA-256 digest with the one in the release's validation record first, as the installer does.

### Run `una` as an ordinary user

The solver refuses to run as root, so `una check` as root fails with U5003. Run `una` as an ordinary user, in a container too (`docker run --user 1000:1000 ...`).

### Installing as root

As root, the installer installs only into a `UNA_HOME` that only root can change:

- `UNA_HOME`, the directories it writes in and the files there are not symbolic links, and they are owned by root and writable by no one else.
- So is every directory above them, except that a directory above an existing, root-owned one may be writable by others when it is sticky, as `/tmp` is. So `UNA_HOME=/tmp/una` is refused unless `/tmp/una` already exists and is root's.
- The same holds for `TMPDIR` (default `/tmp`), where the archive is checked and unpacked, which may itself be sticky. Uninstall makes no work directory and does not check it.
- Each file is written as a new one: an existing name is removed first, so the installer never writes into a file that is a hard link to another one.
- For every user, not only root, what is at a name the installer writes must be something it may replace: where a file goes, a regular file, or for an ordinary user a symbolic link that names no directory; where a directory goes, a directory, which as an ordinary user you must be able to write in. A regular file or a link there is replaced, whoever made it. A directory or a special file is never removed to make room: it is refused, and so is a directory you cannot write in, before anything is written, so the installation does not stop halfway on either.
- Otherwise it refuses before any download, and as root it never runs the installed `una`.
- Only owners and mode bits are read: write access granted by an ACL (on macOS, a `+` after the mode in `ls -l`) is not seen.

### What `una --version` prints

It prints `una` and the release, the editions it serves, such as `editions: 0.1, 0.2, 0.3, 0.4, 0.5`, the editions among them that are previews, such as `preview: 0.3, 0.4, 0.5`, and the version of Z3, the solver built into it. A release with no preview edition prints no `preview:` line.

### If `--version` is an unexpected argument

A release older than 0.3 has no `--version` flag, and answers with an error:

```text
error: unexpected argument '--version' found
```

If you see that error after installing, the shell found an older `una` first. `which -a una` lists every `una` on your `PATH`, in the order the shell tries them. Remove the old one, or put `$HOME/.una/bin` before its directory.
