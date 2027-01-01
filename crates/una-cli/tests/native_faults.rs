//! Canaries of the operations that both engines fault on at a value their obligation or
//! precondition excludes (#2461, lane S): a narrowing conversion out of range, `div` and `mod`
//! by zero on `Int` and on a fixed-width type, a `Decimal` divided by zero, a fixed-width shift
//! outside the width, and `rescale_exact` dropping a nonzero digit; and (#2482) a result of
//! `+`, `-`, `*`, `div`, `mod` or unary `-` outside its fixed-width type, `I64` minimum
//! divided by `-1` among them; and a negative length of a dense constructor or of `reshape`.
//!
//! A verified program never reaches one, so each canary is built only for this test: `una run`
//! and `una build` of the test build of `una` take a stand-in solver child (the test hooks,
//! `UNA_SOLVER_STAND_IN`, ADR 0124) that answers `unsat` to every query, so every obligation
//! counts as proven, as a wrong proof would make it (#2460 showed one can reach native code).
//! The interpreter and the executable of `una build` (Cranelift, without `--release`) must then
//! give the same output, the same U8001 with the interpreter's message, and exit code 3, and
//! nothing after the operation runs. Each canary has a twin inside its range that runs on, so
//! a test that faults too eagerly fails as well. Accepted ADR 0112: division checks stay in every
//! build.
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;
#[path = "common/stand_in.rs"]
mod stand_in;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use native_build::{hooked_una, root, runtime};

/// The stand-in solver child that proves everything: it writes the handshake it is given,
/// reads the query and answers `unsat`.
///
/// Every test of this binary is a thread of one process, so the file is created once per
/// process (#2495: threads that staged it under the same name renamed it from under each
/// other). It is written under a name of its own and renamed into place, so that no process
/// can execute the file while it is still open for writing ("text file busy", #286).
fn lying_solver() -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    static SOLVER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    SOLVER
        .get_or_init(|| {
            let bin = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-faults-solver");
            std::fs::create_dir_all(&bin).unwrap();
            let solver = bin.join("z3");
            let staged = bin.join(format!("z3.staged-{}", std::process::id()));
            std::fs::write(
                &staged,
                "#!/bin/sh\necho \"$1\"\ncat > /dev/null\necho unsat\n",
            )
            .unwrap();
            std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::rename(&staged, &solver).unwrap();
            solver
        })
        .clone()
}

/// A package of edition 0.5 named `name` whose module `m` is `module`, run with `console`.
fn package(name: &str, module: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("native-faults")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        format!(
            "ita {}\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry m\n  grants\n    console\n",
            name.replace('-', "_")
        ),
    )
    .unwrap();
    std::fs::copy(
        root().join("tests/conformance/runtime/decimal_run/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/m.una"), module).unwrap();
    dir
}

/// The runtime library beside the test build of `una`, which [`runtime`] builds.
fn runtime_library() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_una"))
        .parent()
        .unwrap()
        .join("libuna_rt.a")
}

/// `una ARGS` in `dir` with the lying solver and an empty proof cache, run again while the
/// stand-in misses its handshake window on a loaded machine (#1573).
fn una_lying(dir: &Path, args: &[&str]) -> Output {
    let solver = lying_solver();
    let mut late = 0;
    loop {
        let _ = std::fs::remove_dir_all(dir.join(".una"));
        let output = Command::new(hooked_una())
            .env("HOME", env!("CARGO_TARGET_TMPDIR"))
            .env_remove("UNA_PROOF_KEY")
            .env("UNA_SOLVER_STAND_IN", &solver)
            // The held `una` lies outside the target directory, so the runtime that `runtime`
            // built beside `CARGO_BIN_EXE_una` is named.
            .env("UNA_RT_LIB", runtime_library())
            .env("NO_COLOR", "1")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains(stand_in::LATE) && late + 1 < stand_in::ATTEMPTS {
            late += 1;
            continue;
        }
        return output;
    }
}

/// Runs `module` in the interpreter and as an executable of `una build`: both print `before`
/// and the lines of `printed`, then, with `message`, stop with U8001 and exit code 3, and
/// print nothing more; with no `message`, both complete with exit code 0.
fn agree(name: &str, module: &str, printed: &str, message: Option<&str>) {
    runtime();
    let dir = package(name, module);
    let run = una_lying(&dir, &["run", "."]);
    let exe = dir.join("canary");
    let built = una_lying(&dir, &["build", ".", "--out", exe.to_str().unwrap()]);
    assert!(
        built.status.success(),
        "{name}: una build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let native = Command::new(&exe).current_dir(&dir).output().unwrap();
    let expected = format!("before\n{printed}");
    for (engine, output) in [("interpreter", &run), ("native", &native)] {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(stdout, expected, "{name}, {engine}: {stderr}");
        match message {
            Some(message) => {
                assert_eq!(output.status.code(), Some(3), "{name}, {engine}: {stderr}");
                assert!(stderr.contains("U8001"), "{name}, {engine}: {stderr}");
                assert!(
                    stderr.contains(&format!("evaluation stopped: {message}")),
                    "{name}, {engine}: {stderr}"
                );
            }
            None => assert_eq!(output.status.code(), Some(0), "{name}, {engine}: {stderr}"),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A module whose `main` prints `before`, then each of `lines`, `@console.print` arguments, in
/// turn, with `helpers` above it.
fn module(helpers: &str, lines: &[&str]) -> String {
    let mut text = format!(
        "module m\n\n{helpers}\npub main() -> Unit\n  uses @console: Console[print]\n=\n  @console.print(\"before\")\n"
    );
    for line in lines {
        text.push_str(&format!("  @console.print({line})\n"));
    }
    text
}

const NARROW: &str = "narrow(x: Int) -> U8 = x.to_u8()\n\nwide(x: Int) -> I64 = x.to_i64()\n\nunsigned(x: Int) -> U64 = x.to_u64()\n";

#[test]
fn a_narrowing_conversion_out_of_range_faults_in_both_engines() {
    let fault = "`to_u8` of a value outside `U8`, which an `overflow` obligation excludes";
    agree(
        "narrow-over",
        &module(NARROW, &["\"{narrow(255)}\"", "\"{narrow(256)}\""]),
        "255\n",
        Some(fault),
    );
    agree(
        "narrow-under",
        &module(NARROW, &["\"{narrow(-1)}\""]),
        "",
        Some(fault),
    );
    // `I64` and `U64` pass the small integers: a big integer inside them converts, one outside
    // faults, on the runtime's path.
    agree(
        "wide-inside",
        &module(
            NARROW,
            &[
                "\"{wide(9223372036854775807)}\"",
                "\"{wide(-9223372036854775808)}\"",
                "\"{unsigned(18446744073709551615)}\"",
            ],
        ),
        "9223372036854775807\n-9223372036854775808\n18446744073709551615\n",
        None,
    );
    agree(
        "wide-over",
        &module(NARROW, &["\"{wide(9223372036854775808)}\""]),
        "",
        Some("`to_i64` of a value outside `I64`, which an `overflow` obligation excludes"),
    );
    agree(
        "unsigned-under",
        &module(NARROW, &["\"{unsigned(-1)}\""]),
        "",
        Some("`to_u64` of a value outside `U64`, which an `overflow` obligation excludes"),
    );
    agree(
        "unsigned-big-over",
        &module(NARROW, &["\"{unsigned(18446744073709551616)}\""]),
        "",
        Some("`to_u64` of a value outside `U64`, which an `overflow` obligation excludes"),
    );
}

const DIVIDE: &str = "quotient(x: Int, y: Int) -> Int = x / y\n\nleft(x: Int, y: Int) -> Int = x mod y\n\nnarrow_quotient(x: U32, y: U32) -> U32 = x / y\n\nnarrow_left(x: I8, y: I8) -> I8 = x mod y\n";

#[test]
fn div_and_mod_by_zero_fault_in_both_engines() {
    let div = "`div` by zero, which a proof obligation excludes once tier 1 verifies it";
    let rem = "`mod` by zero, which a proof obligation excludes once tier 1 verifies it";
    agree(
        "int-div",
        &module(
            DIVIDE,
            &["\"{quotient(-7, y: 2)}\"", "\"{quotient(7, y: 0)}\""],
        ),
        "-4\n",
        Some(div),
    );
    agree(
        "int-mod",
        &module(DIVIDE, &["\"{left(-7, y: 2)}\"", "\"{left(7, y: 0)}\""]),
        "1\n",
        Some(rem),
    );
    // A big dividend takes the runtime's path; the divisor is still tested first.
    agree(
        "big-div",
        &module(DIVIDE, &["\"{quotient(100000000000000000000000, y: 0)}\""]),
        "",
        Some(div),
    );
    agree(
        "fixed-div",
        &module(
            DIVIDE,
            &[
                "\"{narrow_quotient(4000000000, y: 3)}\"",
                "\"{narrow_quotient(4000000000, y: 0)}\"",
            ],
        ),
        "1333333333\n",
        Some(div),
    );
    agree(
        "fixed-mod",
        &module(
            DIVIDE,
            &["\"{narrow_left(-7, y: 3)}\"", "\"{narrow_left(5, y: 0)}\""],
        ),
        "2\n",
        Some(rem),
    );
}

#[test]
fn a_division_by_zero_in_a_task_stops_the_run_in_both_engines() {
    // In native code the fault stops its task, and the block ends the run with the abort, as
    // at any other abort of a task; nothing after the block runs.
    let module = format!(
        "module m\n\n{DIVIDE}\npub main() -> Unit\n  uses @console: Console[print]\n=\n  @console.print(\"before\")\n  together\n    const a = quotient(8, y: 2)\n    const b = quotient(7, y: 0)\n  @console.print(\"{{a}} {{b}}\")\n"
    );
    agree(
        "int-div-task",
        &module,
        "",
        Some("`div` by zero, which a proof obligation excludes once tier 1 verifies it"),
    );
}

const DECIMAL: &str = "share(x: Decimal[2], y: Decimal[2]) -> Decimal[2] = x.divide(by: y, scale: 2, rounding: TowardZero)\n\nleft(x: Decimal[2], y: Decimal[2]) -> Decimal[2] = x.remainder(by: y, scale: 0)\n";

#[test]
fn a_decimal_divided_by_zero_faults_in_both_engines() {
    let fault = "a decimal divided by zero, which its `division` obligation excludes";
    agree(
        "decimal-divide",
        &module(
            DECIMAL,
            &["\"{share(19.99, y: 3.00)}\"", "\"{share(19.99, y: 0.00)}\""],
        ),
        "6.66\n",
        Some(fault),
    );
    agree(
        "decimal-remainder",
        &module(
            DECIMAL,
            &["\"{left(19.99, y: 3.00)}\"", "\"{left(19.99, y: 0.00)}\""],
        ),
        "1.99\n",
        Some(fault),
    );
}

const SHIFT: &str = "right(x: U8, n: Int) -> U8 = x.shift_right(by: n)\n\nleft(x: I32, n: Int) -> I32 = x.wrapping_shift_left(by: n)\n";

#[test]
fn a_shift_outside_the_width_faults_in_both_engines() {
    agree(
        "shift-right-width",
        &module(SHIFT, &["\"{right(200, n: 7)}\"", "\"{right(200, n: 8)}\""]),
        "1\n",
        Some("`shift_right` by 8, outside `0` to `7`, which a precondition excludes"),
    );
    agree(
        "shift-left-negative",
        &module(SHIFT, &["\"{left(3, n: 0)}\"", "\"{left(3, n: -1)}\""]),
        "3\n",
        Some("`wrapping_shift_left` by -1, outside `0` to `31`, which a precondition excludes"),
    );
    // An amount past the small integers, a big integer, faults as well.
    agree(
        "shift-left-big",
        &module(
            SHIFT,
            &[
                "\"{left(1, n: 31)}\"",
                "\"{left(3, n: 100000000000000000000000)}\"",
            ],
        ),
        "-2147483648\n",
        Some(
            "`wrapping_shift_left` by 100000000000000000000000, outside `0` to `31`, which a precondition excludes",
        ),
    );
}

/// ADR 0107 rules 1 and 4, P1: a shift of a raw receiver, the result of another method, on
/// each type of 32 bits or fewer, which native code computes inline: the amount is tested
/// first, as on the runtime's path, so an amount of `w` faults with the interpreter's message.
#[test]
fn a_shift_by_the_width_of_a_raw_value_faults_in_both_engines_rule_1_4() {
    for (int, bits, method, below, result) in [
        ("I8", 8, "shift_right", "-1", "-1"),
        ("I16", 16, "wrapping_shift_left", "1", "-32768"),
        ("I32", 32, "shift_right", "-2147483648", "-1"),
        ("U8", 8, "wrapping_shift_left", "255", "128"),
        ("U16", 16, "shift_right", "65535", "1"),
        ("U32", 32, "wrapping_shift_left", "4294967295", "2147483648"),
    ] {
        let helper =
            format!("shift(x: {int}, n: Int) -> {int} = x.bit_or(mask: 0).{method}(by: n)\n");
        let last = bits - 1;
        agree(
            &format!("raw-shift-{}", int.to_lowercase()),
            &module(
                &helper,
                &[
                    &format!("\"{{shift({below}, n: {last})}}\""),
                    &format!("\"{{shift({below}, n: {bits})}}\""),
                ],
            ),
            &format!("{result}\n"),
            Some(&format!(
                "`{method}` by {bits}, outside `0` to `{last}`, which a precondition excludes"
            )),
        );
    }
}

const RESCALE: &str = "tenths(x: Decimal[2]) -> Decimal[1] = x.rescale_exact(scale: 1)\n";

#[test]
fn rescale_exact_dropping_a_nonzero_digit_faults_in_both_engines() {
    agree(
        "rescale-exact",
        &module(RESCALE, &["\"{tenths(1.20)}\"", "\"{tenths(1.25)}\""]),
        "1.2\n",
        Some("`rescale_exact` dropped a nonzero digit, which its precondition excludes"),
    );
}

const LENGTHS: &str = "array_of(n: Int) -> Int = array_filled(length: n, value: 1).len\n\nmatrix_of(n: Int) -> Int = matrix_filled(rows: 2, columns: n, value: 1.0).columns\n\ntensor_of(n: Int) -> Int = tensor_filled(shape: [2, n], value: 1.0).dim(axis: 1)\n\nreshaped(n: Int) -> Int = tensor_filled(shape: [2], value: 1.0).reshape(shape: [n]).dim(axis: 0)\n";

#[test]
fn a_negative_length_of_a_dense_value_faults_in_both_engines() {
    let fault = "a dense value of a negative length, which its precondition excludes";
    for (function, inside, printed) in [
        ("array_of", "0", "0\n"),
        ("matrix_of", "3", "3\n"),
        ("tensor_of", "3", "3\n"),
        ("reshaped", "2", "2\n"),
    ] {
        agree(
            &format!("length-{}", function.replace('_', "-")),
            &module(
                LENGTHS,
                &[
                    &format!("\"{{{function}({inside})}}\""),
                    &format!("\"{{{function}(-3)}}\""),
                ],
            ),
            printed,
            Some(fault),
        );
    }
}

const OVERFLOW: &str = "quotient64(x: I64, y: I64) -> I64 = x / y\n\nleft64(x: I64, y: I64) -> I64 = x mod y\n\nquotient8(x: I8, y: I8) -> I8 = x / y\n\nleft8(x: I8, y: I8) -> I8 = x mod y\n\nquotient32(x: I32, y: I32) -> I32 = x / y\n\nsum8(x: U8, y: U8) -> U8 = x + y\n\ndifference8(x: U8, y: U8) -> U8 = x - y\n\nproduct8(x: I8, y: I8) -> I8 = x * y\n\nnegated8(x: I8) -> I8 = -x\n\nproduct_u32(x: U32, y: U32) -> U32 = x * y\n\nproduct_i32(x: I32, y: I32) -> I32 = x * y\n\nsum64(x: U64, y: U64) -> U64 = x + y\n\nnegated64(x: I64) -> I64 = -x\n\nsum_i64(x: I64, y: I64) -> I64 = x + y\n\nnegated_u8(x: U8) -> U8 = -x\n\nsum16(x: I16, y: I16) -> I16 = x + y\n\nproduct_u16(x: U16, y: U16) -> U16 = x * y\n\nproduct64(x: I64, y: I64) -> I64 = x * y\n\nproduct_u64(x: U64, y: U64) -> U64 = x * y\n\ndifference64(x: I64, y: I64) -> I64 = x - y\n\nwrapped(x: U32, y: U32) -> U32 = x.wrapping_mul(by: y)\n\nclamped(x: U8, y: U8) -> U8 = x.saturating_add(by: y)\n";

/// The message of a fixed-width result outside its type (#2482).
fn outside(op: &str, int: &str) -> String {
    format!(
        "`{op}` of `{int}` gave a result outside `{int}`, which an `overflow` obligation excludes"
    )
}

#[test]
fn the_least_value_divided_by_minus_one_faults_in_both_engines_2482() {
    // `I64` minimum divided by -1 is 2^63, outside `I64`: the runtime's path, as a big integer.
    agree(
        "i64-min-div",
        &module(
            OVERFLOW,
            &[
                "\"{quotient64(-9223372036854775807, y: -1)}\"",
                "\"{quotient64(-9223372036854775808, y: -1)}\"",
            ],
        ),
        "9223372036854775807\n",
        Some(&outside("div", "I64")),
    );
    agree(
        "i8-min-div",
        &module(
            OVERFLOW,
            &[
                "\"{quotient8(-127, y: -1)}\"",
                "\"{quotient8(-128, y: -1)}\"",
            ],
        ),
        "127\n",
        Some(&outside("div", "I8")),
    );
    agree(
        "i32-min-div",
        &module(
            OVERFLOW,
            &[
                "\"{quotient32(-2147483648, y: 1)}\"",
                "\"{quotient32(-2147483648, y: -1)}\"",
            ],
        ),
        "-2147483648\n",
        Some(&outside("div", "I32")),
    );
    // The remainder of the least value by -1 is 0, inside the type: no fault.
    agree(
        "min-mod",
        &module(
            OVERFLOW,
            &[
                "\"{left64(-9223372036854775808, y: -1)}\"",
                "\"{left8(-128, y: -1)}\"",
                "\"{left64(-7, y: 2)}\"",
            ],
        ),
        "0\n0\n1\n",
        None,
    );
}

#[test]
fn a_fixed_width_result_outside_its_type_faults_in_both_engines_2482() {
    agree(
        "u8-sum",
        &module(
            OVERFLOW,
            &["\"{sum8(200, y: 55)}\"", "\"{sum8(200, y: 56)}\""],
        ),
        "255\n",
        Some(&outside("+", "U8")),
    );
    agree(
        "u8-difference",
        &module(
            OVERFLOW,
            &["\"{difference8(5, y: 5)}\"", "\"{difference8(5, y: 6)}\""],
        ),
        "0\n",
        Some(&outside("-", "U8")),
    );
    agree(
        "i8-product",
        &module(
            OVERFLOW,
            &["\"{product8(-64, y: 2)}\"", "\"{product8(100, y: 2)}\""],
        ),
        "-128\n",
        Some(&outside("*", "I8")),
    );
    agree(
        "i8-negated",
        &module(OVERFLOW, &["\"{negated8(-127)}\"", "\"{negated8(-128)}\""]),
        "127\n",
        Some(&outside("neg", "I8")),
    );
    // Two `U32` operands whose product, 9223372037000250000, is past 2^63: a wrapping machine
    // multiply would give 145474192, inside `U32`, so the product is computed exactly.
    agree(
        "u32-product",
        &module(
            OVERFLOW,
            &[
                "\"{product_u32(65535, y: 65537)}\"",
                "\"{product_u32(3037000500, y: 3037000500)}\"",
            ],
        ),
        "4294967295\n",
        Some(&outside("*", "U32")),
    );
    // The `I32` least value squared is 2^62, one past the tagged range.
    agree(
        "i32-product",
        &module(
            OVERFLOW,
            &[
                "\"{product_i32(-2147483648, y: 1)}\"",
                "\"{product_i32(-2147483648, y: -2147483648)}\"",
            ],
        ),
        "-2147483648\n",
        Some(&outside("*", "I32")),
    );
    // `U64` and `I64` results past the tagged range take the runtime's path.
    agree(
        "u64-sum",
        &module(
            OVERFLOW,
            &[
                "\"{sum64(18446744073709551614, y: 1)}\"",
                "\"{sum64(18446744073709551615, y: 1)}\"",
            ],
        ),
        "18446744073709551615\n",
        Some(&outside("+", "U64")),
    );
    agree(
        "i64-difference",
        &module(
            OVERFLOW,
            &[
                "\"{difference64(-9223372036854775807, y: 1)}\"",
                "\"{difference64(-9223372036854775808, y: 1)}\"",
            ],
        ),
        "-9223372036854775808\n",
        Some(&outside("-", "I64")),
    );
}

#[test]
fn wrapping_and_saturating_methods_never_fault_2482() {
    // Their results are inside the type by their contracts, with no `overflow` obligation.
    agree(
        "wrapping-saturating",
        &module(
            OVERFLOW,
            &[
                "\"{wrapped(3037000500, y: 3037000500)}\"",
                "\"{clamped(200, y: 100)}\"",
            ],
        ),
        "145474192\n255\n",
        None,
    );
}

#[test]
fn the_other_edges_of_the_fixed_width_types_fault_in_both_engines_2482() {
    // Each with an in-range twin that runs on (review 1 of PR #2511, L2).
    let cases: [(&str, &str, &str, &str, &str, &str); 7] = [
        // The negation of the least `I64` is 2^63, the runtime's path.
        (
            "i64-negated",
            "negated64(-9223372036854775807)",
            "negated64(-9223372036854775808)",
            "9223372036854775807",
            "neg",
            "I64",
        ),
        (
            "i64-sum",
            "sum_i64(9223372036854775806, y: 1)",
            "sum_i64(9223372036854775807, y: 1)",
            "9223372036854775807",
            "+",
            "I64",
        ),
        // Unary `-` on an unsigned value holds only for 0 (`spec/18 §3`).
        (
            "u8-negated",
            "negated_u8(0)",
            "negated_u8(1)",
            "0",
            "neg",
            "U8",
        ),
        (
            "i16-sum",
            "sum16(32766, y: 1)",
            "sum16(32767, y: 1)",
            "32767",
            "+",
            "I16",
        ),
        (
            "u16-product",
            "product_u16(255, y: 257)",
            "product_u16(256, y: 256)",
            "65535",
            "*",
            "U16",
        ),
        (
            "i64-product",
            "product64(-4294967296, y: 2147483648)",
            "product64(4294967296, y: 2147483648)",
            "-9223372036854775808",
            "*",
            "I64",
        ),
        (
            "u64-product",
            "product_u64(4294967297, y: 4294967295)",
            "product_u64(4294967296, y: 4294967296)",
            "18446744073709551615",
            "*",
            "U64",
        ),
    ];
    for (name, inside, past, printed, op, int) in cases {
        agree(
            name,
            &module(
                OVERFLOW,
                &[&format!("\"{{{inside}}}\""), &format!("\"{{{past}}}\"")],
            ),
            &format!("{printed}\n"),
            Some(&outside(op, int)),
        );
    }
}

const NATURAL: &str = "kind Natural = Int in 0..4611686018427387903\n\nkind Word = Int in -4611686018427387904..4611686018427387903\n\nnatural(x: Natural, y: Word) -> Int = x mod y\n\nnarrow_natural(x: U32, y: U32) -> U32 = x mod y\n\nprime(x: Natural) -> Int = x mod 1000000007\n";

#[test]
fn mod_by_zero_on_a_non_negative_dividend_faults_in_both_engines_1983() {
    // The unsigned remainder of a dividend proven non-negative (RB-7, #1983) keeps the
    // zero-divisor test, before the remainder, on `Int` and on `U32`.
    let rem = "`mod` by zero, which a proof obligation excludes once tier 1 verifies it";
    agree(
        "natural-mod",
        &module(
            NATURAL,
            &[
                "\"{natural(4611686018427387903, y: -4611686018427387904)}\"",
                "\"{natural(7, y: 0)}\"",
            ],
        ),
        "4611686018427387903\n",
        Some(rem),
    );
    agree(
        "narrow-natural-mod",
        &module(
            NATURAL,
            &[
                "\"{narrow_natural(4294967295, y: 4294967294)}\"",
                "\"{narrow_natural(0, y: 0)}\"",
            ],
        ),
        "1\n",
        Some(rem),
    );
}

#[test]
fn a_wrong_sign_fact_costs_a_wrong_remainder_never_a_crash_1983() {
    // A dividend outside its proven range, as a wrong proof would let through: the interpreter
    // computes the Euclidean remainder exactly, and the executable, which reads the negative
    // dividend as unsigned (RB-7's defined form, ADR 0112 EL-2), runs on with a wrong value
    // that still lies in `[0, |y|)`, never a trap, a fault or a word read as an object. The
    // proven sites are compared by the engines' differential run (`native.rs`).
    runtime();
    let source = module(
        NATURAL,
        &[
            "\"{natural(-7, y: 3)}\"",
            "\"{natural(-7, y: -1000)}\"",
            "\"{prime(-1)}\"",
        ],
    );
    let dir = package("wrong-sign", &source);
    let run = una_lying(&dir, &["run", "."]);
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "before\n2\n993\n1000000006\n",
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(run.status.code(), Some(0));
    let exe = dir.join("canary");
    let built = una_lying(&dir, &["build", ".", "--out", exe.to_str().unwrap()]);
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let native = Command::new(&exe).current_dir(&dir).output().unwrap();
    let stdout = String::from_utf8_lossy(&native.stdout);
    assert_eq!(
        native.status.code(),
        Some(0),
        "{stdout}{}",
        String::from_utf8_lossy(&native.stderr)
    );
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 4, "{stdout}");
    assert_eq!(lines[0], "before");
    for (line, magnitude) in lines[1..].iter().zip([3_i128, 1000, 1_000_000_007]) {
        let value: i128 = line.parse().unwrap();
        assert!((0..magnitude).contains(&value), "{stdout}");
    }
    // The values of the unsigned form, `(2^64 - 7) mod 3`, `(2^64 - 7) mod 1000` and
    // `(2^64 - 1) mod 1000000007`: the executable did take it, at a variable divisor of each
    // sign and at a literal one, where the runtime's `mod` would have given the interpreter's.
    assert_eq!(&lines[1..], ["0", "609", "582344007"], "{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The helpers of the P2a canaries (ADR 0107 rules 1 and 4, #3351): on each type of 32 bits or
/// fewer, `+`, `-`, `*` and unary `-` whose left operand is raw, the result of a method, which
/// native code computes on the raw integer, and conversions of a raw value.
fn raw_helpers() -> String {
    let mut text = String::new();
    for int in ["I8", "I16", "I32", "U8", "U16", "U32"] {
        let name = int.to_lowercase();
        for (op, symbol) in [("add", "+"), ("sub", "-"), ("mul", "*")] {
            text.push_str(&format!(
                "{op}_{name}(x: {int}, y: {int}) -> {int} = x.bit_or(mask: 0) {symbol} y\n\n"
            ));
        }
        text.push_str(&format!(
            "neg_{name}(x: {int}) -> {int}\n=\n  const r = x.bit_or(mask: 0)\n  -r\n\n"
        ));
    }
    for (from, to) in [
        ("I8", "U16"),
        ("I8", "U32"),
        ("I16", "U32"),
        ("U8", "I8"),
        ("U16", "I16"),
        ("U32", "I32"),
        ("I8", "U8"),
        ("I16", "U16"),
        ("I32", "U32"),
        ("I8", "U64"),
        ("I32", "U64"),
        ("I32", "I8"),
        ("U32", "U16"),
        ("I16", "U8"),
    ] {
        let (f, t) = (from.to_lowercase(), to.to_lowercase());
        text.push_str(&format!(
            "{f}_to_{t}(x: {from}) -> {to} = x.bit_or(mask: 0).to_{t}()\n\n"
        ));
    }
    // `spec/18 §4`'s example of narrowing by range, then raw arithmetic on the result.
    text.push_str("bumped(x: I8) -> U16 = x.bit_or(mask: 0).to_u16() + 1\n");
    text
}

/// Each canary: its name, a call inside the range and what it prints, a call past it, and the
/// fault's message.
fn raw_canaries(cases: &[(&str, &str, &str, &str, String)]) {
    let helpers = raw_helpers();
    for (name, inside, printed, past, message) in cases {
        agree(
            name,
            &module(
                &helpers,
                &[&format!("\"{{{inside}}}\""), &format!("\"{{{past}}}\"")],
            ),
            &format!("{printed}\n"),
            Some(message),
        );
    }
}

/// ADR 0107 rules 1 and 4, P2a (#3351): raw `+`, `-`, `*` and unary `-` on the signed types
/// fault at each edge with the interpreter's message, U8001 and exit code 3, and their
/// in-range twins run on: greatest + 1, least - 1, least * -1 (2^31 for `I32`, past the type
/// but inside 64 bits), `I32` least squared (2^62), and the negation of the least value.
#[test]
fn raw_arithmetic_on_signed_types_faults_in_both_engines_3351() {
    let mut cases = Vec::new();
    for (int, least, greatest) in [
        ("I8", "-128", "127"),
        ("I16", "-32768", "32767"),
        ("I32", "-2147483648", "2147483647"),
    ] {
        let name = int.to_lowercase();
        let (low, high): (i64, i64) = (least.parse().unwrap(), greatest.parse().unwrap());
        cases.push((
            format!("raw-add-{name}"),
            format!("add_{name}({}, y: 1)", high - 1),
            greatest.to_owned(),
            format!("add_{name}({greatest}, y: 1)"),
            outside("+", int),
        ));
        cases.push((
            format!("raw-sub-{name}"),
            format!("sub_{name}({}, y: 1)", low + 1),
            least.to_owned(),
            format!("sub_{name}({least}, y: 1)"),
            outside("-", int),
        ));
        cases.push((
            format!("raw-mul-{name}"),
            format!("mul_{name}({least}, y: 1)"),
            least.to_owned(),
            format!("mul_{name}({least}, y: -1)"),
            outside("*", int),
        ));
        cases.push((
            format!("raw-neg-{name}"),
            format!("neg_{name}({})", low + 1),
            greatest.to_owned(),
            format!("neg_{name}({least})"),
            outside("neg", int),
        ));
    }
    cases.push((
        "raw-square-i32".to_owned(),
        "mul_i32(-46341, y: 46340)".to_owned(),
        "-2147441940".to_owned(),
        "mul_i32(-2147483648, y: -2147483648)".to_owned(),
        outside("*", "I32"),
    ));
    let cases: Vec<(&str, &str, &str, &str, String)> = cases
        .iter()
        .map(|(a, b, c, d, e)| (a.as_str(), b.as_str(), c.as_str(), d.as_str(), e.clone()))
        .collect();
    raw_canaries(&cases);
}

/// ADR 0107 rules 1 and 4, P2a (#3351): raw `+`, `-`, `*` and unary `-` on the unsigned types
/// fault at each edge with the interpreter's message, and their twins run on: greatest + 1,
/// `0 - 1`, greatest squared (past 2^63 for `U32`, read unsigned), and the negation of 1 and of
/// the greatest value, since `-` of an unsigned value holds only for 0 (`spec/18 §3`).
#[test]
fn raw_arithmetic_on_unsigned_types_faults_in_both_engines_3351() {
    let mut cases = Vec::new();
    for (int, greatest) in [("U8", "255"), ("U16", "65535"), ("U32", "4294967295")] {
        let name = int.to_lowercase();
        let high: i64 = greatest.parse().unwrap();
        cases.push((
            format!("raw-add-{name}"),
            format!("add_{name}({}, y: 1)", high - 1),
            greatest.to_owned(),
            format!("add_{name}({greatest}, y: 1)"),
            outside("+", int),
        ));
        cases.push((
            format!("raw-sub-{name}"),
            format!("sub_{name}(1, y: 1)"),
            "0".to_owned(),
            format!("sub_{name}(0, y: 1)"),
            outside("-", int),
        ));
        cases.push((
            format!("raw-mul-{name}"),
            format!("mul_{name}({greatest}, y: 1)"),
            greatest.to_owned(),
            format!("mul_{name}({greatest}, y: {greatest})"),
            outside("*", int),
        ));
        cases.push((
            format!("raw-neg-one-{name}"),
            format!("neg_{name}(0)"),
            "0".to_owned(),
            format!("neg_{name}(1)"),
            outside("neg", int),
        ));
        cases.push((
            format!("raw-neg-top-{name}"),
            format!("neg_{name}(0)"),
            "0".to_owned(),
            format!("neg_{name}({greatest})"),
            outside("neg", int),
        ));
    }
    let cases: Vec<(&str, &str, &str, &str, String)> = cases
        .iter()
        .map(|(a, b, c, d, e)| (a.as_str(), b.as_str(), c.as_str(), d.as_str(), e.clone()))
        .collect();
    raw_canaries(&cases);
}

/// ADR 0107 rules 1 and 4, P2a (#3351), and `spec/18 §4` rule 4: narrowing is by range, not
/// width. A conversion of a raw value whose target's range does not hold the source's tests
/// the value, so `I8` to `U16` and `U32`, `I16` to `U32`, every sign flip of one width, and a
/// signed type to `U64` fault with the interpreter's message one past the target's edge, as a
/// conversion to a narrower type does; their twins at the edge run on. A raw `-1` of `I8`
/// never becomes 65535 nor, plus 1, 0.
#[test]
fn a_raw_conversion_narrowing_by_range_faults_in_both_engines_3351() {
    // Each conversion: its helper, a value at the target's edge and one past it, and the target.
    let conversions = [
        ("i8_to_u16", "127", "-1", "U16"),
        ("i8_to_u16", "0", "-128", "U16"),
        ("i8_to_u32", "0", "-1", "U32"),
        ("i16_to_u32", "32767", "-1", "U32"),
        ("u8_to_i8", "127", "128", "I8"),
        ("u16_to_i16", "32767", "32768", "I16"),
        ("u32_to_i32", "2147483647", "2147483648", "I32"),
        ("i8_to_u8", "0", "-1", "U8"),
        ("i16_to_u16", "0", "-1", "U16"),
        ("i32_to_u32", "0", "-1", "U32"),
        ("i8_to_u64", "127", "-1", "U64"),
        ("i32_to_u64", "0", "-2147483648", "U64"),
        ("i32_to_i8", "127", "128", "I8"),
        ("i32_to_i8", "-128", "-129", "I8"),
        ("u32_to_u16", "65535", "65536", "U16"),
        ("i16_to_u8", "255", "256", "U8"),
        ("bumped", "0", "-1", "U16"),
    ];
    let cases: Vec<(String, String, String, String, String)> = conversions
        .iter()
        .map(|(helper, edge, past, to)| {
            // `bumped` adds 1 to the converted value.
            let printed = if *helper == "bumped" {
                "1".to_owned()
            } else {
                (*edge).to_owned()
            };
            (
                format!(
                    "raw-{}-{}",
                    helper.replace('_', "-"),
                    past.replace('-', "minus")
                ),
                format!("{helper}({edge})"),
                printed,
                format!("{helper}({past})"),
                format!(
                    "`to_{}` of a value outside `{to}`, which an `overflow` obligation excludes",
                    to.to_lowercase()
                ),
            )
        })
        .collect();
    let cases: Vec<(&str, &str, &str, &str, String)> = cases
        .iter()
        .map(|(a, b, c, d, e)| (a.as_str(), b.as_str(), c.as_str(), d.as_str(), e.clone()))
        .collect();
    raw_canaries(&cases);
}

/// ADR 0107 rules 1, 4 and 7, P2b of #3319: the faults of raw arithmetic and conversions inside
/// a callee of a raw entry, whose operands are its raw parameters, passed in their machine
/// types, and a raw call result, fault with the interpreter's message, U8001 and exit code 3;
/// their in-range twins run on, and the raw result reaches the caller.
#[test]
fn raw_parameters_fault_inside_their_callee_in_both_engines_3319() {
    let helpers = "plus(x: U8, y: U8) -> U8 = x + y\n\n\
                   next_of(x: U8) -> U8 = plus(x, y: 1)\n\n\
                   minus(x: I16, y: I16) -> I16 = x - y\n\n\
                   times(x: U32, y: U32) -> U32 = x * y\n\n\
                   negated(x: I8) -> I8 = -x\n\n\
                   narrowed(x: I32) -> U16 = x.to_u16()\n";
    let cases = [
        (
            "p2b-plus-u8",
            "plus(254, y: 1)",
            "255",
            "plus(255, y: 1)",
            outside("+", "U8"),
        ),
        (
            "p2b-chained-u8",
            "next_of(254)",
            "255",
            "next_of(255)",
            outside("+", "U8"),
        ),
        (
            "p2b-minus-i16",
            "minus(-32767, y: 1)",
            "-32768",
            "minus(-32768, y: 1)",
            outside("-", "I16"),
        ),
        (
            "p2b-times-u32",
            "times(65535, y: 65537)",
            "4294967295",
            "times(65536, y: 65536)",
            outside("*", "U32"),
        ),
        (
            "p2b-negated-i8",
            "negated(-127)",
            "127",
            "negated(-128)",
            outside("neg", "I8"),
        ),
        (
            "p2b-narrowed-i32",
            "narrowed(65535)",
            "65535",
            "narrowed(-1)",
            "`to_u16` of a value outside `U16`, which an `overflow` obligation excludes".to_owned(),
        ),
    ];
    for (name, inside, printed, past, message) in &cases {
        agree(
            name,
            &module(
                helpers,
                &[&format!("\"{{{inside}}}\""), &format!("\"{{{past}}}\"")],
            ),
            &format!("{printed}\n"),
            Some(message),
        );
    }
}

/// The helpers of the raw division canaries (#3352): on each type of 32 bits or fewer, `/` and
/// `mod` whose left operand is raw, the result of a method, and the same of two parameters,
/// which a direct call passes raw (P2b of #3319).
fn raw_division_helpers() -> String {
    let mut text = String::new();
    for int in ["I8", "I16", "I32", "U8", "U16", "U32"] {
        let name = int.to_lowercase();
        for (op, symbol) in [("div", "/"), ("mod", "mod")] {
            text.push_str(&format!(
                "{op}_{name}(x: {int}, y: {int}) -> {int} = x.bit_or(mask: 0) {symbol} y\n\n\
                 {op}_params_{name}(x: {int}, y: {int}) -> {int} = x {symbol} y\n\n"
            ));
        }
    }
    // One newline after the last helper, as `module` adds the blank line before `main`.
    text.truncate(text.trim_end().len());
    text.push('\n');
    text
}

/// ADR 0107 rule 1 (:56) and `spec/18 §2`, #3352: raw `/` and `mod` on every type of 32 bits or
/// fewer fault on a zero divisor with the interpreter's message, U8001 and exit code 3, of a raw
/// operand and of two parameters alike; their twins, Euclidean on negative operands, run on
/// with the interpreter's values. On the signed types the least value divided by -1 faults with
/// the `overflow` message, and its twin, the least value plus one divided by -1, and the least
/// value mod -1, which is 0, run on.
#[test]
fn raw_division_faults_in_both_engines_3352() {
    let div = "`div` by zero, which a proof obligation excludes once tier 1 verifies it";
    let rem = "`mod` by zero, which a proof obligation excludes once tier 1 verifies it";
    let helpers = raw_division_helpers();
    let mut cases: Vec<(String, String, String, String, String)> = Vec::new();
    for (int, least, greatest) in [
        ("I8", -128_i64, 127_i64),
        ("I16", -32768, 32767),
        ("I32", -2_147_483_648, 2_147_483_647),
    ] {
        let name = int.to_lowercase();
        cases.push((
            format!("raw-div-zero-{name}"),
            format!("div_{name}(-7, y: 2)"),
            "-4".to_owned(),
            format!("div_{name}(-7, y: 0)"),
            div.to_owned(),
        ));
        cases.push((
            format!("raw-div-params-zero-{name}"),
            format!("div_params_{name}(-7, y: -2)"),
            "4".to_owned(),
            format!("div_params_{name}({greatest}, y: 0)"),
            div.to_owned(),
        ));
        cases.push((
            format!("raw-mod-zero-{name}"),
            format!("mod_{name}(-7, y: -2)"),
            "1".to_owned(),
            format!("mod_{name}({least}, y: 0)"),
            rem.to_owned(),
        ));
        cases.push((
            format!("raw-mod-params-zero-{name}"),
            format!("mod_params_{name}({least}, y: -1)"),
            "0".to_owned(),
            format!("mod_params_{name}(-1, y: 0)"),
            rem.to_owned(),
        ));
        cases.push((
            format!("raw-min-div-{name}"),
            format!("div_{name}({}, y: -1)", least + 1),
            greatest.to_string(),
            format!("div_{name}({least}, y: -1)"),
            outside("div", int),
        ));
        cases.push((
            format!("raw-min-div-params-{name}"),
            format!("div_params_{name}({least}, y: {greatest})"),
            "-2".to_owned(),
            format!("div_params_{name}({least}, y: -1)"),
            outside("div", int),
        ));
    }
    for (int, greatest) in [("U8", 255_i64), ("U16", 65535), ("U32", 4_294_967_295)] {
        let name = int.to_lowercase();
        cases.push((
            format!("raw-div-zero-{name}"),
            format!("div_{name}({greatest}, y: 2)"),
            (greatest / 2).to_string(),
            format!("div_{name}({greatest}, y: 0)"),
            div.to_owned(),
        ));
        cases.push((
            format!("raw-div-params-zero-{name}"),
            format!("div_params_{name}(7, y: {greatest})"),
            "0".to_owned(),
            format!("div_params_{name}(0, y: 0)"),
            div.to_owned(),
        ));
        cases.push((
            format!("raw-mod-zero-{name}"),
            format!("mod_{name}({greatest}, y: {})", greatest - 1),
            "1".to_owned(),
            format!("mod_{name}({greatest}, y: 0)"),
            rem.to_owned(),
        ));
        cases.push((
            format!("raw-mod-params-zero-{name}"),
            format!("mod_params_{name}({greatest}, y: 7)"),
            (greatest % 7).to_string(),
            format!("mod_params_{name}(1, y: 0)"),
            rem.to_owned(),
        ));
    }
    for (name, inside, printed, past, message) in &cases {
        agree(
            name,
            &module(
                &helpers,
                &[&format!("\"{{{inside}}}\""), &format!("\"{{{past}}}\"")],
            ),
            &format!("{printed}\n"),
            Some(message),
        );
    }
}

/// The helpers of the 64-bit canaries (#3320): on `I64` and `U64`, `+`, `-`, `*`, unary `-`, `/`
/// and `mod` whose left operand is raw, the result of a method, which native code computes on
/// the raw 64-bit word; a shift of a raw value; and conversions of a raw value.
fn raw_wide_helpers() -> String {
    let mut text = String::new();
    for int in ["I64", "U64"] {
        let name = int.to_lowercase();
        for (op, symbol) in [
            ("add", "+"),
            ("sub", "-"),
            ("mul", "*"),
            ("div", "/"),
            ("mod", "mod"),
        ] {
            text.push_str(&format!(
                "{op}_{name}(x: {int}, y: {int}) -> {int} = x.bit_or(mask: 0) {symbol} y\n\n"
            ));
        }
        text.push_str(&format!(
            "neg_{name}(x: {int}) -> {int}\n=\n  const r = x.bit_or(mask: 0)\n  -r\n\n\
             shifted_{name}(x: {int}, by: Int) -> {int} = x.bit_or(mask: 0).shift_right(by: by)\n\n"
        ));
    }
    for (from, to) in [
        ("I64", "U64"),
        ("U64", "I64"),
        ("I64", "I32"),
        ("I64", "U8"),
        ("U64", "U32"),
        ("U64", "I8"),
    ] {
        let (f, t) = (from.to_lowercase(), to.to_lowercase());
        text.push_str(&format!(
            "{f}_to_{t}(x: {from}) -> {to} = x.bit_or(mask: 0).to_{t}()\n\n"
        ));
    }
    text.truncate(text.trim_end().len());
    text.push('\n');
    text
}

/// ADR 0107 rules 1 and 4, #3320: raw `+`, `-`, `*`, unary `-`, `/` and `mod` on `I64` and
/// `U64`, whose raw values are whole 64-bit words, fault at the 64-bit edges with the
/// interpreter's message, U8001 and exit code 3, and their twins run on: greatest + 1, least -
/// 1, a product just past the type (and its twin just inside it), the negation of the least
/// `I64` and of 1 in `U64`, the least `I64` divided by -1 (while the least `I64` mod -1 is 0),
/// and zero divisors. The values cross the tagged range, so the raw operands are unboxed from
/// promoted words and the results boxed into them.
#[test]
fn raw_wide_arithmetic_faults_in_both_engines_3320() {
    let div = "`div` by zero, which a proof obligation excludes once tier 1 verifies it";
    let rem = "`mod` by zero, which a proof obligation excludes once tier 1 verifies it";
    let (least, greatest) = ("-9223372036854775808", "9223372036854775807");
    let top = "18446744073709551615";
    let cases: Vec<(&str, String, &str, String, String)> = vec![
        (
            "wide-add-i64",
            "add_i64(9223372036854775806, y: 1)".to_owned(),
            greatest,
            format!("add_i64({greatest}, y: 1)"),
            outside("+", "I64"),
        ),
        (
            "wide-sub-i64",
            "sub_i64(-9223372036854775807, y: 1)".to_owned(),
            least,
            format!("sub_i64({least}, y: 1)"),
            outside("-", "I64"),
        ),
        (
            "wide-mul-i64",
            "mul_i64(3037000499, y: 3037000499)".to_owned(),
            "9223372030926249001",
            "mul_i64(3037000500, y: -3037000500)".to_owned(),
            outside("*", "I64"),
        ),
        (
            "wide-mul-least-i64",
            format!("mul_i64({least}, y: 1)"),
            least,
            format!("mul_i64({least}, y: -1)"),
            outside("*", "I64"),
        ),
        (
            "wide-neg-i64",
            "neg_i64(-9223372036854775807)".to_owned(),
            greatest,
            format!("neg_i64({least})"),
            outside("neg", "I64"),
        ),
        (
            "wide-div-i64",
            "div_i64(-9223372036854775807, y: -1)".to_owned(),
            greatest,
            format!("div_i64({least}, y: -1)"),
            outside("div", "I64"),
        ),
        (
            "wide-mod-i64",
            format!("mod_i64({least}, y: -1)"),
            "0",
            format!("mod_i64({least}, y: 0)"),
            rem.to_owned(),
        ),
        (
            "wide-div-zero-i64",
            format!("div_i64({least}, y: 2)"),
            "-4611686018427387904",
            "div_i64(-7, y: 0)".to_owned(),
            div.to_owned(),
        ),
        (
            "wide-add-u64",
            "add_u64(18446744073709551614, y: 1)".to_owned(),
            top,
            format!("add_u64({top}, y: 1)"),
            outside("+", "U64"),
        ),
        (
            "wide-sub-u64",
            "sub_u64(9223372036854775808, y: 9223372036854775808)".to_owned(),
            "0",
            "sub_u64(0, y: 1)".to_owned(),
            outside("-", "U64"),
        ),
        (
            "wide-mul-u64",
            "mul_u64(4294967295, y: 4294967297)".to_owned(),
            top,
            "mul_u64(4294967296, y: 4294967296)".to_owned(),
            outside("*", "U64"),
        ),
        (
            "wide-neg-u64",
            "neg_u64(0)".to_owned(),
            "0",
            "neg_u64(1)".to_owned(),
            outside("neg", "U64"),
        ),
        (
            "wide-div-zero-u64",
            format!("div_u64({top}, y: 2)"),
            greatest,
            "div_u64(1, y: 0)".to_owned(),
            div.to_owned(),
        ),
        (
            "wide-mod-zero-u64",
            format!("mod_u64({top}, y: 9223372036854775808)"),
            greatest,
            format!("mod_u64({top}, y: 0)"),
            rem.to_owned(),
        ),
        (
            "wide-shift-i64",
            format!("shifted_i64({least}, by: 63)"),
            "-1",
            format!("shifted_i64({least}, by: 64)"),
            "`shift_right` by 64, outside `0` to `63`, which a precondition excludes".to_owned(),
        ),
    ];
    let helpers = raw_wide_helpers();
    for (name, inside, printed, past, message) in &cases {
        agree(
            name,
            &module(
                &helpers,
                &[&format!("\"{{{inside}}}\""), &format!("\"{{{past}}}\"")],
            ),
            &format!("{printed}\n"),
            Some(message),
        );
    }
}

/// ADR 0107 rules 1 and 4, #3320, and `spec/18 §4` rule 4: a conversion of a raw `I64` or
/// `U64` whose target's range does not hold the source's tests the value, so `I64` to `U64` at
/// -1, `U64` to `I64` at `2^63`, and the narrowings to 32 bits and fewer fault with the
/// interpreter's message one past the target's edge; their twins at the edge run on.
#[test]
fn a_raw_wide_conversion_faults_in_both_engines_3320() {
    let conversions = [
        ("i64_to_u64", "9223372036854775807", "-1", "U64"),
        (
            "u64_to_i64",
            "9223372036854775807",
            "9223372036854775808",
            "I64",
        ),
        ("i64_to_i32", "-2147483648", "-9223372036854775808", "I32"),
        ("i64_to_u8", "255", "4611686018427387904", "U8"),
        ("u64_to_u32", "4294967295", "18446744073709551615", "U32"),
        ("u64_to_i8", "127", "9223372036854775808", "I8"),
    ];
    let helpers = raw_wide_helpers();
    for (helper, edge, past, to) in conversions {
        let message = format!(
            "`to_{}` of a value outside `{to}`, which an `overflow` obligation excludes",
            to.to_lowercase()
        );
        agree(
            &format!(
                "wide-{}-{}",
                helper.replace('_', "-"),
                past.replace('-', "minus")
            ),
            &module(
                &helpers,
                &[
                    &format!("\"{{{helper}({edge})}}\""),
                    &format!("\"{{{helper}({past})}}\""),
                ],
            ),
            &format!("{edge}\n"),
            Some(&message),
        );
    }
}

/// A module whose `main` prints `before`, then calls `pick` over `[2^62, 1, 2]`: in `pick`, an
/// `if` in an inner loop ends, on one branch, in `r`, a raw `I64` of the outer loop past the
/// tagged range, and `body` reads the join's value `j` (#3320, review round 1, H1).
fn outer_raw_join(body: &str) -> String {
    format!(
        "module m\n\npick(xs: List[I64]) -> Unit\n  uses @console: Console[print]\n=\n  for a in xs\n    const r = a.bit_or(mask: 0)\n    for b in xs\n      const s = b.bit_or(mask: 0)\n      const j = if b < a then r else s\n{body}\npub main() -> Unit\n  uses @console: Console[print]\n=\n  @console.print(\"before\")\n  const xs: List[I64] = [4611686018427387904, 1, 2]\n  pick(xs)\n"
    )
}

/// #3320, review round 1, H1: a branch that ends in a raw `I64` of an enclosing scope, whose
/// word is a promoted `Int` past the tagged range, gives the join its own reference: the
/// enclosing scope's word stays live, as a word read of the join's value (`{j}`) shows, as the
/// interpreter prints it.
#[test]
fn a_join_of_an_outer_raw_wide_value_keeps_it_live_for_a_word_read_3320() {
    let big = "4611686018427387904";
    agree(
        "wide-join-word",
        &outer_raw_join("      @console.print(\"{j}\")\n"),
        &format!("{big}\n{big}\n{big}\n{big}\n1\n2\n{big}\n2\n2\n"),
        None,
    );
}

/// #3320, review round 1, H1: as above, with a raw read of the join's value (`wrapping_add`),
/// which unboxes the promoted word, as the interpreter computes it.
#[test]
fn a_join_of_an_outer_raw_wide_value_keeps_it_live_for_a_raw_read_3320() {
    agree(
        "wide-join-raw",
        &outer_raw_join("      const k = j.wrapping_add(by: s)\n      @console.print(\"{k}\")\n"),
        "-9223372036854775808\n4611686018427387905\n4611686018427387906\n\
         -9223372036854775808\n2\n4\n-9223372036854775808\n3\n4\n",
        None,
    );
}

/// The helpers of the crossing canaries (#3320): `add`, called with raw arguments and a raw
/// result; `sum`, a loop whose raw state goes through `add`, with a list of promoted values
/// alive; `step`, which fails with its raw parameter as the payload; and `climb`, which passes
/// that failure on out of a loop that holds a raw item, a boxed item and a list.
const RAW_CROSSINGS: &str = "kind Limit = Past(value: U64) | Unmet

add(x: I64, y: I64) -> I64 = x + y

sum(xs: List[I64]) -> I64
=
  var acc: I64 = 0
  for x in xs
    acc = add(acc, y: x)
  acc

step(x: U64, limit: U64) -> U64
  fails Limit
=
  if x > limit then fail Past(value: x) else x.wrapping_add(by: 4611686018427387904)

climb(rounds: Int, limit: U64) -> Text
  fails Limit
=
  var raw: U64 = 1
  var kept: U64 = 9223372036854775808
  var made: List[U64] = []
  for i in 0..<rounds
    raw = step(raw, limit: limit)
      if error pass
    kept = kept.wrapping_add(by: 1)
    made = made.append(item: kept)
  \"{raw} {made}\"

told(rounds: Int, limit: U64) -> Text
=
  const r = attempt climb(rounds, limit: limit)
  when r
    is Ok(line) -> line
    is Err(e) ->
      when e
        is Past(value) -> \"past {value}\"
        is Unmet -> \"unmet\"
";

/// ADR 0107 rules 4, 7 and 9 (#3320): an `overflow` fault in a callee reached with raw `I64`
/// arguments, from a loop whose raw state lies past the tagged range, stops the run with the
/// interpreter's message, and its twin at the edge of the type runs on.
#[test]
fn a_fault_behind_a_raw_64_bit_call_is_the_interpreters_3320() {
    agree(
        "wide-call-fault",
        &module(
            RAW_CROSSINGS,
            &[
                "\"{sum([4611686018427387904, 4611686018427387903])}\"",
                "\"{sum([9223372036854775807, -1, 2])}\"",
            ],
        ),
        "9223372036854775807\n",
        Some(&outside("+", "I64")),
    );
}

/// ADR 0107 rules 6 and 7 (#3320): a failure whose payload is a raw `U64` past the tagged range
/// leaves two frames and a loop that hold raw and boxed `U64` values and a list: the payload is
/// the interpreter's, and the debug runtime, which exits with 0 only when every value is
/// released once, counts no value left and no use of a released one.
#[test]
fn a_failure_leaves_raw_and_boxed_64_bit_values_released_once_3320() {
    agree(
        "wide-call-failure",
        &module(
            RAW_CROSSINGS,
            &[
                "told(2, limit: 18446744073709551615)",
                "told(5, limit: 9223372036854775808)",
                "told(5, limit: 0)",
            ],
        ),
        "9223372036854775809 [9223372036854775809, 9223372036854775810]\n\
         past 9223372036854775809\npast 1\n",
        None,
    );
}

/// ADR 0107 rules 6 and 7 (#3336): a failure whose payload is a raw `F64` leaves two frames and
/// a loop that hold a raw item, a boxed item and a list of `F64`s: the payload is the
/// interpreter's, a NaN among them, and the debug runtime, which exits with 0 only when every
/// value is released once, counts no value left and no use of a released one.
#[test]
fn a_failure_leaves_raw_and_boxed_floats_released_once_3336() {
    let helpers = "kind Limit = Past(value: F64) | Unmet

step(x: F64, limit: F64) -> F64
  fails Limit
=
  if x > limit then fail Past(value: x) else x * 2.5

climb(rounds: Int, first: F64, limit: F64) -> Text
  fails Limit
=
  var raw = first
  var kept = 0.5
  var made: List[F64] = []
  for i in 0..<rounds
    raw = step(raw, limit: limit)
      if error pass
    kept = kept + 1.0
    made = made.append(item: kept)
  \"{raw} {made}\"

told(rounds: Int, first: F64, limit: F64) -> Text
=
  const r = attempt climb(rounds, first: first, limit: limit)
  when r
    is Ok(line) -> line
    is Err(e) ->
      when e
        is Past(value) -> \"past {value}\"
        is Unmet -> \"unmet\"
";
    agree(
        "float-call-failure",
        &module(
            helpers,
            &[
                "told(2, first: 1.0, limit: 100.0)",
                "told(5, first: 1.0, limit: 2.0)",
                "told(5, first: nan(), limit: 2.0)",
            ],
        ),
        "6.25 [1.5, 2.5]\npast 2.5\npast nan\n",
        None,
    );
}

/// ADR 0107 rule 6 (#3336): a failure leaves a loop that holds a raw `F64` item, a boxed item
/// and a list of `F64`s, its payload computed from the raw item: the payload is the
/// interpreter's, a NaN among them, and the debug runtime, which exits with 0 only when every
/// value is released once, counts no value left and no use of a released one.
#[test]
fn a_failure_leaves_a_loop_of_raw_and_boxed_floats_released_once_3336() {
    let helpers = "kind Limit = Past(value: F64) | Unmet

climb(rounds: Int, first: F64, limit: F64) -> Text
  fails Limit
=
  var raw = first
  var kept = 0.5
  var made: List[F64] = []
  for i in 0..<rounds
    raw = raw * 2.5
    if raw > limit
      const past = raw * 1.0
      fail Past(value: past)
    kept = kept + 1.0
    made = made.append(item: kept)
  \"{raw} {made}\"

told(rounds: Int, first: F64, limit: F64) -> Text
=
  const r = attempt climb(rounds, first: first, limit: limit)
  when r
    is Ok(line) -> line
    is Err(e) ->
      when e
        is Past(value) -> \"past {value}\"
        is Unmet -> \"unmet\"
";
    agree(
        "float-loop-failure",
        &module(
            helpers,
            &[
                "told(2, first: 1.0, limit: 100.0)",
                "told(5, first: 1.0, limit: 3.0)",
                "told(5, first: nan(), limit: 3.0)",
            ],
        ),
        "6.25 [1.5, 2.5]\npast 6.25\npast nan\n",
        None,
    );
}

/// A module whose `main` prints `before`, then calls `pick` over `[1.5, 0.25, 2.0]`: in `pick`,
/// an `if` in an inner loop ends, on one branch, in `r`, a raw `F64` of the outer loop whose
/// word is a boxed `F64` that the outer scope owns, and `body` reads the join's value `j`
/// (#3336, the class of #3320's review round 1, H1: a word with a raw value beside it is still
/// a handle).
fn outer_raw_float_join(body: &str) -> String {
    format!(
        "module m\n\npick(xs: List[F64]) -> Unit\n  uses @console: Console[print]\n=\n  for a in xs\n    const r = a * 3.0\n    for b in xs\n      const s = b + 0.5\n      const j = if b < a then r else s\n{body}\npub main() -> Unit\n  uses @console: Console[print]\n=\n  @console.print(\"before\")\n  const xs: List[F64] = [1.5, 0.25, 2.0]\n  pick(xs)\n"
    )
}

/// #3336: a branch that ends in a raw `F64` of an enclosing scope gives the join its own
/// reference to the boxed word: the enclosing scope's word stays live, as a word read of the
/// join's value (`{j}`) shows, as the interpreter prints it, and the debug runtime counts no
/// use of a released value.
#[test]
fn a_join_of_an_outer_raw_float_keeps_it_live_for_a_word_read_3336() {
    agree(
        "float-join-word",
        &outer_raw_float_join("      @console.print(\"{j}\")\n"),
        "2.0\n4.5\n2.5\n2.0\n0.75\n2.5\n6.0\n6.0\n2.5\n",
        None,
    );
}

/// #3336: as above, with a raw read of the join's value (`*`), which unboxes the word, as the
/// interpreter computes it.
#[test]
fn a_join_of_an_outer_raw_float_keeps_it_live_for_a_raw_read_3336() {
    agree(
        "float-join-raw",
        &outer_raw_float_join("      const k = j * 2.0\n      @console.print(\"{k}\")\n"),
        "4.0\n9.0\n5.0\n4.0\n1.5\n5.0\n12.0\n12.0\n5.0\n",
        None,
    );
}
