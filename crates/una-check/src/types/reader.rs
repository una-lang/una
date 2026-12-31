//! Who reads the labels of a type (`spec/07 §7` rule 2, #3101).
//!
//! A type may hold a variable, at a position where it has no label to give yet. So the functions
//! of [`super::ty::Ty`] that compute a label from a type ([`super::ty::Ty::top_label`],
//! [`super::ty::Ty::deep_label`] and the others) take a [`LabelReader`], which answers for each
//! variable they meet: code that reads a label cannot compile without saying who answers, and
//! the reader of a declaration being checked records the read by itself.

use super::label::Label;
use super::unify::Vars;

/// What answers for the variables of a type whose labels are read.
#[derive(Clone, Copy, Debug)]
pub(crate) enum LabelReader<'v> {
    /// Code of the declaration being checked computes with the label: a watched variable met
    /// unsolved is read at `public`, and held to it when the declaration ends; one met solved,
    /// so without the labels of its value, refuses the declaration ([`Vars::misread`]).
    Code(&'v Vars),
    /// As `Code`, for a comparison that is made again with the final labels of its variables
    /// ([`super::flow::UnsettledFlow`]): an unsolved variable is not read.
    Again(&'v Vars),
    /// A type written in a declaration, which holds no variable. Were one met, its label would be
    /// its own symbol, `?v`, which flows into no label below `⊤`.
    Written,
    /// A type recorded once its declaration was checked without an error, its variables replaced.
    /// One left has met no value, so it has no label.
    Recorded,
}

impl LabelReader<'_> {
    /// The label at a position that is the variable `var`. O(1).
    pub(super) fn at_variable(self, var: usize) -> Label {
        match self {
            LabelReader::Code(vars) => vars.read_variable(var, true),
            LabelReader::Again(vars) => vars.read_variable(var, false),
            LabelReader::Written => Label::symbol(format!("?{var}")),
            LabelReader::Recorded => Label::public(),
        }
    }
}

#[cfg(test)]
mod tests {
    use una_core::Coll;
    use una_syntax::{FileId, SourceDb, Span};

    use super::super::flow::flow_violation;
    use super::super::ty::{FnRefinements, FnTy, KindLabels, Shared, Ty};
    use super::super::unify::Origin;
    use super::*;

    fn secret() -> Label {
        Label {
            level: una_core::Level::Secret,
            ..Label::public()
        }
    }

    /// A variable of `vars` that the lambda parameter 0 watches.
    fn watched(vars: &mut Vars) -> (usize, Ty) {
        let mut db = SourceDb::new();
        let file: FileId = db.add("a.una", b"x");
        let ty = vars.fresh(Origin::Element, Span::at(file, 0));
        let Ty::Var(var) = ty else {
            panic!("a fresh variable is a variable");
        };
        vars.watch(&ty, 0, true);
        (var, ty)
    }

    /// A function that computes a label from a type.
    type Read = fn(&Ty, &KindLabels, LabelReader<'_>) -> Label;

    /// Every function that computes a label from a type, by its name.
    const READS: [(&str, Read); 7] = [
        ("top_label", |ty, _, by| ty.top_label(by)),
        ("deep_label", |ty, kinds, by| ty.deep_label(kinds, by)),
        ("argument_label", |ty, _, by| ty.argument_label(by)),
        ("computed_label", |ty, kinds, by| {
            ty.computed_label(kinds, by)
        }),
        ("every_label", |ty, kinds, by| ty.every_label(kinds, by)),
        ("compared_label", |ty, kinds, by| {
            ty.compared_label(kinds, by)
        }),
        ("sent_label", |ty, kinds, by| ty.sent_label(true, kinds, by)),
    ];

    /// Types that hold `ty` at a position that every function but `top_label` reads.
    fn around(ty: &Ty) -> Vec<Ty> {
        let node = || Shared::new(ty.clone());
        vec![
            ty.clone(),
            ty.clone().with_label(&secret()),
            Ty::List(node()),
            Ty::Map(node(), Shared::new(Ty::Int)),
            Ty::Map(Shared::new(Ty::Int), node()),
            Ty::Kind(0, vec![ty.clone()].into()),
            Ty::Coll(Coll::HashSet, vec![ty.clone()].into()),
            Ty::List(Shared::new(Ty::List(node()))),
        ]
    }

    #[test]
    fn each_label_computed_from_an_unsolved_variable_is_a_read_of_it() {
        let kinds = KindLabels::default();
        for (name, read) in READS {
            for index in 0..8 {
                if name == "top_label" && index > 1 {
                    continue;
                }
                let mut vars = Vars::default();
                let (var, ty) = watched(&mut vars);
                let types = around(&ty);
                let ty = &types[index];
                assert!(!vars.has_reads());
                let _ = read(ty, &kinds, vars.reader());
                let reads = vars.take_reads();
                assert!(
                    reads.get(&var).is_some_and(|first| first.value.is_none()),
                    "{name} of {ty:?}"
                );
                assert!(!vars.misread(), "{name} of {ty:?}");
            }
        }
    }

    #[test]
    fn a_label_of_a_part_that_is_not_computed_from_is_no_read() {
        let kinds = KindLabels::default();
        let mut vars = Vars::default();
        let (_, ty) = watched(&mut vars);
        let list = Ty::List(Shared::new(ty.clone()));
        let _ = list.top_label(vars.reader());
        let function = Ty::Fn(Shared::new(FnTy {
            params: vec![ty.clone()],
            result: Ty::Int,
            uses: Vec::new(),
            fails: None,
            refinements: FnRefinements::default(),
        }));
        let _ = function.deep_label(&kinds, vars.reader());
        let _ = function.sent_label(true, &kinds, vars.reader());
        assert!(!vars.has_reads());
        let _ = function.every_label(&kinds, vars.reader());
        assert!(vars.has_reads());
    }

    #[test]
    fn a_label_computed_before_a_solved_variable_is_replaced_refuses_the_declaration() {
        let kinds = KindLabels::default();
        for (name, read) in READS {
            let mut vars = Vars::default();
            let (var, ty) = watched(&mut vars);
            vars.solve(var, Ty::Int.with_label(&secret()));
            // Replaced first, the label is the value's, and nothing is refused.
            assert_eq!(
                read(&vars.resolve_labeled(&ty), &kinds, vars.reader()),
                secret(),
                "{name}"
            );
            assert!(!vars.misread(), "{name}");
            let _ = read(&ty, &kinds, vars.reader());
            assert!(vars.misread(), "{name}");
        }
    }

    #[test]
    fn a_comparison_that_is_made_again_reads_no_unsolved_variable() {
        let kinds = KindLabels::default();
        let mut vars = Vars::default();
        let (var, ty) = watched(&mut vars);
        let flow = |vars: &Vars, by: LabelReader<'_>| {
            let _ = flow_violation(&ty, &Ty::Int, true, &secret(), &kinds, by);
            vars.has_reads()
        };
        assert!(!flow(&vars, LabelReader::Again(&vars)));
        assert!(flow(&vars, vars.reader()));
        // One that is solved was to be replaced first there too.
        vars.solve(var, Ty::Int.with_label(&secret()));
        assert!(!vars.misread());
        flow(&vars, LabelReader::Again(&vars));
        assert!(vars.misread());
    }

    #[test]
    fn no_read_is_recorded_once_the_reads_have_ended() {
        let mut vars = Vars::default();
        let (_, ty) = watched(&mut vars);
        vars.end_reads();
        let _ = ty.top_label(vars.reader());
        let _ = vars.top_label(&ty);
        assert!(!vars.has_reads());
    }

    #[test]
    fn a_join_that_drops_a_variable_reads_it_and_one_that_keeps_it_does_not() {
        for flip in [false, true] {
            let mut vars = Vars::default();
            let (var, ty) = watched(&mut vars);
            assert_eq!(vars.join(&ty, &ty), ty);
            assert!(!vars.has_reads());
            let joined = if flip {
                vars.join(&Ty::Int, &ty)
            } else {
                vars.join(&ty, &Ty::Int)
            };
            assert_eq!(joined, Ty::Int);
            assert!(vars.take_reads().contains_key(&var));
        }
    }

    #[test]
    fn a_written_type_with_a_variable_has_a_label_that_flows_into_no_level() {
        let label = Ty::Var(3).top_label(LabelReader::Written);
        assert!(!label.is_public());
        assert!(!label.flows_to(&Label::public()));
        assert!(!label.flows_to(&secret()));
        assert!(Ty::Var(3).top_label(LabelReader::Recorded).is_public());
    }
}
