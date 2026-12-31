//! Unification variables, for generic instantiations, empty lists and lambda parameters
//! (`spec/03 §7`).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use una_syntax::Span;

use super::label::Label;
use super::reader::LabelReader;
use super::ty::{
    Flagged, FnTy, FnUse, KindLabels, Shared, Ty, map_args, map_function, map_same, mix_nested,
    reuse,
};

/// Why a unification variable exists, for the diagnostic when inference leaves it unknown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// The element type of an empty list.
    Element,
    /// A type parameter of a generic function or kind, instantiated at a use.
    Instance { param: String, of: String },
}

#[derive(Clone, Debug)]
struct Slot {
    value: Option<Ty>,
    origin: Origin,
    span: Span,
}

/// Each node with a label below it that was erased, by its address, with the node itself and
/// its erased form: type nodes, a kind's arguments and function types, each in its own map.
#[derive(Clone, Debug, Default)]
struct ErasedMemo {
    types: Erased<Ty>,
    args: Erased<[Ty]>,
    functions: Erased<FnTy>,
}

/// Nodes by their address, each with the node itself and its erased form.
type Erased<T> = HashMap<*const (), (Shared<T>, Shared<T>)>;

/// Whether resolving a type with its labels counts as reading the labels of the watched
/// variables it meets (#3101, `spec/07 §7` rule 2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ReadMode {
    /// Every resolution with labels is a read: a solved variable replaced by its value, and,
    /// through [`Vars::note_unsolved`], an unsolved one left for the code to read as `public`.
    #[default]
    Read,
    /// The binding of a lambda parameter: a solved variable replaced by its value is a read,
    /// since the parameter's type keeps that value; an unsolved one stays a variable, which no
    /// code has read yet.
    Bind,
    /// A comparison that is made again with the final labels, as a flow into a declared type
    /// ([`super::flow::UnsettledFlow`]), or a resolution without labels: no read.
    Off,
}

/// The first read of the labels of a watched variable (#3101): its value then, or `None` when
/// it was unsolved, so read as `public` at every position.
#[derive(Clone, Debug)]
pub(crate) struct FirstRead {
    /// The variable's value when it was first read; its own labels are what the code read.
    pub(crate) value: Option<Ty>,
}

/// The unification variables of one declaration.
#[derive(Clone, Debug, Default)]
pub(crate) struct Vars {
    slots: Vec<Slot>,
    /// The labels of the kinds' fields, for the deep labels of the variables' values.
    kinds: Rc<KindLabels>,
    /// How many times a variable was solved: a memo of what variables resolve to is valid
    /// only while this stays as it was when the memo was made (ADR 0077 memo rule 3).
    generation: usize,
    /// The erased form of each labeled node erased in this declaration (ADR 0077 stage 3a).
    /// Keyed by the node's address, so each entry holds the node itself as long as it holds
    /// its address, and no freed node's address can come back to it (memo rule 1). Erasing
    /// reads no variable, so it stays valid as variables are solved.
    erased: RefCell<ErasedMemo>,
    /// Whether a type of a name that does not resolve reached a variable or a unification
    /// (#581): the declaration then reports no variable it left unsolved, which only the
    /// missing name could have solved.
    saw_unknown: bool,
    /// While unifying an expected type with a found one ([`Vars::unify_expected`]): a solved
    /// variable of the found side takes the refinements the expected side writes (ADR 0103
    /// rule 5: the expected type fixes a type argument).
    expected_wins: bool,
    /// For each variable, the lambda parameters without an annotation that receive data at a
    /// position of it (#3101), by their index in the checker's list of watched parameters, in
    /// the order they were bound: every parameter that shares the variable, so that the U4001
    /// and its repair name each of them. A variable met only at a contravariant position of
    /// such a parameter's type, outside an argument of an invariant kind parameter, is not
    /// watched, since the lambda sends data there and does not receive it.
    watched: Vec<Vec<usize>>,
    /// For each variable, whether it was met inside an argument of an invariant parameter of a
    /// kind, where every position is watched, function parameters included (ADR 0046).
    watched_whole: Vec<bool>,
    /// Whether any variable is watched: when none is, no read is recorded, in O(1).
    watching: bool,
    /// The first read of each watched variable that code read, by variable (#3101).
    reads: RefCell<BTreeMap<usize, FirstRead>>,
    /// Whether a resolution with labels is a read now.
    mode: Cell<ReadMode>,
    /// Whether the declaration is typed and its final labels are being read ([`Vars::seal`]).
    sealed: bool,
    /// Whether a label was read from a type whose variables were not replaced, or a variable
    /// was solved after the final labels were read ([`Vars::misread`]).
    misread: Cell<bool>,
}

impl Vars {
    /// No variables yet, over the kinds described by `kinds`.
    pub(crate) fn new(kinds: Rc<KindLabels>) -> Vars {
        Vars {
            slots: Vec::new(),
            kinds,
            generation: 0,
            erased: RefCell::new(ErasedMemo::default()),
            saw_unknown: false,
            expected_wins: false,
            watched: Vec::new(),
            watched_whole: Vec::new(),
            watching: false,
            reads: RefCell::new(BTreeMap::new()),
            mode: Cell::new(ReadMode::Read),
            sealed: false,
            misread: Cell::new(false),
        }
    }

    /// What `resolve` gives while a resolution with labels is a read as `mode` says. Private: the
    /// callers of this module resolve through the functions below, each of which says what
    /// checks the labels it gives.
    fn in_mode<T>(&self, mode: ReadMode, resolve: impl FnOnce() -> T) -> T {
        let saved = self.mode.replace(mode);
        let resolved = resolve();
        self.mode.set(saved);
        resolved
    }

    /// Ends the reads of the declaration (#3101): it is typed, so what is resolved from here on
    /// has the final labels of its variables, and is no read of what the code assumed.
    pub(crate) fn end_reads(&self) {
        self.mode.set(ReadMode::Off);
    }

    /// The reader of the labels of a type that code computes with, a type resolved with its
    /// labels ([`Vars::resolve_labeled`]).
    pub(crate) fn reader(&self) -> LabelReader<'_> {
        LabelReader::Code(self)
    }

    /// Reads the label at a position that is the variable `var` itself: `public`, since the
    /// position has none. Where `var` is watched and unsolved, this is a read of it when `counts`
    /// (#3101). A watched variable that is solved was not replaced by its value, whose labels are
    /// then missing here: the declaration is refused ([`Vars::misread`]). O(1).
    pub(super) fn read_variable(&self, var: usize, counts: bool) -> Label {
        if self.watching && !self.watchers(var).is_empty() {
            let solved = self.slots.get(var).is_some_and(|slot| slot.value.is_some());
            if solved {
                self.misread.set(true);
            } else if counts && self.mode.get() != ReadMode::Off {
                self.note(var, None);
            }
        }
        Label::public()
    }

    /// Whether a label was read where [`Vars::read_variable`] refuses it, or a variable was
    /// solved after [`Vars::seal`]: an internal error, never an accepted declaration.
    pub(crate) fn misread(&self) -> bool {
        self.misread.get()
    }

    /// The top label of `ty`, its solved variables replaced, reading only the variables that
    /// decide it (#3101). O(S) for the resolution.
    pub(crate) fn top_label(&self, ty: &Ty) -> Label {
        let label = self
            .in_mode(ReadMode::Off, || self.resolve_labeled(ty))
            .kept_label();
        self.note_top(ty);
        label
    }

    /// [`Vars::resolve_labeled`] for a type that keeps the variables still unsolved: a solved
    /// watched variable is read, and an unsolved one is not ([`ReadMode::Bind`], #3101).
    pub(crate) fn resolve_keeping(&self, ty: &Ty) -> Ty {
        self.in_mode(ReadMode::Bind, || self.resolve_labeled(ty))
    }

    /// [`Vars::resolve_labeled`] for a flow that is checked again with the final labels
    /// ([`super::flow::UnsettledFlow`]): no read (#3101).
    pub(crate) fn resolve_again(&self, ty: &Ty) -> Ty {
        self.in_mode(ReadMode::Off, || self.resolve_labeled(ty))
    }

    /// The deep label of `ty` when it holds a watched variable, without reading it: the caller
    /// records the label again once the declaration ends (#3101). `None` when it holds none.
    /// O(S), and O(1) when no variable is watched.
    #[must_use]
    pub(crate) fn deferred_deep(&self, ty: &Ty, kinds: &KindLabels) -> Option<Label> {
        self.holds_watched(ty).then(|| {
            self.in_mode(ReadMode::Off, || {
                self.resolve_labeled(ty).deep_label(kinds, self.reader())
            })
        })
    }

    /// The parameters that watch `var`, in the order they were bound; empty when none does.
    pub(crate) fn watchers(&self, var: usize) -> &[usize] {
        self.watched.get(var).map_or(&[][..], Vec::as_slice)
    }

    /// Watches the variables at the positions of `ty` where a value of `ty` carries data in,
    /// for the parameter `param` (#3101): every position but those under an odd number of
    /// function parameters, every position of an argument of an invariant parameter of a kind,
    /// function parameters included, and so on through the values of solved variables.
    /// `covariant` is the polarity of `ty` itself. A variable is walked again only for a
    /// parameter, or a reason (`whole`), it was not yet watched for, so each variable is walked
    /// at most twice per parameter that shares it: O(P × S) for the `P` parameters that share
    /// a variable and the nodes `S` of the values walked, O(S) when none is shared.
    pub(crate) fn watch(&mut self, ty: &Ty, param: usize, covariant: bool) {
        self.watch_in(ty, param, covariant, false);
    }

    /// [`Vars::watch`]; `whole` inside an argument of an invariant kind parameter.
    fn watch_in(&mut self, ty: &Ty, param: usize, covariant: bool, whole: bool) {
        if !ty.flags().var {
            return;
        }
        match ty {
            Ty::Var(var) => {
                if !covariant && !whole {
                    return;
                }
                let var = *var;
                if self.watched.len() <= var {
                    self.watched.resize(var + 1, Vec::new());
                    self.watched_whole.resize(var + 1, false);
                }
                let (Some(params), Some(was_whole)) =
                    (self.watched.get_mut(var), self.watched_whole.get_mut(var))
                else {
                    return;
                };
                let new_param = !params.contains(&param);
                let new_whole = whole && !*was_whole;
                if !new_param && !new_whole {
                    return;
                }
                if new_param {
                    params.push(param);
                }
                if new_whole {
                    *was_whole = true;
                }
                let whole = *was_whole;
                // A new reason walks the value for every parameter of the variable.
                let params = if new_whole {
                    params.clone()
                } else {
                    vec![param]
                };
                self.watching = true;
                if let Some(value) = self.slots.get(var).and_then(|slot| slot.value.clone()) {
                    for each in params {
                        self.watch_in(&value, each, true, whole);
                    }
                }
            }
            Ty::Labeled(_, inner) | Ty::Refined(_, inner) | Ty::Measured(_, inner) => {
                self.watch_in(inner, param, covariant, whole);
            }
            Ty::List(element) | Ty::Dense(_, element) => {
                self.watch_in(element, param, covariant, whole);
            }
            Ty::Map(key, value) => {
                self.watch_in(key, param, covariant, whole);
                self.watch_in(value, param, covariant, whole);
            }
            Ty::Kind(id, args) => {
                let kinds = self.kinds.clone();
                for (index, arg) in args.iter().enumerate() {
                    // An invariant argument carries data both ways (ADR 0046): every position
                    // of it is watched, function parameters included.
                    let invariant = kinds.is_invariant(*id, index);
                    self.watch_in(arg, param, covariant || invariant, whole || invariant);
                }
            }
            Ty::Coll(_, args) => {
                for arg in args.iter() {
                    self.watch_in(arg, param, covariant, whole);
                }
            }
            Ty::Fn(function) => {
                for p in function.params.iter() {
                    self.watch_in(p, param, !covariant, whole);
                }
                self.watch_in(&function.result, param, covariant, whole);
            }
            _ => {}
        }
    }

    /// Whether `ty` holds a watched variable, directly or through the values of solved
    /// variables (#3101). O(1) when none is watched; otherwise O(S) for the nodes of `ty` and of
    /// the values it reaches that hold a variable, each variable's value walked once.
    fn holds_watched(&self, ty: &Ty) -> bool {
        self.watching && self.holds_watched_in(ty, &mut std::collections::HashSet::new())
    }

    /// [`Vars::holds_watched`], with the variables whose values were walked already.
    fn holds_watched_in(&self, ty: &Ty, seen: &mut std::collections::HashSet<usize>) -> bool {
        if !ty.flags().var {
            return false;
        }
        match ty {
            Ty::Var(var) => {
                if !self.watchers(*var).is_empty() {
                    return true;
                }
                if !seen.insert(*var) {
                    return false;
                }
                self.slots
                    .get(*var)
                    .and_then(|slot| slot.value.as_ref())
                    .is_some_and(|value| self.holds_watched_in(value, seen))
            }
            Ty::Labeled(_, inner) | Ty::Refined(_, inner) | Ty::Measured(_, inner) => {
                self.holds_watched_in(inner, seen)
            }
            Ty::List(element) | Ty::Dense(_, element) => self.holds_watched_in(element, seen),
            Ty::Map(key, value) => {
                self.holds_watched_in(key, seen) || self.holds_watched_in(value, seen)
            }
            Ty::Kind(_, args) | Ty::Coll(_, args) => {
                args.iter().any(|arg| self.holds_watched_in(arg, seen))
            }
            Ty::Fn(function) => function
                .params
                .iter()
                .chain([&function.result])
                .chain(function.fails.as_ref())
                .any(|part| self.holds_watched_in(part, seen)),
            _ => false,
        }
    }

    /// Records that code read the top label of `ty` (#3101): the labels of the variables that
    /// decide it, the chain of variables at its top through their values, and every variable a
    /// lazy label `?v` there names, which [`Vars::resolve_labeled`] settles into the top label.
    /// The positions below the top are not read. O(1) per wrapper and variable of the chain,
    /// plus a resolution with labels when a lazy label is met.
    fn note_top(&self, ty: &Ty) {
        if !self.watching || self.mode.get() == ReadMode::Off {
            return;
        }
        match ty {
            Ty::Labeled(label, inner) => {
                if label.symbols.iter().any(|s| s.starts_with('?')) {
                    // A lazy label stands for every label of its variable: read as a whole.
                    let _ = self.resolve_labeled(&Ty::Bool.with_label(label));
                }
                self.note_top(inner);
            }
            Ty::Refined(_, inner) | Ty::Measured(_, inner) => self.note_top(inner),
            Ty::Var(var) => match self.slots.get(*var).and_then(|slot| slot.value.as_ref()) {
                Some(value) => {
                    self.note(*var, Some(value));
                    self.note_top(value);
                }
                None if self.mode.get() == ReadMode::Read => self.note(*var, None),
                None => {}
            },
            _ => {}
        }
    }

    /// Records that code read the labels of the watched variables that `ty` is, through links
    /// and solved values, at its top (#3101): each such variable that is solved is read at its
    /// value. O(1) per variable of the chain, as [`Vars::shallow_ref`] walks it.
    fn note_chain(&self, ty: &Ty) {
        if !self.watching || self.mode.get() == ReadMode::Off {
            return;
        }
        let mut current = ty;
        while let Ty::Var(var) = current {
            let Some(value) = self.slots.get(*var).and_then(|slot| slot.value.as_ref()) else {
                break;
            };
            self.note(*var, Some(value));
            current = value;
        }
    }

    /// Records that code read every unsolved watched variable in `ty`, a type already resolved,
    /// as `public` at every position (#3101). Only in [`ReadMode::Read`]: a parameter's binding
    /// keeps such a variable, and reads nothing. O(S) for the nodes of `ty` that hold a
    /// variable.
    pub(crate) fn note_unsolved(&self, ty: &Ty) {
        self.note_unsolved_in(ty, self.mode.get() == ReadMode::Read);
    }

    /// [`Vars::note_unsolved`] when `reading`.
    fn note_unsolved_in(&self, ty: &Ty, reading: bool) {
        if !self.watching || !reading || !ty.flags().var {
            return;
        }
        match ty {
            Ty::Var(var) => {
                if self
                    .slots
                    .get(*var)
                    .is_some_and(|slot| slot.value.is_none())
                {
                    self.note(*var, None);
                }
            }
            Ty::Labeled(_, inner) | Ty::Refined(_, inner) | Ty::Measured(_, inner) => {
                self.note_unsolved_in(inner, true);
            }
            Ty::List(element) | Ty::Dense(_, element) => self.note_unsolved_in(element, true),
            Ty::Map(key, value) => {
                self.note_unsolved_in(key, true);
                self.note_unsolved_in(value, true);
            }
            Ty::Kind(_, args) | Ty::Coll(_, args) => {
                for arg in args.iter() {
                    self.note_unsolved_in(arg, true);
                }
            }
            Ty::Fn(function) => {
                for p in function.params.iter() {
                    self.note_unsolved_in(p, true);
                }
                self.note_unsolved_in(&function.result, true);
                if let Some(fails) = &function.fails {
                    self.note_unsolved_in(fails, true);
                }
            }
            _ => {}
        }
    }

    /// Records the first read of `var`, if it is watched: its value then, or `None`. Labels
    /// only rise, so the first read is the one every later label must stay below.
    fn note(&self, var: usize, value: Option<&Ty>) {
        if self.watchers(var).is_empty() {
            return;
        }
        self.reads
            .borrow_mut()
            .entry(var)
            .or_insert_with(|| FirstRead {
                value: value.cloned(),
            });
    }

    /// The first read of each watched variable, by variable, taken: once the declaration ends,
    /// each variable's final type MUST flow into the type it had when it was first read.
    pub(crate) fn take_reads(&self) -> BTreeMap<usize, FirstRead> {
        std::mem::take(&mut *self.reads.borrow_mut())
    }

    /// Whether code read a watched variable.
    pub(crate) fn has_reads(&self) -> bool {
        !self.reads.borrow().is_empty()
    }

    /// A new variable.
    pub(crate) fn fresh(&mut self, origin: Origin, span: Span) -> Ty {
        self.slots.push(Slot {
            value: None,
            origin,
            span,
        });
        Ty::Var(self.slots.len() - 1)
    }

    /// [`Vars::shallow`] by reference: no part of the type is copied (#331).
    fn shallow_ref<'s>(&'s self, ty: &'s Ty) -> &'s Ty {
        let mut current = ty;
        while let Ty::Var(var) = current {
            match self.slots.get(*var).and_then(|slot| slot.value.as_ref()) {
                Some(value) => current = value,
                None => break,
            }
        }
        current
    }

    /// The top node of `ty` through solved variables and labels, without rebuilding the type:
    /// what an arithmetic operator reads of its operands, unit included (ADR 0104), in O(1)
    /// nodes whatever the operand's size.
    pub(crate) fn peel(&self, ty: &Ty) -> Ty {
        let mut current = self.shallow(ty);
        // A refined element type (ADR 0103) sits inside its label, as `Pos of Meter` in a
        // `List[Pos of Meter]`: its refinements are not part of what an operator reads.
        while let Ty::Labeled(_, inner) | Ty::Refined(_, inner) = &current {
            let next = self.shallow(inner);
            current = next;
        }
        current
    }

    /// `ty` with its outermost variables replaced by their values.
    fn shallow(&self, ty: &Ty) -> Ty {
        let mut current = ty.clone();
        while let Ty::Var(var) = current {
            match self.slots.get(var).and_then(|slot| slot.value.clone()) {
                Some(value) => current = value,
                None => break,
            }
        }
        current
    }

    /// `ty` with every solved variable replaced by its value, and without labels: what type
    /// checking compares. A variable solved at a refined element type, as a lambda's parameter
    /// over a `List[Pos]`, resolves to its base: the checks that match on a type's shape see
    /// `Int`, and the recorded types, resolved with their labels, keep the refinements (ADR
    /// 0103 rule 5). Nested positions keep theirs.
    pub(crate) fn resolve_unlabeled(&self, ty: &Ty) -> Ty {
        // Without labels: no read (#3101).
        let shape = self.in_mode(ReadMode::Off, || self.resolve_shape(ty));
        match self.erase(&shape) {
            Ty::Refined(_, inner) => (*inner).clone(),
            other => other,
        }
    }

    /// [`Ty::erase`], each labeled node erased once in this declaration.
    pub(crate) fn erase(&self, ty: &Ty) -> Ty {
        if !ty.flags().label {
            return ty.clone();
        }
        match ty {
            Ty::Labeled(_, inner) => (*self.erase_node(inner)).clone(),
            // ADR 0103: erasing labels keeps the refinements of a nested position.
            Ty::Refined(refinements, inner) => {
                Ty::Refined(refinements.clone(), self.erase_node(inner))
            }
            Ty::List(element) => Ty::List(self.erase_node(element)),
            Ty::Dense(dense, element) => Ty::Dense(*dense, self.erase_node(element)),
            Ty::Map(key, value) => Ty::Map(self.erase_node(key), self.erase_node(value)),
            Ty::Kind(id, args) => Ty::Kind(*id, self.erase_args(args)),
            Ty::Coll(coll, args) => Ty::Coll(*coll, self.erase_args(args)),
            Ty::Fn(function) => Ty::Fn(self.erase_function(function)),
            other => other.clone(),
        }
    }

    /// A kind's arguments erased, once per node in this declaration: nested kinds, as
    /// `Some(Some(…))`, are arguments within arguments, with no type node between them.
    fn erase_args(&self, args: &Shared<[Ty]>) -> Shared<[Ty]> {
        if !args.flags().label {
            return args.clone();
        }
        if let Some((_, erased)) = self.erased.borrow().args.get(&args.address()) {
            return erased.clone();
        }
        let erased = map_args(args, |a| self.erase(a));
        self.erased
            .borrow_mut()
            .args
            .insert(args.address(), (args.clone(), erased.clone()));
        erased
    }

    /// A function type erased, once per node in this declaration.
    fn erase_function(&self, function: &Shared<FnTy>) -> Shared<FnTy> {
        if !function.flags().label {
            return function.clone();
        }
        if let Some((_, erased)) = self.erased.borrow().functions.get(&function.address()) {
            return erased.clone();
        }
        let erased = map_function(
            function,
            |p| self.erase(p),
            |r| self.erase(r),
            Some(&|f: &Ty| self.erase(f)),
        );
        self.erased
            .borrow_mut()
            .functions
            .insert(function.address(), (function.clone(), erased.clone()));
        erased
    }

    fn erase_node(&self, node: &Shared<Ty>) -> Shared<Ty> {
        if !node.flags().label {
            return node.clone();
        }
        if let Some((_, erased)) = self.erased.borrow().types.get(&node.address()) {
            return erased.clone();
        }
        let erased = reuse(node, self.erase(node));
        self.erased
            .borrow_mut()
            .types
            .insert(node.address(), (node.clone(), erased.clone()));
        erased
    }

    /// A resolver for the end of a declaration, once its variables are all solved: it resolves
    /// each variable once, however many types name it (ADR 0077 stage 3a, `Records::absorb`).
    /// It borrows `self`, so no variable can be solved while it lives, and it checks that too.
    pub(crate) fn resolver(&self) -> Resolver<'_> {
        Resolver {
            vars: self,
            generation: self.generation,
            shapes: RefCell::new(HashMap::new()),
        }
    }

    /// `ty` with every solved variable replaced by its value, labels included,
    /// and the label of each variable that a label names (see [`Vars::label_of`]) replaced by
    /// the join of every label of the variable's value, as it is now.
    pub(crate) fn resolve_labeled(&self, ty: &Ty) -> Ty {
        self.settle(&self.resolve_shape(ty), &[], false)
    }

    /// [`Vars::resolve_labeled`] for a local bound by `let`: the labels of solved variables are
    /// settled as they are now, and the label of a variable still unsolved is kept, so that
    /// the call that later solves it, like the call of a generic function bound with `let`,
    /// counts its labels (ADR 0038 D3.2, D-137).
    /// D-162: a variable left unsolved by the `let` keeps its label, and the local
    /// is not generalized: every call of it solves the same variable, whose labels join.
    pub(crate) fn resolve_bound(&self, ty: &Ty) -> Ty {
        self.settle(&self.resolve_shape(ty), &[], true)
    }

    /// Ends the inference of the declaration: from here on, no variable is solved or takes a
    /// label, so what [`Vars::settled`] gives is final. A debug build stops at one that does.
    pub(crate) fn seal(&mut self) {
        self.sealed = true;
    }

    /// [`Vars::resolve_labeled`] once the variables are sealed, or `None` when a variable that
    /// inference left unsolved is still in the type or behind a label that it names: such a
    /// variable has no label, where [`Vars::resolve_labeled`] reads it as `public`. O(S) for the
    /// nodes of `ty` and of the values that its labels name, each value walked once.
    pub(crate) fn settled(&self, ty: &Ty) -> Option<Ty> {
        debug_assert!(self.sealed, "a final label is read before inference ended");
        let mut seen = std::collections::HashSet::new();
        let mut work = vec![self.resolve_shape(ty)];
        while let Some(ty) = work.pop() {
            let flags = ty.flags();
            if flags.var {
                return None;
            }
            if !flags.var_label {
                continue;
            }
            let named = RefCell::new(Vec::new());
            let _ = ty.map_labels(&|label| {
                let vars = label.symbols.iter().filter_map(|s| s.strip_prefix('?'));
                named
                    .borrow_mut()
                    .extend(vars.filter_map(|n| n.parse::<usize>().ok()));
                label.clone()
            });
            for var in named.into_inner() {
                if seen.insert(var) {
                    work.push(self.resolve_shape(&Ty::Var(var)));
                }
            }
        }
        Some(self.resolve_labeled(ty))
    }

    /// The symbolic label that stands for `ℓ*(σ)` of the variables among `tys`, the join of every
    /// label of their values, resolved lazily by [`Vars::resolve_labeled`] so that labels the
    /// variables take later count (ADR 0038 D3, generic instantiation).
    pub(crate) fn label_of(tys: &[Ty]) -> Label {
        let mut label = Label::public();
        for ty in tys {
            if let Ty::Var(var) = ty {
                label.symbols.insert(&format!("?{var}"));
            }
        }
        label
    }

    /// `ty` with every solved variable replaced by its value, its own labels apart from those
    /// inside it: the top label, and the type under it with its inner labels kept.
    pub(crate) fn resolve_labels(&self, ty: &Ty) -> (Label, Ty) {
        let mut label = Label::public();
        let mut ty = self.resolve_shape(ty);
        while let Ty::Labeled(top, inner) = ty {
            label = label.join(&top);
            ty = (*inner).clone();
        }
        // The code reads these labels, an unsolved variable among them as `public` (#3101).
        self.note_unsolved(&ty);
        (label, ty)
    }

    /// `ty` with every solved variable replaced by its value, labels included, and the labels
    /// of variables left symbolic.
    pub(super) fn resolve_shape(&self, ty: &Ty) -> Ty {
        self.resolve_shape_in(ty, None)
    }

    /// [`Vars::resolve_shape`], with `shapes` holding what each solved variable resolves to
    /// when a [`Resolver`] asks.
    fn resolve_shape_in(&self, ty: &Ty, shapes: Option<&RefCell<HashMap<usize, Ty>>>) -> Ty {
        if let (Ty::Var(var), Some(shapes)) = (ty, shapes) {
            if let Some(shape) = shapes.borrow().get(var) {
                return shape.clone();
            }
            let node = self.shallow_ref(ty);
            if matches!(node, Ty::Var(_)) {
                return node.clone();
            }
            let shape = self.resolve_shape_in(node, Some(shapes));
            shapes.borrow_mut().insert(*var, shape.clone());
            return shape;
        }
        // A watched variable replaced by its value is read at it (#3101).
        if matches!(ty, Ty::Var(_)) {
            self.note_chain(ty);
        }
        // Through references, so each node of the type is visited once (#331).
        // A part that holds no solved variable comes back as the same node (ADR 0077 stage 2b).
        let node = self.shallow_ref(ty);
        // What the walk below changes: a solved variable, anywhere, the failure kind of a
        // function type included (#216), and a label not in normal form. A node that holds no
        // variable and only normal labels is its own result (ADR 0077 stage 3a).
        let flags = node.flags();
        if !flags.var && flags.normal {
            return node.clone();
        }
        let resolve = |ty: &Ty| self.resolve_shape_in(ty, shapes);
        match node {
            Ty::Labeled(label, inner) => node.relabeled(resolve(inner), label),
            Ty::Refined(refinements, inner) => {
                Ty::refined(refinements.clone(), reuse(inner, resolve(inner)))
            }
            Ty::List(element) => Ty::List(reuse(element, resolve(element))),
            Ty::Dense(dense, element) => Ty::Dense(*dense, reuse(element, resolve(element))),
            Ty::Map(key, value) => Ty::Map(reuse(key, resolve(key)), reuse(value, resolve(value))),
            Ty::Kind(id, args) => Ty::Kind(*id, map_args(args, resolve)),
            Ty::Coll(coll, args) => Ty::Coll(*coll, map_args(args, resolve)),
            // The failure kind keeps its labels too, as every part of the type does (#216).
            Ty::Fn(function) => Ty::Fn(map_function(function, resolve, resolve, Some(&resolve))),
            other => other.clone(),
        }
    }

    /// `ty`, already resolved, with the labels of variables replaced; `visiting` holds the
    /// variables being replaced, whose labels are not counted twice.
    /// `keep` keeps the labels of unsolved variables (see [`Vars::resolve_bound`]).
    fn settle(&self, ty: &Ty, visiting: &[usize], keep: bool) -> Ty {
        // What settling changes: a label that names a variable's label, and, as `map_labels`
        // rebuilds, a label not in normal form (ADR 0077 stage 3a).
        let flags = ty.flags();
        if !flags.var_label && flags.normal {
            return ty.clone();
        }
        ty.map_labels(&|label| self.settle_label(label, &mut visiting.to_vec(), keep))
    }

    pub(super) fn settle_label(
        &self,
        label: &Label,
        visiting: &mut Vec<usize>,
        keep: bool,
    ) -> Label {
        if !label.symbols.iter().any(|s| s.starts_with('?')) {
            return label.clone();
        }
        let mut settled = label.clone();
        settled.symbols.retain(|s| !s.starts_with('?'));
        for symbol in &label.symbols {
            let Some(var) = symbol
                .strip_prefix('?')
                .and_then(|n| n.parse::<usize>().ok())
            else {
                continue;
            };
            if visiting.contains(&var) {
                continue;
            }
            let value = self.resolve_shape(&Ty::Var(var));
            if keep && let Ty::Var(unsolved) = value {
                settled.symbols.insert(&format!("?{unsolved}"));
                continue;
            }
            // Settled now, into a label: an unsolved variable is read as `public`, in a
            // parameter's binding too, whose type then keeps that label (#3101).
            self.note_unsolved_in(&value, self.mode.get() != ReadMode::Off);
            visiting.push(var);
            let value = self.settle(&value, visiting, keep);
            settled = settled.join(&value.deep_label(&self.kinds, self.reader()));
            visiting.pop();
        }
        settled
    }

    /// `ty` with the variables and labels at its top removed: its shape at the top.
    fn bare(&self, ty: &Ty) -> Ty {
        let mut current = self.shallow_ref(ty);
        while let Ty::Labeled(_, inner) | Ty::Refined(_, inner) = current {
            current = self.shallow_ref(inner);
        }
        current.clone()
    }

    /// `ty` with the variables at its top replaced by their values, labels kept; its
    /// components stay as they are, so later unifications still reach their variables.
    pub(crate) fn head(&self, ty: &Ty) -> Ty {
        // Its top labels are the values' (#3101).
        self.note_chain(ty);
        match self.shallow(ty) {
            Ty::Labeled(label, inner) => self.head(&inner).with_label(&label),
            Ty::Refined(refinements, inner) => {
                Ty::refined(refinements, Shared::new(self.head(&inner)))
            }
            other => other,
        }
    }

    /// The labels of `a` and `b` joined position by position; they have one shape, as after
    /// unification. Function parameters meet, since they are contravariant.
    pub(crate) fn join(&self, a: &Ty, b: &Ty) -> Ty {
        combine(
            &self.resolve_shape(a),
            &self.resolve_shape(b),
            true,
            &self.kinds,
            self.reader(),
        )
    }

    fn occurs(&self, var: usize, ty: &Ty) -> bool {
        match self.shallow_ref(ty) {
            Ty::Labeled(_, inner) | Ty::Refined(_, inner) => self.occurs(var, inner),
            Ty::Var(other) => *other == var,
            Ty::List(element) | Ty::Dense(_, element) => self.occurs(var, element),
            Ty::Map(key, value) => self.occurs(var, key) || self.occurs(var, value),
            Ty::Kind(_, args) | Ty::Coll(_, args) => args.iter().any(|arg| self.occurs(var, arg)),
            Ty::Fn(function) => {
                function.params.iter().any(|p| self.occurs(var, p))
                    || self.occurs(var, &function.result)
            }
            _ => false,
        }
    }

    /// Solves `var` as `ty`, as it is: for the tests of what resolving gives.
    #[cfg(test)]
    pub(super) fn solve(&mut self, var: usize, ty: Ty) {
        self.bind(var, ty);
    }

    fn bind(&mut self, var: usize, ty: Ty) {
        debug_assert!(
            !self.sealed,
            "a variable is solved after the declaration's final labels were read"
        );
        if self.sealed {
            self.misread.set(true);
        }
        if ty.is_unknown() {
            self.saw_unknown = true;
        }
        // A watched variable's value carries the data its positions receive: the variables in
        // it, a variable it links to included, are watched for the same parameter (#3101).
        if !self.watchers(var).is_empty() {
            let whole = self.watched_whole.get(var).copied().unwrap_or(false);
            for param in self.watchers(var).to_vec() {
                self.watch_in(&ty, param, true, whole);
            }
        }
        if let Some(slot) = self.slots.get_mut(var) {
            slot.value = Some(ty);
            self.generation += 1;
        }
    }

    /// The solved variable that `ty` is, through labels and links between variables.
    fn solved_head(&self, ty: &Ty) -> Option<usize> {
        let mut current = ty.clone();
        loop {
            match current {
                Ty::Labeled(_, inner) | Ty::Refined(_, inner) => current = (*inner).clone(),
                Ty::Var(var) => match self.slots.get(var).and_then(|slot| slot.value.clone()) {
                    Some(Ty::Var(next)) => current = Ty::Var(next),
                    Some(Ty::Labeled(label, inner)) if matches!(*inner, Ty::Var(_)) => {
                        current = Ty::Labeled(label, inner);
                    }
                    Some(_) => return Some(var),
                    None => return None,
                },
                _ => return None,
            }
        }
    }

    /// Makes `a` and `b` equal, solving variables; false when they cannot be. The error type
    /// and `Never` agree with every type (ADR 0024 rule 2); a variable meeting `Never` stays
    /// unsolved. Labels do not take part in equality: a variable takes the labels of the type
    /// it is solved with, and a solved variable keeps the join of the labels of every type it
    /// meets.
    pub(crate) fn unify(&mut self, a: &Ty, b: &Ty) -> bool {
        self.unify_in(a, b, false)
    }

    /// [`Vars::unify`] of an `expected` type with a `found` one: a solved variable of the found
    /// side takes, at each position, the refinements the expected type writes there (ADR 0103
    /// rule 5). So `let b: List[Pos] = a.append(item: n)` instantiates `append` at `Pos`, and
    /// the argument `n` flows into `Pos` with its obligation.
    pub(crate) fn unify_expected(&mut self, expected: &Ty, found: &Ty) -> bool {
        let saved = std::mem::replace(&mut self.expected_wins, true);
        let unified = self.unify_in(expected, found, false);
        self.expected_wins = saved;
        unified
    }

    /// [`Vars::unify_expected`] of the operand of a dense kernel, whose units are the kernel's
    /// own rule (ADR 0120 rule 64): `magnitude` and `found` are the types of the parameter and
    /// of the operand, resolved and without their units. `expected` is the parameter's type as
    /// the call instantiates it: the variables solved in it, which `magnitude` no longer names,
    /// take the labels of `found` as [`Vars::unify`] gives them, and keep their units.
    pub(crate) fn unify_magnitudes(&mut self, expected: &Ty, magnitude: &Ty, found: &Ty) -> bool {
        if !self.unify_expected(magnitude, found) {
            return false;
        }
        self.take_labels(expected, found);
        true
    }

    /// Joins the labels of `found` into the solved variables of `ty`, of one shape with it but
    /// for units: a variable keeps its unit and its refinements. The parameters of the dense
    /// kernels are dense values and scalars of one type parameter, so no other type holds a
    /// variable here.
    fn take_labels(&mut self, ty: &Ty, found: &Ty) {
        if !found.flags().label {
            return;
        }
        if let Some(var) = self.solved_head(ty)
            && let Some(value) = self.slots.get(var).and_then(|slot| slot.value.clone())
        {
            let joined = overlay(&self.join(&value, found), &self.resolve_shape(&value));
            self.bind(var, joined);
        } else if let (Ty::Dense(_, element), Ty::Dense(_, other)) =
            (ty.unlabeled(), found.unlabeled())
        {
            self.take_labels(element, other);
        }
    }

    /// [`Vars::unify`]; under an invariant parameter of a kind (`fixed`), a solved variable
    /// keeps its labels, since values of the kind at one label do not flow into it at another
    /// (ADR 0046 rule 2): the flow that follows compares them.
    /// D-161: ADR 0046 fixes the flow, not unification; a join here would raise
    /// the argument after the flows that fixed it were checked.
    fn unify_in(&mut self, a: &Ty, b: &Ty, fixed: bool) -> bool {
        if !self.unify_shapes(a, b, fixed) {
            return false;
        }
        if fixed {
            return true;
        }
        for (target, other, found) in [(a, b, false), (b, a, true)] {
            if let Some(var) = self.solved_head(target)
                && let Some(value) = self.slots.get(var).and_then(|slot| slot.value.clone())
            {
                let joined = self.join(&value, other);
                let joined = if found && self.expected_wins {
                    overlay(&joined, &self.resolve_shape(other))
                } else {
                    joined
                };
                self.bind(var, joined);
            }
        }
        true
    }

    fn unify_shapes(&mut self, a: &Ty, b: &Ty, fixed: bool) -> bool {
        let (given_a, given_b) = (a, b);
        let a = self.shallow(a);
        let b = self.shallow(b);
        // Top labels do not take part in equality; an unsolved variable takes the other side
        // with its labels.
        let (a_bare, b_bare) = (self.bare(&a), self.bare(&b));
        match (&a_bare, &b_bare) {
            (Ty::Var(x), Ty::Var(y)) if x == y => return true,
            (Ty::Var(_), Ty::Never) | (Ty::Never, Ty::Var(_)) => return true,
            (Ty::Var(x), Ty::Var(y)) => {
                // The later variable points to the earlier one, whose origin is reported.
                let (early, late) = if x < y { (*x, *y) } else { (*y, *x) };
                self.bind(late, Ty::Var(early));
                return true;
            }
            (Ty::Var(var), _) => {
                if self.occurs(*var, &b) {
                    return false;
                }
                // `var` takes a copy of the value, labels included, of every variable `b` is
                // through links: a read of those (#3101).
                self.note_chain(given_b);
                self.bind(*var, b.clone());
                return true;
            }
            (_, Ty::Var(var)) => {
                if self.occurs(*var, &a) {
                    return false;
                }
                self.note_chain(given_a);
                self.bind(*var, a.clone());
                return true;
            }
            _ => {}
        }
        let (a, b) = (a_bare, b_bare);
        match (&a, &b) {
            (Ty::Never, _) | (_, Ty::Never) => true,
            (Ty::Error(_), _) | (_, Ty::Error(_)) => {
                if a.is_unknown() || b.is_unknown() {
                    self.saw_unknown = true;
                }
                true
            }
            (Ty::Fixed(x), Ty::Fixed(y)) => x == y,
            // ADR 0104 rule 2: one unit, and one magnitude type.
            (Ty::Measured(u, x), Ty::Measured(v, y)) => u == v && self.unify_in(x, y, fixed),
            (Ty::Int, Ty::Int)
            | (Ty::Bool, Ty::Bool)
            | (Ty::Text, Ty::Text)
            | (Ty::Unit, Ty::Unit)
            | (Ty::Hashed, Ty::Hashed)
            | (Ty::ReplyRight, Ty::ReplyRight)
            | (Ty::F64, Ty::F64)
            | (Ty::F32, Ty::F32) => true,
            (Ty::Decimal(a), Ty::Decimal(b)) => a == b,
            (Ty::List(x), Ty::List(y)) => self.unify_in(x, y, fixed),
            (Ty::Dense(a, x), Ty::Dense(b, y)) => a == b && self.unify_in(x, y, fixed),
            (Ty::Map(xk, xv), Ty::Map(yk, yv)) => {
                self.unify_in(xk, yk, fixed) && self.unify_in(xv, yv, fixed)
            }
            (Ty::Kind(i, xs), Ty::Kind(j, ys)) => {
                let kinds = self.kinds.clone();
                i == j
                    && xs.len() == ys.len()
                    && xs
                        .iter()
                        .zip(ys)
                        .enumerate()
                        .fold(true, |ok, (index, (x, y))| {
                            let fixed = fixed || kinds.is_invariant(*i, index);
                            self.unify_in(x, y, fixed) && ok
                        })
            }
            (Ty::Coll(i, xs), Ty::Coll(j, ys)) => {
                i == j
                    && xs.len() == ys.len()
                    && xs
                        .iter()
                        .zip(ys.iter())
                        .fold(true, |ok, (x, y)| self.unify_in(x, y, fixed) && ok)
            }
            (Ty::Param(i), Ty::Param(j)) => i == j,
            (Ty::Fn(f), Ty::Fn(g)) => {
                f.params.len() == g.params.len()
                    && f.params
                        .iter()
                        .zip(&g.params)
                        .fold(true, |ok, (x, y)| self.unify_in(x, y, fixed) && ok)
                    && self.unify_in(&f.result, &g.result, fixed)
            }
            _ => false,
        }
    }

    /// The variables still unsolved, each with its origin and span, in creation order.
    /// Whether a type of a name that does not resolve reached a variable or a unification.
    pub(crate) fn saw_unknown(&self) -> bool {
        self.saw_unknown
    }

    /// Records that the declaration refers to a name that does not resolve (#581).
    pub(crate) fn mark_unknown(&mut self) {
        self.saw_unknown = true;
    }

    /// Whether a name that does not resolve has been met, which is now `value`.
    pub(crate) fn swap_unknown(&mut self, value: bool) -> bool {
        std::mem::replace(&mut self.saw_unknown, value)
    }

    pub(crate) fn unsolved(&self) -> Vec<(Origin, Span)> {
        self.slots
            .iter()
            .filter(|slot| slot.value.is_none())
            .map(|slot| (slot.origin.clone(), slot.span))
            .collect()
    }
}

/// [`Vars::resolver`]: what each solved variable resolves to, computed once.
pub(crate) struct Resolver<'v> {
    vars: &'v Vars,
    /// The variables' generation when the resolver was made.
    generation: usize,
    /// What each solved variable resolves to, by its index: no address is a key.
    shapes: RefCell<HashMap<usize, Ty>>,
}

impl Resolver<'_> {
    /// [`Vars::resolve_labeled`], each solved variable resolved once.
    pub(crate) fn resolve_labeled(&self, ty: &Ty) -> Ty {
        debug_assert_eq!(
            self.generation, self.vars.generation,
            "a variable was solved while a resolver lived"
        );
        let shape = self.vars.resolve_shape_in(ty, Some(&self.shapes));
        self.vars.settle(&shape, &[], false)
    }
}

/// `a` and `b`, of one shape, with their labels joined (`join`) or met (not `join`) position
/// by position; function parameters take the other operation. An argument of an invariant
/// parameter of a kind keeps the labels of `a` (ADR 0046 rule 2): a value of `b` flows into
/// it only at equal labels, which the flow that follows checks (D-160).
pub(super) fn combine(a: &Ty, b: &Ty, join: bool, kinds: &KindLabels, by: LabelReader<'_>) -> Ty {
    let (la, lb) = (a.kept_label(), b.kept_label());
    let label = if join { la.join(&lb) } else { la.meet(&lb) };
    // ADR 0103 rule 5: a join keeps the refinements both sides carry at this position, and a
    // meet those of either. Without any on either side, the paths below are as before.
    if a.refinements().is_some() || b.refinements().is_some() {
        match (a.unlabeled(), b.unlabeled()) {
            (Ty::Never, _) => return b.clone().with_label(&label),
            (_, Ty::Never) => return a.clone().with_label(&label),
            (Ty::Error(_), _) | (_, Ty::Error(_)) => return Ty::error(),
            _ => {}
        }
        let refinements = mix_nested(a.refinements(), b.refinements(), join);
        let (bare_a, bare_b) = (a.unlabeled().clone(), b.unlabeled().clone());
        let base = combine(&bare_a, &bare_b, join, kinds, by);
        let base = base.unlabeled().clone();
        let inner = match refinements {
            Some(refinements) => Ty::Refined(refinements, Shared::new(base)),
            None => base,
        };
        return inner.with_label(&label);
    }
    let base = match (a.unlabeled(), b.unlabeled()) {
        (Ty::Never, other) | (other, Ty::Never) => return other.clone().with_label(&label),
        (Ty::Error(_), _) | (_, Ty::Error(_)) => return Ty::error(),
        // A child that comes out as either side's child is that child's node: a join often
        // gives back `b`, as when `a` is `b` without its labels (ADR 0077 stage 3a, R-1).
        (Ty::List(x), Ty::List(y)) => Ty::List(either(x, y, combine(x, y, join, kinds, by))),
        (Ty::Dense(a, x), Ty::Dense(b, y)) if a == b => {
            Ty::Dense(*a, either(x, y, combine(x, y, join, kinds, by)))
        }
        (Ty::Map(xk, xv), Ty::Map(yk, yv)) => Ty::Map(
            either(xk, yk, combine(xk, yk, join, kinds, by)),
            either(xv, yv, combine(xv, yv, join, kinds, by)),
        ),
        (Ty::Kind(i, xs), Ty::Kind(j, ys)) if i == j && xs.len() == ys.len() => {
            let args: Vec<Ty> = xs
                .iter()
                .zip(ys)
                .enumerate()
                .map(|(index, (x, y))| {
                    if kinds.is_invariant(*i, index) {
                        x.clone()
                    } else {
                        combine(x, y, join, kinds, by)
                    }
                })
                .collect();
            let all = |side: &[Ty]| args.iter().zip(side).all(|(new, old)| new.same(old));
            if all(xs) {
                Ty::Kind(*i, xs.clone())
            } else if all(ys) {
                Ty::Kind(*i, ys.clone())
            } else {
                Ty::Kind(*i, args.into_iter().collect())
            }
        }
        (Ty::Coll(i, xs), Ty::Coll(j, ys)) if i == j && xs.len() == ys.len() => {
            let args: Vec<Ty> = xs
                .iter()
                .zip(ys.iter())
                .map(|(x, y)| combine(x, y, join, kinds, by))
                .collect();
            let all = |side: &[Ty]| args.iter().zip(side).all(|(new, old)| new.same(old));
            if all(xs) {
                Ty::Coll(*i, xs.clone())
            } else if all(ys) {
                Ty::Coll(*i, ys.clone())
            } else {
                Ty::Coll(*i, args.into_iter().collect())
            }
        }
        (Ty::Fn(f), Ty::Fn(g)) if f.params.len() == g.params.len() => {
            let mut index = 0;
            let params = map_same(&f.params, |x| {
                let combined = match g.params.get(index) {
                    Some(y) => combine(x, y, !join, kinds, by),
                    None => x.clone(),
                };
                index += 1;
                combined
            });
            let result = combine(&f.result, &g.result, join, kinds, by);
            if Shared::ptr_eq(f, g)
                && params.is_none()
                && result.same(&f.result)
                && distinct_uses(&f.uses)
            {
                // A function node met with itself: its own `uses`, `fails` and refinements, as
                // `union_uses` and `FnRefinements::combine` of a value with itself give back.
                // Only the same node qualifies: `==` ignores refinements (D-150). `union_uses`
                // gives `uses` back only when no two of them name the same capability: the
                // first of two such would take the operations of the second.
                Ty::Fn(f.clone())
            } else {
                Ty::Fn(Shared::new(FnTy {
                    params: params.unwrap_or_else(|| f.params.clone()),
                    result,
                    // ADR 0038 D1: a joined function type keeps the `uses` and `fails` of both.
                    uses: union_uses(&f.uses, &g.uses),
                    fails: f.fails.clone().or_else(|| g.fails.clone()),
                    // ADR 0037 rule 1: the refinements of a join, position by position.
                    refinements: f.refinements.combine(&g.refinements, join),
                }))
            }
        }
        // A variable that the result does not keep is read here, at no label.
        (Ty::Var(var), other) if !matches!(other, Ty::Var(_)) => {
            by.at_variable(*var);
            other.clone()
        }
        (same, Ty::Var(var)) => {
            if !matches!(same, Ty::Var(own) if own == var) {
                by.at_variable(*var);
            }
            same.clone()
        }
        (same, _) => same.clone(),
    };
    // `base.with_label(&label)`, or the side that is already that value.
    if b.keeps(&base, &label) && !a.keeps(&base, &label) {
        return b.clone();
    }
    a.relabeled(base, &label)
}

/// `ty` with the refinements that `from`, of the same shape, writes at each position in place
/// of its own; a position where `from` writes none keeps those of `ty` (ADR 0103 rule 5).
fn overlay(ty: &Ty, from: &Ty) -> Ty {
    // Without a refinement on either side the overlay is `ty` itself, in O(1): editions
    // before `0.3` never pay for it.
    if !ty.flags().refined && !from.flags().refined {
        return ty.clone();
    }
    let inner = match (ty.unlabeled(), from.unlabeled()) {
        (Ty::List(x), Ty::List(y)) => Ty::List(Shared::new(overlay(x, y))),
        (Ty::Dense(a, x), Ty::Dense(b, y)) if a == b => Ty::Dense(*a, Shared::new(overlay(x, y))),
        (Ty::Map(xk, xv), Ty::Map(yk, yv)) => {
            Ty::Map(Shared::new(overlay(xk, yk)), Shared::new(overlay(xv, yv)))
        }
        (Ty::Kind(i, xs), Ty::Kind(j, ys)) if i == j && xs.len() == ys.len() => Ty::Kind(
            *i,
            xs.iter()
                .zip(ys.iter())
                .map(|(x, y)| overlay(x, y))
                .collect(),
        ),
        (Ty::Coll(i, xs), Ty::Coll(j, ys)) if i == j && xs.len() == ys.len() => Ty::Coll(
            *i,
            xs.iter()
                .zip(ys.iter())
                .map(|(x, y)| overlay(x, y))
                .collect(),
        ),
        (other, _) => other.clone(),
    };
    let refinements = from.refinements().or_else(|| ty.refinements()).cloned();
    let inner = match refinements {
        Some(refinements) if !matches!(inner, Ty::Error(_) | Ty::Never) => {
            Ty::refined(refinements, Shared::new(inner))
        }
        _ => inner,
    };
    inner.with_label(&ty.kept_label())
}

/// `new` as a child node: the node of `x` or of `y` when `new` is the same value as it.
fn either(x: &Shared<Ty>, y: &Shared<Ty>, new: Ty) -> Shared<Ty> {
    if new.same(x) {
        x.clone()
    } else if new.same(y) {
        y.clone()
    } else {
        Shared::new(new)
    }
}

/// The capabilities of `a` and those of `b`: a reference both name keeps the operations of
/// both, in the order of `a`, then `b`.
/// Whether no two of `uses` name the same capability, so that `union_uses(uses, uses)` is
/// `uses` itself.
fn distinct_uses(uses: &[FnUse]) -> bool {
    uses.iter().enumerate().all(|(index, u)| {
        uses.iter()
            .skip(index + 1)
            .all(|other| other.name != u.name || other.capability != u.capability)
    })
}

pub(super) fn union_uses(a: &[FnUse], b: &[FnUse]) -> Vec<FnUse> {
    let mut uses = a.to_vec();
    for need in b {
        match uses
            .iter_mut()
            .find(|u| u.name == need.name && u.capability == need.capability)
        {
            Some(known) => {
                for op in &need.ops {
                    if !known.ops.contains(op) {
                        known.ops.push(op.clone());
                    }
                }
            }
            None => uses.push(need.clone()),
        }
    }
    uses
}

#[cfg(test)]
mod tests {
    use una_syntax::{FileId, SourceDb};

    use super::*;

    fn span() -> Span {
        let mut db = SourceDb::new();
        let file: FileId = db.add("a.una", b"x");
        Span::at(file, 0)
    }

    #[test]
    fn variables_are_solved_and_resolved() {
        let mut vars = Vars::default();
        let a = vars.fresh(Origin::Element, span());
        assert!(vars.unify(
            &Ty::List(Shared::new(a.clone())),
            &Ty::List(Shared::new(Ty::Int))
        ));
        assert_eq!(vars.resolve_unlabeled(&a), Ty::Int);
        assert!(!vars.unify(&a, &Ty::Text));
        assert!(vars.unsolved().is_empty());
    }

    #[test]
    fn never_and_error_agree_with_everything() {
        let mut vars = Vars::default();
        let a = vars.fresh(Origin::Element, span());
        assert!(vars.unify(&a, &Ty::Never));
        assert_eq!(vars.unsolved().len(), 1);
        assert!(vars.unify(&Ty::error(), &Ty::Text));
        assert!(vars.unify(&a, &Ty::error()));
        assert!(vars.unsolved().is_empty());
    }

    #[test]
    fn resolving_with_labels_keeps_those_of_a_failure_kind() {
        // #216: `resolve_shape` keeps the labels inside a function type, its failure kind's
        // included, so `resolve_labels` hands them to the flow checks.
        use una_core::{Label, Level};
        let secret = Label {
            level: Level::Secret,
            categories: una_core::Names::new(),
            symbols: una_core::Names::new(),
        };
        let vars = Vars::default();
        let function = Ty::Fn(Shared::new(FnTy {
            params: vec![Ty::Int],
            result: Ty::Bool,
            uses: Vec::new(),
            fails: Some(Ty::Text.with_label(&secret)),
            refinements: super::super::ty::FnRefinements::default(),
        }));
        let (_, resolved) = vars.resolve_labels(&function);
        let Ty::Fn(resolved) = resolved else {
            panic!("a function type resolves to a function type");
        };
        assert_eq!(resolved.fails, Some(Ty::Text.with_label(&secret)));
    }

    #[test]
    fn a_kernel_parameter_takes_its_operands_labels_and_keeps_its_unit() {
        use super::super::{ty::Dense, units::Unit};
        use una_core::{Label, Level};
        let secret = Label {
            level: Level::Secret,
            categories: una_core::Names::new(),
            symbols: una_core::Names::new(),
        };
        let array = |element: Ty| Ty::Dense(Dense::Array, Shared::new(element));
        let Some(thousand) = Unit::factor(1000) else {
            panic!("a factor above zero is a unit");
        };
        let measured = Ty::measured(thousand, Ty::F64);
        for solved in [Ty::F64, measured] {
            let mut vars = Vars::default();
            let t = vars.fresh(Origin::Element, span());
            assert!(vars.unify(&t, &solved));
            // The operand's elements have a label, and neither type its unit.
            assert!(vars.unify_magnitudes(
                &array(t.clone()),
                &array(Ty::F64),
                &array(Ty::F64.with_label(&secret)),
            ));
            assert_eq!(vars.resolve_labeled(&t), solved.clone().with_label(&secret));
            // An operand without a label changes nothing, and a scalar joins at its top.
            assert!(vars.unify_magnitudes(&t, &Ty::F64, &Ty::F64));
            assert_eq!(vars.resolve_labeled(&t), solved.with_label(&secret));
        }
    }

    #[test]
    fn variables_keep_the_join_of_the_labels_they_meet() {
        use una_core::{Label, Level};
        let secret = Label {
            level: Level::Secret,
            categories: una_core::Names::new(),
            symbols: una_core::Names::new(),
        };
        let mut vars = Vars::default();
        let t = vars.fresh(Origin::Element, span());
        assert!(vars.unify(
            &Ty::List(Shared::new(t.clone())),
            &Ty::List(Shared::new(Ty::Int))
        ));
        assert!(vars.unify(&t, &Ty::Int.with_label(&secret)));
        assert_eq!(vars.resolve_labeled(&t), Ty::Int.with_label(&secret));
        assert_eq!(vars.resolve_unlabeled(&t), Ty::Int);
        // Labels never make types unequal.
        assert!(vars.unify(&Ty::Text.with_label(&secret), &Ty::Text));
        assert!(!vars.unify(&Ty::Text.with_label(&secret), &Ty::Int));
    }

    #[test]
    fn a_variable_left_unsolved_has_no_final_label() {
        let mut vars = Vars::default();
        let known = vars.fresh(Origin::Element, span());
        let unknown = vars.fresh(Origin::Element, span());
        assert!(vars.unify(&known, &Ty::Int));
        let through = vars.fresh(Origin::Element, span());
        assert!(vars.unify(&through, &Ty::List(Shared::new(unknown.clone()))));
        vars.seal();
        assert_eq!(vars.settled(&known), Some(Ty::Int));
        assert_eq!(vars.settled(&unknown), None);
        assert_eq!(vars.settled(&through), None);
        // Behind a label that names it, directly or in the value of the named variable.
        for named in [unknown, through] {
            let label = Vars::label_of(std::slice::from_ref(&named));
            assert_eq!(vars.settled(&Ty::Bool.with_label(&label)), None);
        }
        let label = Vars::label_of(&[known]);
        assert_eq!(vars.settled(&Ty::Bool.with_label(&label)), Some(Ty::Bool));
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "after the declaration's final labels were read")]
    fn a_sealed_variable_is_not_solved() {
        let mut vars = Vars::default();
        let t = vars.fresh(Origin::Element, span());
        vars.seal();
        let _ = vars.unify(&t, &Ty::Int);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "before inference ended")]
    fn a_final_label_is_not_read_before_inference_ends() {
        let _ = Vars::default().settled(&Ty::Int);
    }

    #[test]
    fn the_occurs_check_rejects_infinite_types() {
        let mut vars = Vars::default();
        let a = vars.fresh(Origin::Element, span());
        assert!(!vars.unify(&a, &Ty::List(Shared::new(a.clone()))));
    }

    #[test]
    fn two_variables_keep_the_earlier_origin() {
        let mut vars = Vars::default();
        let a = vars.fresh(Origin::Element, span());
        let b = vars.fresh(
            Origin::Instance {
                param: "T".to_owned(),
                of: "first".to_owned(),
            },
            span(),
        );
        assert!(vars.unify(&b, &a));
        assert_eq!(vars.unsolved(), vec![(Origin::Element, span())]);
    }
}
