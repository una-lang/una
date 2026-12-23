//! The debug copy counter (`copies.rs`, ADR 0132 rule 17) at each site of the machine that
//! updates shared storage: an update of a value another reference holds counts one copy at every
//! size, and leaves that value as it was; the same update of a value held alone counts none;
//! and an update that changes nothing counts none either way.

#![allow(clippy::unwrap_used, clippy::panic)]
// The order of a `Key` never reads the lazy index of its text (`sets.rs`).
#![allow(clippy::mutable_key_type)]

use una_core::{BitSetOp, HashMapOp, HashSetOp, PriorityOp, SeqOp, SetOp};
use una_hash::SipKey;

use super::tests::with_fixed_heap;
use super::*;
use crate::value::{Bits, Dense, DenseKind, Elements, Entries, HashTable, Items};

/// A small size and one ten times as large.
const SIZES: [usize; 2] = [100, 1_000];

/// An update of a receiver, whose other arguments it makes itself.
type Change = for<'p, 'w> fn(&mut Machine<'p, 'w>, Value<'p>, usize, Span) -> Flow<'p>;

/// The copies `run` makes, and its value.
fn counted<'p>(run: impl FnOnce() -> Flow<'p>) -> (usize, Value<'p>) {
    let before = copies::copies().unwrap();
    let Ok(value) = run() else {
        panic!("an operation stopped");
    };
    (copies::copies().unwrap() - before, value)
}

/// Asserts what `change` counts on the value `make(n)`, held alone and shared, at both sizes:
/// nothing in place, and `shared` copies when another reference holds it, whose value stays.
fn assert_counts(
    what: &str,
    shared: usize,
    make: for<'p, 'w> fn(&mut Machine<'p, 'w>, usize, Span) -> Value<'p>,
    change: Change,
) {
    for n in SIZES {
        with_fixed_heap(0, |machine, span| {
            let alone = make(machine, n, span);
            let (count, _) = counted(|| change(machine, alone, n, span));
            assert_eq!(count, 0, "{what} at {n}, held alone");

            let held = make(machine, n, span);
            let before = format!("{held:?}");
            let given = held.clone();
            let (count, _) = counted(|| change(machine, given, n, span));
            assert_eq!(count, shared, "{what} at {n}, shared");
            assert_eq!(
                format!("{held:?}"),
                before,
                "{what} at {n}: the other holder"
            );
        });
    }
}

fn n_int<'p>(n: usize) -> Value<'p> {
    Value::Int(BigInt::from(n))
}

fn list<'p>(n: usize) -> Value<'p> {
    Value::List(Rc::new((0..n).map(n_int).collect()))
}

fn entry<'p>(n: usize) -> (Key, Value<'p>) {
    (Key::of(&n_int(n)).unwrap(), n_int(n))
}

fn map<'p>(n: usize) -> Value<'p> {
    let entries: Entries<'p> = (0..n)
        .map(entry)
        .map(|(key, value)| (key, (value, Value::Unit)))
        .collect();
    Value::Map(Rc::new(entries))
}

fn set<'p>(items: std::ops::Range<usize>) -> Value<'p> {
    let items: Items<'p> = items.map(entry).collect();
    Value::Set(Rc::new(items))
}

fn bits<'p>(size: usize) -> Value<'p> {
    Value::BitSet(Rc::new(Bits {
        words: vec![1; size.div_ceil(64)],
        size,
        count: size.div_ceil(64),
    }))
}

/// A hash map or a hash set of the keys `0..n`.
fn table<'p>(machine: &Machine<'p, '_>, hashed_set: bool, n: usize, span: Span) -> Value<'p> {
    let empty = Rc::new(HashTable::new(SipKey { k0: 1, k1: 2 }));
    let (mut made, prim) = if hashed_set {
        (Value::HashSet(empty), Prim::HashSet(HashSetOp::With))
    } else {
        (Value::HashMap(empty), Prim::HashMap(HashMapOp::With))
    };
    for k in 0..n {
        let Ok(next) = machine.hash_apply(prim, vec![made, n_int(k), Value::Unit], span) else {
            panic!("a hash table was not made");
        };
        made = next;
    }
    made
}

fn hash_map<'p>(machine: &mut Machine<'p, '_>, n: usize, span: Span) -> Value<'p> {
    table(machine, false, n, span)
}

fn hash_set<'p>(machine: &mut Machine<'p, '_>, n: usize, span: Span) -> Value<'p> {
    table(machine, true, n, span)
}

fn queue<'p>(n: usize) -> Value<'p> {
    (0..n).fold(
        priority::empty(true),
        |queue, k| match priority::priority_apply(PriorityOp::Push, vec![queue, n_int(k), n_int(k)])
        {
            Ok(queue) => queue,
            Err(_) => panic!("a push stopped"),
        },
    )
}

fn array<'p>(n: usize) -> Value<'p> {
    Value::Dense(Rc::new(Dense {
        kind: DenseKind::Array,
        buffer: Rc::new(Elements::F64(vec![1.0; n])),
        offset: 0,
        shape: vec![n],
        strides: vec![1],
    }))
}

#[test]
fn a_shared_list_counts_one_copy_at_append_and_at_set() {
    assert_counts(
        "append",
        1,
        |_, n, _| list(n),
        |m, xs, _, span| m.update("append", vec![xs, Value::int(7)], span),
    );
    assert_counts(
        "set",
        1,
        |_, n, _| list(n),
        |m, xs, n, span| m.update("set", vec![xs, n_int(n - 1), Value::int(7)], span),
    );
}

#[test]
fn a_shared_map_counts_one_copy_at_with_and_at_without() {
    assert_counts(
        "map with",
        1,
        |_, n, _| map(n),
        |_, m, n, _| map_apply(MapOp::With, vec![m, n_int(n), Value::Unit]),
    );
    assert_counts(
        "map without",
        1,
        |_, n, _| map(n),
        |_, m, _, _| map_apply(MapOp::Without, vec![m, n_int(0)]),
    );
    assert_counts(
        "map without an absent key",
        0,
        |_, n, _| map(n),
        |_, m, n, _| map_apply(MapOp::Without, vec![m, n_int(n)]),
    );
}

#[test]
fn a_shared_text_counts_one_copy_at_an_append() {
    assert_counts(
        "text append",
        1,
        |_, n, _| Value::text(&"é".repeat(n)),
        |m, t, _, span| {
            let Value::Text(t) = t else {
                panic!("not a text");
            };
            m.append_in_place(t, &[Value::text("x"), Value::text("y")], span)
        },
    );
}

#[test]
fn a_shared_sequence_counts_one_copy_at_each_push_and_removal() {
    fn seq<'p>(n: usize) -> Value<'p> {
        Value::Seq(Rc::new((0..n).map(n_int).collect()))
    }
    let changes: [(&str, Change); 4] = [
        ("push_front", |_, s, _, _| {
            seqs::seq_apply(SeqOp::PushFront, vec![s, Value::Unit])
        }),
        ("push_back", |_, s, _, _| {
            seqs::seq_apply(SeqOp::PushBack, vec![s, Value::Unit])
        }),
        ("pop_front", |_, s, _, _| {
            seqs::seq_apply(SeqOp::PopFront, vec![s])
        }),
        ("pop_back", |_, s, _, _| {
            seqs::seq_apply(SeqOp::PopBack, vec![s])
        }),
    ];
    for (what, change) in changes {
        assert_counts(what, 1, |_, n, _| seq(n), change);
    }
    assert_counts(
        "pop of an empty sequence",
        0,
        |_, _, _| seq(0),
        changes[2].1,
    );
}

#[test]
fn a_shared_set_counts_one_copy_at_each_update_and_rebuilt_operation() {
    let changes: [(&str, usize, Change); 7] = [
        ("with", 1, |_, s, n, _| {
            sets::set_apply(SetOp::With, vec![s, n_int(n)])
        }),
        ("with a member", 0, |_, s, _, _| {
            sets::set_apply(SetOp::With, vec![s, n_int(0)])
        }),
        ("without", 1, |_, s, _, _| {
            sets::set_apply(SetOp::Without, vec![s, n_int(0)])
        }),
        // One item against n: in place when the receiver is held alone.
        ("union", 1, |_, s, n, _| {
            sets::set_apply(SetOp::Union, vec![s, set(n..n + 1)])
        }),
        ("difference", 1, |_, s, _, _| {
            sets::set_apply(SetOp::Difference, vec![s, set(0..1)])
        }),
        // n items against n: a merge into a new set is cheaper, whoever holds the receiver.
        ("union of equal sizes", 0, |_, s, n, _| {
            sets::set_apply(SetOp::Union, vec![s, set(n..2 * n)])
        }),
        ("intersection", 0, |_, s, _, _| {
            sets::set_apply(SetOp::Intersection, vec![s, set(0..1)])
        }),
    ];
    for (what, shared, change) in changes {
        assert_counts(what, shared, |_, n, _| set(0..n), change);
    }
}

#[test]
fn a_shared_hash_table_counts_one_copy_at_each_update_and_rebuilt_difference() {
    assert_counts("hash map with", 1, hash_map, |m, t, n, span| {
        m.hash_apply(
            Prim::HashMap(HashMapOp::With),
            vec![t, n_int(n), Value::Unit],
            span,
        )
    });
    assert_counts("hash map without", 1, hash_map, |m, t, _, span| {
        m.hash_apply(Prim::HashMap(HashMapOp::Without), vec![t, n_int(0)], span)
    });
    assert_counts("hash set with", 1, hash_set, |m, t, n, span| {
        m.hash_apply(Prim::HashSet(HashSetOp::With), vec![t, n_int(n)], span)
    });
    assert_counts("hash set without", 1, hash_set, |m, t, _, span| {
        m.hash_apply(Prim::HashSet(HashSetOp::Without), vec![t, n_int(0)], span)
    });
    assert_counts("hash set union", 1, hash_set, |m, t, _, span| {
        let other = table(m, true, 1, span);
        m.hash_apply(Prim::HashSet(HashSetOp::Union), vec![t, other], span)
    });
    assert_counts("hash set difference", 1, hash_set, |m, t, _, span| {
        let other = table(m, true, 1, span);
        m.hash_apply(Prim::HashSet(HashSetOp::Difference), vec![t, other], span)
    });
}

#[test]
fn a_shared_priority_queue_counts_one_copy_at_push_and_at_pop() {
    assert_counts(
        "push",
        1,
        |_, n, _| queue(n),
        |_, q, _, _| {
            priority::priority_apply(PriorityOp::Push, vec![q, Value::Unit, Value::int(1)])
        },
    );
    assert_counts(
        "pop",
        1,
        |_, n, _| queue(n),
        |_, q, _, _| priority::priority_apply(PriorityOp::Pop, vec![q]),
    );
}

#[test]
fn a_shared_bit_set_counts_one_copy_at_each_update_and_word_wise_operation() {
    let changes: [(&str, Change); 4] = [
        ("with", |_, b, _, _| {
            bitsets::bit_set_apply(BitSetOp::With, vec![b, n_int(1)], None)
        }),
        ("without", |_, b, _, _| {
            bitsets::bit_set_apply(BitSetOp::Without, vec![b, n_int(0)], None)
        }),
        ("union", |_, b, n, _| {
            bitsets::bit_set_apply(BitSetOp::Union, vec![b, bits(n)], None)
        }),
        ("difference", |_, b, n, _| {
            bitsets::bit_set_apply(BitSetOp::Difference, vec![b, bits(n)], None)
        }),
    ];
    for (what, change) in changes {
        assert_counts(what, 1, |_, n, _| bits(n), change);
    }
}

#[test]
fn a_shared_dense_value_counts_one_copy_at_a_write() {
    assert_counts(
        "array set",
        1,
        |_, n, _| array(n),
        |m, a, _, span| m.dense_call("dense_array_set", vec![a, n_int(0), Value::F64(2.0)], span),
    );
}
