//! The `HashMap` and the `HashSet` of `std.collections` (`spec/28 §1` and `§7`, ADR 0119 rules 8
//! to 12 and 19): the ordered hash table of `una_hash`, keyed by SipHash-2-4 under the key of
//! each table, over the hash encoding of `spec/28 §1` rule 2, which this module writes from the
//! interpreter's values.
//!
//! A table lists its entries in the order their keys were first added, never in the order of
//! their hashes, so no output and no trace depends on the key (rule 10). A table is a value: an
//! update happens in place when the machine holds the only reference to it, a binding given up
//! at its last use, and on a copy otherwise, which keeps the table's key (`spec/16 §4` rule 7).
//! Keys are compared by `==` (`spec/20 §5`), within the run's memory budget, as `==` is.
//!
//! The process key is read before the run starts, only when the code the run can reach makes
//! a table ([`process_key`]).

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use una_core::bigint::{BigInt, Sign};
use una_core::{Bound, Expectation, Expr, HashMapOp, HashSetOp, LoopSource, Rhs, Source};
use una_hash::{Encoder, KeyError, ProcessKey, Sink, SipKey};
use una_syntax::Span;

use super::{Abort, Flow, Index, Stop, fault, none, prelude_ctor, some};
use crate::copies;
use crate::value::{Dense, DenseKind, Elements, HashTable, Value, equal_within};

/// The functions of `std.collections` that make a table (ADR 0119 rule 9).
const CONSTRUCTORS: [&str; 4] = [
    "empty_hash_map",
    "empty_hash_set",
    "to_hash_map",
    "to_hash_set",
];

/// Whether `name` of `std.collections` makes a hash table.
pub(super) fn constructs(name: &str) -> bool {
    CONSTRUCTORS.contains(&name)
}

/// What a key comparison may hold: the pairs of composite values of the run's memory budget,
/// and where an operation that exceeds it aborts with U6003 (ADR 0061).
pub(super) struct Budget {
    /// The pairs one comparison may hold at once.
    pub(super) pairs: usize,
    /// The operation.
    pub(super) span: Span,
    /// The budget, in MiB, for the message.
    pub(super) limit: usize,
}

impl Budget {
    fn exceeded<'p>(&self) -> Stop<'p> {
        Stop::Abort(Abort::Memory {
            span: self.span,
            limit: self.limit,
        })
    }
}

/// The process key of a run whose roots are `roots`: read from the host's random source when
/// the code they reach makes a hash table, `None` when it makes none, and U6009 when the host
/// gives no random bytes. Called before the run starts, so a missing source aborts before any
/// effect (ADR 0119 rule 9).
pub(crate) fn process_key<'p>(
    index: &Index<'p>,
    roots: &[&'p Expr],
) -> Result<Option<ProcessKey>, Abort> {
    if !reaches_tables(index, roots) {
        return Ok(None);
    }
    ProcessKey::from_host()
        .map(Some)
        .map_err(|_| Abort::NoRandomBytes)
}

/// The roots of an example: its `do` line, inside its `given` lines, and its expectations.
pub(crate) fn example_roots(example: &una_core::Example) -> Vec<&Expr> {
    let mut roots = vec![&example.body];
    for expectation in &example.expectations {
        if let Expectation::Holds { check, .. } = expectation {
            roots.push(check);
        }
    }
    roots
}

/// Whether the code that `roots` reach, through calls of declared functions and predicates,
/// lambdas, handlers and `via` functions, calls a function of `std.collections` that makes a
/// table. O(size of the reachable Core), each function and handler visited once.
fn reaches_tables<'p>(index: &Index<'p>, roots: &[&'p Expr]) -> bool {
    let mut pending: Vec<&'p Expr> = roots.to_vec();
    let mut visited: BTreeSet<(&'p str, &'p str)> = BTreeSet::new();
    while let Some(expr) = pending.pop() {
        match expr {
            Expr::Atom { .. }
            | Expr::Exit { .. }
            | Expr::Fail { .. }
            | Expr::Unreachable { .. } => {}
            Expr::Let {
                name: _,
                ty: _,
                value,
                body,
                span: _,
                written: _,
            } => {
                pending.push(body);
                match value.as_ref() {
                    Bound::Expr(inner) => pending.push(inner),
                    Bound::Rhs(rhs) => match rhs {
                        Rhs::Call {
                            function,
                            type_args: _,
                            args: _,
                            arg_spans: _,
                            span: _,
                        } => {
                            if function.module == una_core::COLLECTIONS_MODULE
                                && constructs(&function.name)
                            {
                                return true;
                            }
                            enter(
                                index,
                                &mut visited,
                                &function.module,
                                &function.name,
                                &mut pending,
                            );
                        }
                        Rhs::Lambda {
                            params: _,
                            body,
                            function: _,
                        } => pending.push(body),
                        Rhs::Checked {
                            value: _,
                            it: _,
                            predicate,
                            formula: _,
                            ctor: _,
                            args: _,
                            arg_spans: _,
                            span: _,
                        } => pending.push(predicate),
                        Rhs::Declassify {
                            policy: _,
                            via,
                            arg: _,
                            arg_span: _,
                            span: _,
                        } => {
                            enter(index, &mut visited, &via.module, &via.name, &mut pending);
                        }
                        Rhs::Atom(_)
                        | Rhs::Tuple(_)
                        | Rhs::Prim { .. }
                        | Rhs::Apply { .. }
                        | Rhs::Op { .. }
                        | Rhs::Construct { .. }
                        | Rhs::Field { .. }
                        | Rhs::List(_) => {}
                    },
                }
            }
            Expr::LetTuple {
                names: _,
                value: _,
                body,
                span: _,
            }
            | Expr::Attempt { body, span: _ }
            | Expr::Within {
                deadline: _,
                deadline_span: _,
                body,
                timeout: _,
                wrap: _,
                span: _,
            }
            | Expr::Tasks {
                bound: _,
                body,
                span: _,
            } => {
                pending.push(body);
            }
            Expr::Loop {
                source,
                var: _,
                state: _,
                init: _,
                body,
                on_stop,
                span: _,
            } => {
                pending.push(body);
                // The `on stop` block runs when the loop ends, and can make a table of its own.
                if let Some(on_stop) = on_stop {
                    pending.push(&on_stop.body);
                }
                pending.extend(source_condition(source));
            }
            Expr::Together { tasks, span: _ } | Expr::FirstOf { tasks, .. } => {
                pending.extend(tasks.iter());
            }
            Expr::TogetherFor {
                source,
                var: _,
                task,
                span: _,
            } => {
                pending.push(task);
                pending.extend(source_condition(source));
            }
            // A started task runs code of the run as a `together` task does (`spec/27 §7`).
            Expr::Start {
                task,
                rights: _,
                span: _,
            }
            | Expr::Quiet {
                body: task,
                timing: _,
                span: _,
            } => {
                pending.push(task);
            }
            Expr::If {
                cond: _,
                then,
                otherwise,
            } => {
                pending.push(then);
                pending.push(otherwise);
            }
            Expr::Case {
                scrutinee: _,
                arms,
                otherwise,
            } => {
                pending.extend(arms.iter().map(|arm| &arm.body));
                if let Some(otherwise) = otherwise {
                    pending.push(otherwise);
                }
            }
            Expr::Handle {
                body,
                error: _,
                handler,
            } => {
                pending.push(body);
                pending.push(handler);
            }
            Expr::With {
                cap: _,
                source,
                body,
            } => {
                pending.push(body);
                if let Source::Handler {
                    handler,
                    args: _,
                    arg_spans: _,
                    given: _,
                    span: _,
                } = source
                {
                    enter(
                        index,
                        &mut visited,
                        &handler.module,
                        &handler.name,
                        &mut pending,
                    );
                }
            }
        }
    }
    false
}

/// The condition of an `until` source, the only part of a loop's source that is an expression.
fn source_condition(source: &LoopSource) -> Option<&Expr> {
    match source {
        LoopSource::Until {
            cond,
            holds: _,
            measure: _,
            decreases: _,
        } => Some(cond),
        LoopSource::List(_)
        | LoopSource::Range {
            low: _,
            high: _,
            inclusive: _,
        }
        | LoopSource::Ever { within: _ } => None,
    }
}

/// Queues the body of the function or predicate, or the operations of the handler, named
/// `module.name`, the first time it is met.
fn enter<'p>(
    index: &Index<'p>,
    visited: &mut BTreeSet<(&'p str, &'p str)>,
    module: &'p str,
    name: &'p str,
    pending: &mut Vec<&'p Expr>,
) {
    if !visited.insert((module, name)) {
        return;
    }
    let key = (module, name);
    if let Some(fun) = index.functions.get(&key) {
        pending.push(&fun.body);
    } else if let Some((_, body, _)) = index.predicates.get(&key) {
        pending.push(*body);
    } else if let Some(handler) = index.handlers.get(&key) {
        pending.extend(handler.ops.iter().map(|op| &op.body));
    }
}

/// A part of a value still to encode: a value, or a raw `F64` of a dense buffer.
enum Part<'v, 'p> {
    Value(&'v Value<'p>),
    Raw(f64),
}

/// An integer by its mathematical value (`spec/28 §1` rule 2).
fn integer<S: Sink>(encoder: &mut Encoder<'_, S>, n: &BigInt) {
    let (sign, magnitude) = n.to_bytes_le();
    encoder.big(sign == Sign::Minus, &magnitude);
}

/// Writes the hash encoding of an `Lu[T]` (`spec/28 §1` rule 2): its size, then its factors, a
/// matrix, and its pivots, a list of integers, as `factors()` and `pivots()` give them. The
/// layout that holds the pivots as a last row of floats ([`DenseKind::Lu`]) never shows.
/// `false` for a value of another layout. O(size²).
fn lu<S: Sink>(encoder: &mut Encoder<'_, S>, dense: &Dense<'_>) -> bool {
    let (&[_, n], Elements::F64(items)) = (dense.shape.as_slice(), dense.buffer.as_ref()) else {
        return false;
    };
    let at = |k: usize| {
        dense
            .position_at(k)
            .and_then(|position| items.get(position).copied())
    };
    let factors = n.saturating_mul(n);
    encoder.len(n);
    encoder.len(n);
    encoder.len(n);
    for k in 0..factors {
        let Some(x) = at(k) else {
            return false;
        };
        encoder.f64_bits(una_core::float::to_bits(x));
    }
    encoder.len(n);
    for k in 0..n {
        let Some(pivot) = at(factors.saturating_add(k)) else {
            return false;
        };
        // A row index, an exact small integer.
        encoder.len(pivot as usize);
    }
    true
}

/// Writes the hash encoding of `value` (`spec/28 §1` rule 2), with a worklist, so a deep key
/// never recurses on the native stack (ADR 0119 rule 1). `false` for a value that has no
/// encoding, a function or a table, which no `Eq` key holds. O(|encoding|).
fn encode<S: Sink>(encoder: &mut Encoder<'_, S>, value: &Value<'_>) -> bool {
    let mut pending = vec![Part::Value(value)];
    while let Some(part) = pending.pop() {
        let value = match part {
            Part::Raw(x) => {
                encoder.f64_bits(una_core::float::to_bits(x));
                continue;
            }
            Part::Value(value) => value,
        };
        match value {
            Value::Int(n) => integer(encoder, n),
            // Every `F64` is canonical, so every NaN encodes alike, and `-0.0` and `0.0` differ,
            // as their `==` does (ADR 0114 rule 6.1).
            Value::F64(x) => encoder.f64_bits(una_core::float::to_bits(*x)),
            // The integer whose value is its 32 canonical bits (`spec/28 §1` rule 2).
            Value::F32(x) => encoder.uint(u64::from(una_core::float32::to_bits(*x))),
            // Its coefficient: the keys of one table share one type, so one scale (ADR 0120,
            // the amendment of ADR 0119 rule 9).
            Value::Decimal(coefficient, _) => integer(encoder, coefficient),
            Value::Bool(b) => encoder.bool(*b),
            Value::Unit => encoder.unit(),
            Value::Text(t) => encoder.bytes(t.as_str().as_bytes()),
            Value::Hashed(bytes) => encoder.bytes(bytes),
            // A reply right has no hash (ADR 0123 rule 1), so no table holds one as a key;
            // its word is the encoding, should a defect reach here.
            Value::Right(right) => encoder.uint(*right),
            // A variant's declaration index, then its fields in order; a variant without
            // payload is its index alone.
            Value::Data(data) => {
                encoder.index(data.ctor.index as u64);
                pending.extend(data.fields.iter().rev().map(Part::Value));
            }
            Value::Tuple(items) => {
                encoder.index(0);
                pending.extend(items.iter().rev().map(Part::Value));
            }
            Value::List(items) => {
                encoder.len(items.len());
                pending.extend(items.iter().rev().map(Part::Value));
            }
            Value::Seq(items) => {
                encoder.len(items.len());
                pending.extend(items.iter().rev().map(Part::Value));
            }
            Value::Set(items) => {
                encoder.len(items.len());
                pending.extend(items.values().rev().map(Part::Value));
            }
            Value::Map(entries) => {
                encoder.len(entries.len());
                for (key, value) in entries.values().rev() {
                    pending.push(Part::Value(value));
                    pending.push(Part::Value(key));
                }
            }
            Value::Dense(dense) if dense.kind == DenseKind::Lu => {
                if !lu(encoder, dense) {
                    return false;
                }
            }
            // The shape, a tensor's rank before its lengths, then each element in row-major
            // order, whatever the view's offset and strides (ADR 0120, the amendment of ADR
            // 0119 rule 9).
            Value::Dense(dense) => {
                if dense.kind == DenseKind::Tensor {
                    encoder.len(dense.shape.len());
                }
                for length in &dense.shape {
                    encoder.len(*length);
                }
                for k in (0..dense.count()).rev() {
                    let Some(position) = dense.position_at(k) else {
                        return false;
                    };
                    match dense.buffer.as_ref() {
                        Elements::F64(items) => match items.get(position) {
                            Some(x) => pending.push(Part::Raw(*x)),
                            None => return false,
                        },
                        Elements::Values(items) => match items.get(position) {
                            Some(item) => pending.push(Part::Value(item)),
                            None => return false,
                        },
                    }
                }
            }
            // Its size as an integer, then its words, little-endian (ADR 0119 rule 9). The bits
            // past the size stay zero, so two equal bit sets encode alike.
            Value::BitSet(bits) => {
                encoder.len(bits.size);
                encoder.words(&bits.words);
            }
            Value::Closure(_) | Value::HashMap(_) | Value::HashSet(_) | Value::Priority(_) => {
                return false;
            }
        }
    }
    true
}

/// The hash of `value` under the table key `key`: SipHash-2-4 of its hash encoding.
fn hash_of<'p>(key: SipKey, value: &Value<'_>) -> Result<u64, Stop<'p>> {
    let mut encoded = true;
    let hash = una_hash::hash(key, |encoder| encoded = encode(encoder, value));
    if encoded {
        Ok(hash)
    } else {
        Err(fault("a hash table key without a hash encoding"))
    }
}

/// The hash of an entry of a table of key `from`, stored as `stored`, in a table of key `to`:
/// the stored hash when both tables have one key, a copy's, else the key hashed again.
fn rehash<'p>(to: SipKey, from: SipKey, stored: u64, value: &Value<'_>) -> Result<u64, Stop<'p>> {
    if to == from {
        Ok(stored)
    } else {
        hash_of(to, value)
    }
}

/// The comparison of a probed key with the stored keys, by `==` within `budget`: a comparison
/// past it sets `over`, which the operation reports as U6003.
fn same<'a, 'p>(
    probe: &'a Value<'p>,
    budget: &'a Budget,
    over: &'a Cell<bool>,
) -> impl FnMut(&Value<'p>) -> bool + 'a {
    move |stored| match equal_within(stored, probe, budget.pairs) {
        Some(equal) => equal,
        None => {
            over.set(true);
            false
        }
    }
}

/// The value of `found` unless a comparison went past the budget.
fn within<'p, T>(found: T, over: &Cell<bool>, budget: &Budget) -> Result<T, Stop<'p>> {
    if over.get() {
        Err(budget.exceeded())
    } else {
        Ok(found)
    }
}

/// The value stored at `key` in `table`, if any. Expected O(|k|).
fn lookup<'t, 'p>(
    table: &'t HashTable<'p>,
    hash: u64,
    key: &Value<'p>,
    budget: &Budget,
) -> Result<Option<&'t Value<'p>>, Stop<'p>> {
    let over = Cell::new(false);
    let found = table.entries.get(hash, same(key, budget, &over));
    within(found, &over, budget)
}

/// Sets `key` to `value` in `table`: a present key keeps its place, a new one goes last.
/// Expected O(|k|), amortized.
fn insert<'p>(
    table: &mut HashTable<'p>,
    hash: u64,
    key: Value<'p>,
    value: Value<'p>,
    budget: &Budget,
) -> Result<(), Stop<'p>> {
    let over = Cell::new(false);
    let probe = key.clone();
    table
        .entries
        .insert(hash, key, value, same(&probe, budget, &over));
    within((), &over, budget)
}

/// Removes `key` from `table`. Expected O(|k|), amortized.
fn remove<'p>(
    table: &mut HashTable<'p>,
    hash: u64,
    key: &Value<'p>,
    budget: &Budget,
) -> Result<(), Stop<'p>> {
    let over = Cell::new(false);
    table.entries.remove(hash, same(key, budget, &over));
    within((), &over, budget)
}

/// The receiver of a table operation, and the arguments after it.
fn receiver<'p>(
    args: Vec<Value<'p>>,
    hashed_set: bool,
) -> Option<(Rc<HashTable<'p>>, std::vec::IntoIter<Value<'p>>)> {
    let mut args = args.into_iter();
    match (args.next(), hashed_set) {
        (Some(Value::HashMap(table)), false) | (Some(Value::HashSet(table)), true) => {
            Some((table, args))
        }
        _ => None,
    }
}

/// A hash map's built-in method over its arguments, receiver first (`spec/28 §7`).
pub(super) fn map_apply<'p>(op: HashMapOp, args: Vec<Value<'p>>, budget: &Budget) -> Flow<'p> {
    let bad = || {
        fault(format!(
            "hash map `{}` applied to values of the wrong types",
            op.as_str()
        ))
    };
    let (mut table, mut args) = receiver(args, false).ok_or_else(bad)?;
    Ok(match op {
        // Expected O(|k|).
        HashMapOp::Has | HashMapOp::Get => {
            let key = args.next().ok_or_else(bad)?;
            let hash = hash_of(table.key, &key)?;
            let found = lookup(&table, hash, &key, budget)?;
            match (op, found) {
                (HashMapOp::Has, found) => Value::Bool(found.is_some()),
                (_, Some(value)) => some(value.clone()),
                (_, None) => none(),
            }
        }
        // Expected O(|k|), amortized, in place; on a copy, which keeps the key, otherwise.
        HashMapOp::With => {
            let key = args.next().ok_or_else(bad)?;
            let value = args.next().ok_or_else(bad)?;
            let hash = hash_of(table.key, &key)?;
            insert(copies::make_mut(&mut table), hash, key, value, budget)?;
            Value::HashMap(table)
        }
        // A map without the key is given back unchanged, with no copy.
        HashMapOp::Without => {
            let key = args.next().ok_or_else(bad)?;
            let hash = hash_of(table.key, &key)?;
            if lookup(&table, hash, &key, budget)?.is_some() {
                remove(copies::make_mut(&mut table), hash, &key, budget)?;
            }
            Value::HashMap(table)
        }
        // O(n), in insertion order.
        HashMapOp::Keys => Value::List(Rc::new(
            table.entries.iter().map(|(key, _)| key.clone()).collect(),
        )),
        HashMapOp::Values => Value::List(Rc::new(
            table
                .entries
                .iter()
                .map(|(_, value)| value.clone())
                .collect(),
        )),
        HashMapOp::Entries => Value::List(Rc::new(
            table
                .entries
                .iter()
                .map(|(key, value)| {
                    Value::data(
                        prelude_ctor("Entry", "Entry", 0),
                        vec![key.clone(), value.clone()],
                    )
                })
                .collect(),
        )),
        // The same keys, each with an equal value, whatever the order: each key of the
        // receiver looked up in the other, O(n · |k|) expected.
        HashMapOp::SameEntries => {
            let Some(Value::HashMap(other)) = args.next() else {
                return Err(bad());
            };
            Value::Bool(same_entries(&table, &other, true, budget)?)
        }
    })
}

/// Whether `a` and `b` hold the same keys, and with `values`, each with an equal value: equal
/// sizes, and each key of `a` found in `b`. O(n · |k|) expected, O(1) when the sizes differ.
fn same_entries<'p>(
    a: &HashTable<'p>,
    b: &HashTable<'p>,
    values: bool,
    budget: &Budget,
) -> Result<bool, Stop<'p>> {
    if a.entries.len() != b.entries.len() {
        return Ok(false);
    }
    holds_all(a, b, values, budget)
}

/// Whether `b` holds every key of `a`, and with `values`, each with an equal value. O(n · |k|)
/// expected for the n keys of `a`.
fn holds_all<'p>(
    a: &HashTable<'p>,
    b: &HashTable<'p>,
    values: bool,
    budget: &Budget,
) -> Result<bool, Stop<'p>> {
    for (stored, key, value) in a.entries.iter_hashed() {
        let hash = rehash(b.key, a.key, stored, key)?;
        match lookup(b, hash, key, budget)? {
            None => return Ok(false),
            Some(other) if values => match equal_within(value, other, budget.pairs) {
                Some(true) => {}
                Some(false) => return Ok(false),
                None => return Err(budget.exceeded()),
            },
            Some(_) => {}
        }
    }
    Ok(true)
}

/// `xs.to_hash_set()` and `es.to_hash_map()` (`spec/28 §10`, ADR 0119 rule 16): a new table
/// under `key`, filled from the list in its order. A set holds each item once, at its first
/// occurrence; a map lists each key at its first occurrence, with the value of its last entry,
/// as `set` of a present key keeps its place. O(n · |k|) expected, amortized.
pub(super) fn from_list<'p>(
    name: &str,
    key: SipKey,
    args: &[Value<'p>],
    budget: &Budget,
) -> Flow<'p> {
    let Some(Value::List(xs)) = args.first() else {
        return Err(fault(format!("`{name}` without a list")));
    };
    let mut table = HashTable::new(key);
    if name == "to_hash_map" {
        for entry in xs.iter() {
            let Value::Data(entry) = entry else {
                return Err(fault("`to_hash_map` of an element that is not an `Entry`"));
            };
            let [k, v] = entry.fields.as_slice() else {
                return Err(fault("`to_hash_map` of an element that is not an `Entry`"));
            };
            let hash = hash_of(table.key, k)?;
            insert(&mut table, hash, k.clone(), v.clone(), budget)?;
        }
        return Ok(Value::HashMap(Rc::new(table)));
    }
    for item in xs.iter() {
        let hash = hash_of(table.key, item)?;
        if lookup(&table, hash, item, budget)?.is_none() {
            insert(&mut table, hash, item.clone(), Value::Unit, budget)?;
        }
    }
    Ok(Value::HashSet(Rc::new(table)))
}

/// A hash set's built-in method over its arguments, receiver first (`spec/28 §7`). Each item
/// is a key whose value is `unit`.
pub(super) fn set_apply<'p>(op: HashSetOp, args: Vec<Value<'p>>, budget: &Budget) -> Flow<'p> {
    let bad = || {
        fault(format!(
            "hash set `{}` applied to values of the wrong types",
            op.as_str()
        ))
    };
    let (mut table, mut args) = receiver(args, true).ok_or_else(bad)?;
    Ok(match op {
        // Expected O(|k|).
        HashSetOp::Has => {
            let item = args.next().ok_or_else(bad)?;
            let hash = hash_of(table.key, &item)?;
            Value::Bool(lookup(&table, hash, &item, budget)?.is_some())
        }
        // A set that already holds the item is given back unchanged, with no copy.
        HashSetOp::With => {
            let item = args.next().ok_or_else(bad)?;
            let hash = hash_of(table.key, &item)?;
            if lookup(&table, hash, &item, budget)?.is_none() {
                insert(
                    copies::make_mut(&mut table),
                    hash,
                    item,
                    Value::Unit,
                    budget,
                )?;
            }
            Value::HashSet(table)
        }
        HashSetOp::Without => {
            let item = args.next().ok_or_else(bad)?;
            let hash = hash_of(table.key, &item)?;
            if lookup(&table, hash, &item, budget)?.is_some() {
                remove(copies::make_mut(&mut table), hash, &item, budget)?;
            }
            Value::HashSet(table)
        }
        // O(n), in insertion order.
        HashSetOp::Items => Value::List(Rc::new(
            table.entries.iter().map(|(item, _)| item.clone()).collect(),
        )),
        HashSetOp::Union
        | HashSetOp::Intersection
        | HashSetOp::Difference
        | HashSetOp::IsSubset
        | HashSetOp::SameItems => {
            let Some(Value::HashSet(other)) = args.next() else {
                return Err(bad());
            };
            match op {
                HashSetOp::Union => Value::HashSet(union(table, &other, budget)?),
                HashSetOp::Intersection => Value::HashSet(intersection(&table, &other, budget)?),
                HashSetOp::Difference => Value::HashSet(difference(table, &other, budget)?),
                HashSetOp::IsSubset => Value::Bool(
                    table.entries.len() <= other.entries.len()
                        && holds_all(&table, &other, false, budget)?,
                ),
                _ => Value::Bool(same_entries(&table, &other, false, budget)?),
            }
        }
    })
}

/// `s.union(other: t)`: the receiver's items, then the items of `t` it lacks, in the order of
/// `t` (ADR 0119 rule 10), under the receiver's key. Each item of `t` is inserted into the
/// receiver: O(m · |k|) expected when the receiver is given up, plus an O(n) copy otherwise.
fn union<'p>(
    mut s: Rc<HashTable<'p>>,
    t: &Rc<HashTable<'p>>,
    budget: &Budget,
) -> Result<Rc<HashTable<'p>>, Stop<'p>> {
    if t.entries.is_empty() || Rc::ptr_eq(&s, t) {
        return Ok(s);
    }
    let key = s.key;
    let owned = copies::make_mut(&mut s);
    for (stored, item, _) in t.entries.iter_hashed() {
        let hash = rehash(key, t.key, stored, item)?;
        if lookup(owned, hash, item, budget)?.is_none() {
            insert(owned, hash, item.clone(), Value::Unit, budget)?;
        }
    }
    Ok(s)
}

/// The cost, in steps, of sorting `r` positions: `r` times the bits of `r + 1`.
fn sort_cost(r: usize) -> usize {
    let bits = usize::BITS - r.saturating_add(1).leading_zeros();
    r.saturating_mul(bits as usize)
}

/// `s.intersection(other: t)`: the items of `s` that `t` holds, in the receiver's order, under
/// the receiver's key. Either the smaller set's items are looked up in the larger and the hits
/// sorted by their places in the receiver, O(min(n, m) · |k| + r log r) expected for r hits, or
/// the receiver is walked, O(n · |k|), whichever is cheaper for the sizes at hand.
fn intersection<'p>(
    s: &Rc<HashTable<'p>>,
    t: &Rc<HashTable<'p>>,
    budget: &Budget,
) -> Result<Rc<HashTable<'p>>, Stop<'p>> {
    if Rc::ptr_eq(s, t) {
        return Ok(Rc::clone(s));
    }
    let (n, m) = (s.entries.len(), t.entries.len());
    let mut out = HashTable::new(s.key);
    if m.saturating_add(sort_cost(m)) < n {
        // The items of the smaller `t`, looked up in `s`, with their places there.
        let mut hits: Vec<(usize, u64, &Value<'p>)> = Vec::new();
        for (stored, item, _) in t.entries.iter_hashed() {
            let hash = rehash(s.key, t.key, stored, item)?;
            let over = Cell::new(false);
            let place = s.entries.position(hash, same(item, budget, &over));
            if let Some(place) = within(place, &over, budget)? {
                hits.push((place, hash, item));
            }
        }
        hits.sort_by_key(|(place, ..)| *place);
        for (_, hash, item) in hits {
            insert(&mut out, hash, item.clone(), Value::Unit, budget)?;
        }
    } else {
        for (stored, item, _) in s.entries.iter_hashed() {
            let hash = rehash(t.key, s.key, stored, item)?;
            if lookup(t, hash, item, budget)?.is_some() {
                insert(&mut out, stored, item.clone(), Value::Unit, budget)?;
            }
        }
    }
    Ok(Rc::new(out))
}

/// `s.difference(other: t)`: the items of `s` that `t` lacks, in the receiver's order, under
/// the receiver's key. When the receiver is given up and `t` is the smaller, the items of `t`
/// are removed from it, O(m · |k|) expected; otherwise the receiver is walked, O(n · |k|).
fn difference<'p>(
    mut s: Rc<HashTable<'p>>,
    t: &Rc<HashTable<'p>>,
    budget: &Budget,
) -> Result<Rc<HashTable<'p>>, Stop<'p>> {
    if t.entries.is_empty() {
        return Ok(s);
    }
    if Rc::ptr_eq(&s, t) {
        return Ok(Rc::new(HashTable::new(s.key)));
    }
    let (n, m) = (s.entries.len(), t.entries.len());
    let key = s.key;
    if m < n
        && let Some(owned) = copies::held_alone(&mut s)
    {
        for (stored, item, _) in t.entries.iter_hashed() {
            let hash = rehash(key, t.key, stored, item)?;
            remove(owned, hash, item, budget)?;
        }
        return Ok(s);
    }
    let mut out = HashTable::new(key);
    for (stored, item, _) in s.entries.iter_hashed() {
        let hash = rehash(t.key, key, stored, item)?;
        if lookup(t, hash, item, budget)?.is_none() {
            insert(&mut out, stored, item.clone(), Value::Unit, budget)?;
        }
    }
    Ok(Rc::new(out))
}

/// What stops a run that makes a hash table its analysis found it makes none of: a defect of the
/// analysis, so an internal fault, U8001, in both engines.
pub(crate) const UNFORESEEN_TABLE: &str =
    "a hash table made in a run whose code the analysis found makes none";

/// The key of a new table, from the process key's counter (ADR 0119 rule 9): U6003 when the
/// counter is exhausted, and an internal fault when the run read no process key, which the
/// analysis of [`process_key`] rules out.
pub(super) fn table_key<'p>(process: Option<&ProcessKey>, span: Span) -> Result<SipKey, Stop<'p>> {
    let Some(process) = process else {
        // Native code stops at the same site with the same message (ADR 0119 rule 9).
        return Err(Stop::Abort(Abort::Fault {
            message: UNFORESEEN_TABLE.to_owned(),
            span: Some(span),
        }));
    };
    process.next_table_key().map_err(|error| match error {
        KeyError::CounterExhausted => Stop::Abort(Abort::Tables { span }),
        KeyError::NoRandomBytes => Stop::Abort(Abort::NoRandomBytes),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// The hash encoding of `value`, as bytes.
    fn encoded(value: &Value<'_>) -> Vec<u8> {
        let mut bytes = Vec::new();
        assert!(encode(&mut Encoder::new(&mut bytes), value));
        bytes
    }

    #[test]
    fn equal_integers_encode_alike_whatever_their_size() {
        // A value that fits 64 bits takes the small form, whatever its representation.
        let small = Value::Int(BigInt::from(-5));
        assert_eq!(encoded(&small), {
            let mut v = vec![0u8];
            v.extend_from_slice(&(-5i64).to_le_bytes());
            v
        });
        // 2^63 takes the big form, a `U64` of that value and an `Int` alike.
        let big = Value::Int(BigInt::from(1u64 << 63));
        let mut expected = vec![1u8, 0];
        expected.extend_from_slice(&8u64.to_le_bytes());
        expected.extend_from_slice(&(1u64 << 63).to_le_bytes());
        assert_eq!(encoded(&big), expected);
    }

    #[test]
    fn zeros_differ_and_nans_agree() {
        let zero = encoded(&Value::F64(0.0));
        let negative = encoded(&Value::F64(-0.0));
        assert_ne!(zero, negative);
        let a = encoded(&Value::F64(f64::NAN));
        let b = encoded(&Value::F64(-f64::NAN));
        assert_eq!(a, b);
    }

    #[test]
    fn lists_carry_their_length_so_prefixes_differ() {
        let one = Value::List(Rc::new(vec![Value::int(1)]));
        let two = Value::List(Rc::new(vec![Value::int(1), Value::int(0)]));
        assert_ne!(encoded(&one), encoded(&two));
        let text = |t: &str| Value::text(t);
        let ab = Value::List(Rc::new(vec![text("a"), text("b")]));
        let joined = Value::List(Rc::new(vec![text("ab")]));
        assert_ne!(encoded(&ab), encoded(&joined));
    }

    // The bytes below are written by hand from `spec/28 §1` rule 2 (ADR 0120, Appendix A), and
    // `una-rt`'s `hashes` pins the same ones for native code.

    /// The integer `n`, below 256: the byte 0, then 8 bytes, little-endian.
    fn small(n: u8) -> Vec<u8> {
        vec![0, n, 0, 0, 0, 0, 0, 0, 0]
    }

    /// An `F64` whose canonical bits end in six zero bytes: the byte 2, then the 8 bytes,
    /// little-endian. 1.0 is `0x3FF0...`, 2.0 `0x4000...`, 3.0 `0x4008...`, 4.0 `0x4010...`,
    /// 5.0 `0x4014...` and 6.0 `0x4018...`.
    fn float(high: u8, low: u8) -> Vec<u8> {
        vec![2, 0, 0, 0, 0, 0, 0, low, high]
    }

    fn dense<'p>(
        kind: DenseKind,
        buffer: Elements<'p>,
        offset: usize,
        shape: &[usize],
        strides: &[usize],
    ) -> Value<'p> {
        Value::Dense(Rc::new(Dense {
            kind,
            buffer: Rc::new(buffer),
            offset,
            shape: shape.to_vec(),
            strides: strides.to_vec(),
        }))
    }

    #[test]
    fn a_decimal_encodes_as_its_coefficient() {
        // 12.50 at scale 2 is 1250, 0x04E2; the scale is not encoded.
        let price = |n: i64| Value::Decimal(BigInt::from(n), 2);
        assert_eq!(encoded(&price(1250)), [0, 0xE2, 0x04, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            encoded(&price(-1250)),
            [0, 0x1E, 0xFB, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]
        );
        // 2^70, past 64 bits: the byte 1, the sign, 9 bytes of magnitude.
        let wide = Value::Decimal(BigInt::from(1u128 << 70), 2);
        assert_eq!(
            encoded(&wide),
            [1, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x40]
        );
    }

    #[test]
    fn a_complex_value_encodes_as_index_0_then_its_components() {
        let ctor = crate::machine::prelude_ctor("Complex", "Complex", 0);
        let x = Value::data(ctor.clone(), vec![Value::F64(1.0), Value::F64(-2.0)]);
        assert_eq!(
            encoded(&x),
            [small(0), float(0x3F, 0xF0), float(0xC0, 0x00)].concat()
        );
        // 1.0 is 0x3F800000 in binary32 and -2.0 is 0xC0000000, each an integer.
        let y = Value::data(ctor, vec![Value::F32(1.0), Value::F32(-2.0)]);
        assert_eq!(
            encoded(&y),
            [
                0, 0, 0, 0, 0, 0, 0, 0, 0, // the declaration index
                0, 0, 0, 0x80, 0x3F, 0, 0, 0, 0, // `re`
                0, 0, 0, 0, 0xC0, 0, 0, 0, 0, // `im`
            ]
        );
    }

    #[test]
    fn a_dense_value_encodes_as_its_shape_then_its_elements() {
        let one = float(0x3F, 0xF0);
        let zero = vec![2, 0, 0, 0, 0, 0, 0, 0, 0];
        let array = |xs: &[f64]| {
            let n = xs.len();
            dense(DenseKind::Array, Elements::F64(xs.to_vec()), 0, &[n], &[1])
        };
        assert_eq!(encoded(&array(&[1.0])), [small(1), one.clone()].concat());
        assert_eq!(
            encoded(&array(&[1.0, 0.0])),
            [small(2), one.clone(), zero].concat()
        );
        // Integer elements, each by its own case.
        let ints = dense(
            DenseKind::Array,
            Elements::Values(vec![Value::int(7), Value::int(8)]),
            0,
            &[2],
            &[1],
        );
        assert_eq!(encoded(&ints), [small(2), small(7), small(8)].concat());
        // The same six elements as 2 rows of 3 and as 3 rows of 2.
        let six = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let elements = [
            one,
            float(0x40, 0x00),
            float(0x40, 0x08),
            float(0x40, 0x10),
            float(0x40, 0x14),
            float(0x40, 0x18),
        ]
        .concat();
        let wide = dense(
            DenseKind::Matrix,
            Elements::F64(six.to_vec()),
            0,
            &[2, 3],
            &[3, 1],
        );
        let tall = dense(
            DenseKind::Matrix,
            Elements::F64(six.to_vec()),
            0,
            &[3, 2],
            &[2, 1],
        );
        assert_eq!(
            encoded(&wide),
            [small(2), small(3), elements.clone()].concat()
        );
        assert_eq!(
            encoded(&tall),
            [small(3), small(2), elements.clone()].concat()
        );
        // A tensor writes its rank first.
        let tensor = dense(
            DenseKind::Tensor,
            Elements::F64(six.to_vec()),
            0,
            &[2, 3],
            &[3, 1],
        );
        assert_eq!(
            encoded(&tensor),
            [small(2), small(2), small(3), elements.clone()].concat()
        );
        // Without its rank, an integer tensor of shape [2] that holds 2 and 0 would encode as an
        // empty one of shape [2, 2, 0].
        let integers = |xs: &[i64], shape: &[usize], strides: &[usize]| {
            let items = xs.iter().map(|x| Value::int(*x)).collect();
            dense(
                DenseKind::Tensor,
                Elements::Values(items),
                0,
                shape,
                strides,
            )
        };
        assert_eq!(
            encoded(&integers(&[2, 0], &[2], &[1])),
            [small(1), small(2), small(2), small(0)].concat()
        );
        assert_eq!(
            encoded(&integers(&[], &[2, 2, 0], &[0, 0, 1])),
            [small(3), small(2), small(2), small(0)].concat()
        );
        // A NaN is the canonical one, 0x7FF8 and six zero bytes, whatever its payload, and `-0.0`,
        // 0x8000 and six zero bytes, is not `0.0`.
        let odd = f64::from_bits(0xFFF0_0000_0000_0001);
        assert_eq!(
            encoded(&array(&[odd, -0.0, 0.0])),
            [
                small(3),
                float(0x7F, 0xF8),
                float(0x80, 0x00),
                float(0x00, 0x00)
            ]
            .concat()
        );
        // A transpose that starts past the first element of its buffer encodes as its copy.
        let view = dense(
            DenseKind::Matrix,
            Elements::F64(vec![9.0, 1.0, 4.0, 2.0, 5.0, 3.0, 6.0]),
            1,
            &[2, 3],
            &[1, 2],
        );
        assert_eq!(encoded(&view), encoded(&wide));
        // Raw floats and floats held as values encode alike.
        let values = dense(
            DenseKind::Matrix,
            Elements::Values(six.iter().map(|x| Value::F64(*x)).collect()),
            0,
            &[2, 3],
            &[3, 1],
        );
        assert_eq!(encoded(&values), encoded(&wide));
    }

    #[test]
    fn an_lu_encodes_as_its_size_its_factors_and_its_pivots() {
        // Size 2, the factors [6.0, 3.0, 2.0, 1.0] and the pivots [1, 1].
        let f = dense(
            DenseKind::Lu,
            Elements::F64(vec![6.0, 3.0, 2.0, 1.0, 1.0, 1.0]),
            0,
            &[3, 2],
            &[2, 1],
        );
        assert_eq!(
            encoded(&f),
            [
                small(2), // the size
                small(2), // the factors: rows, columns, elements
                small(2),
                float(0x40, 0x18),
                float(0x40, 0x08),
                float(0x40, 0x00),
                float(0x3F, 0xF0),
                small(2), // the pivots: length, items
                small(1),
                small(1),
            ]
            .concat()
        );
        let empty = dense(
            DenseKind::Lu,
            Elements::F64(Vec::new()),
            0,
            &[1, 0],
            &[0, 1],
        );
        assert_eq!(
            encoded(&empty),
            [small(0), small(0), small(0), small(0)].concat()
        );
    }

    #[test]
    fn a_deep_key_encodes_without_native_recursion() {
        let outcome = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                // A recursive kind is how a program builds a deep value: a loop nests it
                // without calls, so its depth has no bound but the heap's (ADR 0032).
                let node = crate::machine::prelude_ctor("Chain", "Node", 0);
                let mut value = Value::data(node.clone(), vec![Value::int(1)]);
                for _ in 0..100_000 {
                    value = Value::data(node.clone(), vec![value]);
                }
                let n = encoded(&value).len();
                drop(value);
                n
            })
            .unwrap()
            .join()
            .unwrap();
        assert!(outcome > 100_000);
    }

    #[test]
    fn functions_have_no_encoding() {
        let mut bytes = Vec::new();
        let table = Value::HashSet(Rc::new(HashTable::new(SipKey { k0: 1, k1: 2 })));
        assert!(!encode(&mut Encoder::new(&mut bytes), &table));
    }

    #[test]
    fn a_table_the_analysis_missed_stops_the_run_at_the_table() {
        // ADR 0119 rule 9: no key is read late. A table made in a run that read no process key
        // is an internal fault at its site, with the message native code reports there too.
        let mut sources = una_syntax::SourceDb::new();
        let file = sources.add("table.una", b"");
        let span = Span::new(file, 3, 9);
        let stopped = table_key(None, span);
        assert!(
            matches!(
                &stopped,
                Err(Stop::Abort(Abort::Fault { message, span: Some(at) }))
                    if message == UNFORESEEN_TABLE && *at == span
            ),
            "a table without a process key was not a fault at its site"
        );
    }
}
