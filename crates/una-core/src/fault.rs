//! The faults of operations at a value that an obligation or a precondition excludes, which
//! both engines raise (#2461): the interpreter stops with U8001 and the message of
//! [`Fault::message`], and native code, built without `--release`, tests the same operands
//! and aborts with U8001 and the same message (`una_rt_fault`). A verified program never
//! reaches one; the test is defense in depth against a fact that was not proven (accepted
//! ADR 0112: division checks stay in every build).
//!
//! A fault crosses from generated code to the runtime as two words, [`Fault::code`], which
//! [`Fault::from_code`] reads back.

use crate::bigint::BigInt;
use crate::{FixedOp, IntType, Prim};

/// The operations whose result on a fixed-width type carries an `overflow` obligation
/// (`spec/18 §3`), in the order of [`Fault::Overflow`]'s code.
pub const OVERFLOW_OPS: [Prim; 6] = [
    Prim::Add,
    Prim::Sub,
    Prim::Mul,
    Prim::Div,
    Prim::Mod,
    Prim::Neg,
];

/// An operation at a value its obligation or precondition excludes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// `div` (`/`) by zero (`spec/11 §4`), on `Int` or a fixed-width type.
    Div,
    /// `mod` by zero, on `Int` or a fixed-width type.
    Mod,
    /// A conversion `to_<int>()` of a value outside the range of `int` (`spec/18 §4`).
    Convert(IntType),
    /// A shift method of a fixed-width type by an amount outside `0` to the width minus one
    /// (`spec/18 §5`).
    Shift(FixedOp, IntType),
    /// `divide` or `remainder` of a `Decimal` by zero (`spec/29 §16`).
    DecimalByZero,
    /// `rescale_exact` that would drop a nonzero digit (`spec/29 §16`).
    RescaleInexact,
    /// `+`, `-`, `*`, `div`, `mod` or unary `-` (one of [`OVERFLOW_OPS`]) whose exact result
    /// lies outside the range of its fixed-width type, which the operation's `overflow`
    /// obligation excludes (`spec/18 §3`, #2482).
    Overflow(Prim, IntType),
}

impl Fault {
    /// The message of the fault, after "evaluation stopped: "; `amount` is the shift amount of
    /// [`Fault::Shift`], unused by the others.
    pub fn message(self, amount: &BigInt) -> String {
        match self {
            Fault::Div | Fault::Mod => format!(
                "`{}` by zero, which a proof obligation excludes once tier 1 verifies it",
                if self == Fault::Div { "div" } else { "mod" }
            ),
            Fault::Convert(int) => format!(
                "`{}` of a value outside `{}`, which an `overflow` obligation excludes",
                crate::Prim::Convert(Some(int)).as_str(),
                int.as_str()
            ),
            Fault::Shift(op, int) => format!(
                "`{}` by {amount}, outside `0` to `{}`, which a precondition excludes",
                op.as_str(),
                int.bits() - 1
            ),
            Fault::DecimalByZero => {
                "a decimal divided by zero, which its `division` obligation excludes".to_owned()
            }
            Fault::RescaleInexact => {
                "`rescale_exact` dropped a nonzero digit, which its precondition excludes"
                    .to_owned()
            }
            Fault::Overflow(op, int) => format!(
                "`{}` of `{}` gave a result outside `{}`, which an `overflow` obligation excludes",
                op.as_str(),
                int.as_str(),
                int.as_str()
            ),
        }
    }

    /// The fault as two words: its kind, and for a conversion the position of its type in
    /// [`IntType::ALL`], for a shift the position of its method in [`FixedOp::ALL`] times 16
    /// plus that of its type, for an overflow the position of its operation in
    /// [`OVERFLOW_OPS`] times 16 plus that of its type; 0 otherwise.
    pub fn code(self) -> (i64, i64) {
        let int_index = |int: IntType| IntType::ALL.iter().position(|x| *x == int);
        let op_index = |op: FixedOp| FixedOp::ALL.iter().position(|x| *x == op);
        let word = |n: Option<usize>| n.and_then(|n| i64::try_from(n).ok()).unwrap_or(-1);
        match self {
            Fault::Div => (0, 0),
            Fault::Mod => (1, 0),
            Fault::Convert(int) => (2, word(int_index(int))),
            Fault::Shift(op, int) => (
                3,
                word(op_index(op).zip(int_index(int)).map(|(o, i)| o * 16 + i)),
            ),
            Fault::DecimalByZero => (4, 0),
            Fault::RescaleInexact => (5, 0),
            Fault::Overflow(op, int) => (
                6,
                word(
                    OVERFLOW_OPS
                        .iter()
                        .position(|x| *x == op)
                        .zip(int_index(int))
                        .map(|(o, i)| o * 16 + i),
                ),
            ),
        }
    }

    /// The fault of [`Fault::code`]'s words, or `None` for words that name none.
    pub fn from_code(kind: i64, detail: i64) -> Option<Fault> {
        let int = |i: i64| {
            usize::try_from(i)
                .ok()
                .and_then(|i| IntType::ALL.get(i).copied())
        };
        match kind {
            0 => Some(Fault::Div),
            1 => Some(Fault::Mod),
            2 => int(detail).map(Fault::Convert),
            3 => {
                let op = usize::try_from(detail.checked_div(16)?)
                    .ok()
                    .and_then(|i| FixedOp::ALL.get(i).copied())?;
                let int = int(detail.checked_rem(16)?)?;
                op.shift().then_some(Fault::Shift(op, int))
            }
            4 => Some(Fault::DecimalByZero),
            5 => Some(Fault::RescaleInexact),
            6 => {
                let op = usize::try_from(detail.checked_div(16)?)
                    .ok()
                    .and_then(|i| OVERFLOW_OPS.get(i).copied())?;
                let int = int(detail.checked_rem(16)?)?;
                Some(Fault::Overflow(op, int))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_fault_reads_back_from_its_code() {
        let mut all = vec![
            Fault::Div,
            Fault::Mod,
            Fault::DecimalByZero,
            Fault::RescaleInexact,
        ];
        for int in IntType::ALL {
            all.push(Fault::Convert(int));
            for op in FixedOp::ALL.into_iter().filter(|op| op.shift()) {
                all.push(Fault::Shift(op, int));
            }
            for op in OVERFLOW_OPS {
                all.push(Fault::Overflow(op, int));
            }
        }
        for fault in all {
            let (kind, detail) = fault.code();
            assert_eq!(Fault::from_code(kind, detail), Some(fault), "{fault:?}");
        }
    }

    #[test]
    fn words_that_name_no_fault_read_as_none() {
        for (kind, detail) in [
            (-1, 0),
            (7, 0),
            (6, -1),
            (6, 8),
            // No seventh operation.
            (6, 6 * 16),
            (i64::MAX, 0),
            (2, 8),
            (2, -1),
            (3, -1),
            // `bit_and`, a method that shifts nothing.
            (3, 6 * 16),
            (3, 12 * 16),
            (3, 10 * 16 + 8),
        ] {
            assert_eq!(Fault::from_code(kind, detail), None, "{kind} {detail}");
        }
    }

    #[test]
    fn the_messages_are_the_interpreter_s() {
        assert_eq!(
            Fault::Div.message(&BigInt::default()),
            "`div` by zero, which a proof obligation excludes once tier 1 verifies it"
        );
        assert_eq!(
            Fault::Convert(IntType::U8).message(&BigInt::default()),
            "`to_u8` of a value outside `U8`, which an `overflow` obligation excludes"
        );
        assert_eq!(
            Fault::Shift(FixedOp::ShiftRight, IntType::U8).message(&BigInt::from(8)),
            "`shift_right` by 8, outside `0` to `7`, which a precondition excludes"
        );
        assert_eq!(
            Fault::Overflow(Prim::Div, IntType::I64).message(&BigInt::default()),
            "`div` of `I64` gave a result outside `I64`, which an `overflow` obligation excludes"
        );
    }
}
