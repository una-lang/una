# The Una specification

The chapters of this directory are the normative definition of Una (RFC 2119 keywords). `docs/README.md` gives the reading order; `spec/13 §7` states the terms of each edition.

## Status of the specification

Each chapter opens with a `Status:` line. It says where the chapter was **introduced**: the release or the edition that first defined its rules, and the record that decided them. It does not say that the chapter is frozen at that release.

- A chapter is current for the release that serves it. The copy of this directory in a release is the specification of that release.
- Later additions are marked inline at the rule they add or change: by release line, as `(v0.2, ADR 0056.)`, or by edition, as `(Edition 0.4, ADR 0117 rule 10.)` in `spec/16`.
- `v0.2` names the development line of edition `0.2` (tags `v0.2.0-alpha.1` to `v0.2.0-alpha.3`), first released in `v0.3.0`.
- **Editions are cumulative** (`spec/13 §7`): an edition has every construct, keyword and rule of the edition before it, unless a rule says otherwise. A chapter introduced for one edition therefore governs that edition and every later one, unless its own **Editions** paragraph says otherwise.
- Editions `0.1` and `0.2` are stable: a later release does not change what they accept or reject, except to fix a soundness or security error.
- ADR 0140 (accepted) retires editions `0.1` and `0.2` from `main`: from the release that ships it, no release from `main` serves them, and their promise binds the releases that served them (ADR 0121, amendment of 2026-12-01).
- Editions `0.3`, `0.4` and `0.5` are previews.

### What "preview" means

A preview edition is governed by ADR 0121, which its amendment of 2026-11-06 extends to every preview edition. While an edition is a preview, a release may change it, but never silently:

- A form whose meaning changes gets a new form. The old form is then U7007, "this form of edition `0.N` changed in release X", with the new form as its repair (ADR 0121 rules 4, 5 and 19).
- Each release that changes a preview edition lists every change under the changelog heading "Edition `0.N` preview: changes that may need edits" (ADR 0121 rule 6).
- `una --version` names the editions that are previews, on its `preview:` line.
- A preview edition becomes stable by the stabilizing record of ADR 0121 rule 15. From then on it has the promise of a stable edition. ADR 0144 (accepted, with its amendment of 2026-12-17) is that record for editions `0.3`, `0.4` and `0.5`. Its rule 1, as item 2 of that amendment reads it: "Editions `0.3`, `0.4` and `0.5` become stable at the first release, R0.7.2 or later, whose gated commit is no earlier than 2027-02-26 and at which gates G1 to G9 of section B hold (tag by the Owner). An increment released earlier ships these editions as previews. If a gate does not hold, they become stable at the release that rule 13 names."

Chapter 32 is a draft: no part of it is normative until the phase that implements it lands (ADR 0127 rule 34).

### The chapters

| Chapter | Introduced in | Editions it governs |
|---|---|---|
| 01. Lexical structure | v0.1 | every edition; each edition has its own keyword table (§5) |
| 02. Grammar | v0.1 | every edition |
| 03. Types | v0.1 | every edition |
| 04. Functions and contracts | v0.1 | every edition |
| 05. Capabilities and effects | v0.1 | every edition |
| 06. Errors | v0.1 | every edition |
| 07. Information flow | v0.1 | every edition |
| 08. Requirements and tests | v0.1 | every edition |
| 09. Core IR | v0.1 | every edition |
| 10. Static semantics | v0.1 | every edition |
| 11. Dynamic semantics | v0.1 | every edition |
| 12. Verification | v0.1 | every edition |
| 13. Diagnostics, Agent ABI and project files | v0.1 | every edition; §7 states the terms of each edition |
| 14. Standard library | v0.1 | every edition; later modules and items are marked by edition |
| 15. Canonical form | v0.1 | every edition |
| 16. Native backend | v0.2 (ADR 0055) | every edition; the parts marked edition `0.4` apply from edition `0.4` |
| 17. Memory model | v0.2 (ADR 0056) | `0.2` and later |
| 18. Fixed-width integers | v0.2 (ADR 0057) | `0.2` and later |
| 19. Structured concurrency | v0.2 (ADR 0065) | `0.2` and later |
| 20. Constraints on generics | v0.2 (ADR 0066) | `0.2` and later |
| 21. Maps | v0.2 (ADR 0069) | `0.2` and later |
| 22. Text operations | v0.2 (ADR 0070) | `0.2` and later |
| 23. JSON | v0.2 (ADR 0073) | `0.2` and later |
| 24. HTTP | v0.2 (ADR 0074) | `0.2` and later |
| 25. Units of measure | edition `0.3`, a preview (ADR 0104) | `0.3` and later; the number types of edition `0.5` take a unit from `0.5` (§9) |
| 26. Long-running programs | edition `0.4`, a preview (ADR 0116) | `0.4` and later; the rule for quiet code (§6 rule 4) applies in every edition |
| 27. Tasks and time | edition `0.4`, a preview (ADR 0117) | `0.4` and later; §1 to §4, the runtime of tasks, add no construct to any edition |
| 28. Collections | edition `0.5`, a preview (ADR 0119; ADR 0139 moved it from edition `0.4`) | `0.5` |
| 29. Numerics | edition `0.3`, a preview (ADR 0114); §16 to §19 edition `0.5` (ADR 0120) | §1 to §15: `0.3` and later; §16 to §19: `0.5` |
| 30. Packages and dependencies | edition `0.4`, a preview (ADR 0122) | `0.4` and later; editions `0.1` to `0.3` keep `una.toml` (`spec/13 §7`) |
| 31. HTTP servers | edition `0.4`, a preview (ADR 0123) | `0.4` and later |
| 32. Quality | draft (ADR 0127) | not normative yet; when it is, Una Quality reads packages of every edition |

The **Editions** paragraph near the top of a chapter, where it has one, is the normative statement of the editions it governs; this table summarizes it.
