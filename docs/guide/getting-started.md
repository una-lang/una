# Getting started with Una

In five minutes you install Una, write a function with a contract, watch `una check` find the input that breaks it, repair it, and see the proof pass.

Every code block here is tested against this release, except that the outputs shown in `text` blocks are not compared with a run.

> [!NOTE]
> Una runs on macOS on arm64. From 0.5.7, Linux is not a shipped target: on Linux on arm64 and x86-64, and on Windows through WSL 2, the last release is 0.5.6, installed with `UNA_VERSION=0.5.6`. [More about installing](#more-about-installing) lists the supported systems.

## 1. Install

Una runs on macOS on Apple silicon (arm64). On Linux on arm64 and x86-64 with glibc 2.28 or later, and on Windows through WSL 2, the last release is 0.5.6: Linux is not a shipped target from 0.5.7, and the installer there refuses a later version with "Linux is not a shipped target from v0.5.7; the last Linux release is v0.5.6: run the installer with UNA_VERSION=0.5.6". Install it as the user who will run it, not as root, and with no `sudo`.

Run the installer:

```sh
curl -fsSL https://raw.githubusercontent.com/una-lang/una/main/install.sh | sh
```

The installer downloads the current release, checks it against the digest that the release's validation record lists, and puts it in `~/.una`. It changes nothing outside `~/.una` and does not edit your shell's profile.

When it is done, it prints the version it installed and, if `~/.una/bin` is not on your `PATH` yet, the line to add. Add this line to your shell's profile, `~/.zshrc` for zsh (the default on macOS) or `~/.bashrc` for bash, and run it once in the current terminal:

```sh
export PATH="$HOME/.una/bin:$PATH"
```

Check that the install worked:

```sh
una --version
```

It prints the release, the editions it serves, the editions among them that are previews, and the version of Z3, the prover built into `una`. Release 0.5.5, for example, prints:

```text
una 0.5.5
editions: 0.1, 0.2, 0.3, 0.4, 0.5
preview: 0.3, 0.4, 0.5
z3: 5.1.0
```

If you see those lines, you have everything you need to check, test and run programs. If the shell answers `una: command not found`, the `PATH` line is not active in this terminal: run it, or open a new terminal. To update or remove Una later, see [Update and uninstall](#update-and-uninstall).

## 2. A contract, and a proof that fails

A contract says what a function needs and what it promises. Una proves it for every input, before the program runs.

Make a directory `wordfreq` and write two files in it: `ita.una` names the package and its edition, `0.5`, the edition for new code (a preview), and `src/wordfreq.una` holds the module. Then, in the `wordfreq` directory, run `una ita lock`. It writes the third file, `ita.lock`, which pins the prover's version and settings, so a check that passes on your machine passes on every other. Without it, `una check` stops with U7009 and asks for it. The three files:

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

- **A whole program:** [Your first program](first-program.md) grows `wordfreq` into a program that counts words, prints JSON, runs with only the authority you grant it and builds into a native executable.
- **A construct:** [the syntax reference](syntax-reference.md) lists the constructs of edition `0.2`, and some of what the later editions add.
- **A diagnostic:** `una explain <code>` explains any code, with examples.
- **What does not work yet:** [Known limits](known-limits.md).

## More about installing

### Supported systems

| System | Supported | What `una build` needs in addition |
| --- | --- | --- |
| macOS on arm64 (Apple silicon) | Yes | Nothing: `una` has its own linker |
| Linux on arm64 or x86-64, with glibc 2.28 or later and a 64-bit userland | Up to 0.5.6 only: run the installer with `UNA_VERSION=0.5.6` | A C compiler available as `cc`, such as gcc or clang, with the C library's development files (`sudo apt install build-essential` on Ubuntu and Debian) |
| Windows 10 (version 2004 or later) or Windows 11, through WSL 2 with Ubuntu 24.04 | Up to 0.5.6 only, with the Linux release ([below](#windows-through-wsl-2)) | The same as on Linux |

`una check`, `una test` and `una run` need no other program on any of them.

The Linux release is tested on Ubuntu 22.04, Debian 12 and AlmaLinux 8. Ubuntu 20.04, Debian 10 and 11, and RHEL 8 and later also have glibc 2.28 or later, but are not tested. `getconf GNU_LIBC_VERSION` prints the glibc version of a Linux system.

Not supported: macOS on Intel processors, Linux with musl (Alpine, for example), Linux with a glibc older than 2.28, a 32-bit userland on a 64-bit kernel, and Windows outside WSL 2 ([ADR 0143](../adr/0143-a-windows-target.md) plans a native Windows target). On these systems the installer stops with a message before it downloads anything.

**Earlier releases.** The installer installs release 0.4.0 or later. Linux has no release after 0.5.6, and Linux on x86-64 has releases from 0.5.3 to 0.5.6. On Linux on arm64, the releases 0.4.0 to 0.5.1 need glibc 2.39 or later (Ubuntu 24.04, for example). The installer refuses a release that has no archive for your system, or that would not start on it.

### What the installer does

1. It checks your system: the operating system, the processor and, on Linux, the C library and a 64-bit userland.
2. It reads the release's validation record, `docs/validation/<version>.md` in the [repository](https://github.com/una-lang/una/tree/main/docs/validation), and stops unless the record's verdict says the release passed its gates or was accepted.
3. It downloads the archive for your system from the [releases page](https://github.com/una-lang/una/releases) and compares its SHA-256 digest with the one the record lists. On a mismatch it stops and installs nothing. A macOS archive packed again after its release is accepted only when [`docs/validation/repacked.md`](../validation/repacked.md) pairs it with the listed digest.
4. It unpacks the archive in a temporary directory, which it deletes when it ends, and refuses an archive that holds a link or a file other than those a release ships.
5. It writes `~/.una/bin/una`, `~/.una/README.md`, `~/.una/LICENSE` and the guides under `~/.una/docs/guide/`, and records each file and directory it made in `~/.una/.una-install`.
6. It runs `una --version`, prints the `PATH` line when `~/.una/bin` is not on your `PATH`, and on Linux reminds you that `una build` needs `cc`.

It needs `curl` or `wget`, `tar`, `shasum` or `sha256sum`, and `id`, and on Linux `getconf`. It installs no separate Z3: the prover is built into `una`, which never looks for a `z3` on `PATH`. The [README](https://github.com/una-lang/una#install) says more about the installer and the release archives.

### Update and uninstall

**To update,** run the installer again:

```sh
curl -fsSL https://raw.githubusercontent.com/una-lang/una/main/install.sh | sh
```

It replaces the release in `~/.una` with the current one and prints the new version. It removes the files of the earlier release that the new one does not hold, and names them. `una --version` then shows the new release.

**To install a given release,** set `UNA_VERSION` to it, 0.4.0 or later:

```sh
curl -fsSL https://raw.githubusercontent.com/una-lang/una/main/install.sh | UNA_VERSION=0.5.4 sh
```

**To install somewhere other than `~/.una`,** set `UNA_HOME`, then put `$UNA_HOME/bin` on your `PATH`. Set the same `UNA_HOME` to update or uninstall that installation.

**To uninstall,** run:

```sh
curl -fsSL https://raw.githubusercontent.com/una-lang/una/main/install.sh | sh -s -- --uninstall
```

- It removes the files that `~/.una/.una-install` lists, and the directories it created once they are empty. Without that record it removes nothing.
- It also removes `~/.una/proof-cache.key`, the key of the proof cache that `una` makes on first use, and then `~/.una` when nothing else is in it.
- It removes no other file, and names what it kept. A key file that `UNA_PROOF_KEY` names is yours, and is kept.
- Remove the `PATH` line from your shell's profile yourself: the installer never edited it.

### Which edition to write

`una` serves every edition its `--version` lists. Write new code in edition `0.5`: the rest of this guide uses it. Editions `0.1` and `0.2` are stable. Editions `0.3`, `0.4`, `0.5` and `0.6` are previews: a later release may change what they accept, and its changelog lists each such change. Edition `0.6` is in development and open to try; `0.5` is the more stable of the two. Una plans to retire editions `0.3` and `0.4`, so start new packages in `0.5`.

### Windows: through WSL 2

Una has no native Windows release yet. On Windows, run it in WSL 2, the Windows Subsystem for Linux, with Ubuntu 24.04. Since Linux is not a shipped target from 0.5.7, this route ends at 0.5.6: run the installer with `UNA_VERSION=0.5.6` until a Linux target returns. WSL 2 runs a real Linux kernel, so the Linux release runs there unchanged.

1. In PowerShell, install WSL with Ubuntu 24.04, then restart if asked:

   ```powershell
   wsl --install -d Ubuntu-24.04
   ```

2. Check that Ubuntu runs under WSL 2, not WSL 1: `wsl -l -v` lists it with `VERSION` 2. If it shows 1, run `wsl --set-version Ubuntu-24.04 2`. Under WSL 1, `una check` stops with U5003, because WSL 1 has no Linux kernel to confine the prover.
3. Open the Ubuntu shell and follow [Install](#1-install) from the start. The installer picks the archive for the machine's processor, x86-64 or arm64.
4. For `una build`, install a C compiler: `sudo apt install build-essential`.
5. Keep your packages under your Linux home directory (`~/`), not under `/mnt/c`. Files on the Windows drives are slow to read from Linux, and their permissions are emulated so that every user appears able to write them, which Una treats as a directory it cannot trust ([spec/30 §1](../spec/30-packages.md)).

What is tested: the Linux archives, on Linux machines ([release gates](../release-gates.md)). The release gates do not run a WSL 2 test yet; ADR 0143 plans one.

### An archive downloaded by hand on macOS

The installer is the supported way to install. The `una` in the macOS archive of the releases page is signed ad hoc and is not notarized. A browser marks what it downloads with the `com.apple.quarantine` attribute, and the files unpacked from the archive carry it. macOS does not run that `una`: started from a terminal, it is killed (exit code 137) and prints nothing. Either use the installer, whose download carries no such attribute, or first compare the archive's SHA-256 digest with the one in the release's validation record, as the installer does, and then remove the attribute from the unpacked `una` with `xattr -d com.apple.quarantine una`.

### Run `una` as an ordinary user

The prover refuses to run as root, so `una check` as root stops with U5003. Run `una` as an ordinary user, in a container too (`docker run --user 1000:1000 ...`).

### Installing as root

For a shared installation, root may install Una, but only into a `UNA_HOME` that no other user can change, so that no other user can redirect root's writes. Otherwise the installer refuses before it downloads anything. As root it never runs the installed `una`; run `una --version` as an ordinary user to check the install.

The rules, in full:

- `UNA_HOME`, the directories the installer writes in and the files there are not symbolic links, and they are owned by root and writable by no one else.
- So is every directory above them, except that a directory above an existing, root-owned one may be writable by others when it is sticky, as `/tmp` is. So `UNA_HOME=/tmp/una` is refused unless `/tmp/una` already exists and is root's.
- The same holds for `TMPDIR` (default `/tmp`), where the archive is checked and unpacked, which may itself be sticky. Uninstall makes no temporary directory and does not check it.
- Only owners and mode bits are read: write access granted by an ACL (on macOS, a `+` after the mode in `ls -l`) is not seen.

For every user, root or not:

- Each file is written as a new one: an existing name is removed first, so the installer never writes into a file that is a hard link to another one.
- What is at a name the installer writes must be something it may replace. Where a file goes, that is a regular file or a symbolic link that names no directory; where a directory goes, a directory, which an ordinary user must be able to write in. A regular file or a link there is replaced, whoever made it. A directory or a special file is never removed to make room: the installer refuses before it writes anything, so it never stops halfway.

### If `--version` is an unexpected argument

A release older than 0.3 has no `--version` flag, and answers with an error:

```text
error: unexpected argument '--version' found
```

If you see that error after installing, the shell found an older `una` first. `which -a una` lists every `una` on your `PATH`, in the order the shell tries them. Remove the old one, or put `$HOME/.una/bin` before its directory.
