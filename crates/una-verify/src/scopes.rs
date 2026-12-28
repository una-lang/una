//! Where the refinement of a field holds in a query (`spec/12 §3`): on the paths that have the
//! value the field belongs to.
//!
//! A query holds the paths of a return obligation, of a branch that is not in tail position and
//! of an `attempt` as the disjuncts of one formula. A binder of one path has a value only on that
//! path, so a fact about it is asserted beside the hypotheses of the path, never for the whole
//! query. Every fact of a query is then true of every run that reaches the obligation, whatever
//! the refinements of the kinds of the other paths say.

use std::collections::{BTreeMap, BTreeSet};

use crate::smt::{Const, ConstRole, F, FunRole, is_path_selector};

/// The facts of the field terms of a query, before they have a place in it.
#[derive(Debug, Default)]
pub(crate) struct Facts {
    /// The facts of each field term.
    of: BTreeMap<F, Vec<F>>,
    /// The field terms that no assertion has, each under the term of the assertions it is a
    /// field of: the fields that an instance of extensionality adds.
    under: BTreeMap<F, Vec<F>>,
}

/// The places of the facts of a query.
#[derive(Debug, Default)]
pub(crate) struct Placed {
    /// The field terms whose facts hold on every path: they are asserted beside the assertions.
    pub(crate) everywhere: BTreeSet<F>,
    /// The facts asserted inside a path.
    pub(crate) inside: BTreeSet<F>,
    /// The assertions, with the facts of each path in it.
    pub(crate) assertions: Vec<F>,
}

impl Facts {
    /// Adds `fact`, a fact of the field term `term`.
    pub(crate) fn add(&mut self, term: &F, fact: F) {
        self.of.entry(term.clone()).or_default().push(fact);
    }

    /// Adds the field term `term`, which no assertion has, under its nearest owner in `known`,
    /// the terms of the assertions. A term with no such owner has no place, so no fact of it is
    /// asserted.
    pub(crate) fn add_under(&mut self, term: &F, known: &BTreeSet<F>) {
        let mut current = term;
        while let F::App { fun, args } = current
            && matches!(fun.role, FunRole::Field { .. })
            && let Some(owner) = args.first()
        {
            if known.contains(owner) {
                self.under
                    .entry(owner.clone())
                    .or_default()
                    .push(term.clone());
                return;
            }
            current = owner;
        }
    }

    /// Whether there is no fact to place.
    pub(crate) fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    /// Places each fact in `assertions`: in the outermost path where every binder of the term it
    /// is about has a value. A binder has a value where `bound` says so, in the context of the
    /// obligation; in a path where a hypothesis outside a deeper path mentions it; and where
    /// every path of a branch has it. A term that no path has keeps its facts out of the query.
    ///
    /// With `q` the size of the assertions and `d` the depth of their paths, O(q d log q), a
    /// comparison of two terms counted as one step: each term and each binder moves out at most
    /// `d` times. A fact is repeated at most once per path
    /// that has its term, as the hypotheses of the path are.
    pub(crate) fn place(&self, assertions: &[F], bound: &dyn Fn(&str) -> bool) -> Placed {
        let mut root = Scope::default();
        let mut paths: BTreeMap<&F, Scope<'_>> = BTreeMap::new();
        for assertion in assertions {
            match selected(assertion) {
                Some((selector, path)) => {
                    paths.insert(selector, self.survey(path));
                }
                None => self.part(assertion, &mut root),
            }
        }
        // A return obligation asserts the disjunction of its selectors, so a binder that all of
        // their paths have has a value.
        for assertion in assertions {
            let selectors: Vec<&F> = match assertion {
                F::Op { op: "or", args } => args.iter().collect(),
                other => vec![other],
            };
            let taken: Option<Vec<&Scope<'_>>> =
                selectors.into_iter().map(|one| paths.get(one)).collect();
            if let Some(taken) = taken {
                root.live.extend(shared(&taken));
            }
        }
        let mut live = root.live.clone();
        let mut found = self.fields(&root);
        for scope in root.inner.iter_mut().chain(paths.values_mut()) {
            found.extend(self.settle(scope, &mut live, bound));
        }
        let mut placed = Placed::default();
        for term in found {
            self.hold(
                term,
                &mut placed.everywhere,
                &mut Vec::new(),
                &mut Vec::new(),
            );
        }
        let mut seen = placed.everywhere.clone();
        let mut inner = root.inner.iter();
        for assertion in assertions {
            let path = selected(assertion)
                .and_then(|(selector, path)| Some((selector, path, paths.get(selector)?)));
            let rebuilt = match path {
                Some((selector, path, scope)) => F::eq(
                    selector.clone(),
                    self.rebuild(path, scope, &mut seen, &mut placed.inside),
                ),
                None => self.rebuild_part(assertion, &mut inner, &mut seen, &mut placed.inside),
            };
            placed.assertions.push(rebuilt);
        }
        placed
    }

    /// The scope of the path `path`.
    fn survey<'q>(&self, path: &'q F) -> Scope<'q> {
        let mut scope = Scope::default();
        self.part(path, &mut scope);
        scope
    }

    /// Adds the part `f` of a path to its scope: a disjunct and the consequent of an implication
    /// are scopes of their own.
    fn part<'q>(&self, f: &'q F, scope: &mut Scope<'q>) {
        match split(f) {
            Split::All(parts) => {
                for part in parts {
                    self.part(part, scope);
                }
            }
            Split::Any(parts) => {
                let paths: Vec<Scope<'q>> = parts.iter().map(|part| self.survey(part)).collect();
                scope.live.extend(shared(&paths.iter().collect::<Vec<_>>()));
                scope.inner.extend(paths);
            }
            Split::Then(guard, then) => {
                self.leaf(guard, scope);
                scope.inner.push(self.survey(then));
            }
            Split::Leaf => self.leaf(f, scope),
        }
    }

    /// Adds the binders and the field terms of `f`, a formula with no path in it, to `scope`.
    fn leaf<'q>(&self, f: &'q F, scope: &mut Scope<'q>) {
        let mut terms = Vec::new();
        f.visit(&mut terms);
        for term in terms {
            if let Some(name) = binder(term) {
                scope.live.insert(name);
            }
            if self.of.contains_key(term) || self.under.contains_key(term) {
                scope.terms.insert(term);
            }
        }
    }

    /// The field terms with a fact that `scope` has outside its deeper paths.
    fn fields<'q>(&'q self, scope: &Scope<'q>) -> BTreeSet<&'q F> {
        let mut fields = BTreeSet::new();
        for term in &scope.terms {
            let under = self.under.get(*term).into_iter().flatten();
            fields.extend(
                std::iter::once(*term)
                    .chain(under)
                    .filter(|term| self.of.contains_key(*term)),
            );
        }
        fields
    }

    /// Settles which field terms have their facts in `scope`, and gives back the ones whose
    /// binders all have a value around it, by `live` and `bound`, which belong further out.
    fn settle<'q>(
        &'q self,
        scope: &mut Scope<'q>,
        live: &mut BTreeSet<&'q str>,
        bound: &dyn Fn(&str) -> bool,
    ) -> BTreeSet<&'q F> {
        let mut added = Vec::new();
        for name in &scope.live {
            if live.insert(*name) {
                added.push(*name);
            }
        }
        let mut found = self.fields(scope);
        for inner in &mut scope.inner {
            found.extend(self.settle(inner, live, bound));
        }
        for name in added {
            live.remove(name);
        }
        let mut out = BTreeSet::new();
        for field in found {
            let mut terms = Vec::new();
            field.visit(&mut terms);
            let around = terms
                .into_iter()
                .filter_map(binder)
                .all(|name| bound(name) || live.contains(name));
            if around {
                out.insert(field);
            } else {
                scope.own.insert(field);
            }
        }
        out
    }

    /// Adds to `out` the facts of the field term `field`, and of the field terms in those facts,
    /// except of the terms in `seen`, whose facts hold there already. The terms it adds go to
    /// `seen` and `added`.
    fn hold(&self, field: &F, seen: &mut BTreeSet<F>, added: &mut Vec<F>, out: &mut Vec<F>) {
        let mut pending = vec![field];
        while let Some(term) = pending.pop() {
            let Some(facts) = self.of.get(term) else {
                continue;
            };
            if !seen.insert(term.clone()) {
                continue;
            }
            added.push(term.clone());
            for fact in facts {
                out.push(fact.clone());
                let mut terms = Vec::new();
                fact.visit(&mut terms);
                pending.extend(terms.into_iter().filter(|term| self.of.contains_key(*term)));
            }
        }
    }

    /// The path `f`, whose scope is `scope`, with its facts.
    fn rebuild(
        &self,
        f: &F,
        scope: &Scope<'_>,
        seen: &mut BTreeSet<F>,
        inside: &mut BTreeSet<F>,
    ) -> F {
        let mut added = Vec::new();
        let mut facts = Vec::new();
        for field in &scope.own {
            self.hold(field, seen, &mut added, &mut facts);
        }
        let path = self.rebuild_part(f, &mut scope.inner.iter(), seen, inside);
        for term in &added {
            seen.remove(term);
        }
        if facts.is_empty() {
            return path;
        }
        inside.extend(facts.iter().cloned());
        let mut parts = match path {
            F::Op { op: "and", args } => args,
            other => vec![other],
        };
        parts.append(&mut facts);
        F::and(parts)
    }

    /// The part `f` of a path, each path in it with its facts. `inner` gives their scopes, in
    /// the order [`Facts::part`] added them.
    fn rebuild_part(
        &self,
        f: &F,
        inner: &mut std::slice::Iter<'_, Scope<'_>>,
        seen: &mut BTreeSet<F>,
        inside: &mut BTreeSet<F>,
    ) -> F {
        match split(f) {
            Split::All(parts) => {
                let mut all = Vec::with_capacity(parts.len());
                for part in parts {
                    all.push(self.rebuild_part(part, inner, seen, inside));
                }
                F::op("and", all)
            }
            Split::Any(parts) => {
                let mut any = Vec::with_capacity(parts.len());
                for part in parts {
                    any.push(self.rebuild_next(part, inner, seen, inside));
                }
                F::op("or", any)
            }
            Split::Then(guard, then) => {
                let then = self.rebuild_next(then, inner, seen, inside);
                F::op("=>", vec![guard.clone(), then])
            }
            Split::Leaf => f.clone(),
        }
    }

    /// The path `f`, whose scope is the next one of `inner`, with its facts.
    fn rebuild_next(
        &self,
        f: &F,
        inner: &mut std::slice::Iter<'_, Scope<'_>>,
        seen: &mut BTreeSet<F>,
        inside: &mut BTreeSet<F>,
    ) -> F {
        match inner.next() {
            Some(scope) => self.rebuild(f, scope, seen, inside),
            // `part` adds one scope per path, so there is one; without it the path has no
            // facts, which proves less.
            None => f.clone(),
        }
    }
}

/// A path of a query, or the query itself: what holds together.
#[derive(Debug, Default)]
struct Scope<'q> {
    /// The binders that have a value here.
    live: BTreeSet<&'q str>,
    /// The terms here, outside the deeper paths, that have facts or fields with facts.
    terms: BTreeSet<&'q F>,
    /// The deeper paths, in the order of the formula.
    inner: Vec<Scope<'q>>,
    /// The field terms whose facts are asserted here.
    own: BTreeSet<&'q F>,
}

/// A formula by the paths in it.
enum Split<'q> {
    /// All of these hold.
    All(&'q [F]),
    /// One of these holds: each is a path.
    Any(&'q [F]),
    /// Under the first, the second holds: it is a path.
    Then(&'q F, &'q F),
    /// A formula with no path in it.
    Leaf,
}

fn split(f: &F) -> Split<'_> {
    match f {
        F::Op { op: "and", args } => Split::All(args),
        F::Op { op: "or", args } => Split::Any(args),
        F::Op { op: "=>", args } => match args.as_slice() {
            [guard, then] => Split::Then(guard, then),
            _ => Split::Leaf,
        },
        _ => Split::Leaf,
    }
}

/// The selector and the path of `assertion`, when it defines a selector of a return obligation.
fn selected(assertion: &F) -> Option<(&F, &F)> {
    let F::Op { op: "=", args } = assertion else {
        return None;
    };
    let [selector, path] = args.as_slice() else {
        return None;
    };
    is_path_selector(selector).then_some((selector, path))
}

/// The binder of the program that `term` is.
fn binder(term: &F) -> Option<&str> {
    match term {
        F::Const(Const {
            name,
            role: ConstRole::Plain,
            ..
        }) => Some(name),
        _ => None,
    }
}

/// The binders that every one of `paths` has.
fn shared<'q>(paths: &[&Scope<'q>]) -> BTreeSet<&'q str> {
    let Some((first, rest)) = paths.split_first() else {
        return BTreeSet::new();
    };
    let mut names = first.live.clone();
    for path in rest {
        names.retain(|name| path.live.contains(name));
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smt::{Fun, path_selector, reset_steps, steps};

    fn var(name: &str) -> F {
        F::Const(Const {
            name: name.to_owned(),
            sort: "Rec".to_owned(),
            role: ConstRole::Plain,
        })
    }

    fn field(owner: F) -> F {
        F::App {
            fun: Fun {
                name: "n".to_owned(),
                args: vec!["Rec".to_owned()],
                result: "Rec".to_owned(),
                role: FunRole::Field {
                    module: "m".to_owned(),
                    kind: "Rec".to_owned(),
                    variant: 0,
                    index: 0,
                    variants: 1,
                },
            },
            args: vec![owner],
        }
    }

    /// A hypothesis about `term`.
    fn about(term: &F) -> F {
        F::op(">", vec![term.clone(), F::Int("5".to_owned())])
    }

    /// The fact of the field term `term`.
    fn fact(term: &F) -> F {
        F::op("<", vec![term.clone(), F::Int("9".to_owned())])
    }

    fn facts(terms: &[&F]) -> Facts {
        let mut facts = Facts::default();
        for term in terms {
            facts.add(term, fact(term));
        }
        facts
    }

    fn nothing(_: &str) -> bool {
        false
    }

    fn texts(assertions: &[F]) -> Vec<String> {
        assertions.iter().map(F::text).collect()
    }

    #[test]
    fn a_fact_about_a_binder_of_one_path_is_asserted_on_that_path() {
        let term = field(var("v"));
        let other = about(&var("w"));
        let query = [F::or(vec![other.clone(), about(&term)])];
        let placed = facts(&[&term]).place(&query, &nothing);
        assert!(placed.everywhere.is_empty());
        assert_eq!(placed.inside, BTreeSet::from([fact(&term)]));
        let expected = F::or(vec![other, F::and(vec![about(&term), fact(&term)])]);
        assert_eq!(texts(&placed.assertions), texts(&[expected]));
    }

    #[test]
    fn a_fact_about_a_binder_with_a_value_on_every_path_is_asserted_once() {
        let term = field(var("v"));
        let binds = about(&var("v"));
        let other = about(&var("w"));
        // A hypothesis before the paths has the binder; every path has it; the context has it.
        let before = [binds.clone(), F::or(vec![other.clone(), about(&term)])];
        let each = [F::or(vec![binds, about(&term)])];
        let context = [F::or(vec![other, about(&term)])];
        let of_context = |name: &str| name == "v";
        type Bound<'a> = &'a dyn Fn(&str) -> bool;
        let cases: [(&[F], Bound<'_>); 3] = [
            (&before, &nothing),
            (&each, &nothing),
            (&context, &of_context),
        ];
        for (query, bound) in cases {
            let placed = facts(&[&term]).place(query, bound);
            assert_eq!(placed.everywhere, BTreeSet::from([term.clone()]));
            assert!(placed.inside.is_empty());
            assert_eq!(placed.assertions, query);
        }
    }

    #[test]
    fn a_fact_of_two_deeper_paths_is_asserted_on_the_path_around_them() {
        // The binder of a path that branches again: both branches have it, the other path does
        // not.
        let term = field(var("v"));
        let other = about(&var("w"));
        let branches = F::or(vec![about(&term), F::not(about(&term))]);
        let query = [F::or(vec![other.clone(), branches.clone()])];
        let placed = facts(&[&term]).place(&query, &nothing);
        assert!(placed.everywhere.is_empty());
        let expected = F::or(vec![other, F::and(vec![branches, fact(&term)])]);
        assert_eq!(texts(&placed.assertions), texts(&[expected]));
    }

    #[test]
    fn the_paths_of_a_return_obligation_are_scopes() {
        let (one, two) = (path_selector(1), path_selector(2));
        let (v, w) = (field(var("v")), field(var("w")));
        // Both paths have `w`, and only the second has `v`.
        let query = [
            F::eq(one.clone(), about(&w)),
            F::eq(two.clone(), F::and(vec![about(&w), about(&v)])),
            F::or(vec![one.clone(), two.clone()]),
        ];
        let placed = facts(&[&v, &w]).place(&query, &nothing);
        assert_eq!(placed.everywhere, BTreeSet::from([w.clone()]));
        let expected = [
            query[0].clone(),
            F::eq(two, F::and(vec![about(&w), about(&v), fact(&v)])),
            query[2].clone(),
        ];
        assert_eq!(texts(&placed.assertions), texts(&expected));
        // Without the disjunction of the selectors, nothing says that one of the paths is taken.
        let placed = facts(&[&w]).place(&query[..2], &nothing);
        assert!(placed.everywhere.is_empty());
    }

    #[test]
    fn the_consequent_of_an_implication_is_a_path_and_its_guard_is_not() {
        // The value of an `attempt`: its facts hold where it is `Ok`.
        let (v, w) = (field(var("v")), field(var("w")));
        let query = [F::op("=>", vec![about(&w), about(&v)])];
        let placed = facts(&[&v, &w]).place(&query, &nothing);
        assert_eq!(placed.everywhere, BTreeSet::from([w.clone()]));
        let expected = F::op("=>", vec![about(&w), F::and(vec![about(&v), fact(&v)])]);
        assert_eq!(texts(&placed.assertions), texts(&[expected]));
    }

    #[test]
    fn the_facts_of_a_field_in_a_fact_go_with_it() {
        let outer = field(var("v"));
        let inner = field(outer.clone());
        let mut facts = Facts::default();
        // The refinement of `outer` reads its field.
        facts.add(&outer, about(&inner));
        facts.add(&inner, fact(&inner));
        let other = about(&var("w"));
        let query = [F::or(vec![other.clone(), about(&outer)])];
        let placed = facts.place(&query, &nothing);
        let expected = F::or(vec![
            other,
            F::and(vec![about(&outer), about(&inner), fact(&inner)]),
        ]);
        assert_eq!(texts(&placed.assertions), texts(&[expected]));
    }

    #[test]
    fn a_field_that_no_assertion_has_goes_with_its_owner() {
        let v = var("v");
        let term = field(field(v.clone()));
        let mut facts = facts(&[&term]);
        facts.add_under(&term, &BTreeSet::from([v.clone()]));
        let other = about(&var("w"));
        let query = [F::or(vec![other.clone(), about(&v)])];
        let placed = facts.place(&query, &nothing);
        let expected = F::or(vec![other, F::and(vec![about(&v), fact(&term)])]);
        assert_eq!(texts(&placed.assertions), texts(&[expected]));
        // A field with no owner in the assertions has no place.
        let placed = facts.place(&[about(&var("w"))], &nothing);
        assert!(placed.everywhere.is_empty() && placed.inside.is_empty());
    }

    #[test]
    fn the_work_grows_with_the_size_of_the_query() {
        // `n` paths, each with a binder of its own, then the same nested four deep: the terms
        // met per path stay the same as `n` grows.
        let work = |n: usize, depth: usize| -> usize {
            let mut all = Facts::default();
            let mut paths = Vec::new();
            for index in 0..n {
                let term = field(var(&format!("v{index}")));
                all.add(&term, fact(&term));
                paths.push(about(&term));
            }
            let mut query = F::or(paths);
            for level in 0..depth {
                query = F::or(vec![about(&var(&format!("w{level}"))), query]);
            }
            reset_steps();
            let placed = all.place(&[query], &nothing);
            assert_eq!(placed.inside.len(), n);
            steps()
        };
        for depth in [0, 4] {
            let (small, large) = (work(100, depth), work(1_000, depth));
            assert!(
                large <= small * 11,
                "{small} steps for 100 paths, {large} for 1000"
            );
        }
    }
}
