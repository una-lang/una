//! Whether two types of Core IR are the same type, for [`super::mistyped`]: the same base and
//! the same types inside it. Labels, refinements, capability contexts and error kinds are left
//! out: they do not change how a value is held.

use crate::{Atom, Base, IntType, Label, Type};

/// The type arguments that stand for a declaration's type parameters.
#[derive(Clone, Copy, Debug)]
pub(super) struct Subst<'t> {
    params: &'t [String],
    /// `None` when the arguments are not known: each parameter is then any type.
    args: Option<&'t [Type]>,
}

impl<'t> Subst<'t> {
    /// No declaration's: a type parameter is itself.
    pub(super) const NONE: Subst<'static> = Subst {
        params: &[],
        args: None,
    };

    /// `args` for `params`; `None` when they differ in number.
    pub(super) fn new(params: &'t [String], args: Option<&'t [Type]>) -> Option<Subst<'t>> {
        args.is_none_or(|args| args.len() == params.len())
            .then_some(Subst { params, args })
    }

    /// What stands for `ty`: `None` when it is no parameter of the declaration, and
    /// `Some(None)` when it is one whose argument is not known.
    fn of(self, ty: &Type) -> Option<Option<&'t Type>> {
        let Type::Base {
            base: Base::Param(name),
            ..
        } = ty
        else {
            return None;
        };
        let index = self.params.iter().position(|param| param == name)?;
        Some(self.args.and_then(|args| args.get(index)))
    }
}

/// Where a value stands, as far as it changes what goes with a type.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    /// Whether an integer literal may be outside its fixed-width type.
    pub(super) wide: bool,
    /// Whether nothing here is ever reached, by a binder around it that no value comes to: a
    /// type that inference left open then takes any value.
    pub(super) dead: bool,
}

/// What a value must be.
#[derive(Clone, Debug)]
pub(super) enum Shape<'t> {
    /// Any type.
    Any,
    /// `Int` or a fixed-width type, or also a type parameter.
    Integer {
        /// Whether a type parameter is one, by its constraint `Integer`.
        param: bool,
    },
    /// `Decimal`, at any scale.
    Decimal,
    /// One of these kinds of a module, with any arguments.
    OneOf(&'static str, &'static [&'static str]),
    /// A base type with no types inside it.
    Plain(Base),
    /// A type of Core IR, with the arguments of the declaration it is written in.
    Of(&'t Type, Subst<'t>),
    /// A kind, with its arguments.
    Named(&'static str, &'static str, Vec<Shape<'t>>),
}

/// `base`, one with no types inside it.
pub(super) fn plain<'t>(base: Base) -> Shape<'t> {
    Shape::Plain(base)
}

/// `Option[shape]`.
pub(super) fn option(shape: Shape<'_>) -> Shape<'_> {
    Shape::Named(crate::PRELUDE_MODULE, "Option", vec![shape])
}

impl Shape<'_> {
    /// Whether a value of type `value` is one of this shape. Linear in the smaller of the two.
    pub(super) fn has_type(&self, value: &Type, place: Place) -> bool {
        self.meets(value, place, false)
    }

    /// Whether a binder of type `binder` takes a value of this shape. Linear in the smaller of
    /// the two.
    pub(super) fn goes_to(&self, binder: &Type, place: Place) -> bool {
        self.meets(binder, place, true)
    }

    /// Whether `ty` is the type of this shape: that of a value, or of the binder of one when
    /// `binder`.
    fn meets(&self, ty: &Type, place: Place, binder: bool) -> bool {
        if open(ty) {
            return !binder || place.dead || self.is_open();
        }
        match self {
            Shape::Any => true,
            Shape::Of(own, subst) if binder => same(own, *subst, ty, Subst::NONE, place),
            Shape::Of(own, subst) => same(ty, Subst::NONE, own, *subst, place),
            Shape::Integer { param } => match ty {
                Type::Base { base, .. } => match base {
                    Base::Int | Base::Fixed(_) => true,
                    Base::Param(_) => *param,
                    _ => false,
                },
                Type::Fn { .. } => false,
            },
            Shape::Decimal => matches!(
                ty,
                Type::Base {
                    base: Base::Decimal(_),
                    ..
                }
            ),
            Shape::OneOf(own, names) => matches!(
                ty,
                Type::Base {
                    base: Base::Named { module, name, .. },
                    ..
                } if module == own && names.contains(&name.as_str())
            ),
            Shape::Plain(own) => match ty {
                Type::Base { base, .. } => same_base(own, Subst::NONE, base, Subst::NONE, place),
                Type::Fn { .. } => false,
            },
            Shape::Named(own_module, own_name, shapes) => match ty {
                Type::Base {
                    base: Base::Named { module, name, args },
                    ..
                } => {
                    module == own_module
                        && name == own_name
                        && args.len() == shapes.len()
                        && shapes
                            .iter()
                            .zip(args)
                            .all(|(shape, ty)| shape.meets(ty, place, binder))
                }
                Type::Base { .. } | Type::Fn { .. } => false,
            },
        }
    }

    /// Whether this is a type that inference left open. One that is any, as the argument of a
    /// kind is where it is not known, is not.
    pub(super) fn is_open(&self) -> bool {
        match self {
            Shape::Of(ty, subst) => match subst.of(ty) {
                Some(arg) => arg.is_some_and(open),
                None => open(ty),
            },
            Shape::Any
            | Shape::Integer { .. }
            | Shape::Decimal
            | Shape::OneOf(..)
            | Shape::Plain(_)
            | Shape::Named(..) => false,
        }
    }

    /// Whether the literal `atom` is a value of this shape.
    pub(super) fn has_literal(&self, atom: &Atom, place: Place) -> bool {
        match self {
            Shape::Any => true,
            Shape::Integer { .. } => matches!(atom, Atom::Int(_)),
            Shape::Decimal => matches!(atom, Atom::Decimal { .. }),
            Shape::Plain(base) => literal_of(atom, base, place),
            Shape::Of(ty, subst) => match subst.of(ty) {
                Some(None) => true,
                Some(Some(ty)) => Shape::Of(ty, Subst::NONE).has_literal(atom, place),
                None => match ty {
                    Type::Base { base, .. } => literal_of(atom, base, place),
                    Type::Fn { .. } => false,
                },
            },
            Shape::OneOf(..) | Shape::Named(..) => false,
        }
    }

    /// The type of a value of this shape, with no label or refinement; `None` when it is not
    /// one type. Linear in the size of the type.
    pub(super) fn to_type(&self) -> Option<Type> {
        match self {
            Shape::Any | Shape::Integer { .. } | Shape::Decimal | Shape::OneOf(..) => None,
            Shape::Plain(base) => Some(bare(base.clone())),
            Shape::Of(ty, subst) => Some(replace(ty, *subst)),
            Shape::Named(module, name, shapes) => {
                let args = shapes.iter().map(Shape::to_type).collect::<Option<_>>()?;
                Some(bare(Base::Named {
                    module: (*module).to_owned(),
                    name: (*name).to_owned(),
                    args,
                }))
            }
        }
    }
}

/// Whether inference left `ty` open.
pub(super) fn open(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Base {
            base: Base::Unknown,
            ..
        }
    )
}

/// A literal under a base type. An integer literal has the type its context gives it, `Int` or a
/// fixed-width one that holds it, or any where it may be wide; every other literal has one type.
fn literal_of(atom: &Atom, base: &Base, place: Place) -> bool {
    if matches!(base, Base::Unknown) {
        return place.dead;
    }
    match atom {
        Atom::Var(_) => false,
        Atom::Int(digits) => match base {
            Base::Int => true,
            Base::Fixed(ty) => place.wide || holds_literal(*ty, digits),
            _ => false,
        },
        Atom::F64(_) => matches!(base, Base::F64),
        Atom::Decimal { scale, .. } => matches!(base, Base::Decimal(own) if own == scale),
        Atom::F32(_) => matches!(base, Base::F32),
        Atom::Bool(_) => matches!(base, Base::Bool),
        Atom::Text(_) => matches!(base, Base::Text),
        Atom::Unit => matches!(base, Base::Unit),
    }
}

/// Whether the integer that `digits` writes is a value of `ty`.
fn holds_literal(ty: IntType, digits: &str) -> bool {
    let value = digits.parse::<i128>();
    value.is_ok_and(|value| (ty.least()..=ty.greatest()).contains(&value))
}

/// Whether a binder of type `b` under `sb` takes a value of type `a` under `sa`: they are the
/// same type. No value has an open type, so one goes with any binder, and only a value that is
/// never reached goes to an open binder. A parameter of a function value is the binder of what
/// the caller gives, so there the two change places. Linear in the smaller of the two.
fn same(a: &Type, sa: Subst<'_>, b: &Type, sb: Subst<'_>, place: Place) -> bool {
    if let Some(arg) = sa.of(a) {
        return arg.is_none_or(|arg| same(arg, Subst::NONE, b, sb, place));
    }
    if let Some(arg) = sb.of(b) {
        return arg.is_none_or(|arg| same(a, sa, arg, Subst::NONE, place));
    }
    match (a, b) {
        (Type::Base { base: x, .. }, Type::Base { base: y, .. }) => same_base(x, sa, y, sb, place),
        (
            Type::Fn {
                params: xs,
                result: x,
                ..
            },
            Type::Fn {
                params: ys,
                result: y,
                ..
            },
        ) => all_same(ys, sb, xs, sa, place) && same(x, sa, y, sb, place),
        (Type::Base { .. }, Type::Fn { .. }) => open(a),
        (Type::Fn { .. }, Type::Base { .. }) => open(b) && place.dead,
    }
}

fn all_same(xs: &[Type], sa: Subst<'_>, ys: &[Type], sb: Subst<'_>, place: Place) -> bool {
    let mut pairs = xs.iter().zip(ys);
    xs.len() == ys.len() && pairs.all(|(x, y)| same(x, sa, y, sb, place))
}

fn same_base(a: &Base, sa: Subst<'_>, b: &Base, sb: Subst<'_>, place: Place) -> bool {
    if matches!(b, Base::Unknown) {
        return place.dead || matches!(a, Base::Unknown);
    }
    match a {
        Base::Unknown => true,
        Base::Int => matches!(b, Base::Int),
        Base::Fixed(x) => matches!(b, Base::Fixed(y) if x == y),
        Base::F64 => matches!(b, Base::F64),
        Base::Decimal(x) => matches!(b, Base::Decimal(y) if x == y),
        Base::F32 => matches!(b, Base::F32),
        Base::Bool => matches!(b, Base::Bool),
        Base::Text => matches!(b, Base::Text),
        Base::Unit => matches!(b, Base::Unit),
        Base::Hashed => matches!(b, Base::Hashed),
        Base::ReplyRight => matches!(b, Base::ReplyRight),
        Base::Param(x) => matches!(b, Base::Param(y) if x == y),
        Base::Tuple(xs) => matches!(b, Base::Tuple(ys) if all_same(xs, sa, ys, sb, place)),
        Base::Named { module, name, args } => matches!(
            b,
            Base::Named { module: m, name: n, args: ys }
                if module == m && name == n && all_same(args, sa, ys, sb, place)
        ),
    }
}

fn bare(base: Base) -> Type {
    Type::Base {
        base,
        refinements: Vec::new(),
        label: Label::public(),
    }
}

/// `ty` under `subst`, with no label or refinement.
fn replace(ty: &Type, subst: Subst<'_>) -> Type {
    match subst.of(ty) {
        Some(Some(arg)) => return replace(arg, Subst::NONE),
        Some(None) => return bare(Base::Unknown),
        None => {}
    }
    let all = |types: &[Type]| types.iter().map(|ty| replace(ty, subst)).collect();
    match ty {
        Type::Base { base, .. } => bare(match base {
            Base::Named { module, name, args } => Base::Named {
                module: module.clone(),
                name: name.clone(),
                args: all(args),
            },
            Base::Tuple(types) => Base::Tuple(all(types)),
            other => other.clone(),
        }),
        Type::Fn { params, result, .. } => Type::Fn {
            params: all(params),
            result: Box::new(replace(result, subst)),
            uses: Vec::new(),
            fails: None,
            label: Label::public(),
        },
    }
}
