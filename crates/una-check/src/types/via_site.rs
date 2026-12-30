//! What decides a timing site that a `via` function reaches, beside the `via`'s own work
//! (`spec/07 §5` rule 7, ADR 0098). No label is checked in a `via` body, so the outcome of a
//! deadline or a race there reaches the policy's result whatever its label. The author of the
//! policy answers for its own work: that of the `via` and of the functions of its module. Four
//! things are not that, or are more than the types there say:
//! - **beside:** a part of a task construct that runs beside the site. In code that a `via`
//!   reaches it counts at all that the `via` can hold ([`super::timing::concurrency_with`]);
//! - **inside, another policy:** all that it can hold must flow to `public`;
//! - **inside, a function or a handler of another module:** the label of its work must flow to
//!   the policy's `from`, which is what the policy says it works on;
//! - **before:** a request left running before the policy is called, whose label, with that of
//!   the code since then ([`super::age`]), must flow to `public`.
//!
//! **Whose site it is.** A site belongs to the `via` functions that reach it without the call of
//! another policy: what a policy called in a `via` does is its own. A function that several `via`
//! functions reach belongs to each of them, so its site is held to every one's rule.
//!
//! **Cost.** Each table is one closure over the graph: O(V + E) joins, those of the work of
//! other modules each O(h) for the `h` atoms of a label, and O(1) or O(h) for each site.

use std::collections::{BTreeMap, BTreeSet};

use una_core::{Label, Level};
use una_syntax::Span;

use super::Findings;
use super::env::Env;
use super::reader::LabelReader;
use super::timing::{Graph, Target, TimingFrame, ViaReach, close, over_frames, via_callers};

/// Two things with different keys, the least ones, each with a node that a message names: all
/// that a table must keep to say whether something differs from a given key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Two([Option<(usize, usize)>; 2]);

impl Two {
    fn one(key: usize, node: usize) -> Two {
        Two([Some((key, node)), None])
    }

    fn join(&self, other: &Two) -> Two {
        let mut out = Two::default();
        for &(key, node) in self.0.iter().chain(&other.0).flatten() {
            out.add(key, node);
        }
        out
    }

    fn add(&mut self, key: usize, node: usize) {
        let [first, second] = &mut self.0;
        match first {
            None => *first = Some((key, node)),
            Some(held) if held.0 == key => held.1 = held.1.min(node),
            Some(held) if key < held.0 => {
                *second = Some(*held);
                *first = Some((key, node));
            }
            Some(_) => match second {
                Some(held) if held.0 == key => held.1 = held.1.min(node),
                Some(held) if held.0 < key => {}
                _ => *second = Some((key, node)),
            },
        }
    }

    /// The first whose key is not `key`: its node.
    fn but(&self, key: Option<usize>) -> Option<usize> {
        let mut all = self.0.iter().flatten();
        all.find(|&&(own, _)| Some(own) != key)
            .map(|&(_, node)| node)
    }

    /// One of `other` whose key is not that of one of these: its node.
    fn unlike(&self, other: &Two) -> Option<usize> {
        let mine = |key: usize| self.0.iter().flatten().any(|&(own, _)| own != key);
        other
            .0
            .iter()
            .flatten()
            .find(|&&(key, _)| mine(key))
            .map(|&(_, node)| node)
    }
}

/// The work of the functions and handlers of each module, by the atoms of its label.
type Work = BTreeMap<Label, Two>;

fn join_work(a: &Work, b: &Work) -> Work {
    if a.is_empty() {
        return b.clone();
    }
    let mut out = a.clone();
    for (atom, by) in b {
        let slot = out.entry(atom.clone()).or_default();
        *slot = slot.join(by);
    }
    out
}

/// The labels whose join is `label`: its level, each category and each symbol.
fn atoms(label: &Label) -> Vec<Label> {
    let mut out = Vec::new();
    if label.level != Level::Public {
        out.push(Label {
            level: label.level,
            ..Label::public()
        });
    }
    for name in label.categories.iter() {
        let mut one = Label::public();
        one.categories.insert(name);
        out.push(one);
    }
    for name in label.symbols.iter() {
        out.push(Label::symbol(&**name));
    }
    out
}

/// What the `via` functions that a node belongs to say of it.
#[derive(Clone, Debug, Default)]
struct Owner {
    /// The `via` functions.
    vias: Two,
    /// Their modules, each with one of them.
    modules: Two,
    /// The greatest label below the `from` of every policy that names one of them.
    from: Option<Label>,
    /// The join of what was left running before the calls of their policies, `None` when
    /// nothing was.
    before: Option<Label>,
}

impl Owner {
    fn join(a: &Option<Owner>, b: &Option<Owner>) -> Option<Owner> {
        let (Some(a), Some(b)) = (a, b) else {
            return a.clone().or_else(|| b.clone());
        };
        Some(Owner {
            vias: a.vias.join(&b.vias),
            modules: a.modules.join(&b.modules),
            from: match (&a.from, &b.from) {
                (Some(a), Some(b)) => Some(a.meet(b)),
                (one, other) => one.clone().or_else(|| other.clone()),
            },
            before: match (&a.before, &b.before) {
                (Some(a), Some(b)) => Some(a.join(b)),
                (one, other) => one.clone().or_else(|| other.clone()),
            },
        })
    }
}

/// Why a site is refused beside its concurrent label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The site, of the first `via` function, reaches the call of the policy of the second one,
    /// which can hold the label.
    Policy(usize, usize, Label),
    /// The site, of this `via` function, reaches a function or a handler of another module, the
    /// second node, whose work has a label that the `from`, the last one, does not take.
    Foreign(usize, usize, Label, Label),
    /// Requests can be left running before the policy of this `via` function is called, with
    /// this label.
    Before(usize, Label),
}

/// The tables of the rule.
pub(crate) struct ViaSites {
    owners: Vec<Option<Owner>>,
    /// For each frame, the `via` functions with data above `public` that it reaches.
    policies: Vec<Two>,
    /// For each frame, the work it reaches, by module.
    work: Vec<Work>,
    /// What each `via` function can hold itself.
    held: BTreeMap<usize, Label>,
}

/// The label that the declared types of the parameters of `f` give, symbolic labels as `⊤`.
fn declared(env: &Env<'_>, f: usize) -> Label {
    let params = env.functions.get(f).into_iter().flat_map(|def| &def.params);
    let label = params.fold(Label::public(), |label, param| {
        label.join(
            &param
                .ty
                .base
                .deep_label(env.kind_labels.as_ref(), LabelReader::Written),
        )
    });
    if super::flow::symbolic(&label) {
        Label::top(&env.categories)
    } else {
        label
    }
}

/// The tables of the rule for the package. `before` is, for each node, the label of what was left
/// running when it is entered ([`super::age::Ages::entered`]).
pub(crate) fn via_sites(
    env: &Env<'_>,
    findings: &Findings,
    graph: &Graph,
    outside: &super::timing::Outside,
    reach: &ViaReach,
    before: &[Option<Label>],
) -> ViaSites {
    let nodes = graph.succ.len();
    let module = |f: usize| env.functions.get(f).map_or(usize::MAX, |def| def.module);
    let mut owners: Vec<Option<Owner>> = vec![None; nodes];
    let mut held: BTreeMap<usize, Label> = BTreeMap::new();
    for policy in 0..env.functions.len() {
        let Some(via) = env.via_of(policy) else {
            continue;
        };
        let owner = Owner {
            vias: Two::one(via, via),
            modules: Two::one(module(via), via),
            from: Some(declared(env, policy)),
            before: before.get(via).cloned().flatten(),
        };
        if let Some(slot) = owners.get_mut(via) {
            *slot = Owner::join(slot, &Some(owner));
        }
        let own = outside
            .own_held(via)
            .cloned()
            .unwrap_or_else(|| Label::top(&env.categories));
        held.insert(via, own);
    }
    // Back along the calls, but not from a `via` to its policy: a site there is not the caller's.
    let mut pred = via_callers(findings, graph, reach);
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); nodes];
    for (to, froms) in pred.iter().enumerate() {
        for &from in froms {
            if let Some(edges) = succ.get_mut(from) {
                edges.push(to);
            }
        }
    }
    // The code that calls a policy has an edge to its `via` too, at the span of the call.
    let released: BTreeSet<Span> = findings
        .graph_edges
        .iter()
        .filter(|edge| matches!(edge.to, Target::Function(f) if env.via_of(f).is_some()))
        .map(|edge| edge.span)
        .collect();
    for via in env.vias.keys() {
        if let Some(edges) = pred.get_mut(*via) {
            edges.retain(|&from| from == graph.lambda);
        }
    }
    for edge in &findings.graph_edges {
        let Target::Function(via) = edge.to else {
            continue;
        };
        if !env.vias.contains_key(&via) || released.contains(&edge.span) {
            continue;
        }
        // Written in a lambda, a call is one of the code that holds the lambda.
        for from in [edge.from, edge.home].into_iter().flatten() {
            if let (Some(from), Some(edges)) = (graph.node_of(from), pred.get_mut(via)) {
                edges.push(from);
            }
        }
    }
    let owners = close(&pred, &owners, Owner::join);
    // A frame records the policy it calls, whose node leads to the `via`.
    for &(policy, via) in &findings.policy_vias {
        if let Some(edges) = succ.get_mut(policy) {
            edges.push(via);
        }
    }
    let mut policies = vec![Two::default(); nodes];
    for (&via, label) in &held {
        if !label.is_public()
            && let Some(slot) = policies.get_mut(via)
        {
            *slot = Two::one(via, via);
        }
    }
    let policies = close(&succ, &policies, Two::join);
    let top = Label::top(&env.categories);
    let work: Vec<Work> = (0..nodes)
        .map(|node| {
            let module = if node < graph.functions {
                module(node)
            } else if node < graph.functions + graph.handlers {
                env.handlers
                    .get(node - graph.functions)
                    .map_or(usize::MAX, |handler| handler.module)
            } else if node == graph.lambda {
                // Code that no one knows, where it can run at all.
                usize::MAX
            } else {
                return Work::new();
            };
            // The functions of the standard modules work on what they are given.
            if module != usize::MAX && module >= env.prelude {
                return Work::new();
            }
            let unseen = module == usize::MAX || !env.reports(module);
            let label = if unseen {
                &top
            } else {
                graph.local.get(node).unwrap_or(&top)
            };
            atoms(&label.concrete())
                .into_iter()
                .map(|atom| (atom, Two::one(module, node)))
                .collect()
        })
        .collect();
    let work = close(&succ, &work, join_work);
    let lambda = reach.reaches(graph.lambda);
    let at = |node: Option<usize>| match node {
        // A function value made in the code that the `via` reaches: its code is in the frame, or
        // in a function that this code names.
        Some(node) if node == graph.lambda && !lambda => None,
        node => node,
    };
    ViaSites {
        owners,
        policies: over_frames(
            graph,
            &findings.frames,
            &Two::default(),
            |node| {
                at(node)
                    .and_then(|node| policies.get(node).copied())
                    .unwrap_or_default()
            },
            Two::join,
        ),
        work: over_frames(
            graph,
            &findings.frames,
            &Work::new(),
            |node| {
                at(node)
                    .and_then(|node| work.get(node).cloned())
                    .unwrap_or_default()
            },
            join_work,
        ),
        held,
    }
}

impl ViaSites {
    /// Why the site of `frame`, in the code of `node`, is refused, when it is.
    pub(crate) fn refused(&self, frame: TimingFrame, node: Option<usize>) -> Option<Refused> {
        let owner = self.owners.get(node?)?.as_ref()?;
        if let Some(label) = owner.before.as_ref().filter(|label| !label.is_public()) {
            return Some(Refused::Before(owner.vias.but(None)?, label.clone()));
        }
        let policies = self.policies.get(frame.0)?;
        if let Some(via) = owner.vias.unlike(policies) {
            let label = self.held.get(&via).cloned().unwrap_or_else(Label::public);
            return Some(Refused::Policy(owner.vias.but(Some(via))?, via, label));
        }
        let from = owner.from.clone().unwrap_or_else(Label::public);
        self.work
            .get(frame.0)?
            .iter()
            .filter(|(atom, _)| !atom.flows_to(&from))
            .find_map(|(atom, by)| {
                let node = owner.modules.unlike(by)?;
                let via = owner.vias.but(None)?;
                Some(Refused::Foreign(via, node, atom.clone(), from.clone()))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_keeps_enough_to_find_a_different_key() {
        let mut some = Two::default();
        for key in [5, 3, 5, 9, 1] {
            some = some.join(&Two::one(key, key * 10));
        }
        assert_eq!(some, Two([Some((1, 10)), Some((3, 30))]));
        assert_eq!(Two::one(1, 0).unlike(&some), Some(30));
        assert_eq!(Two::one(3, 0).unlike(&some), Some(10));
        assert_eq!(Two::one(7, 0).unlike(&some), Some(10));
        assert_eq!(some.unlike(&Two::one(1, 4)), Some(4));
        assert_eq!(Two::one(1, 0).unlike(&Two::one(1, 4)), None);
        assert_eq!(Two::default().unlike(&some), None);
        assert_eq!(some.unlike(&Two::default()), None);
    }

    #[test]
    fn two_joins_in_any_order() {
        let ones: Vec<Two> = (0..4).map(|key| Two::one(key, key + 7)).collect();
        let forth = ones.iter().fold(Two::default(), |a, b| a.join(b));
        let back = ones.iter().rev().fold(Two::default(), |a, b| a.join(b));
        assert_eq!(forth, back);
        assert_eq!(Two::one(2, 9).join(&Two::one(2, 4)), Two::one(2, 4));
    }

    #[test]
    fn the_atoms_of_a_label_join_to_it() {
        let mut label = Label::top(&["a".to_owned(), "b".to_owned()]);
        label.symbols.insert("T*");
        let parts = atoms(&label);
        assert_eq!(parts.len(), 4);
        let joined = parts.iter().fold(Label::public(), |a, b| a.join(b));
        assert_eq!(joined, label);
        assert!(atoms(&Label::public()).is_empty());
    }
}
