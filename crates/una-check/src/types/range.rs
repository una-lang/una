//! The literal bounds of a range over a number type (#3366): range sugar on a type
//! (`kind Ratio = F64 in 0.25..4.0`, `Decimal[2] in 0.00..100.00`) and a range test or arm
//! (`x in 0.5..1.0`).
//!
//! An integer type takes integer bounds. From edition 0.3, `F64` takes float literals (ADR 0114
//! rules 1.3, 5.4 and 5.6), and in edition 0.5 `F32` and `Decimal[s]` do too (ADR 0120 rule 2).
//! A bound of the other kind is U2001 (ADR 0114 rule 2.6, ADR 0120 rule 12); a float bound
//! that rounds to an infinity, or is not zero and rounds to zero, is U2031 (ADR 0114 rule 2.5,
//! ADR 0120 rule 5); a float bound of value zero is U2033, since a range compares with its
//! bounds by totalOrder (ADR 0114 rule 5.5); and a decimal bound must fit its scale, U2037
//! (ADR 0120 rule 2).

use una_core::float::{self, Literal as FloatLiteral};
use una_core::float32::{self, Literal as Float32Literal};
use una_core::{IntType, MAX_INT_DIGITS, decimal};
use una_diag::Code;
use una_syntax::ast::{Range, SignedInt};

use super::Report;
use super::float::float_literal_is_zero;
use super::ty::Ty;

/// The number type a range bounds, as its bounds read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RangeNumber {
    /// `Int`, or a fixed-width integer type: integer bounds.
    Integer(Option<IntType>),
    /// `F64`: float bounds, by totalOrder.
    F64,
    /// `F32`: float bounds, each rounded once to binary32.
    F32,
    /// `Decimal[s]`: float literals, each exact at scale s.
    Decimal(u8),
}

impl RangeNumber {
    /// The number type that `number`, a resolved type with no label, refinement or unit, is,
    /// when a range can bound it.
    pub(crate) fn of(number: &Ty) -> Option<RangeNumber> {
        match number {
            Ty::Int => Some(RangeNumber::Integer(None)),
            Ty::Fixed(int) => Some(RangeNumber::Integer(Some(*int))),
            Ty::F64 => Some(RangeNumber::F64),
            Ty::F32 => Some(RangeNumber::F32),
            Ty::Decimal(scale) => Some(RangeNumber::Decimal(*scale)),
            _ => None,
        }
    }

    /// The type's name with its article: `an F64`, `a Decimal[2]`, `a U8`.
    fn with_article(self) -> String {
        let name = self.name();
        let article = if name.starts_with(['D', 'U']) {
            "a"
        } else {
            "an"
        };
        format!("{article} `{name}`")
    }

    fn name(self) -> String {
        match self {
            RangeNumber::Integer(None) => "Int".to_owned(),
            RangeNumber::Integer(Some(int)) => int.as_str().to_owned(),
            RangeNumber::F64 => "F64".to_owned(),
            RangeNumber::F32 => "F32".to_owned(),
            RangeNumber::Decimal(scale) => format!("Decimal[{scale}]"),
        }
    }
}

/// The bound as written, with its sign.
pub(crate) fn bound_text(bound: &SignedInt) -> String {
    format!("{}{}", if bound.negative { "-" } else { "" }, bound.digits)
}

/// A bound as written, `-` and its literal.
fn split(text: &str) -> (bool, &str) {
    match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    }
}

/// The canonical bits of the float bound `text`, as written with its sign, of a range over
/// `F64`, when it is in range: the literal's value, negated by its sign (ADR 0114 rule 2.4).
pub(crate) fn f64_bits(text: &str) -> Option<u64> {
    let (negative, digits) = split(text);
    match float::literal(digits) {
        FloatLiteral::Value(value) => Some(if negative { -value } else { value }.to_bits()),
        FloatLiteral::Overflows | FloatLiteral::Underflows => None,
    }
}

/// The bits of the float bound `text`, as written with its sign, of a range over `F32`,
/// rounded once from its decimal value (ADR 0120 rule 6), when it is in range.
pub(crate) fn f32_bits(text: &str) -> Option<u32> {
    let (negative, digits) = split(text);
    match float32::literal(digits) {
        Float32Literal::Value(value) => Some(if negative { -value } else { value }.to_bits()),
        Float32Literal::Overflows | Float32Literal::Underflows => None,
    }
}

/// The coefficient, in decimal with an optional `-`, of the bound `text`, as written with its
/// sign, of a range over `Decimal[scale]`, when it is exact at that scale (ADR 0120 rule 12).
pub(crate) fn decimal_coefficient(text: &str, scale: u8) -> Option<String> {
    let (negative, digits) = split(text);
    match decimal::literal(digits, scale) {
        decimal::Literal::Value(coefficient) => Some(if negative {
            (-coefficient).to_string()
        } else {
            coefficient.to_string()
        }),
        decimal::Literal::Inexact | decimal::Literal::TooLong => None,
    }
}

/// Reports what is wrong with the literal bounds of `range` over `number`, and returns whether
/// both are well formed. `value` names what the range tests, `it` for range sugar, so that
/// U2033's repair can write the comparison it means.
pub(crate) fn check_bounds(
    report: &mut Report<'_>,
    number: RangeNumber,
    range: &Range,
    value: &str,
) -> bool {
    let mut ok = true;
    for bound in [&range.low, &range.high] {
        ok &= check_bound(report, number, bound);
    }
    if !ok {
        return false;
    }
    if matches!(number, RangeNumber::F64 | RangeNumber::F32) {
        for (bound, low) in [(&range.low, true), (&range.high, false)] {
            if float_literal_is_zero(&bound.digits) {
                zero_bound(report, number, range, bound, low, value);
                ok = false;
            }
        }
    }
    ok
}

/// U2001, U2031 or U2037 at the literal bound `bound` of a range over `number`.
fn check_bound(report: &mut Report<'_>, number: RangeNumber, bound: &SignedInt) -> bool {
    let text = bound_text(bound);
    let name = number.name();
    let what = number.with_article();
    match number {
        RangeNumber::Integer(_) if bound.float => {
            report.error(
                Code::U2001,
                bound.span,
                format!(
                    "the float literal `{text}` is not {what}; a range over an integer type has integer bounds"
                ),
            );
            false
        }
        RangeNumber::Integer(_) => true,
        RangeNumber::F64 | RangeNumber::F32 | RangeNumber::Decimal(_) if !bound.float => {
            let mut diagnostic = report.make(
                Code::U2001,
                bound.span,
                format!(
                    "the integer literal `{text}` is not {what}; a bound of a range over `{name}` is a literal with a point"
                ),
            );
            diagnostic.repairs.push(report.edit(
                format!("write `{text}.0`"),
                bound.span,
                format!("{text}.0"),
            ));
            report.push(diagnostic);
            false
        }
        RangeNumber::F64 => match float::literal(&bound.digits) {
            FloatLiteral::Value(_) => true,
            FloatLiteral::Overflows => {
                out_of_range(
                    report,
                    bound,
                    &text,
                    "rounds to an infinity; the largest finite `F64` is `1.7976931348623157e308`",
                );
                false
            }
            FloatLiteral::Underflows => {
                out_of_range(
                    report,
                    bound,
                    &text,
                    "is not zero and rounds to zero; the smallest positive `F64` is `5.0e-324`",
                );
                false
            }
        },
        RangeNumber::F32 => match float32::literal(&bound.digits) {
            Float32Literal::Value(_) => true,
            Float32Literal::Overflows => {
                out_of_range(
                    report,
                    bound,
                    &text,
                    "rounds to an infinity as an `F32`; the largest finite `F32` is `3.4028235e38`",
                );
                false
            }
            Float32Literal::Underflows => {
                out_of_range(
                    report,
                    bound,
                    &text,
                    "is not zero and rounds to zero as an `F32`; the smallest positive `F32` is `1.0e-45`",
                );
                false
            }
        },
        RangeNumber::Decimal(scale) => match decimal::literal(&bound.digits, scale) {
            decimal::Literal::Value(_) => true,
            decimal::Literal::Inexact => {
                report.error(
                    Code::U2037,
                    bound.span,
                    format!(
                        "the bound `{text}` has a nonzero digit beyond the scale of `Decimal[{scale}]`, and a range bound must fit the scale"
                    ),
                );
                false
            }
            decimal::Literal::TooLong => {
                report.error(
                    Code::U2037,
                    bound.span,
                    format!(
                        "the bound `{text}` has more than {MAX_INT_DIGITS} digits at the scale of `Decimal[{scale}]`, the language's digit cap"
                    ),
                );
                false
            }
        },
    }
}

/// U2031 at a float bound out of range: `what` says how it rounds.
fn out_of_range(report: &mut Report<'_>, bound: &SignedInt, text: &str, what: &str) {
    report.error(
        Code::U2031,
        bound.span,
        format!("the float bound `{text}` {what}"),
    );
}

/// U2033 at the bound `bound` of value zero, the low one when `low`, with the repair that
/// writes the range's comparisons with an IEEE method for the zero bound (ADR 0114 rule 5.5).
fn zero_bound(
    report: &mut Report<'_>,
    number: RangeNumber,
    range: &Range,
    bound: &SignedInt,
    low: bool,
    value: &str,
) {
    let name = number.name();
    let what = number.with_article();
    let text = bound_text(bound);
    let lower = if float_literal_is_zero(&range.low.digits) {
        format!("{value}.ieee_ge(other: 0.0)")
    } else {
        format!("{value} >= {}", bound_text(&range.low))
    };
    let upper = match (float_literal_is_zero(&range.high.digits), range.exclusive) {
        (true, false) => format!("{value}.ieee_le(other: 0.0)"),
        (true, true) => format!("{value}.ieee_lt(other: 0.0)"),
        (false, false) => format!("{value} <= {}", bound_text(&range.high)),
        (false, true) => format!("{value} < {}", bound_text(&range.high)),
    };
    let side = if low { "low" } else { "high" };
    let mut diagnostic = report.make(
        Code::U2033,
        bound.span,
        format!(
            "the {side} bound `{text}` compares {what} with a literal zero, which tells `-0.0` from `0.0` by the order of `{name}`"
        ),
    );
    let repair = if value == "it" {
        format!(
            "write the refinement with `where` and an IEEE method for the zero bound: `{name} where {lower} and {upper}`"
        )
    } else {
        format!("compare with an IEEE method for the zero bound: `{lower} and {upper}`")
    };
    diagnostic.repairs.push(Report::advice(repair));
    report.push(diagnostic);
}
