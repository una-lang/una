//! The type that tier 1 keeps for the value of a temporary (`spec/12 §3`).
//!
//! A type that the program or the elaborator writes for a value is not a fact about it until an
//! obligation has proved it there. So what is kept is the type the value had where it came from,
//! its origin, until a flow into a target has added its obligations and left none out. The
//! fields are private, and [`Flow::end`] is the only code that keeps a target's type.

use una_core::{Base, Type};

/// What counts the obligations that a flow adds.
pub(crate) trait Obligations {
    /// How many obligations were added so far, and how many were asked for and left out.
    fn counts(&self) -> (usize, usize);
}

/// The type kept for a value: its origin's, or that of a target it is proved at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    ty: Type,
    proved: bool,
}

impl Kept {
    /// The type `ty` that a value has where it comes from: its binder's, or its expression's.
    pub(crate) fn origin(ty: Type) -> Self {
        Kept { ty, proved: false }
    }

    /// The type kept.
    pub(crate) fn ty(&self) -> &Type {
        &self.ty
    }

    /// Whether the type kept is that of a target the value is proved at.
    pub(crate) fn proved(&self) -> bool {
        self.proved
    }

    /// What is kept for the component `index` of a tuple, none for any other type.
    pub(crate) fn component(&self, index: usize) -> Option<Kept> {
        let Type::Base {
            base: Base::Tuple(types),
            ..
        } = &self.ty
        else {
            return None;
        };
        types.get(index).map(|ty| Kept {
            ty: ty.clone(),
            proved: self.proved,
        })
    }
}

/// A flow of one value into a target, whose obligations may be walked in several parts, as those
/// of the nested positions and those of the function types of one path of a join are.
#[derive(Debug)]
pub(crate) struct Flow {
    from: Kept,
    added: bool,
    left_out: bool,
}

impl Flow {
    /// The start of a flow of a value for which `from` is kept.
    pub(crate) fn new(from: Kept) -> Self {
        Flow {
            from,
            added: false,
            left_out: false,
        }
    }

    /// Walks a part of the flow, which gets the type kept for the value so far.
    pub(crate) fn part<W: Obligations>(
        &mut self,
        walker: &mut W,
        walk: impl FnOnce(&mut W, &Type),
    ) {
        let before = walker.counts();
        walk(walker, &self.from.ty);
        let after = walker.counts();
        self.added |= after.0 > before.0;
        self.left_out |= after.1 > before.1;
    }

    /// Whether an obligation of the flow was left out.
    pub(crate) fn left_out(&self) -> bool {
        self.left_out
    }

    /// The type kept once every part of the flow into `target` is walked: `target`'s, below the
    /// top, when the flow added an obligation and left none out, so that the same proof is not
    /// asked for again where the value goes next. Otherwise it is what was kept before, which
    /// the next flow compares. The top is never `target`'s: its binder proves that.
    pub(crate) fn end(self, target: &Type) -> Kept {
        if !self.added || self.left_out {
            return self.from;
        }
        let ty = match (self.from.ty, target) {
            (
                Type::Base {
                    refinements, label, ..
                },
                Type::Base { base, .. },
            ) => Type::Base {
                base: base.clone(),
                refinements,
                label,
            },
            (Type::Base { .. } | Type::Fn { .. }, target) => target.clone(),
        };
        Kept { ty, proved: true }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use una_core::Label;

    /// A walker that adds and leaves out as many obligations as each part says.
    #[derive(Default)]
    struct Counter {
        added: usize,
        left_out: usize,
    }

    impl Obligations for Counter {
        fn counts(&self) -> (usize, usize) {
            (self.added, self.left_out)
        }
    }

    fn base(base: Base) -> Type {
        Type::Base {
            base,
            refinements: Vec::new(),
            label: Label::public(),
        }
    }

    /// What is kept after a flow of `Int` into `Bool`, two types that cannot be mistaken, whose
    /// parts add and leave out `parts`.
    fn after(parts: &[(usize, usize)]) -> Kept {
        let mut counter = Counter::default();
        let mut flow = Flow::new(Kept::origin(base(Base::Int)));
        for (added, left_out) in parts {
            flow.part(&mut counter, |counter, source| {
                assert_eq!(source, &base(Base::Int), "each part compares the origin");
                counter.added += added;
                counter.left_out += left_out;
            });
        }
        flow.end(&base(Base::Bool))
    }

    #[test]
    fn a_target_is_kept_only_when_its_obligations_were_added() {
        for parts in [
            &[(1, 0)][..],
            &[(2, 0)],
            &[(0, 0), (1, 0)],
            &[(1, 0), (0, 0)],
        ] {
            assert_eq!(after(parts).ty(), &base(Base::Bool), "{parts:?}");
        }
        for parts in [&[][..], &[(0, 0)], &[(0, 1)]] {
            assert_eq!(after(parts).ty(), &base(Base::Int), "{parts:?}");
        }
    }

    #[test]
    fn one_obligation_left_out_keeps_the_origin() {
        for parts in [
            &[(1, 1)][..],
            &[(1, 0), (0, 1)],
            &[(0, 1), (1, 0)],
            &[(3, 1)],
        ] {
            let kept = after(parts);
            assert_eq!(kept.ty(), &base(Base::Int), "{parts:?}");
            assert!(!kept.proved(), "{parts:?}");
        }
    }

    #[test]
    fn a_later_flow_with_everything_added_keeps_its_own_target() {
        let mut counter = Counter::default();
        let mut flow = Flow::new(after(&[(1, 1)]));
        flow.part(&mut counter, |counter, _| counter.added += 1);
        assert_eq!(flow.end(&base(Base::Bool)).ty(), &base(Base::Bool));
    }

    #[test]
    fn a_component_is_proved_as_its_tuple_is() {
        let pair = |ty| base(Base::Tuple(vec![base(ty), base(Base::Unit)]));
        let kept = Kept::origin(pair(Base::Int));
        assert_eq!(kept.component(0), Some(Kept::origin(base(Base::Int))));
        assert_eq!(kept.component(2), None);
        let mut counter = Counter::default();
        let mut flow = Flow::new(kept);
        flow.part(&mut counter, |counter, _| counter.added += 1);
        let component = flow.end(&pair(Base::Bool)).component(0).unwrap();
        assert!(component.proved());
        assert_eq!(component.ty(), &base(Base::Bool));
    }
}
