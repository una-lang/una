//! What each primitive of Core IR takes and gives, for [`super::mistyped`]. Every match names
//! each form, so a new primitive does not compile until it has a line here, and the test below
//! holds every one of them.

use super::shape::{Place, Shape, Subst, option, plain};
use crate::{
    Atom, Base, BitSetOp, COLLECTIONS_MODULE, DecimalOp, FixedOp, FloatOp, HashMapOp, HashSetOp,
    IntType, MapOp, PRELUDE_MODULE, Prim, PriorityOp, SeqOp, SetOp, ShapeFun, Type,
};

/// What is known of an operand.
#[derive(Clone, Copy, Debug)]
pub(super) enum Seen<'t> {
    /// Its binder has no type in Core IR, or a type that inference left open.
    Open,
    /// Nothing binds its name.
    Unbound,
    /// The type of its binder.
    Typed(&'t Type),
    /// A literal.
    Literal(&'t Atom),
}

/// That a primitive has no signature: no operands of these types, or no value of this type, go
/// with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Unsigned;

/// How integers are computed where a primitive stands (`spec/18 §2` rule 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ints {
    /// In code: each operand has the type of the result, or of the other operand, and a literal
    /// is a value of its type.
    Code,
    /// In the body of a `reflect` predicate: as in code, but exact, so a literal may be outside
    /// the type.
    Reflect,
    /// In the predicate of `checked`: exact, so the integer types mix, and the result of the
    /// arithmetic is an `Int`.
    Mixed,
}

/// The operands of a primitive, in order, and its result.
pub(super) type Signature<'t> = (Vec<Shape<'t>>, Shape<'t>);

/// The signature of `prim` for the operands `seen` and a result of type `target`, each of which
/// the caller then compares. Where the operand that decides it is not known, the signature says
/// what does not depend on it: the number of the operands, and what of the others and of the
/// result is the same for all. O(1) but for `concat`, linear in its operands.
pub(super) fn signature<'t>(
    prim: Prim,
    seen: &[Seen<'t>],
    target: &'t Type,
    ints: Ints,
) -> Result<Signature<'t>, Unsigned> {
    let of = |ty| Shape::Of(ty, Subst::NONE);
    let int = || plain(Base::Int);
    let bool = || plain(Base::Bool);
    let text = || plain(Base::Text);
    match prim {
        Prim::Add | Prim::Sub | Prim::Mul | Prim::Div | Prim::Mod if mixes(target, ints) => {
            let any = Shape::Integer { param: false };
            Ok((vec![any.clone(), any], int()))
        }
        Prim::Neg if mixes(target, ints) => Ok((vec![Shape::Integer { param: false }], int())),
        // Integer arithmetic keeps its operands' type, which the result's binder has.
        Prim::Add | Prim::Sub | Prim::Mul | Prim::Div | Prim::Mod => {
            integer(target)?;
            Ok((vec![of(target), of(target)], of(target)))
        }
        Prim::Neg => {
            integer(target)?;
            Ok((vec![of(target)], of(target)))
        }
        Prim::Eq | Prim::Ne | Prim::Lt | Prim::Le | Prim::Gt | Prim::Ge => {
            let one = compared(seen, ints)?;
            Ok((vec![one.clone(), one], bool()))
        }
        Prim::Not => Ok((vec![bool()], bool())),
        Prim::Len => match seen.first().copied() {
            Some(Seen::Typed(ty)) if has_length(ty) => Ok((vec![of(ty)], int())),
            Some(Seen::Literal(Atom::Text(_))) => Ok((vec![text()], int())),
            Some(Seen::Open) => Ok((vec![Shape::Any], int())),
            _ => Err(Unsigned),
        },
        Prim::Concat => Ok((seen.iter().map(|_| text()).collect(), text())),
        Prim::ToText => Ok((vec![Shape::Any], text())),
        // `to_int` is the one conversion of a value of a type parameter (`spec/20 §1`).
        Prim::Convert(None) => Ok((vec![Shape::Integer { param: true }], int())),
        Prim::Convert(Some(to)) => Ok((
            vec![Shape::Integer { param: false }],
            plain(Base::Fixed(to)),
        )),
        Prim::Fixed(op, ty) => {
            let own = || plain(Base::Fixed(ty));
            let operands = match op {
                FixedOp::WrappingAdd
                | FixedOp::WrappingSub
                | FixedOp::WrappingMul
                | FixedOp::SaturatingAdd
                | FixedOp::SaturatingSub
                | FixedOp::SaturatingMul
                | FixedOp::BitAnd
                | FixedOp::BitOr
                | FixedOp::BitXor => vec![own(), own()],
                FixedOp::BitNot => vec![own()],
                FixedOp::ShiftRight | FixedOp::WrappingShiftLeft => vec![own(), int()],
            };
            Ok((operands, own()))
        }
        Prim::Map(op) => {
            let (map, args) = receiver(seen, PRELUDE_MODULE, &["Map"])?;
            let (key, value) = (argument(args, 0)?, argument(args, 1)?);
            Ok(match op {
                MapOp::Has => (vec![map, key], bool()),
                MapOp::Get => (vec![map, key], option(value)),
                MapOp::With => (vec![map.clone(), key, value], map),
                MapOp::Without => (vec![map.clone(), key], map),
                MapOp::Keys => (vec![map], list(key)),
                MapOp::Values => (vec![map], list(value)),
                MapOp::Entries => (vec![map], list(entry(key, value))),
            })
        }
        Prim::Seq(op) => {
            let (seq, args) = receiver(seen, COLLECTIONS_MODULE, &["Stack", "Queue"])?;
            let item = argument(args, 0)?;
            Ok(match op {
                SeqOp::PushFront | SeqOp::PushBack => (vec![seq.clone(), item], seq),
                SeqOp::PopFront | SeqOp::PopBack => (vec![seq.clone()], seq),
                SeqOp::PeekFront | SeqOp::PeekBack => (vec![seq], option(item)),
                SeqOp::Items => (vec![seq], list(item)),
            })
        }
        Prim::Set(op) => {
            let (set, args) = receiver(seen, COLLECTIONS_MODULE, &["Set"])?;
            let item = argument(args, 0)?;
            Ok(match op {
                SetOp::Has => (vec![set, item], bool()),
                SetOp::With | SetOp::Without => (vec![set.clone(), item], set),
                SetOp::First | SetOp::Last => (vec![set], option(item)),
                SetOp::Between => (vec![set, item.clone(), item.clone()], list(item)),
                SetOp::Items => (vec![set], list(item)),
                SetOp::Union | SetOp::Intersection | SetOp::Difference => {
                    (vec![set.clone(), set.clone()], set)
                }
                SetOp::IsSubset => (vec![set.clone(), set], bool()),
            })
        }
        Prim::HashMap(op) => {
            let (map, args) = receiver(seen, COLLECTIONS_MODULE, &["HashMap"])?;
            let (key, value) = (argument(args, 0)?, argument(args, 1)?);
            Ok(match op {
                HashMapOp::Has => (vec![map, key], bool()),
                HashMapOp::Get => (vec![map, key], option(value)),
                HashMapOp::With => (vec![map.clone(), key, value], map),
                HashMapOp::Without => (vec![map.clone(), key], map),
                HashMapOp::Keys => (vec![map], list(key)),
                HashMapOp::Values => (vec![map], list(value)),
                HashMapOp::Entries => (vec![map], list(entry(key, value))),
                HashMapOp::SameEntries => (vec![map.clone(), map], bool()),
            })
        }
        Prim::HashSet(op) => {
            let (set, args) = receiver(seen, COLLECTIONS_MODULE, &["HashSet"])?;
            let item = argument(args, 0)?;
            Ok(match op {
                HashSetOp::Has => (vec![set, item], bool()),
                HashSetOp::With | HashSetOp::Without => (vec![set.clone(), item], set),
                HashSetOp::Items => (vec![set], list(item)),
                HashSetOp::Union | HashSetOp::Intersection | HashSetOp::Difference => {
                    (vec![set.clone(), set.clone()], set)
                }
                HashSetOp::IsSubset | HashSetOp::SameItems => (vec![set.clone(), set], bool()),
            })
        }
        Prim::Priority(op) => {
            let (queue, args) = receiver(seen, COLLECTIONS_MODULE, &["PriorityQueue"])?;
            let (item, priority) = (argument(args, 0)?, argument(args, 1)?);
            Ok(match op {
                PriorityOp::Push => (vec![queue.clone(), item, priority], queue),
                PriorityOp::Pop => (vec![queue.clone()], queue),
                PriorityOp::Peek => (vec![queue], option(item)),
                PriorityOp::PeekPriority => (vec![queue], option(priority)),
                PriorityOp::PeekRanked => {
                    let ranked = Shape::Named(COLLECTIONS_MODULE, "Ranked", vec![item, priority]);
                    (vec![queue], option(ranked))
                }
                PriorityOp::Items => (vec![queue], list(item)),
            })
        }
        Prim::BitSet(op) => {
            let bits = Shape::Named(COLLECTIONS_MODULE, "BitSet", Vec::new());
            Ok(match op {
                BitSetOp::Size => (vec![bits], int()),
                BitSetOp::Has => (vec![bits, int()], bool()),
                BitSetOp::With | BitSetOp::Without => (vec![bits.clone(), int()], bits),
                BitSetOp::Union | BitSetOp::Intersection | BitSetOp::Difference => {
                    (vec![bits.clone(), bits.clone()], bits)
                }
                BitSetOp::IsSubset => (vec![bits.clone(), bits], bool()),
                BitSetOp::First | BitSetOp::Last => (vec![bits], option(int())),
                BitSetOp::Items => (vec![bits], list(int())),
            })
        }
        Prim::Float(op) => float(op, false),
        Prim::Float32(op) => float(op, true),
        Prim::Shape(fun) => {
            let of: &'static [&'static str] = match fun {
                ShapeFun::Rows | ShapeFun::Columns => &["Matrix"],
                ShapeFun::Rank | ShapeFun::Count => &["Tensor"],
                ShapeFun::Size => &["Lu"],
            };
            let (dense, _) = receiver(seen, PRELUDE_MODULE, of)?;
            Ok((vec![dense], int()))
        }
        Prim::Decimal(op) => decimal(op, seen),
    }
}

/// The operators, methods and conversions of `F64`, or of `F32` when `single`.
fn float<'t>(op: FloatOp, single: bool) -> Result<Signature<'t>, Unsigned> {
    let own = || plain(if single { Base::F32 } else { Base::F64 });
    let bool = || plain(Base::Bool);
    Ok(match op {
        FloatOp::Neg
        | FloatOp::Abs
        | FloatOp::Sqrt
        | FloatOp::Floor
        | FloatOp::Ceil
        | FloatOp::Trunc
        | FloatOp::RoundHalfEven
        | FloatOp::RoundHalfAway => (vec![own()], own()),
        FloatOp::Add
        | FloatOp::Sub
        | FloatOp::Mul
        | FloatOp::Div
        | FloatOp::Rem
        | FloatOp::CopySign
        | FloatOp::IeeeMin
        | FloatOp::IeeeMax => (vec![own(), own()], own()),
        FloatOp::Fma | FloatOp::Clamp => (vec![own(), own(), own()], own()),
        FloatOp::Eq
        | FloatOp::Ne
        | FloatOp::Lt
        | FloatOp::Le
        | FloatOp::Gt
        | FloatOp::Ge
        | FloatOp::IeeeEq
        | FloatOp::IeeeNe
        | FloatOp::IeeeLt
        | FloatOp::IeeeLe
        | FloatOp::IeeeGt
        | FloatOp::IeeeGe => (vec![own(), own()], bool()),
        FloatOp::IsNan
        | FloatOp::IsFinite
        | FloatOp::IsInfinite
        | FloatOp::IsSignNegative
        | FloatOp::IsZero
        | FloatOp::IsPositiveZero
        | FloatOp::IsNegativeZero => (vec![own()], bool()),
        FloatOp::ToBits => {
            let bits = if single { IntType::U32 } else { IntType::U64 };
            (vec![own()], plain(Base::Fixed(bits)))
        }
        FloatOp::ToIntExact => (vec![own()], option(plain(Base::Int))),
        FloatOp::FromInt => (vec![Shape::Integer { param: false }], own()),
        FloatOp::ToText => (vec![own()], plain(Base::Text)),
        FloatOp::ToF32 if !single => (vec![own()], plain(Base::F32)),
        FloatOp::ToF64 if single => (vec![own()], plain(Base::F64)),
        // A conversion of a type to itself is no primitive.
        FloatOp::ToF32 | FloatOp::ToF64 => return Err(Unsigned),
    })
}

/// The operators, methods and conversions of `Decimal[s]`, by the scales they carry.
fn decimal<'t>(op: DecimalOp, seen: &[Seen<'t>]) -> Result<Signature<'t>, Unsigned> {
    let at = |scale| plain(Base::Decimal(scale));
    let bool = || plain(Base::Bool);
    let rounding = || Shape::Named(PRELUDE_MODULE, "Rounding", Vec::new());
    Ok(match op {
        DecimalOp::Add(a, b) | DecimalOp::Sub(a, b) => (vec![at(a), at(b)], at(a.max(b))),
        DecimalOp::Mul => {
            let (a, b) = (scale(seen.first())?, scale(seen.get(1))?);
            let product = a.zip(b).map(|(a, b)| a.saturating_add(b));
            (vec![scaled(a), scaled(b)], scaled(product))
        }
        DecimalOp::Neg | DecimalOp::Abs => {
            let a = scale(seen.first())?;
            (vec![scaled(a)], scaled(a))
        }
        DecimalOp::Eq(a, b)
        | DecimalOp::Ne(a, b)
        | DecimalOp::Lt(a, b)
        | DecimalOp::Le(a, b)
        | DecimalOp::Gt(a, b)
        | DecimalOp::Ge(a, b) => (vec![at(a), at(b)], bool()),
        DecimalOp::Widen(a, s) | DecimalOp::RescaleExact(a, s) => (vec![at(a)], at(s)),
        DecimalOp::Rescale(a, s) => (vec![at(a), rounding()], at(s)),
        DecimalOp::Divide(a, b, s) => (vec![at(a), at(b), rounding()], at(s)),
        // `x - y * q`, with the quotient `q` at scale `s` (`spec/29 §16`).
        DecimalOp::Remainder(a, b, s) => (vec![at(a), at(b)], at(a.max(b.saturating_add(s)))),
        DecimalOp::ToInt(a) => (vec![at(a), rounding()], plain(Base::Int)),
        DecimalOp::Coefficient => (vec![scaled(scale(seen.first())?)], plain(Base::Int)),
        DecimalOp::FromInt => (vec![Shape::Integer { param: false }], at(0)),
        DecimalOp::FromF64(s) => (vec![plain(Base::F64), rounding()], option(at(s))),
        DecimalOp::ToF64(a) => (vec![at(a)], plain(Base::F64)),
        DecimalOp::FromF32(s) => (vec![plain(Base::F32), rounding()], option(at(s))),
        DecimalOp::ToF32(a) => (vec![at(a)], plain(Base::F32)),
        DecimalOp::ToText(a) => (vec![at(a)], plain(Base::Text)),
        DecimalOp::ToJson(a) => (
            vec![at(a)],
            Shape::Named(PRELUDE_MODULE, "Json", Vec::new()),
        ),
        // Calls of the prelude's functions in Core IR, never primitives.
        DecimalOp::Parse(_) | DecimalOp::FromJson(_) => return Err(Unsigned),
    })
}

fn list(item: Shape<'_>) -> Shape<'_> {
    Shape::Named(PRELUDE_MODULE, "List", vec![item])
}

fn entry<'t>(key: Shape<'t>, value: Shape<'t>) -> Shape<'t> {
    Shape::Named(PRELUDE_MODULE, "Entry", vec![key, value])
}

/// That integer arithmetic can give a `ty`.
fn integer(ty: &Type) -> Result<(), Unsigned> {
    match ty {
        Type::Base {
            base: Base::Int | Base::Fixed(_),
            ..
        } => Ok(()),
        // The binder of what no value ever comes to.
        Type::Base {
            base: Base::Unknown,
            ..
        } => Ok(()),
        Type::Base { .. } | Type::Fn { .. } => Err(Unsigned),
    }
}

/// Whether integer arithmetic with a result of type `target` takes operands of any integer
/// types, literals of any size included.
fn mixes(target: &Type, ints: Ints) -> bool {
    let int = matches!(
        target,
        Type::Base {
            base: Base::Int,
            ..
        }
    );
    int && ints == Ints::Mixed
}

/// The one type of the operands of a comparison: a binder's when one has a type, else that of
/// the first literal, else any when a binder has none. Where the integer types mix, any of them
/// for the operands of a comparison of integers.
fn compared<'t>(seen: &[Seen<'t>], ints: Ints) -> Result<Shape<'t>, Unsigned> {
    let typed = seen.iter().copied().find_map(|seen| match seen {
        Seen::Typed(ty) => Some(ty),
        Seen::Open | Seen::Unbound | Seen::Literal(_) => None,
    });
    if let Some(ty) = typed {
        let number = Shape::Integer { param: false };
        // The place does not change whether a type is an integer one.
        let place = Place {
            wide: false,
            dead: false,
        };
        let mixed = ints == Ints::Mixed && number.has_type(ty, place);
        return Ok(if mixed {
            number
        } else {
            Shape::Of(ty, Subst::NONE)
        });
    }
    let literal = seen.iter().find_map(|seen| match seen {
        // Compared with a value whose type is not known, an integer may be of a fixed width.
        Seen::Literal(Atom::Int(_)) => Some(Shape::Integer { param: false }),
        Seen::Literal(atom) => literal_base(atom).map(plain),
        Seen::Open | Seen::Unbound | Seen::Typed(_) => None,
    });
    let open = seen.iter().any(|seen| matches!(seen, Seen::Open));
    literal.or(open.then_some(Shape::Any)).ok_or(Unsigned)
}

/// The base type of a literal by itself.
fn literal_base(atom: &Atom) -> Option<Base> {
    Some(match atom {
        Atom::Var(_) => return None,
        Atom::Int(_) => Base::Int,
        Atom::F64(_) => Base::F64,
        Atom::Decimal { scale, .. } => Base::Decimal(*scale),
        Atom::F32(_) => Base::F32,
        Atom::Bool(_) => Base::Bool,
        Atom::Text(_) => Base::Text,
        Atom::Unit => Base::Unit,
    })
}

/// A decimal at `scale`, or at any when it is not known.
fn scaled<'t>(scale: Option<u8>) -> Shape<'t> {
    scale.map_or(Shape::Decimal, |scale| plain(Base::Decimal(scale)))
}

/// The scale of a decimal operand; `None` when its type is not known.
fn scale(seen: Option<&Seen<'_>>) -> Result<Option<u8>, Unsigned> {
    match seen {
        Some(Seen::Open) => Ok(None),
        Some(Seen::Literal(Atom::Decimal { scale, .. })) => Ok(Some(*scale)),
        Some(Seen::Typed(Type::Base {
            base: Base::Decimal(scale),
            ..
        })) => Ok(Some(*scale)),
        _ => Err(Unsigned),
    }
}

/// Whether `.len` reads a value of type `ty`.
fn has_length(ty: &Type) -> bool {
    match ty {
        Type::Base {
            base: Base::Text, ..
        } => true,
        Type::Base {
            base: Base::Named { module, name, .. },
            ..
        } => {
            (module == PRELUDE_MODULE && matches!(name.as_str(), "List" | "Map" | "Array"))
                || (module == COLLECTIONS_MODULE && crate::Coll::from_name(name).is_some())
        }
        Type::Base { .. } | Type::Fn { .. } => false,
    }
}

/// The first operand, a value of one of the kinds `names` of `module`, with its type arguments;
/// `None` for the arguments when its type is not known.
fn receiver<'t>(
    seen: &[Seen<'t>],
    module: &'static str,
    names: &'static [&'static str],
) -> Result<(Shape<'t>, Option<&'t [Type]>), Unsigned> {
    match seen.first().copied() {
        Some(Seen::Open) => Ok((Shape::OneOf(module, names), None)),
        Some(Seen::Typed(
            ty @ Type::Base {
                base:
                    Base::Named {
                        module: of,
                        name,
                        args,
                    },
                ..
            },
        )) if of == module && names.contains(&name.as_str()) => {
            Ok((Shape::Of(ty, Subst::NONE), Some(args)))
        }
        _ => Err(Unsigned),
    }
}

/// Type argument `index` of a receiver, any type when they are not known.
fn argument(args: Option<&[Type]>, index: usize) -> Result<Shape<'_>, Unsigned> {
    let Some(args) = args else {
        return Ok(Shape::Any);
    };
    let ty = args.get(index).ok_or(Unsigned)?;
    Ok(Shape::Of(ty, Subst::NONE))
}
