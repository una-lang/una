---
construct: trusted modules
editions: ["0.1", "0.2", "0.3", "0.4", "0.5"]
spec: ["spec/07 §6", "spec/07 §5", "spec/07 §1", "spec/02 §1", "spec/13 §6", "spec/13 §7"]
codes: [U4004, U7005]
---

# `trusted` modules

## What it does

A trusted module may hold declassification [policies](policy.md): declared releases of data to a lower [label](labels.md), the only code that lowers a label (marks data as less sensitive). A module is trusted only when two places agree: its header says `trusted module`, and the package's manifest lists it: in the `trusted` section of `ita.una` from edition `0.4` (see [`ita.una`](../../configure/ita/manifest.md)), and under [`[trusted] modules`](../../configure/trusted/modules.md) in `una.toml` before it. A dependency's module needs the root's grant too: a trust line of the root names it, and the root's lock records the consent (see [`trust`](../../configure/ita/trust.md)). The rest of its code is checked as usual. `una report` lists trusted modules and their line counts under `tcb` (the trusted computing base: the parts the guarantees rely on, which people review), so reviewers know exactly what to read.

The samples on this page are of edition `0.5`, each package marked by its `ita.una`.

Learn more: [Releasing data: policies and trusted modules](/learn/information-flow/releasing-data-policies-and-trusted-modules/).

`ita.una`

```una
ita shop
  version 0.1.0
  edition 0.5

labels
  Private

trusted
  shop.release
```

`src/shop/release.una`

```una
trusted module shop.release

pub policy length_band
  from confidential[Private] Text
  to public Nat
  via hundreds
  purpose "show how long a customer note is without showing it"
  owner support

hundreds(text: confidential[Private] Text) -> public Nat = text.len / 100
```

`src/shop/notes.una`

```una
module shop.notes

import shop.release (length_band)

pub note_size(note: confidential[Private] Text) -> Nat = length_band(note)
```

## Forms

In the grammar below, each rule gives a name, `=`, what the name stands for and `;`, quoted words are written as shown, NEWLINE, INDENT and DEDENT stand for a line break and for one more or one less level of indentation, `[ ]` marks an optional part, `{ }` a part that may repeat, `|` separates alternatives, `( )` groups them, and `(* *)` holds a comment.

```ebnf
module_header   = [ "trusted" ] "module" module_path NEWLINE ;
```

In `ita.una`, the `trusted` section lists module paths, one per line; in `una.toml`, `[trusted] modules` is an array of module paths. Each is a module of the package whose header says `trusted module`.

## Examples

The header alone does not make a module trusted:

`ita.una`

```una
ita shop
  version 0.1.0
  edition 0.5

labels
  Private
```

`src/shop/release.una`

```una
-- fails with U7005
trusted module shop.release

pub policy length_band
  from confidential[Private] Text
  to public Nat
  via hundreds
  purpose "show how long a customer note is without showing it"
  owner support

hundreds(text: confidential[Private] Text) -> public Nat = text.len / 100
```

Without both, a policy has no place to live:

`ita.una`

```una
ita shop
  version 0.1.0
  edition 0.5

labels
  Private
```

`src/shop/release.una`

```una
-- fails with U4004
module shop.release

pub policy length_band
  from confidential[Private] Text
  to public Nat
  via hundreds
  purpose "show how long a customer note is without showing it"
  owner support

hundreds(text: confidential[Private] Text) -> public Nat = text.len / 100
```

## Edge cases

Further rules:

- **Everything else is checked.** Only the `via` functions of policies skip label checks; every other declaration of a trusted module is checked normally, and every obligation of a `via` function is proven.
- **Reported.** `una report` lists each trusted module with its line count under `tcb`.

## Reading the trust report

Read the report fields separately:

- `proven` gives the number of proven obligations as `semantic`; `security` and `authority` are `"by typing"`. A proof shows that the program keeps its contracts, not that the contracts capture the whole requirement or that an external system behaves as declared.
- `assumptions` lists every capability the package declares, with its operations and their `ensures` clauses; those clauses are assumed of the implementation, not proven.
- `escapes.checked` lists every module that uses `checked`, with its count and its budget.
- `tcb` lists the trusted modules with their line counts, the host capabilities, the solver and the proof cache with its key. Line counts locate the code to review; they do not say whether a policy's purpose is appropriate.
- `out_of_model` lists the channels outside the information-flow guarantee, such as timing, termination and divergence, resource consumption, hard links, and external systems beyond their declared signatures.

A review of the report still compares each policy's purpose and owner with the requirement, and reads the assumptions and the excluded channels.

## Diagnostics

- [U4004](../../../../crates/una-explain/explain/U4004.md): a policy in a module that is not trusted.
- [U7005](../../../../crates/una-explain/explain/U7005.md): a module trusted in its header or in the package's manifest, but not in both.

## Edition

Trusted modules are the same in editions `0.1` and `0.2`. From edition `0.3`, a preview, the language adds boundaries (groups of modules whose authority `una.toml`, or from edition `0.4` `ita.una`, caps): a module inside a boundary is never trusted, and a call into a boundary that could reach a policy call is rejected. See [`[boundaries]`](../../configure/boundaries.md) and [A ceiling for a module: boundaries](/learn/authority/a-ceiling-for-a-module-boundaries/).

## Normative source

- `spec/07 §6`: trusted modules, and from edition `0.3`, boundary modules that are never trusted; `spec/07 §5`: policies.
- `spec/02 §1`: the module header.
- `spec/13 §6`: the build report, its `tcb` and the fields a review reads; `spec/13 §7`: `[trusted] modules`.
- `spec/07 §1`: the scope of information flow.
- Decision record: ADR 0093, for boundaries.
