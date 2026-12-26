//! Editions are cumulative (`spec/13 §7`): every edition `0.3` package of the conformance suite,
//! migrated to edition `0.4`, reports the same `una --json check` output and exit status, but
//! for the rules that target edition `0.4`. The test compares each edition `main` serves with the
//! one before it, from `0.3` against `0.4` (ADR 0121 rule 11, as ADR 0140 rule 20 amends it); the
//! comparison of edition `0.2` with `0.3`, and its list of expected differences, were retired with
//! edition `0.2` and are kept in the history of this file.
//!
//! The rules that target edition `0.4` list what they may break, such as the words that ADR 0116
//! rule 0 reserves; each such package is in `EXPECTED_DIFFERENCES_0_4`. Every edition `0.4` package, checked as
//! edition `0.5`, does the same, but for the rules of ADRs 0119 and 0120, which ADR 0139 rule 6
//! moves from edition `0.4` to edition `0.5`: the functions named like a built-in method of a
//! collection, or `update` on a `Map` (ADR 0119 rules 0 and 18), and the built-in names of the
//! numeric foundation. Each is in `EXPECTED_DIFFERENCES_0_5`, the edition test of ADR 0119 rule
//! 0 as its amendment of 2026-11-06 makes it. Each `0.3` package is moved to edition `0.4` by `una migrate` before the comparison, as the
//! note of ADR 0122 Question 8.1 on ADR 0121 rule 11 says, since edition `0.4` is written in
//! `ita.una`; what the migration alone changes, the manifest's own diagnostics, is not compared.
//!
//! Every edition `0.5` package, checked as edition `0.6`, gives a byte-identical result, but for
//! the packages of `EXPECTED_DIFFERENCES_0_6`: the rules that target edition `0.6` (#2919, #3462,
//! #3434, #3438, #3051). The package's `ita.lock` moves too, to the encoding of its edition
//! (`spec/12 §9`), as `una ita lock` writes it.
//!
//! The module `clashes` derives the clashes of the pairs `0.3` to `0.4` and `0.4` to `0.5` from
//! the compiler's own tables, so that a clash that a record forgot fails (#2901).
//!
//! Each difference of those two pairs has a kind, `New`, `Stricter` or `Looser` (rule 11), and a
//! `Stricter` one cites its clash in the edition ledger. `NEW_PACKAGES` adds a `New` package for
//! each construct that no package of the conformance suite writes in the edition before. The
//! coverage check fails for a ledger entry with no `New` package, and for a clash with neither a
//! `Stricter` package nor a generated program (#2902).

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

#[path = "common/pinned_una.rs"]
mod pinned_una;

#[path = "editions/clashes.rs"]
mod clashes;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use clashes::{Pair, TO_0_4, TO_0_5};
use serde_json::Value;
use una_project::Edition;
use una_project::ledger::{Construct, Entry};

/// The kind of a difference between two editions (ADR 0121 rule 11).
enum Change {
    /// The package writes these constructs of the later edition: the earlier one refuses it, and
    /// the later one reads it, with a result of its own.
    New(&'static [Construct]),
    /// The later edition refuses what the earlier one accepts.
    Stricter(Cause),
    /// The later edition accepts what the earlier one refuses, or refuses it at a later point or
    /// with another message. The text is the rule, or the ledger id of its clash.
    Looser(&'static str),
}

/// What a `Stricter` difference cites.
enum Cause {
    /// The ledger ids of its clashes, as rule 11 asks.
    Ledger(&'static [&'static str]),
    /// The rule that makes the later edition stricter, for a rule that no construct of the
    /// ledger carries, as an entry of `EXPECTED_DIFFERENCES_0_6` cites its decision.
    Record(&'static str),
}

/// A package whose output in an edition differs by design from its output in the edition before:
/// the kind of the difference, the diagnostics the later edition adds and those it removes, a
/// code and `file:line:col` each.
struct Difference {
    /// The package, relative to `tests/conformance`.
    case: &'static str,
    /// The kind of the difference.
    change: Change,
    /// The diagnostics the later edition reports and the earlier one does not.
    added: &'static [(&'static str, &'static str)],
    /// The diagnostics the earlier edition reports and the later one does not.
    removed: &'static [(&'static str, &'static str)],
}

/// The edition `0.3` packages whose output in edition `0.4` differs by design. The rules of ADRs
/// 0119 and 0120 are no longer among them: ADR 0139 rule 6 moves them to edition `0.5`, so their
/// packages are in `EXPECTED_DIFFERENCES_0_5`.
const EXPECTED_DIFFERENCES_0_4: &[Difference] = &[
    // ADR 0116 rule 0: `within` is a reserved word, so the function of that name is U0103 at
    // its declaration, and the module that no longer parses reports no U4002 in its body (a case
    // of edition 0.2 moved to 0.3, ADR 0140 rule 20; its edition 0.1 twin was deleted, rule 18).
    Difference {
        case: "security/s17_checked_reads_secret",
        change: Change::Stricter(Cause::Ledger(&["0116-within-name"])),
        added: &[("U0103", "src/main.una:17:5")],
        removed: &[("U4002", "src/main.una:20:3")],
    },
    // ADR 0073 J5, the same rule as `security/json_labels_0_3` below, in a case of edition 0.2
    // moved to 0.3 (ADR 0140 rule 20).
    Difference {
        case: "security/json_labels",
        change: Change::Looser("ADR 0073 J5, amendment of 2026-11-09 (#917)"),
        added: &[("U4001", "src/json_labels.una:25:43")],
        removed: &[("U4001", "src/json_labels.una:25:47")],
    },
    // ADR 0073 J5, accepted amendment of 2026-11-09 (#917): a `Json` constructor accepts a
    // labeled argument from edition 0.4 and labels its result, so the U4001 at the argument
    // moves to where the `secret Json` meets the declared `Json` result.
    Difference {
        case: "security/json_labels_0_3",
        change: Change::Looser("ADR 0073 J5, amendment of 2026-11-09 (#917)"),
        added: &[("U4001", "src/json_labels_0_3.una:25:43")],
        removed: &[("U4001", "src/json_labels_0_3.una:25:47")],
    },
    // ADR 0116 amendment of 2026-11-09 (#898, C1, C6): a reading of `Clock.now` carries its
    // timing label from edition 0.4, so the handler's `op count`, which returns one as the plain
    // `Int` its operation declares, is U4001 there (moved from a loose file, ADR 0140 rule 20).
    Difference {
        case: "authority/host_in_given_arg",
        change: Change::Stricter(Cause::Record(
            "ADR 0116, amendment of 2026-11-09 (#898, C1, C6)",
        )),
        added: &[("U4001", "src/host_in_given_arg.una:16:16")],
        removed: &[],
    },
    // ADR 0116 amendment of 2026-11-09 (#898, C1, C6): a reading of `Clock.now` carries its
    // timing label from edition 0.4, so the elapsed time of work on a `secret` prints no more.
    Difference {
        case: "security/clock_reading_edition_0_3",
        change: Change::Stricter(Cause::Record(
            "ADR 0116, amendment of 2026-11-09 (#898, C1, C6)",
        )),
        added: &[("U4003", "src/leak.una:15:18")],
        removed: &[],
    },
    // `spec/07 §7` rule 8: from edition 0.4 a value of another type that a `when` on a value of a
    // type parameter `T` gives has the label `T*`, where it had `T`. What it decides carries that
    // label to the caller, and to an update of a binding of type `T` under it.
    Difference {
        case: "security/when_type_parameter_choice_0_3",
        change: Change::Stricter(Cause::Record("`spec/07 §7` rule 8")),
        added: &[
            ("U4001", "src/rules.una:23:9"),
            ("U4001", "src/rules.una:26:31"),
        ],
        removed: &[],
    },
    // The same rule: a computation that starts from such a value is accepted from edition 0.4.
    Difference {
        case: "security/when_type_parameter_computed_0_3",
        change: Change::Looser("`spec/07 §7` rule 8"),
        added: &[],
        removed: &[
            ("U4001", "src/rules.una:13:37"),
            ("U4001", "src/rules.una:13:40"),
            ("U4001", "src/rules.una:19:9"),
            ("U4001", "src/rules.una:27:12"),
        ],
    },
    // ADR 0123 rule 0 (`spec/31 §1`): `std.host` exports `HttpServer` from edition 0.4.
    Difference {
        case: "names/host_server_import_0_3",
        change: Change::New(&[Construct::HttpServer]),
        added: &[],
        removed: &[("U1001", "src/m.una:6:18")],
    },
    // ADR 0116 rule 12: `HttpError.Interrupted` is a variant from edition 0.4, and so is
    // `RateLimited` (ADR 0117 rule 8), which the `when` then lacks.
    Difference {
        case: "names/http_interrupted_0_3",
        change: Change::New(&[Construct::ForEver]),
        added: &[("U2007", "src/poll.una:9:3")],
        removed: &[("U1001", "src/poll.una:18:8")],
    },
    // ADR 0117 rule 8: `HttpError.RateLimited` is a variant from edition 0.4, and so is
    // `Interrupted` (ADR 0116 rule 12), which the `when` then lacks.
    Difference {
        case: "names/http_rate_limited_0_3",
        change: Change::New(&[Construct::GrantLimits]),
        added: &[("U2007", "src/poll.una:9:3")],
        removed: &[("U1001", "src/poll.una:18:8")],
    },
    // ADR 0117 rule 9 (`spec/27 §10`): `std.limit` is an importable module from edition 0.4.
    Difference {
        case: "names/limit_0_3",
        change: Change::New(&[Construct::Limiter]),
        added: &[],
        removed: &[("U1001", "src/gate.una:6:8")],
    },
    // ADR 0123 rule 21 (`spec/31 §8`): `test_request` is a name of `std.testing` from edition
    // 0.4.
    Difference {
        case: "names/test_request_import_0_3",
        change: Change::New(&[Construct::HttpServer]),
        added: &[],
        removed: &[("U1001", "src/m.una:6:21")],
    },
    // ADR 0117 rule 6: `first of` is an expression from edition 0.4.
    Difference {
        case: "syntax/first_of_before_0_4",
        change: Change::New(&[Construct::FirstOf]),
        added: &[],
        removed: &[("U0101", "src/late.una:10:17")],
    },
    // ADR 0116 rule 0: `diverges` and `within` are reserved words.
    Difference {
        case: "syntax/long_running_words_in_0_3",
        change: Change::Stricter(Cause::Ledger(&["0116-diverges-name", "0116-within-name"])),
        added: &[
            ("U0103", "src/words03.una:8:7"),
            ("U0103", "src/words03.una:9:7"),
            ("U0103", "src/words03.una:10:3"),
            ("U0103", "src/words03.una:10:14"),
        ],
        removed: &[],
    },
    // ADR 0116 rule 0: `within` is a reserved word, so a function of that name is U0103 at its
    // declaration and at each call; a module that does not parse has no canonical form, so the
    // line over 100 columns that `una migrate` cannot rewrap is U7001 (a case of edition 0.2
    // moved to 0.3, ADR 0140 rule 20).
    Difference {
        case: "runtime/constraint_native",
        change: Change::Stricter(Cause::Ledger(&["0116-within-name"])),
        added: &[
            ("U7001", "src/constraint_native.una:22:1"),
            ("U0103", "src/constraint_native.una:25:1"),
            ("U0103", "src/constraint_native.una:69:14"),
            ("U0103", "src/constraint_native.una:70:16"),
        ],
        removed: &[],
    },
    // ADR 0116 rule 5: `stop when` and `skip` are statements from edition 0.4.
    Difference {
        case: "syntax/loop_exits_before_0_4",
        change: Change::New(&[Construct::StopSkip]),
        added: &[],
        removed: &[("U0101", "src/before.una:10:10")],
    },
    // ADR 0105, amendment of 2026-11-05 (`spec/01 §5`): `example` is reserved in edition 0.3
    // and an identifier from edition 0.4. A name `example` is accepted there, and an `example`
    // declaration loses its U0103 and rewrite: it is the ordinary syntax error of a name at
    // column 1 followed by a text literal, and its body is no longer read as a test's.
    Difference {
        case: "fmt/example_in_0_3_untouched",
        change: Change::Looser("ADR 0105, amendment of 2026-11-05"),
        added: &[("U0101", "src/m.una:8:9")],
        removed: &[("U0103", "src/m.una:8:1")],
    },
    Difference {
        case: "names/example_name_0_3",
        change: Change::Looser("ADR 0105, amendment of 2026-11-05"),
        added: &[],
        removed: &[("U0101", "src/m.una:8:7")],
    },
    Difference {
        case: "syntax/example_in_0_3",
        change: Change::Looser("ADR 0105, amendment of 2026-11-05"),
        added: &[("U0101", "src/m.una:8:9")],
        removed: &[("U0103", "src/m.una:8:1")],
    },
    Difference {
        case: "syntax/example_recovery_0_3",
        change: Change::Looser("ADR 0105, amendment of 2026-11-05"),
        added: &[("U0101", "src/m.una:9:9")],
        removed: &[("U0103", "src/m.una:9:1"), ("U1001", "src/m.una:11:20")],
    },
    // ADR 0116 rule 19: an example's `stop after` line exists from edition 0.4.
    Difference {
        case: "syntax/stop_after_before_0_4",
        change: Change::New(&[Construct::StopAfter]),
        added: &[],
        removed: &[("U0101", "src/before.una:11:3")],
    },
    // ADR 0116 rule 5 (spec/26 §3 rule 1, #1807): `stop` and `skip` are statements from
    // edition 0.4 and names before it.
    Difference {
        case: "syntax/bare_stop_skip_before_0_4",
        change: Change::New(&[Construct::StopSkip]),
        added: &[("U2040", "src/loops.una:11:5")],
        removed: &[
            ("U1001", "src/loops.una:10:5"),
            ("U1001", "src/loops.una:12:7"),
        ],
    },
    // The same rule; a case of edition 0.2 moved to 0.3 (ADR 0140 rule 20).
    Difference {
        case: "syntax/bare_stop_before_0_4_edition_0_2",
        change: Change::New(&[Construct::StopSkip]),
        added: &[],
        removed: &[("U1001", "src/loops.una:9:5")],
    },
    Difference {
        case: "syntax/stop_skip_bound_before_0_4",
        change: Change::Stricter(Cause::Ledger(&["0116-stop-skip-statement"])),
        added: &[
            ("U2034", "src/names.una:11:5"),
            ("U2034", "src/names.una:13:5"),
        ],
        removed: &[],
    },
    Difference {
        case: "syntax/stop_when_before_0_4",
        change: Change::New(&[Construct::StopSkip]),
        added: &[],
        removed: &[("U0101", "src/loops.una:9:10")],
    },
    // ADR 0117 rules 1 and 2: `tasks` and `start` are statements from edition 0.4.
    Difference {
        case: "syntax/tasks_before_0_4",
        change: Change::New(&[Construct::TasksStart]),
        added: &[],
        removed: &[("U0101", "src/late.una:11:5")],
    },
    // ADR 0116 rule 7: `for until` is a loop form from edition 0.4.
    Difference {
        case: "syntax/until_before_0_4",
        change: Change::New(&[Construct::ForUntil]),
        added: &[],
        removed: &[("U0101", "src/before.una:9:13")],
    },
    // ADR 0117 rule 13: `e within d` is an expression from edition 0.4, and there its unitless
    // deadline `5` is refused where a duration is required.
    Difference {
        case: "syntax/within_before_0_4",
        change: Change::New(&[Construct::Within]),
        added: &[("U2028", "src/late.una:10:26")],
        removed: &[("U0101", "src/late.una:10:19")],
    },
];

/// The edition `0.4` packages whose output in edition `0.5` differs by design: those that use,
/// or clash with, a construct of ADR 0119 or ADR 0120, which ADR 0139 rule 6 moves from edition
/// `0.4` to edition `0.5`. Each is the edition `0.4` twin of an edition `0.3` package that this
/// comparison made with edition `0.4` before the move (ADR 0119 and ADR 0120, amendments of
/// 2026-11-06: "each comparison with edition `0.3` is made with edition `0.4`").
const EXPECTED_DIFFERENCES_0_5: &[Difference] = &[
    // ADR 0126 rule 1: a module constant exists from edition 0.5.
    Difference {
        case: "syntax/module_constant_before_0_5",
        change: Change::New(&[Construct::ModuleConstants]),
        added: &[],
        removed: &[("U0101", "src/m.una:6:7")],
    },
    // ADR 0119 rule 0: `std.collections` is an importable module from edition 0.5.
    Difference {
        case: "names/collections_import_0_4",
        change: Change::New(&[Construct::Collections]),
        added: &[],
        removed: &[("U1001", "src/m.una:6:8")],
    },
    // ADR 0120 rule 4 (`spec/29 §18` rule 6, `§16` rule 5): the built-in `to_f32` and
    // `to_decimal` resolve ahead of a package function of their name from edition 0.5.
    Difference {
        case: "names/conversion_functions_in_0_4",
        change: Change::Stricter(Cause::Ledger(&[
            "0120-to-f32-integer",
            "0120-to-f32-f64",
            "0120-to-f32-parameter",
            "0120-to-decimal-integer",
            "0120-to-decimal-float",
            "0120-to-decimal-parameter",
        ])),
        added: &[
            ("U1002", "src/a.una:3:5"),
            ("U1002", "src/b.una:3:5"),
            ("U1002", "src/c.una:3:5"),
            ("U1002", "src/d.una:3:5"),
            ("U1002", "src/e.una:3:5"),
            ("U1002", "src/m.una:6:5"),
        ],
        removed: &[],
    },
    // ADR 0120 rule 36 (`spec/29 §17` rule 9): from edition 0.5 the built-in `to_finite` of a
    // dense value resolves ahead of a package function that can take one.
    Difference {
        case: "names/to_finite_generic_function_in_0_4",
        change: Change::Stricter(Cause::Ledger(&["0120-to-finite-dense"])),
        added: &[("U1002", "src/m.una:6:5")],
        removed: &[],
    },
    // The same for a predicate and a policy (#3568); two calls then give the built-in's type.
    Difference {
        case: "runtime/conversion_predicates_0_4_run",
        change: Change::Stricter(Cause::Ledger(&[
            "0120-to-f32-integer",
            "0120-to-f32-f64",
            "0120-to-decimal-integer",
        ])),
        added: &[
            ("U1002", "src/counts.una:10:19"),
            ("U1002", "src/counts.una:13:19"),
            ("U1002", "src/journal.una:4:8"),
            ("U1002", "src/journal.una:12:8"),
            ("U2001", "src/journal.una:23:36"),
            ("U2001", "src/journal.una:25:39"),
        ],
        removed: &[],
    },
    Difference {
        case: "project/ita_path_dep_0_4_conversion_predicate_import_error/deps/util",
        change: Change::Stricter(Cause::Ledger(&[
            "0120-to-f32-integer",
            "0120-to-decimal-integer",
        ])),
        added: &[
            ("U1002", "src/counts.una:4:23"),
            ("U1002", "src/journal.una:4:12"),
        ],
        removed: &[],
    },
    // ADR 0120 (`spec/29 §16`): `Decimal[s]` is a type from edition 0.5.
    Difference {
        case: "names/decimal_edition_0_4",
        change: Change::New(&[Construct::Decimal]),
        added: &[],
        removed: &[("U0101", "src/m.una:6:22")],
    },
    // ADR 0120 rule 15 (`spec/29 §18` rule 6): `to_decimal` of an `F32` exists from edition
    // 0.5, where it gives the `Option[Decimal[2]]` that this function's `Option[Int]` refuses.
    Difference {
        case: "names/decimal_f32_conversions_in_0_4",
        change: Change::New(&[Construct::Decimal, Construct::F32]),
        added: &[("U2001", "src/m.una:7:36")],
        removed: &[("U1001", "src/m.una:7:14"), ("U1001", "src/m.una:7:69")],
    },
    // ADR 0120 rule 15 (`spec/29 §16` rule 5): `to_f32()` of a `Decimal[2]` exists from
    // edition 0.5, where it gives the `F32` that this function's `Int` refuses.
    Difference {
        case: "names/decimal_to_f32_in_0_4",
        change: Change::New(&[Construct::Decimal, Construct::F32]),
        added: &[("U2001", "src/m.una:6:36")],
        removed: &[("U0101", "src/m.una:6:23")],
    },
    // ADR 0119 rule 18: a package function `update` whose first parameter is a `Map`.
    Difference {
        case: "names/map_update_function_in_0_4",
        change: Change::Stricter(Cause::Ledger(&["0119-map-update"])),
        added: &[("U1002", "src/a.una:6:5")],
        removed: &[],
    },
    // ADR 0120 rule 1: `F32`, `Decimal`, `Complex`, `Array`, `Matrix`, `Tensor` and `Lu` are
    // built-in names from edition 0.5, so a kind, variant or unit of one of those names is
    // refused there.
    Difference {
        case: "names/numeric_names_in_0_4",
        change: Change::Stricter(Cause::Ledger(&["0120-type-names"])),
        added: &[
            ("U1002", "src/m.una:6:10"),
            ("U1002", "src/m.una:8:10"),
            ("U1002", "src/m.una:11:10"),
            ("U1002", "src/m.una:14:10"),
            ("U1002", "src/m.una:16:18"),
            ("U1002", "src/m.una:16:27"),
            ("U1002", "src/m.una:18:13"),
        ],
        removed: &[],
    },
    // ADR 0120: the names of the numeric foundation resolve from edition 0.5, where
    // `as_decimal` returns the `Option[Decimal[2]]` that edition 0.4 cannot write.
    Difference {
        case: "names/numerics_in_0_4",
        change: Change::New(&[
            Construct::Decimal,
            Construct::Dense,
            Construct::F32,
            Construct::Complex,
        ]),
        added: &[("U2001", "src/m.una:17:38")],
        removed: &[
            ("U1001", "src/m.una:11:13"),
            ("U1001", "src/m.una:13:13"),
            ("U2002", "src/m.una:15:13"),
            ("U1001", "src/m.una:17:38"),
            ("U1001", "src/m.una:19:15"),
            ("U1001", "src/m.una:19:26"),
        ],
    },
    // ADR 0137 rule 1 (`spec/01 §5`): `const` and `var` are keywords of edition 0.5, so the
    // bindings edition 0.4 refuses are accepted there.
    Difference {
        case: "syntax/const_var_in_0_4",
        change: Change::New(&[Construct::ConstVar]),
        added: &[],
        removed: &[("U0101", "src/m.una:9:9"), ("U0103", "src/m.una:14:3")],
    },
    // ADR 0120 rule 1 (`spec/01 §5`): `simd` is reserved before edition 0.5 and an identifier
    // from it.
    Difference {
        case: "syntax/simd_word_in_0_4",
        change: Change::Looser("0120-simd-word"),
        added: &[],
        removed: &[
            ("U0103", "src/simd04.una:9:7"),
            ("U0103", "src/simd04.una:10:3"),
        ],
    },
    // ADR 0120 rule 1 and its amendment of 2026-12-20 (#3409): `simd` is reserved before edition
    // 0.5, so `simd required` is U0103 at `simd` in edition 0.4; edition 0.5 frees the word but
    // has no `simd required` clause, which is edition 0.6, so the same clause is U0101 there.
    Difference {
        case: "syntax/simd_required_in_0_4",
        change: Change::Looser("0120-simd-word"),
        added: &[("U0101", "src/lanes.una:8:3")],
        removed: &[("U0103", "src/lanes.una:8:3")],
    },
    // ADR 0122 rule 49 (#2260): the dependencies of edition 0.4 of the cases of a root of
    // edition 0.5, each checked alone here, use or clash with names of edition 0.5; under their
    // root they keep their own edition's result, which the cases expect.
    Difference {
        case: "project/ita_path_dep_0_4_array_in_0_5_error/deps/util",
        change: Change::New(&[Construct::Dense]),
        added: &[],
        removed: &[("U2002", "src/text.una:3:13")],
    },
    Difference {
        case: "project/ita_path_dep_0_4_f32_in_0_5_error/deps/util",
        change: Change::New(&[Construct::F32]),
        added: &[],
        removed: &[
            ("U1001", "src/text.una:3:13"),
            ("U1001", "src/text.una:3:21"),
        ],
    },
    // #2295: the type checker of a module of edition 0.4 has none of the upper-case names of
    // edition 0.5 either; in edition 0.5 they are the built-ins, with their own errors.
    Difference {
        case: "project/ita_path_dep_0_4_complex_arity_error/deps/util",
        change: Change::New(&[Construct::Complex]),
        added: &[("U2003", "src/text.una:3:13")],
        removed: &[("U1001", "src/text.una:3:13")],
    },
    Difference {
        case: "project/ita_path_dep_0_4_f32_refinement_error/deps/util",
        change: Change::New(&[Construct::F32]),
        added: &[("U2001", "src/text.una:3:36")],
        removed: &[("U1001", "src/text.una:3:21")],
    },
    Difference {
        case: "project/ita_path_dep_0_4_finite_rounding_error/deps/util",
        change: Change::New(&[Construct::Decimal, Construct::F32]),
        added: &[("U2001", "src/text.una:3:39")],
        removed: &[
            ("U1001", "src/text.una:3:15"),
            ("U1001", "src/text.una:3:28"),
            ("U1001", "src/text.una:5:23"),
        ],
    },
    Difference {
        case: "project/ita_path_dep_0_4_in_0_5_own_rules/deps/util",
        change: Change::Stricter(Cause::Ledger(&[
            "0120-to-decimal-integer",
            "0119-map-update",
        ])),
        added: &[("U1002", "src/text.una:3:5"), ("U1002", "src/text.una:5:5")],
        removed: &[],
    },
    Difference {
        case: "project/ita_path_dep_0_4_to_decimal_import_error/deps/util",
        change: Change::Stricter(Cause::Ledger(&["0120-to-decimal-integer"])),
        added: &[("U1002", "src/text.una:3:5")],
        removed: &[],
    },
    Difference {
        case: "project/ita_path_dep_0_4_to_finite_import_error/deps/util",
        change: Change::Stricter(Cause::Ledger(&["0120-to-finite-dense"])),
        added: &[("U1002", "src/text.una:3:5")],
        removed: &[],
    },
    // The same rule by method syntax: `t.parse_decimal(scale: 2)`, `t.parse_f32()` and
    // `xs.array()` find no function of edition 0.5 in a module of edition 0.4 (U1001).
    Difference {
        case: "project/ita_path_dep_0_4_array_method_error/deps/util",
        change: Change::New(&[Construct::Dense]),
        added: &[],
        removed: &[("U1001", "src/text.una:5:14")],
    },
    Difference {
        case: "project/ita_path_dep_0_4_parse_decimal_method_error/deps/util",
        change: Change::New(&[Construct::Decimal]),
        added: &[],
        removed: &[("U1001", "src/text.una:5:27")],
    },
    Difference {
        case: "project/ita_path_dep_0_4_parse_f32_method_error/deps/util",
        change: Change::New(&[Construct::F32]),
        added: &[],
        removed: &[("U1001", "src/text.una:5:27")],
    },
    // Kinds named `F32`, `Complex` and `Matrix`, valid in edition 0.4 and U1002 in edition 0.5;
    // their root of edition 0.5 is U1002 at each import.
    Difference {
        case: "project/ita_path_dep_0_4_f32_kind_import_error/deps/util",
        change: Change::Stricter(Cause::Ledger(&["0120-type-names"])),
        added: &[
            ("U1002", "src/text.una:3:10"),
            ("U1002", "src/text.una:5:10"),
        ],
        removed: &[],
    },
    Difference {
        case: "project/ita_path_dep_0_4_matrix_kind_import_error/deps/util",
        change: Change::Stricter(Cause::Ledger(&["0120-type-names"])),
        added: &[
            ("U1002", "src/text.una:3:10"),
            ("U2003", "src/text.una:5:15"),
        ],
        removed: &[],
    },
    // ADR 0122 rule 49: a root of edition 0.4 cannot depend on a package of edition 0.5 (U7012);
    // as edition 0.5 it can.
    Difference {
        case: "project/ita_path_dep_0_5_in_0_4_error",
        change: Change::Looser("ADR 0122 rule 49"),
        added: &[],
        removed: &[("U7012", "ita.una:6:3")],
    },
    // ADR 0120 (`spec/29 §17`): `Matrix`, `Tensor` and `Lu` are built in from edition 0.5.
    Difference {
        case: "types/dense_edition_0_4",
        change: Change::Stricter(Cause::Ledger(&["0120-type-names"])),
        added: &[
            ("U1002", "src/dense.una:6:10"),
            ("U1002", "src/dense.una:8:10"),
            ("U2003", "src/dense.una:13:33"),
            ("U2001", "src/dense.una:15:36"),
        ],
        removed: &[],
    },
    // ADR 0120 rule 2 (`spec/29 §16`, #3366): range sugar with decimal bounds is of edition
    // 0.5, where `Decimal[s]` is a type.
    Difference {
        case: "types/decimal_range_sugar_edition_0_4",
        change: Change::New(&[Construct::Decimal]),
        added: &[],
        removed: &[("U0101", "src/m.una:6:28")],
    },
];

const EDITION_0_3: &str = "edition = \"0.3\"";

/// The start of every `una --json check` document (`spec/13 §5`).
const DOCUMENT: &[u8] = b"{\"schema\":\"una.diagnostics/1\"";

/// The conformance packages whose expected result is U8001: a declaration that type-checked but
/// did not elaborate rejects the package with exit code 3 (`spec/09 §3`). Each of them may, and
/// must, exit 3 here; its diagnostics are still compared across editions. Every other package
/// exits 0 or 1.
const REJECTED_AS_INTERNAL: &[&str] = &[
    "verification/assign_list_len_rejected",
    "verification/assign_nonlocal_root_rejected",
    "verification/edit_marker_builtin_method_rejected",
];

/// The conformance packages of edition `0.3` whose `una.toml` `una migrate` refuses by design,
/// each with the text of its refusal: the case pins a manifest that `ita.una` cannot write, so it
/// stays in edition `0.3`, the newest edition a `una.toml` names (ADR 0140 rules 11 and 18).
/// None today: `authority/empty_grants`, `[run] grants = []`, migrates to `run grants none`
/// since the ADR 0122 amendment of 2026-12-06 (#2635), and is compared as every other case.
const REFUSED_BY_MIGRATE: &[(&str, &str)] = &[];

/// The conformance packages of edition `0.3` that hold a module out of canonical form on purpose,
/// to pin its U7001: `una migrate` writes the canonical form of edition `0.4`, which repairs what
/// the case pins, so the comparison does not apply. Each must still be rewritten by more than
/// white space, so the list stays exact; the rule it pins in edition `0.4` and later is the
/// canonical form itself (ADR 0140 rule 20).
const CANONICALIZED_BY_MIGRATE: &[&str] = &[
    "fmt/constructor_order_inline_comment_0_3",
    "fmt/constructor_order_trailing_one_line_0_3",
    "fmt/imported_constructor_order",
];

/// Whether `package` is one of [`REJECTED_AS_INTERNAL`].
fn rejected_as_internal(package: &Path) -> bool {
    package
        .strip_prefix(conformance())
        .is_ok_and(|name| REJECTED_AS_INTERNAL.contains(&name.to_string_lossy().as_ref()))
}

/// Whether `status` is an exit code that a check of `package` may end with.
fn expected_status(package: &Path, status: Option<i32>) -> bool {
    if rejected_as_internal(package) {
        status == Some(3)
    } else {
        matches!(status, Some(0 | 1))
    }
}

fn conformance() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance")
}

/// Every package directory under `dir`, in a stable order.
fn packages(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    entries.sort();
    for entry in entries {
        if entry.join("una.toml").is_file() {
            out.push(entry);
        } else {
            packages(&entry, out);
        }
    }
}

/// The `ita.lock` of a package with no `needs`.
const LOCK: &str = "lock 1\n\nsolver\n  encoding \"una-smt-1\"\n  name \"z3\"\n  version \"5.1.0\"\n  logic \"QF_UFLIA\"\n  steps 5000000\n  seed 0\n";

/// Writes the project files of a package of `edition` at `root`: `ita.una` and `ita.lock`, or
/// before edition `0.4` `una.toml` and `verification.lock`. `sections` follows the head.
fn write_project(root: &Path, edition: Edition, sections: &str) {
    let name = edition.name();
    if edition >= Edition::V0_4 {
        write_ita(root, name, sections);
    } else {
        std::fs::write(
            root.join("una.toml"),
            format!(
                "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"{name}\"\n{sections}"
            ),
        )
        .unwrap();
        let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../verification.lock");
        std::fs::copy(lock, root.join("verification.lock")).unwrap();
    }
}

/// Writes at `root` an `ita.una` that names `edition`, and its lock.
fn write_ita(root: &Path, edition: &str, sections: &str) {
    std::fs::write(
        root.join("ita.una"),
        format!("ita demo\n  version 0.1.0\n  edition {edition}\n{sections}"),
    )
    .unwrap();
    std::fs::write(root.join("ita.lock"), LOCK).unwrap();
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// The exit status and output of `una --json check .` on a fresh copy of `package` at `work`,
/// with its manifest's edition line replaced by `edition`.
fn check_as(package: &Path, work: &Path, edition: &str) -> (Option<i32>, Vec<u8>, Vec<u8>) {
    run_as(package, work, edition, "check", DOCUMENT)
}

/// The exit status and output of `una --json <command> .` on a fresh copy of `package` at
/// `work`, with its manifest's edition line replaced by `edition`; stdout starts with `document`.
fn run_as(
    package: &Path,
    work: &Path,
    edition: &str,
    command: &str,
    document: &[u8],
) -> (Option<i32>, Vec<u8>, Vec<u8>) {
    if work.exists() {
        std::fs::remove_dir_all(work).unwrap();
    }
    copy_dir(package, work);
    // The manifest's edition line, whichever edition it names, becomes `edition`, on the same
    // line, so a position in `una.toml` stays where it was.
    let manifest = work.join("una.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let replaced: String = text
        .lines()
        .map(|line| {
            if line.trim() == EDITION_0_3 {
                edition
            } else {
                line
            }
        })
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&manifest, replaced).unwrap();
    let output = Command::new(pinned_una::una_with_runtime())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .args(["--json", command, "."])
        .current_dir(work)
        .output()
        .unwrap();
    std::fs::remove_dir_all(work).unwrap();
    // A run that fails the same way in both editions, before it checks anything, must not count
    // as the same result: each run exits 0 or 1 with a diagnostics document, or 3 for a package
    // of `REJECTED_AS_INTERNAL`.
    assert!(
        expected_status(package, output.status.code()) && output.stdout.starts_with(document),
        "{} as {edition}: status {:?}, stdout {:?}, stderr {:?}",
        package.display(),
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.code(), output.stdout, output.stderr)
}
/// Every edition `0.3` package of the conformance suite, MIGRATED to edition `0.4` by
/// `una migrate`, checks as it does in edition `0.3`, but for the packages of
/// `EXPECTED_DIFFERENCES_0_4`, each of which gains exactly its listed diagnostics (ADR 0119 rule
/// 0, ADR 0121 rule 11 with the note of ADR 0122 Question 8.1). The invariant is over migrated
/// packages: `una migrate` also rewrites the modules in the canonical form of edition `0.4`,
/// which wraps long lines (ADR 0125, amendment of 2026-10-25), so a package is compared after
/// it, never as edition `0.3` wrote it. That rewrite changes only white space, which is checked,
/// and the positions of edition `0.3` are moved to the same characters of the rewritten modules.
/// A difference that the migration alone causes is not a clash: the diagnostics of the manifest
/// and the lock, whose files the migration renames, are left out of both sides. A package whose
/// `una.toml` `una migrate` refuses is one that edition `0.3` already reports at its manifest.
/// Linear in the packages, each checked twice.
#[test]
fn every_edition_0_3_package_checks_the_same_in_edition_0_4() {
    let root = conformance();
    let mut all = Vec::new();
    packages(&root, &mut all);
    let cases: Vec<(String, PathBuf)> = all
        .into_iter()
        .filter(|package| {
            std::fs::read_to_string(package.join("una.toml"))
                .unwrap()
                .lines()
                .any(|line| line.trim() == EDITION_0_3)
        })
        .map(|package| {
            let name = package
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            (name, package)
        })
        .collect();
    for Difference { case: name, .. } in EXPECTED_DIFFERENCES_0_4 {
        assert!(
            cases.iter().any(|(case, _)| case == name),
            "{name} is not an edition 0.3 package"
        );
    }
    for name in CANONICALIZED_BY_MIGRATE {
        assert!(
            cases.iter().any(|(case, _)| case == name),
            "{name} is not an edition 0.3 package"
        );
    }
    for (name, _) in REFUSED_BY_MIGRATE {
        assert!(
            cases.iter().any(|(case, _)| case == name),
            "{name} is not an edition 0.3 package"
        );
    }
    for name in REJECTED_AS_INTERNAL {
        assert!(
            cases.iter().any(|(case, _)| case == name),
            "{name} is not an edition 0.3 package"
        );
    }
    let workers = 4;
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("editions_0_4");
    let results: Vec<(String, Result<(), String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|worker| {
                let cases = &cases;
                let work = scratch.join(format!("w{worker}"));
                scope.spawn(move || {
                    cases
                        .iter()
                        .skip(worker)
                        .step_by(workers)
                        .map(|(name, package)| {
                            let listed = EXPECTED_DIFFERENCES_0_4
                                .iter()
                                .find(|difference| difference.case == name);
                            let added = listed.map_or(&[][..], |difference| difference.added);
                            let removed = listed.map_or(&[][..], |difference| difference.removed);
                            (
                                name.clone(),
                                compare_migrated(package, &work, added, removed),
                            )
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap())
            .collect()
    });
    let mut wrong: Vec<String> = results
        .into_iter()
        .filter_map(|(name, result)| result.err().map(|why| format!("{name}: {why}")))
        .collect();
    wrong.sort();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The edition line of `ita.una` that the comparison of editions `0.4` and `0.5` replaces.
const ITA_EDITION_0_4: &str = "  edition 0.4";

/// Every package directory under `dir` described by `ita.una`, dependencies included, in a
/// stable order.
fn ita_packages(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    entries.sort();
    for entry in entries {
        if entry.join("ita.una").is_file() {
            out.push(entry.clone());
        }
        ita_packages(&entry, out);
    }
}

/// The exit status and the code and `file:line:col` of each diagnostic of `una --json check .`
/// on a fresh copy of `package` at `work`, its `ita.una` naming `edition`, and the document.
fn ita_check_as(
    package: &Path,
    work: &Path,
    edition: &str,
) -> (Option<i32>, Vec<(String, String)>, Value) {
    if work.exists() {
        std::fs::remove_dir_all(work).unwrap();
    }
    copy_dir(package, work);
    let manifest = work.join("ita.una");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let replaced: String = text
        .lines()
        .map(|line| {
            if line == ITA_EDITION_0_4 {
                edition
            } else {
                line
            }
        })
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&manifest, replaced).unwrap();
    let check = || {
        Command::new(pinned_una::una_with_runtime())
            .env("HOME", env!("CARGO_TARGET_TMPDIR"))
            .env_remove("UNA_PROOF_KEY")
            .args(["--json", "check", "."])
            .current_dir(work)
            .output()
            .unwrap()
    };
    // ADR 0137: a package moves to edition 0.5 with the rewrite of its `let`s to `const` and
    // `var`, the exact repairs of their U7007, which `una fix` applies; the positions of the
    // check after the rewrite are mapped back to the package as written.
    let moved = if edition == ITA_EDITION_0_5 {
        binding_words_of_0_5(work, &check())
    } else {
        Moved::default()
    };
    let output = check();
    std::fs::remove_dir_all(work).unwrap();
    assert!(
        matches!(output.status.code(), Some(0 | 1)) && output.stdout.starts_with(DOCUMENT),
        "{} as {edition}: status {:?}, stdout {:?}, stderr {:?}",
        package.display(),
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    // A rewrite that lengthens a line may take it past the canonical width: `una fix` formats
    // it after the rewrite, so the U7001 of a rewritten line is the move's, not the edition's.
    let all = sites(&document);
    let sites: Vec<(String, String)> = all
        .iter()
        .filter(|(code, at)| !(code == "U7001" && moved.rewrote(at)))
        .map(|(code, at)| (code.clone(), moved.back(at)))
        .collect();
    // Without those, a package with no other diagnostic checks.
    let status = if sites.is_empty() && sites.len() < all.len() {
        Some(0)
    } else {
        output.status.code()
    };
    (status, sites, document)
}

/// The edition line of `ita.una` that moves a package to edition `0.5`.
const ITA_EDITION_0_5: &str = "  edition 0.5";

/// A replaced range of a line: its start column, its end column and the replacement's length.
type Rewrite = (u64, u64, u64);

/// The rewrites of a package moved to edition `0.5`: each replaced range, by file and line.
#[derive(Default)]
struct Moved {
    edits: std::collections::BTreeMap<(String, u64), Vec<Rewrite>>,
}

impl Moved {
    /// Whether the line of `at`, a `file:line:col`, holds a rewrite.
    fn rewrote(&self, at: &str) -> bool {
        let mut parts = at.rsplitn(3, ':');
        let (Some(_), Some(line), Some(file)) = (parts.next(), parts.next(), parts.next()) else {
            return false;
        };
        line.parse::<u64>()
            .is_ok_and(|line| self.edits.contains_key(&(file.to_owned(), line)))
    }

    /// The `file:line:col` of the package as written for `at`, a position after the rewrites.
    fn back(&self, at: &str) -> String {
        let mut parts = at.rsplitn(3, ':');
        let (Some(col), Some(line), Some(file)) = (parts.next(), parts.next(), parts.next()) else {
            return at.to_owned();
        };
        let (Ok(col), Ok(line)) = (col.parse::<u64>(), line.parse::<u64>()) else {
            return at.to_owned();
        };
        let Some(edits) = self.edits.get(&(file.to_owned(), line)) else {
            return at.to_owned();
        };
        let mut shift: i64 = 0;
        for &(start, end, written) in edits {
            let new_start = (start as i64 + shift) as u64;
            let new_end = new_start + written;
            if col < new_end {
                if col >= new_start {
                    return format!("{file}:{line}:{start}");
                }
                break;
            }
            shift += written as i64 - (end - start) as i64;
        }
        format!("{file}:{line}:{}", (col as i64 - shift) as u64)
    }
}

/// Applies, in the package at `work`, the first repair of each U7007 of `output`, a check of
/// it, and returns where the rewrites are.
fn binding_words_of_0_5(work: &Path, output: &std::process::Output) -> Moved {
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut moved = Moved::default();
    for diagnostic in document["diagnostics"].as_array().unwrap() {
        if diagnostic["code"] != "U7007" {
            continue;
        }
        let edit = &diagnostic["repairs"][0]["edit"];
        let file = edit["file"].as_str().unwrap().to_owned();
        let line = edit["start"]["line"].as_u64().unwrap();
        assert_eq!(edit["end"]["line"].as_u64(), Some(line), "{edit}");
        let replacement = edit["replacement"].as_str().unwrap();
        moved.edits.entry((file, line)).or_default().push((
            edit["start"]["col"].as_u64().unwrap(),
            edit["end"]["col"].as_u64().unwrap(),
            replacement.chars().count() as u64,
        ));
    }
    moved
        .edits
        .values_mut()
        .for_each(|edits| edits.sort_unstable());
    let mut by_file: std::collections::BTreeMap<&str, Vec<(u64, u64, u64, String)>> =
        std::collections::BTreeMap::new();
    for diagnostic in document["diagnostics"].as_array().unwrap() {
        if diagnostic["code"] == "U7007" {
            let edit = &diagnostic["repairs"][0]["edit"];
            by_file
                .entry(edit["file"].as_str().unwrap())
                .or_default()
                .push((
                    edit["start"]["line"].as_u64().unwrap(),
                    edit["start"]["col"].as_u64().unwrap(),
                    edit["end"]["col"].as_u64().unwrap(),
                    edit["replacement"].as_str().unwrap().to_owned(),
                ));
        }
    }
    for (file, mut edits) in by_file {
        // From the last edit back, so that each edit's columns are those of the file as read.
        edits.sort_unstable();
        edits.reverse();
        let path = work.join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
        for (line, start, end, replacement) in edits {
            let chars: Vec<char> = lines[line as usize - 1].chars().collect();
            let before: String = chars[..start as usize - 1].iter().collect();
            let after: String = chars[end as usize - 1..].iter().collect();
            lines[line as usize - 1] = format!("{before}{replacement}{after}");
        }
        std::fs::write(&path, lines.join("\n")).unwrap();
    }
    moved
}

/// Every edition `0.4` package of the conformance suite, checked as edition `0.5`, reports the
/// same diagnostics, codes and positions, in order, and the same exit status, but for the
/// packages of `EXPECTED_DIFFERENCES_0_5`, each of which gains exactly its `added` diagnostics
/// and loses exactly its `removed` ones: edition `0.5` accepts every package that edition `0.4`
/// accepts, and moving a package to edition `0.5` changes nothing else (ADR 0139 rules 6 and 8).
/// The move rewrites the package's `let`s to `const` and `var` by the exact repairs of their
/// U7007 (ADR 0137 rules 11 and 12, the equivalence of its Conformance), and the positions are
/// compared in the package as written. Messages may differ, as a message that lists what an
/// edition has does, or names its binding words. Linear in the packages, each checked three
/// times.
#[test]
fn every_edition_0_4_package_checks_the_same_in_edition_0_5() {
    let root = conformance();
    let mut all = Vec::new();
    ita_packages(&root, &mut all);
    let cases: Vec<(String, PathBuf)> = all
        .into_iter()
        .filter(|package| {
            std::fs::read_to_string(package.join("ita.una"))
                .unwrap()
                .lines()
                .any(|line| line == ITA_EDITION_0_4)
        })
        .map(|package| {
            let name = package
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            (name, package)
        })
        .collect();
    for Difference { case: name, .. } in EXPECTED_DIFFERENCES_0_5 {
        assert!(
            cases.iter().any(|(case, _)| case == name),
            "{name} is not an edition 0.4 package"
        );
    }
    let workers = 4;
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("editions_0_5");
    let results: Vec<(String, Result<(), String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|worker| {
                let cases = &cases;
                let work = scratch.join(format!("w{worker}"));
                scope.spawn(move || {
                    cases
                        .iter()
                        .skip(worker)
                        .step_by(workers)
                        .map(|(name, package)| {
                            let listed = EXPECTED_DIFFERENCES_0_5
                                .iter()
                                .find(|difference| difference.case == name);
                            let added = listed.map_or(&[][..], |difference| difference.added);
                            let removed = listed.map_or(&[][..], |difference| difference.removed);
                            let (status_0_4, mut before, document_0_4) =
                                ita_check_as(package, &work, ITA_EDITION_0_4);
                            let (status_0_5, mut after, document_0_5) =
                                ita_check_as(package, &work, ITA_EDITION_0_5);
                            let mut missing = Vec::new();
                            for (list, wanted, which) in [
                                (&mut after, added, "added"),
                                (&mut before, removed, "removed"),
                            ] {
                                for (code, at) in wanted {
                                    match list.iter().position(|(c, a)| c == code && a == at) {
                                        Some(index) => {
                                            list.remove(index);
                                        }
                                        None => missing.push(format!("{which} {code} at {at}")),
                                    }
                                }
                            }
                            let result = if !missing.is_empty() {
                                Err(format!("lacks the listed {}", missing.join(", ")))
                            } else if before != after {
                                Err(format!(
                                    "edition 0.5 reports {after:?} besides the listed diagnostics, and edition 0.4 {before:?}"
                                ))
                            } else if listed.is_none() && status_0_4 != status_0_5 {
                                Err(format!("exits {status_0_5:?} in edition 0.5 and {status_0_4:?} in edition 0.4"))
                            } else {
                                Ok(())
                            };
                            let result = result.map_err(|why| {
                                why + &unknowns([("0.4", &document_0_4), ("0.5", &document_0_5)])
                            });
                            (name.clone(), result)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap())
            .collect()
    });
    let mut wrong: Vec<String> = results
        .into_iter()
        .filter_map(|(name, result)| result.err().map(|why| format!("{name}: {why}")))
        .collect();
    wrong.sort();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The edition line of `ita.una` that moves a package to edition `0.6`.
const ITA_EDITION_0_6: &str = "  edition 0.6";

/// The kind of a difference between editions `0.5` and `0.6` (ADR 0121 rule 11). Only `Looser`
/// and `Stricter` have entries so far; `New` joins with the first entry of its kind.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Change06 {
    /// Edition `0.6` accepts what edition `0.5` refuses: it removes diagnostics and adds none.
    Looser,
    /// Edition `0.6` refuses what edition `0.5` accepts: it adds diagnostics and removes none.
    Stricter,
}

/// An edition `0.5` package whose output in edition `0.6` differs by design: the kind of the
/// difference, and the diagnostics edition `0.6` adds and removes, a code and `file:line:col`
/// each.
struct Difference06 {
    /// The package, relative to `tests/conformance`.
    case: &'static str,
    /// The kind of the difference.
    change: Change06,
    /// The diagnostics edition `0.6` reports and edition `0.5` does not.
    added: &'static [(&'static str, &'static str)],
    /// The diagnostics edition `0.5` reports and edition `0.6` does not.
    removed: &'static [(&'static str, &'static str)],
}

/// The edition `0.5` packages whose output in edition `0.6` differs by design.
const EXPECTED_DIFFERENCES_0_6: &[Difference06] = &[
    // Owner decision 183 (#3434): from edition 0.6 the arguments of a refined kind at the top of
    // a policy's `from` and `to` compare with its `via` without their labels, as `spec/07 §5`
    // rule 4 and §7 rule 5 say; editions 0.1 to 0.5 keep the stricter comparison (decision 77).
    Difference06 {
        case: "security/via_top_label_argument_0_5",
        change: Change06::Looser,
        added: &[],
        removed: &[("U4005", "src/release.una:11:7")],
    },
    // The same rule with only the `via` function's parameter differing by a label (#3481
    // review M1).
    Difference06 {
        case: "security/via_top_label_param_0_5",
        change: Change06::Looser,
        added: &[],
        removed: &[("U4005", "src/release.una:11:7")],
    },
    // The same rule with only the `via` function's result differing by a label (#3481 review
    // M1).
    Difference06 {
        case: "security/via_top_label_result_0_5",
        change: Change06::Looser,
        added: &[],
        removed: &[("U4005", "src/release.una:11:7")],
    },
    // Owner decision 184 (#3438): from edition 0.6 a `take` argument together with a use of its
    // binding in the same call, in the `with` bindings or an earlier argument, the receiver
    // included, is U2018, as decision 175 ruled for `edit` (`spec/17 §3` rule 4); editions 0.1
    // to 0.5 keep accepting it. No ledger construct carries this clash, so the entry cites
    // decision 184 in its place.
    Difference06 {
        case: "types/memory_take_same_call_0_5",
        change: Change06::Stricter,
        added: &[
            ("U2018", "src/memtake.una:35:46"),
            ("U2018", "src/memtake.una:41:49"),
            ("U2018", "src/memtake.una:47:18"),
            ("U2018", "src/memtake.una:59:13"),
        ],
        removed: &[],
    },
    // ADR 0147 rule 6: `una-smt-2` is the encoding of edition 0.6, so a lock that pins it is
    // U5003 in edition 0.5 (`spec/12 §9`). No ledger construct carries the encoding.
    Difference06 {
        case: "project/ita_lock_encoding_0_5",
        change: Change06::Looser,
        added: &[],
        removed: &[("U5003", "ita.lock:5:12")],
    },
    // ADR 0147 (#3051): from edition 0.6 the body of a `reflect` predicate may be a `when` over
    // a sum kind (`spec/03 §4`); editions 0.3 to 0.5 keep U2015.
    Difference06 {
        case: "types/reflect_when_0_5",
        change: Change06::Looser,
        added: &[],
        removed: &[("U2015", "src/verdicts.una:10:3")],
    },
];

/// The exit status and the whole stdout and stderr of `una --json check .` on a fresh copy of
/// `package` at `work`, its `ita.una` edition line `from` replaced by `to`. Only the package's
/// own `ita.una` changes, and the encoding of its `ita.lock`: a dependency keeps its edition.
fn ita_output_as(
    package: &Path,
    work: &Path,
    from: &str,
    to: &str,
) -> (Option<i32>, Vec<u8>, Vec<u8>) {
    if work.exists() {
        std::fs::remove_dir_all(work).unwrap();
    }
    copy_dir(package, work);
    let manifest = work.join("ita.una");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let replaced: String = text
        .lines()
        .map(|line| if line == from { to } else { line })
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&manifest, replaced).unwrap();
    let lock = work.join("ita.lock");
    if to == ITA_EDITION_0_6 && lock.exists() {
        // In bytes, as a case may hold a lock that is not text; the two names have one length.
        let mut bytes = std::fs::read(&lock).unwrap();
        let (old, new) = (b"  encoding \"una-smt-1\"\n", b"  encoding \"una-smt-2\"\n");
        if let Some(at) = bytes.windows(old.len()).position(|window| window == old) {
            bytes[at..at + new.len()].copy_from_slice(new);
            std::fs::write(&lock, bytes).unwrap();
        }
    }
    let output = una_in(work, &["--json", "check", "."]);
    std::fs::remove_dir_all(work).unwrap();
    // Each run exits 0 or 1 with a diagnostics document, or 3 with one for a package that the
    // compiler rejects as internal (U8001), as some edition 0.5 cases expect; the two editions
    // must then agree byte for byte.
    assert!(
        matches!(output.status.code(), Some(0 | 1 | 3)) && output.stdout.starts_with(DOCUMENT),
        "{} as {to}: status {:?}, stdout {:?}, stderr {:?}",
        package.display(),
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.code(), output.stdout, output.stderr)
}

/// The edition test of the pair `0.5` to `0.6` (ADR 0121 rule 11, as its amendment of
/// 2026-11-06 extends it; #2919, #3462). Every edition `0.5` package of the conformance suite,
/// its `ita.una` moved to edition `0.6`, checks byte-identically: the same exit status and the
/// same `una --json check` stdout and stderr, messages included; but for the packages of
/// `EXPECTED_DIFFERENCES_0_6`, whose diagnostics in edition `0.6` are those of edition `0.5`, in
/// order, with exactly `added` among them and exactly `removed` gone, a `Looser` entry adding
/// none and a `Stricter` entry removing none, and which exit 0 in edition `0.6` when none is
/// left. A rule of edition `0.6` that
/// changes the result of a `0.5` package adds its entry there, with the kind of rule 11 (`New`,
/// `Stricter` or `Looser`), in the pull request that lands it; any other difference fails. Each
/// `Stricter` entry cites the ledger id of its clash (ADR 0121 rule 11) or, for a rule change
/// that no ledger construct carries, the Owner decision that rules it. Linear in the packages,
/// each checked twice.
#[test]
fn every_edition_0_5_package_checks_the_same_in_edition_0_6() {
    let root = conformance();
    let mut all = Vec::new();
    ita_packages(&root, &mut all);
    let cases: Vec<(String, PathBuf)> = all
        .into_iter()
        .filter(|package| {
            std::fs::read_to_string(package.join("ita.una"))
                .unwrap()
                .lines()
                .any(|line| line == ITA_EDITION_0_5)
        })
        .map(|package| {
            let name = package
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            (name, package)
        })
        .collect();
    // The suite has edition 0.5 packages, so an empty sweep cannot pass for a clean one.
    assert!(
        cases.len() > 100,
        "only {} edition 0.5 packages",
        cases.len()
    );
    for Difference06 { case: name, .. } in EXPECTED_DIFFERENCES_0_6 {
        assert!(
            cases.iter().any(|(case, _)| case == name),
            "{name} is not an edition 0.5 package"
        );
    }
    let workers = 4;
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("editions_0_6");
    let results: Vec<(String, Result<(), String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|worker| {
                let cases = &cases;
                let work = scratch.join(format!("w{worker}"));
                scope.spawn(move || {
                    cases
                        .iter()
                        .skip(worker)
                        .step_by(workers)
                        .map(|(name, package)| {
                            let before =
                                ita_output_as(package, &work, ITA_EDITION_0_5, ITA_EDITION_0_5);
                            let after =
                                ita_output_as(package, &work, ITA_EDITION_0_5, ITA_EDITION_0_6);
                            let listed = EXPECTED_DIFFERENCES_0_6
                                .iter()
                                .find(|difference| difference.case == name);
                            let result = if let Some(difference) = listed {
                                listed_difference(difference, &before, &after)
                            } else if before == after {
                                Ok(())
                            } else {
                                Err(format!(
                                    "edition 0.6 exits {:?} with {}, and edition 0.5 exits {:?} with {}",
                                    after.0,
                                    String::from_utf8_lossy(&after.1),
                                    before.0,
                                    String::from_utf8_lossy(&before.1)
                                ))
                            };
                            (name.clone(), result)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap())
            .collect()
    });
    let mut wrong: Vec<String> = results
        .into_iter()
        .filter_map(|(name, result)| result.err().map(|why| format!("{name}: {why}")))
        .collect();
    wrong.sort();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Whether `after`, the output of a package of `EXPECTED_DIFFERENCES_0_6` in edition `0.6`,
/// differs from `before`, its output in edition `0.5`, exactly by `difference`: the diagnostics
/// of `0.6` are those of `0.5`, in order, with exactly `added` among them and exactly `removed`
/// gone; a `Looser` difference adds none and a `Stricter` difference removes none; and edition
/// `0.6` exits 0 when nothing is left.
fn listed_difference(
    difference: &Difference06,
    before: &(Option<i32>, Vec<u8>, Vec<u8>),
    after: &(Option<i32>, Vec<u8>, Vec<u8>),
) -> Result<(), String> {
    if difference.change == Change06::Looser && !difference.added.is_empty() {
        return Err("a looser difference adds no diagnostic".to_owned());
    }
    if difference.change == Change06::Stricter && !difference.removed.is_empty() {
        return Err("a stricter difference removes no diagnostic".to_owned());
    }
    let document_0_5: Value = serde_json::from_slice(&before.1).unwrap();
    let document_0_6: Value = serde_json::from_slice(&after.1).unwrap();
    let mut old = sites(&document_0_5);
    let mut new = sites(&document_0_6);
    let mut missing = Vec::new();
    for (list, wanted, which) in [
        (&mut new, difference.added, "added"),
        (&mut old, difference.removed, "removed"),
    ] {
        for (code, at) in wanted {
            match list.iter().position(|(c, a)| c == code && a == at) {
                Some(index) => {
                    list.remove(index);
                }
                None => missing.push(format!("{which} {code} at {at}")),
            }
        }
    }
    if !missing.is_empty() {
        Err(format!(
            "lacks the listed {}{}",
            missing.join(", "),
            unknowns([("0.5", &document_0_5), ("0.6", &document_0_6)])
        ))
    } else if old != new {
        Err(format!(
            "edition 0.6 reports {new:?} besides the listed diagnostics, and edition 0.5 {old:?}{}",
            unknowns([("0.5", &document_0_5), ("0.6", &document_0_6)])
        ))
    } else if new.is_empty() && after.0 != Some(0) {
        Err(format!(
            "exits {:?} in edition 0.6 with nothing left",
            after.0
        ))
    } else {
        Ok(())
    }
}

/// Runs `una` with `args` in `dir`, with the hermetic environment of these tests.
fn una_in(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(pinned_una::una_with_runtime())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// Every file under `dir`, by its path relative to `dir`, as text.
fn tree(dir: &Path) -> std::collections::BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, out: &mut std::collections::BTreeMap<String, String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = std::fs::read(&path).unwrap();
                out.insert(relative, String::from_utf8_lossy(&bytes).into_owned());
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// Writes `edition`, an `ita.una` edition line, for the edition line of edition `0.4` of the
/// package at `work`.
fn set_ita_edition(work: &Path, edition: &str) {
    let manifest = work.join("ita.una");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let replaced: String = text
        .lines()
        .map(|line| {
            if line == ITA_EDITION_0_4 {
                edition
            } else {
                line
            }
        })
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&manifest, replaced).unwrap();
}

/// The `una.fix/1` document of `una --json fix --tier <tier>` in `work`, and its exit status.
fn fix_at(work: &Path, tier: &str) -> (Option<i32>, Value) {
    let output = una_in(work, &["--json", "fix", "--tier", tier, "."]);
    assert!(
        output.stdout.starts_with(b"{\"schema\":\"una.fix/1\""),
        "{}: status {:?}, stderr {}",
        work.display(),
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    (
        output.status.code(),
        serde_json::from_slice(&output.stdout).unwrap(),
    )
}

/// The code and file of each diagnostic of `document` outside the manifest files, sorted.
fn codes_by_file(document: &Value) -> Vec<(String, String)> {
    let mut codes: Vec<(String, String)> = document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| !MANIFEST_FILES.contains(&d["primary"]["file"].as_str().unwrap_or("")))
        .map(|d| {
            (
                d["code"].as_str().unwrap().to_owned(),
                d["primary"]["file"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    codes.sort();
    codes
}

/// Moves the package at `package` to edition `0.5` with `una fix`, in `work`, and checks the
/// move (ADR 0137 rule 11): a copy kept in edition `0.4` and fixed there gives the same
/// diagnostics, by code and file, and the same status, unless the package differs by design
/// (`listed`), which are compared only for the listing and the second run; the moved package's modules are those of the copy fixed in edition `0.4` with
/// each `let` rewritten by its U7007 repair, comments and layout kept, but where `una fmt`
/// wraps a line the rewrite lengthened; every `let` left is listed, in a file that does not
/// parse; and a second `una fix` changes nothing. A package of `una.toml` is first moved to
/// `ita.una` of edition `0.4`: by `una fix` in edition `0.3`, then `una migrate`.
fn moves_to_0_5(package: &Path, work: &Path, listed: bool) -> Result<(), String> {
    if work.exists() {
        std::fs::remove_dir_all(work).unwrap();
    }
    let (kept, moved) = (work.join("a"), work.join("b"));
    copy_dir(package, &kept);
    if !kept.join("ita.una").is_file() {
        // The path of an earlier edition: edition 0.3 with `una fix`, which writes `test` for
        // `example` (ADR 0105), then `ita.una` of edition 0.4 with `una migrate`.
        let manifest = kept.join("una.toml");
        let text = std::fs::read_to_string(&manifest).unwrap();
        let text: String = text
            .lines()
            .map(|line| {
                if line.starts_with("edition = ") {
                    "edition = \"0.3\""
                } else {
                    line
                }
            })
            .map(|line| format!("{line}\n"))
            .collect();
        std::fs::write(&manifest, text).unwrap();
        fix_at(&kept, "0");
        let output = una_in(&kept, &["migrate", "."]);
        if !kept.join("ita.una").is_file() {
            return Err(format!(
                "una migrate wrote no ita.una: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    copy_dir(&kept, &moved);
    set_ita_edition(&moved, ITA_EDITION_0_5);
    // At tier 1, the default of `una fix` and `una check`: the moved package checks as the one
    // kept, obligations included.
    let (status_0_4, before) = fix_at(&kept, "1");
    let (status_0_5, after) = fix_at(&moved, "1");
    // Idempotent: a second run finds nothing to rewrite and writes nothing.
    let files = tree(&moved);
    let (_, again) = fix_at(&moved, "1");
    if again["applied"] != Value::Array(Vec::new())
        || again["formatted"] != Value::Array(Vec::new())
    {
        return Err(format!(
            "a second una fix applied {} and formatted {}",
            again["applied"], again["formatted"]
        ));
    }
    if tree(&moved) != files {
        return Err("a second una fix changed a file".to_owned());
    }
    // Every `let` left is listed: a U7007 that remains is skipped, in a file that does not
    // parse, or of invalid UTF-8.
    let skipped = after["skipped"].as_array().unwrap();
    for diagnostic in after["diagnostics"].as_array().unwrap() {
        if diagnostic["code"] != "U7007" {
            continue;
        }
        let at = location(&diagnostic["repairs"][0]["edit"]);
        let listed_here = skipped.iter().any(|skip| {
            skip["code"] == "U7007"
                && location(skip) == at
                && matches!(
                    skip["reason"].as_str(),
                    Some("does not parse" | "invalid UTF-8")
                )
        });
        if !listed_here {
            return Err(format!("the U7007 at {at} is left and not listed"));
        }
    }
    if listed {
        return Ok(());
    }
    // The texts: the copy fixed in edition 0.4, moved to edition 0.5 by the repairs of its
    // U7007, but in the files that do not parse, which `una fix` leaves.
    set_ita_edition(&kept, ITA_EDITION_0_5);
    let check = una_in(&kept, &["--json", "check", "--tier", "0", "."]);
    let document: Value = serde_json::from_slice(&check.stdout).unwrap();
    let unparsed: std::collections::BTreeSet<String> = document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| {
            d["code"]
                .as_str()
                .is_some_and(|code| code.starts_with("U0"))
        })
        .map(|d| d["primary"]["file"].as_str().unwrap().to_owned())
        .collect();
    let texts = tree(&kept);
    binding_words_of_0_5(&kept, &check);
    for file in &unparsed {
        if let Some(text) = texts.get(file) {
            std::fs::write(kept.join(file), text).unwrap();
        }
    }
    let differs = |kept: &Path| {
        let (a, b) = (tree(kept), tree(moved.as_path()));
        a.keys()
            .filter(|file| file.ends_with(".una") && file.as_str() != "ita.una")
            .filter(|file| a.get(*file) != b.get(*file))
            .cloned()
            .collect::<Vec<String>>()
    };
    if !differs(&kept).is_empty() {
        // A rewrite that lengthens a line past the canonical width is wrapped by the format.
        una_in(&kept, &["fmt", "."]);
        let left = differs(&kept);
        if !left.is_empty() {
            return Err(format!(
                "the moved modules are not the rewrite of those of edition 0.4: {left:?}"
            ));
        }
    }
    // The U7007 left in edition 0.5 are listed above, in files that do not parse.
    let codes_0_4 = codes_by_file(&before);
    let codes_0_5: Vec<(String, String)> = codes_by_file(&after)
        .into_iter()
        .filter(|(code, _)| code != "U7007")
        .collect();
    if codes_0_4 != codes_0_5 {
        return Err(format!(
            "edition 0.5 after una fix reports {codes_0_5:?}, and edition 0.4 {codes_0_4:?}{}",
            unknowns([("0.4", &before), ("0.5", &after)])
        ));
    }
    if status_0_4 != status_0_5 {
        return Err(format!(
            "una fix exits {status_0_5:?} in edition 0.5 and {status_0_4:?} in edition 0.4"
        ));
    }
    Ok(())
}

/// Every package of edition `0.4` of the repository, and every example, moves to edition `0.5`
/// with `una fix` (ADR 0137 rule 11 and the equivalence of its Conformance, #1629): the
/// conformance corpus, the packages of `tests/serve_runs`, `formal/gen` and `examples`, those
/// of `una.toml` moved to `ita.una` of edition `0.4` first. Each move is checked by
/// [`moves_to_0_5`]. The packages of `EXPECTED_DIFFERENCES_0_5`, which differ by design, are
/// moved and checked for the listing and the second run only. Linear in the packages, each
/// fixed three times at tier 1 and checked once at tier 0.
#[test]
fn every_edition_0_4_package_moves_to_edition_0_5_with_una_fix() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut all = Vec::new();
    for dir in [
        "tests/conformance",
        "tests/serve_runs",
        "formal/gen",
        "examples",
    ] {
        ita_packages(&repo.join(dir), &mut all);
    }
    let mut cases: Vec<(String, PathBuf)> = all
        .into_iter()
        .filter(|package| package.join("src").is_dir())
        .filter(|package| {
            std::fs::read_to_string(package.join("ita.una"))
                .unwrap()
                .lines()
                .any(|line| line == ITA_EDITION_0_4)
        })
        .collect::<Vec<PathBuf>>()
        .into_iter()
        .chain(
            std::fs::read_dir(repo.join("examples"))
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.join("una.toml").is_file() && path.join("src").is_dir()),
        )
        .map(|package| {
            let name = package
                .strip_prefix(&repo)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            (name, package)
        })
        .collect();
    cases.sort();
    assert!(
        cases.iter().any(|(name, _)| name.starts_with("examples/"))
            && cases
                .iter()
                .any(|(name, _)| name.starts_with("tests/conformance/")),
        "no package found"
    );
    let workers = 4;
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("editions_fix_0_5");
    let results: Vec<(String, Result<(), String>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|worker| {
                let cases = &cases;
                let work = scratch.join(format!("w{worker}"));
                scope.spawn(move || {
                    cases
                        .iter()
                        .skip(worker)
                        .step_by(workers)
                        .map(|(name, package)| {
                            let listed =
                                name.strip_prefix("tests/conformance/").is_some_and(|case| {
                                    EXPECTED_DIFFERENCES_0_5
                                        .iter()
                                        .any(|difference| difference.case == case)
                                });
                            (name.clone(), moves_to_0_5(package, &work, listed))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap())
            .collect()
    });
    let mut wrong: Vec<String> = results
        .into_iter()
        .filter_map(|(name, result)| result.err().map(|why| format!("{name}: {why}")))
        .collect();
    wrong.sort();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The manifest and lock files of a package: the diagnostics there are the migration's, not the
/// edition's.
const MANIFEST_FILES: [&str; 4] = ["una.toml", "verification.lock", "ita.una", "ita.lock"];

/// The code and `file:line:col` of each diagnostic of `document` outside the manifest files.
fn sites_outside_manifest(document: &Value) -> Vec<(String, String)> {
    document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| !MANIFEST_FILES.contains(&d["primary"]["file"].as_str().unwrap_or("")))
        .map(|d| {
            (
                d["code"].as_str().unwrap().to_owned(),
                location(&d["primary"]),
            )
        })
        .collect()
}

/// Checks `package` in edition `0.3`, then a fresh copy moved to edition `0.4` by `una migrate`,
/// and compares their diagnostics outside the manifest files: those of `0.4` must be those of
/// `0.3`, in order, with exactly `added` among them and exactly `removed` gone.
fn compare_migrated(
    package: &Path,
    work: &Path,
    added: &[(&str, &str)],
    removed: &[(&str, &str)],
) -> Result<(), String> {
    let (_, before, _) = check_as(package, work, EDITION_0_3);
    let before: Value = serde_json::from_slice(&before).unwrap();
    if work.exists() {
        std::fs::remove_dir_all(work).unwrap();
    }
    copy_dir(package, work);
    let una = |args: &[&str]| {
        Command::new(pinned_una::una_with_runtime())
            .env("HOME", env!("CARGO_TARGET_TMPDIR"))
            .env_remove("UNA_PROOF_KEY")
            .args(args)
            .current_dir(work)
            .output()
            .unwrap()
    };
    // A case's directory name with `__` is not a package name: `una migrate` takes the name the
    // conformance runner's test names use, with each `__` folded to `_`.
    let directory = package.file_name().unwrap().to_string_lossy().into_owned();
    let migrated = if directory.contains("__") {
        una(&["migrate", ".", "--name", &directory.replace("__", "_")])
    } else {
        una(&["migrate", "."])
    };
    let result = match migrated.status.code() {
        Some(0) => {
            let checked = una(&["--json", "check", "."]);
            assert!(
                expected_status(package, checked.status.code())
                    && checked.stdout.starts_with(DOCUMENT),
                "{} migrated: status {:?}, stdout {:?}, stderr {:?}",
                package.display(),
                checked.status.code(),
                String::from_utf8_lossy(&checked.stdout),
                String::from_utf8_lossy(&checked.stderr)
            );
            let after: Value = serde_json::from_slice(&checked.stdout).unwrap();
            let mut gained = sites_outside_manifest(&after);
            let mut missing = Vec::new();
            for (code, at) in added {
                match gained.iter().position(|(c, a)| c == code && a == at) {
                    Some(index) => {
                        gained.remove(index);
                    }
                    None => missing.push(format!("{code} at {at}")),
                }
            }
            let mut kept = sites_outside_manifest(&before);
            for (code, at) in removed {
                match kept.iter().position(|(c, a)| c == code && a == at) {
                    Some(index) => {
                        kept.remove(index);
                    }
                    None => missing.push(format!(
                        "{code} at {at} (removed, but edition 0.3 lacks it)"
                    )),
                }
            }
            // The migration rewrites the modules in the canonical form of edition 0.4, which
            // changes only white space: each site of edition 0.3 is at the same character.
            let mut rewritten = Vec::new();
            for module in modules(&package.join("src")) {
                let relative = module.strip_prefix(package).unwrap().to_path_buf();
                let old = std::fs::read_to_string(&module).unwrap();
                let new = std::fs::read_to_string(work.join(&relative)).unwrap();
                if !old
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .eq(new.chars().filter(|c| !c.is_whitespace()))
                {
                    rewritten.push(relative.to_string_lossy().replace('\\', "/"));
                }
            }
            if CANONICALIZED_BY_MIGRATE
                .iter()
                .any(|name| package.ends_with(name))
            {
                std::fs::remove_dir_all(work).unwrap();
                return if rewritten.is_empty() {
                    Err("listed as rewritten, but una migrate changes only white space".to_owned())
                } else {
                    Ok(())
                };
            }
            if !rewritten.is_empty() {
                missing.push(format!(
                    "una migrate changed more than white space in {rewritten:?}"
                ));
            }
            for (_, at) in &mut kept {
                let file = at.rsplitn(3, ':').nth(2).unwrap_or("").to_owned();
                if let (Ok(old), Ok(new)) = (
                    std::fs::read_to_string(package.join(&file)),
                    std::fs::read_to_string(work.join(&file)),
                ) && old != new
                {
                    *at = moved(at, &old, &new);
                }
            }
            if !missing.is_empty() {
                Err(format!(
                    "edition 0.4 lacks the listed {}{}",
                    missing.join(", "),
                    unknowns([("0.3", &before), ("0.4", &after)])
                ))
            } else if gained != kept {
                Err(format!(
                    "edition 0.4 reports {gained:?} besides the listed diagnostics, and edition 0.3 {kept:?}{}",
                    unknowns([("0.3", &before), ("0.4", &after)])
                ))
            } else {
                Ok(())
            }
        }
        // A refusal: only a package whose manifest edition 0.3 already reports, in any of the
        // manifest files, as a package that has both `una.toml` and `ita.una`.
        Some(2)
            if before["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| MANIFEST_FILES.contains(&d["primary"]["file"].as_str().unwrap_or(""))) =>
        {
            if added.is_empty() && removed.is_empty() {
                Ok(())
            } else {
                Err("listed, but una migrate refuses its manifest".to_owned())
            }
        }
        // A refusal by design: a package of `REFUSED_BY_MIGRATE`, refused with its reason.
        Some(2)
            if REFUSED_BY_MIGRATE.iter().any(|(name, why)| {
                package.ends_with(name) && String::from_utf8_lossy(&migrated.stderr).contains(why)
            }) =>
        {
            if added.is_empty() && removed.is_empty() {
                Ok(())
            } else {
                Err("listed, but una migrate refuses its manifest".to_owned())
            }
        }
        other => Err(format!(
            "una migrate exits {other:?}: {}",
            String::from_utf8_lossy(&migrated.stderr)
        )),
    };
    std::fs::remove_dir_all(work).unwrap();
    result
}

/// The `.una` files under `dir`, recursively, in a stable order.
fn modules(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    let mut paths: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            found.extend(modules(&path));
        } else if path.extension().is_some_and(|extension| extension == "una") {
            found.push(path);
        }
    }
    found
}

/// The site `at`, `file:line:col` of the text `old`, at the same character of `new`, which
/// differs from `old` in white space only: the character there is the one with as many
/// characters that are not white space before it. Columns count Unicode scalar values.
fn moved(at: &str, old: &str, new: &str) -> String {
    let mut parts = at.rsplitn(3, ':');
    let (Some(col), Some(line), Some(file)) = (parts.next(), parts.next(), parts.next()) else {
        return at.to_owned();
    };
    let (Ok(line), Ok(col)) = (line.parse::<usize>(), col.parse::<usize>()) else {
        return at.to_owned();
    };
    // The number of characters that are not white space before the site in `old`.
    let mut before = 0;
    for (index, text) in old.split('\n').enumerate() {
        if index + 1 < line {
            before += text.chars().filter(|c| !c.is_whitespace()).count();
        } else {
            before += text
                .chars()
                .take(col.saturating_sub(1))
                .filter(|c| !c.is_whitespace())
                .count();
            break;
        }
    }
    let mut seen = 0;
    for (index, text) in new.split('\n').enumerate() {
        for (column, c) in text.chars().enumerate() {
            if c.is_whitespace() {
                continue;
            }
            if seen == before {
                return format!("{file}:{}:{}", index + 1, column + 1);
            }
            seen += 1;
        }
    }
    at.to_owned()
}

/// The `file:line:col` of a location of the JSON documents.
fn location(at: &Value) -> String {
    let file = at["file"].as_str().unwrap();
    let start = &at["start"];
    format!("{file}:{}:{}", start["line"], start["col"])
}

fn sites(document: &Value) -> Vec<(String, String)> {
    document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["code"].as_str().unwrap().to_owned(),
                location(&d["primary"]),
            )
        })
        .collect()
}

/// A line for each U5002 of the `documents` of a comparison that failed, each document named by
/// its edition: where the obligation is in that edition's modules, and the diagnostic's message,
/// which ends with the reason that the solver gave. Empty when no obligation is unknown.
fn unknowns(documents: [(&str, &Value); 2]) -> String {
    let mut lines = String::new();
    for (edition, document) in documents {
        for diagnostic in document["diagnostics"].as_array().unwrap() {
            if diagnostic["code"] == "U5002" {
                lines.push_str(&format!(
                    "\n  edition {edition}, U5002 at {}: {}",
                    location(&diagnostic["primary"]),
                    diagnostic["message"].as_str().unwrap()
                ));
            }
        }
    }
    lines
}

/// The message of a comparison that fails names the reason of each unknown obligation, here the
/// step budget, on the side that reports it, and adds nothing when no obligation is unknown.
#[test]
fn a_failed_comparison_shows_the_reason_of_an_unknown_obligation() {
    let work = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("editions_unknown_reason");
    if work.exists() {
        std::fs::remove_dir_all(&work).unwrap();
    }
    copy_dir(
        &conformance().join("verification/step_budget_unknown"),
        &work,
    );
    let output = una_in(&work, &["--json", "check", "."]);
    std::fs::remove_dir_all(&work).unwrap();
    let unknown: Value = serde_json::from_slice(&output.stdout).unwrap();
    let clean = serde_json::json!({ "diagnostics": [] });
    let shown = unknowns([("0.3", &unknown), ("0.4", &clean)]);
    assert!(
        shown.starts_with("\n  edition 0.3, U5002 at src/budget.una:")
            && shown
                .lines()
                .skip(1)
                .all(|line| line.contains(" could not be proven (") && line.ends_with(')')),
        "{shown}"
    );
    assert_eq!(unknowns([("0.3", &clean), ("0.4", &clean)]), "");
}

/// A dependency of edition 0.4 under a root of edition 0.5 is read under its own edition (ADR
/// 0122 rules 48 and 49): its `let` bindings check, and its diagnostics keep the words of edition
/// 0.4 (ADR 0137 rule 10, review of #2258, H1).
#[test]
fn a_dependency_of_edition_0_4_keeps_its_words_under_a_root_of_edition_0_5() {
    for (case, expected) in [
        ("project/ita_path_dep_0_4_in_0_5", None),
        (
            "project/ita_path_dep_0_4_in_0_5_error",
            Some(
                "`both` is not editable; declare it `let edit both`, or the parameter `edit both`",
            ),
        ),
    ] {
        let output = Command::new(pinned_una::una_with_runtime())
            .env("HOME", env!("CARGO_TARGET_TMPDIR"))
            .env_remove("UNA_PROOF_KEY")
            .args(["--json", "check", "."])
            .current_dir(conformance().join(case))
            .output()
            .unwrap();
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        let messages: Vec<&str> = document["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["message"].as_str().unwrap())
            .collect();
        match expected {
            None => assert!(messages.is_empty(), "{case}: {messages:?}"),
            Some(message) => assert_eq!(messages, [message], "{case}"),
        }
    }
}

/// A package that writes constructs of an edition and that the conformance suite does not hold
/// as a package of the edition before: its result there, and none in the construct's edition.
struct NewPackage {
    /// The constructs it writes.
    constructs: &'static [Construct],
    /// Its text.
    source: Source,
    /// Every diagnostic of the edition before, at tier 0, in reporting order.
    before: &'static [(&'static str, &'static str)],
}

/// The text of a [`NewPackage`].
enum Source {
    /// A module `src/m.una`, the sections of `ita.una` it needs, and those of `una.toml` that
    /// would say the same before edition `0.4`.
    Module {
        ita: &'static str,
        toml: &'static str,
        module: &'static str,
    },
    /// A package of the conformance suite in the construct's edition. In the edition before only
    /// the edition line of its `ita.una` changes.
    Conformance(&'static str),
}

/// The `New` packages of the constructs that no package of `EXPECTED_DIFFERENCES_0_4` and
/// `EXPECTED_DIFFERENCES_0_5` writes, or that only a name of theirs stands for there.
const NEW_PACKAGES: &[NewPackage] = &[
    NewPackage {
        constructs: &[Construct::Diverges],
        source: Source::Module {
            ita: "",
            toml: "",
            module: "module m

pub watched(rounds: Int) -> Int
  diverges
=
  rounds + 1
",
        },
        before: &[("U0101", "src/m.una:4:3")],
    },
    // A `for ever` needs `diverges`, which edition 0.3 refuses first.
    NewPackage {
        constructs: &[Construct::Diverges, Construct::ForEver, Construct::StopSkip],
        source: Source::Module {
            ita: "",
            toml: "",
            module: "module m

pub drained(queued: Int) -> Int
  diverges
=
  let edit left = queued
  for ever
    stop when left < 1
    left = left - 1
  left
",
        },
        before: &[("U0101", "src/m.una:4:3")],
    },
    NewPackage {
        constructs: &[
            Construct::Diverges,
            Construct::ForEverWithin,
            Construct::StdTime,
        ],
        source: Source::Module {
            ita: "",
            toml: "",
            module: "module m

import std.time (second)

pub polls() -> Int
  diverges
=
  let edit count = 0
  for ever within 2 * second
    count = count + 1
  count
",
        },
        before: &[("U1001", "src/m.una:3:8"), ("U0101", "src/m.una:6:3")],
    },
    NewPackage {
        constructs: &[Construct::Drive],
        source: Source::Module {
            ita: "\ndrive\n  module m\n  ticks 16\n",
            toml: "\n[drive]\nmodule = \"m\"\nticks = 16\n",
            module: "module m

import std.drive (Tick)

pub init() -> Int = 0

pub step(edit missed: Int, input: Tick) -> Unit
=
  missed = missed + input.missed
",
        },
        before: &[
            ("U1001", "src/m.una:3:8"),
            ("U1001", "src/m.una:7:35"),
            ("U7002", "una.toml:6:2"),
        ],
    },
    NewPackage {
        constructs: &[Construct::StdTime],
        source: Source::Module {
            ita: "",
            toml: "",
            module: "module m

import std.time (Millisecond, second)

pub lease() -> Int of Millisecond = 30 * second
",
        },
        before: &[
            ("U1001", "src/m.una:3:8"),
            ("U2029", "src/m.una:5:23"),
            ("U1001", "src/m.una:5:42"),
        ],
    },
    NewPackage {
        constructs: &[Construct::GrantLimits],
        source: Source::Module {
            ita: "\nrun\n  grants\n    http \"https://api.example.com\" get\n      at most 1 per minute\n",
            toml: "\n[run]\ngrants = [\"http:https://api.example.com get at most 1 per minute\"]\n",
            module: "module m

pub retries() -> Int = 3
",
        },
        before: &[("U7002", "una.toml:7:11")],
    },
    NewPackage {
        constructs: &[Construct::HttpServer, Construct::Serve],
        source: Source::Module {
            ita: "\nrun\n  grants\n    serve \"http://127.0.0.1:8080\"\n\nserve\n  module m\n",
            toml: "\n[serve]\nmodule = \"m\"\n",
            module: "module m

import std.host (Reply, Request)

pub handle(request: internal Request) -> internal Reply = Reply(status: 204, headers: [], body: \"\")
",
        },
        before: &[
            ("U1001", "src/m.una:3:18"),
            ("U1001", "src/m.una:3:25"),
            ("U7002", "una.toml:6:2"),
        ],
    },
    // The project files themselves: an `ita.una` that names edition 0.3 is refused as a whole,
    // so its lock and its `needs` have no diagnostic of their own.
    NewPackage {
        constructs: &[
            Construct::ItaManifest,
            Construct::ItaLock,
            Construct::Needs,
        ],
        source: Source::Conformance("project/ita_path_dep"),
        before: &[("U7008", "ita.una:3:11")],
    },
    NewPackage {
        constructs: &[Construct::MapUpdate],
        source: Source::Module {
            ita: "",
            toml: "",
            module: "module m

pub counted(edit visits: Map[Text, Int], page: Text) -> Unit
=
  edit visits.update(key: page, initial: 0, change: fn(count: Int) -> count + 1)
",
        },
        before: &[("U1001", "src/m.una:5:15")],
    },
    NewPackage {
        constructs: &[Construct::Dense, Construct::Sum],
        source: Source::Module {
            ita: "",
            toml: "",
            module: "module m

pub exposure(positions: Array[F64]) -> F64 = positions.sum()
",
        },
        before: &[("U2002", "src/m.una:3:25"), ("U2001", "src/m.una:3:46")],
    },
    NewPackage {
        constructs: &[Construct::Dense, Construct::Dot, Construct::ArgumentLabels],
        source: Source::Module {
            ita: "",
            toml: "",
            module: "module m

pub weighted(prices: Array[F64], weights: Array[F64]) -> F64 = prices.dot(with: weights)
",
        },
        before: &[("U0101", "src/m.una:3:75")],
    },
    NewPackage {
        constructs: &[
            Construct::Dense,
            Construct::MatrixKernels,
            Construct::ArgumentLabels,
        ],
        source: Source::Module {
            ita: "",
            toml: "",
            module: "module m

pub accumulated(edit total: Matrix[F64], left: Matrix[F64], right: Matrix[F64]) -> Unit
=
  edit total.add_product(of: left, and: right)
",
        },
        before: &[("U0101", "src/m.una:5:36")],
    },
    NewPackage {
        constructs: &[Construct::SimdName],
        source: Source::Module {
            ita: "",
            toml: "",
            module: "module m

pub lanes(simd: Int) -> Int = simd * 2
",
        },
        before: &[("U0103", "src/m.una:3:11"), ("U0103", "src/m.una:3:31")],
    },
];

impl NewPackage {
    /// The edition of its constructs, which is one.
    fn edition(&self) -> Edition {
        let edition = self.constructs[0].entry().edition;
        for construct in self.constructs {
            assert_eq!(construct.entry().edition, edition, "{construct:?}");
        }
        edition
    }

    /// Writes it at `root`, as a package of `edition`.
    fn write(&self, root: &Path, edition: Edition) {
        match self.source {
            Source::Module { ita, toml, module } => {
                std::fs::create_dir_all(root.join("src")).unwrap();
                let sections = if edition >= Edition::V0_4 { ita } else { toml };
                write_project(root, edition, sections);
                std::fs::write(root.join("src/m.una"), module).unwrap();
            }
            Source::Conformance(case) => {
                copy_dir(&conformance().join(case), root);
                set_ita_edition(root, &format!("  edition {}", edition.name()));
            }
        }
    }
}

/// The `code file:line:col` of each diagnostic of `package` in `edition`, checked at tier 0 in
/// this process.
fn new_package_as(package: &NewPackage, index: usize, edition: Edition) -> Vec<String> {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "editions-new-{}-{index}-{}",
        std::process::id(),
        edition.name()
    ));
    package.write(&root, edition);
    let checked = una_cli::check(&root, una_cli::Tier::Zero).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    checked
        .diagnostics
        .iter()
        .map(|d| {
            let at = &d.primary;
            format!("{} {}:{}:{}", d.code, at.file, at.start.line, at.start.col)
        })
        .collect()
}

/// Every package of `NEW_PACKAGES` has its diagnostics in the edition before its constructs, and
/// none in theirs.
#[test]
fn every_new_package_is_refused_before_its_edition_and_accepted_in_it() {
    let mut wrong = Vec::new();
    for (index, package) in NEW_PACKAGES.iter().enumerate() {
        let after = package.edition();
        let pair = if after == Edition::V0_4 {
            TO_0_4
        } else {
            TO_0_5
        };
        assert_eq!(pair.after, after);
        assert!(!package.before.is_empty());
        let mut wanted: Vec<String> = package
            .before
            .iter()
            .map(|(code, at)| format!("{code} {at}"))
            .collect();
        let mut found = new_package_as(package, index, pair.before);
        wanted.sort();
        found.sort();
        if found != wanted {
            wrong.push(format!(
                "{:?} in edition {}: {found:?}, not {wanted:?}",
                package.constructs,
                pair.before.name()
            ));
        }
        let found = new_package_as(package, index, after);
        if !found.is_empty() {
            wrong.push(format!(
                "{:?} in edition {}: {found:?}",
                package.constructs,
                after.name()
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The two pairs with their differences.
const DIFFERENCES: [(Pair, &[Difference]); 2] = [
    (TO_0_4, EXPECTED_DIFFERENCES_0_4),
    (TO_0_5, EXPECTED_DIFFERENCES_0_5),
];

/// What is wrong with the kind of `difference`, a package of the pair whose later edition adds
/// the ledger entries `entries`.
fn kind_problem(difference: &Difference, entries: &[&Entry]) -> Option<String> {
    let clash = |id: &str| {
        entries
            .iter()
            .flat_map(|entry| entry.clashes)
            .find(|clash| clash.id == id)
    };
    let adds = |code: &str| difference.added.iter().any(|(added, _)| *added == code);
    match &difference.change {
        Change::New(constructs) => {
            if constructs.is_empty() || difference.removed.is_empty() {
                return Some("a new package names its constructs, refused before".to_owned());
            }
            constructs
                .iter()
                .find(|construct| !entries.iter().any(|entry| entry.id == **construct))
                .map(|construct| format!("{construct:?} is of another edition"))
        }
        Change::Stricter(_) if difference.added.is_empty() => {
            Some("a stricter difference adds a diagnostic".to_owned())
        }
        Change::Stricter(Cause::Record(record)) => record
            .is_empty()
            .then(|| "a stricter difference cites its rule".to_owned()),
        Change::Stricter(Cause::Ledger(ids)) => {
            if ids.is_empty() {
                return Some("a stricter difference cites its clash".to_owned());
            }
            ids.iter().find_map(|id| {
                let Some(clash) = clash(id) else {
                    return Some(format!("`{id}` is no clash of the later edition"));
                };
                let code = clashes::first_code(clash.diagnostic);
                (!code.is_some_and(adds)).then(|| format!("`{id}` says {code:?}, not added here"))
            })
        }
        Change::Looser(rule) => {
            if rule.is_empty() || difference.removed.is_empty() {
                return Some("a looser difference removes a diagnostic, by a rule".to_owned());
            }
            None
        }
    }
}

#[test]
fn every_difference_has_the_kind_its_diagnostics_show() {
    let mut wrong = Vec::new();
    for (pair, differences) in DIFFERENCES {
        let entries: Vec<&Entry> = pair.added().collect();
        for difference in differences {
            if let Some(why) = kind_problem(difference, &entries) {
                wrong.push(format!("{}: {why}", difference.case));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The constructs that a `New` package of `pair` writes, and the clashes that a `Stricter`
/// package cites or a generated program shows.
fn covered(pair: Pair) -> (BTreeSet<Construct>, BTreeSet<&'static str>) {
    let mut constructs: BTreeSet<Construct> = NEW_PACKAGES
        .iter()
        .flat_map(|package| package.constructs)
        .copied()
        .collect();
    let mut ids = clashes::generated_clashes(pair);
    for (_, differences) in DIFFERENCES.iter().filter(|(of, _)| of.after == pair.after) {
        for difference in *differences {
            match &difference.change {
                Change::New(written) => constructs.extend(*written),
                Change::Stricter(Cause::Ledger(cited)) => ids.extend(*cited),
                Change::Stricter(Cause::Record(_)) | Change::Looser(_) => {}
            }
        }
    }
    (constructs, ids)
}

/// The entries with no `New` package among `constructs`, and the clashes of `entries` that are
/// not among `ids` (ADR 0121 rule 11, "Coverage").
fn uncovered(
    entries: &[&Entry],
    constructs: &BTreeSet<Construct>,
    ids: &BTreeSet<&str>,
) -> Vec<String> {
    let mut problems = Vec::new();
    for entry in entries {
        if !constructs.contains(&entry.id) {
            problems.push(format!(
                "the ledger entry `{}` has no `New` package: add one to `NEW_PACKAGES`",
                entry.name
            ));
        }
        for clash in entry.clashes {
            if !ids.contains(clash.id) {
                problems.push(format!(
                    "the clash `{}` has neither a `Stricter` package nor a generated program",
                    clash.id
                ));
            }
        }
    }
    problems
}

#[test]
fn every_ledger_entry_has_a_new_package_and_every_clash_a_case() {
    for pair in [TO_0_4, TO_0_5] {
        let entries: Vec<&Entry> = pair.added().collect();
        assert!(!entries.is_empty());
        let (constructs, ids) = covered(pair);
        let problems = uncovered(&entries, &constructs, &ids);
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}

/// The coverage check fails for each entry without its package, and for each clash without its
/// case.
#[test]
fn a_ledger_entry_or_a_clash_without_its_case_fails_the_coverage() {
    for pair in [TO_0_4, TO_0_5] {
        let entries: Vec<&Entry> = pair.added().collect();
        let (constructs, ids) = covered(pair);
        for entry in &entries {
            let mut fewer = constructs.clone();
            fewer.remove(&entry.id);
            let problems = uncovered(&entries, &fewer, &ids);
            assert_eq!(problems.len(), 1, "{problems:#?}");
            assert!(problems[0].contains(entry.name), "{problems:#?}");
            for clash in entry.clashes {
                let mut fewer = ids.clone();
                fewer.remove(clash.id);
                let problems = uncovered(&entries, &constructs, &fewer);
                assert_eq!(problems.len(), 1, "{problems:#?}");
                assert!(problems[0].contains(clash.id), "{problems:#?}");
            }
        }
    }
}

/// The check of the kinds fails for a kind that the diagnostics do not show.
#[test]
fn a_difference_of_the_wrong_kind_fails_the_check() {
    let entries: Vec<&Entry> = TO_0_4.added().collect();
    let wrong = |change: Change, part: &str| {
        let difference = Difference {
            case: "syntax/long_running_words_in_0_3",
            change,
            added: &[("U0103", "src/words03.una:8:7")],
            removed: &[],
        };
        let problem = kind_problem(&difference, &entries).unwrap_or_default();
        assert!(problem.contains(part), "`{problem}` has no `{part}`");
    };
    wrong(Change::New(&[Construct::Diverges]), "refused before");
    wrong(Change::Looser("ADR 0116 rule 0"), "removes a diagnostic");
    wrong(
        Change::Stricter(Cause::Ledger(&["0137-const-name"])),
        "no clash of the later edition",
    );
    wrong(
        Change::Stricter(Cause::Ledger(&["0117-rate-limited-when"])),
        "not added here",
    );
    wrong(Change::Stricter(Cause::Ledger(&[])), "cites its clash");
}
