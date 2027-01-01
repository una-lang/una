//! The operations on values of a constrained type parameter (`spec/20 §7`, ADR 0066 G4): each
//! takes the type descriptor that the function received for the parameter, and compares or
//! converts by it. A descriptor that does not fit the values, which the generated code never
//! passes, is a fault that the debug runtime's check of reference counting reports
//! ([`values::faults`]), and the operation answers as if the values were equal.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Mutex;

use una_core::Descriptor;
use una_core::bigint::BigInt;

use crate::runtime;
use crate::values::{self, fault, int_value, int_word, retain, tag};

/// The composite descriptors of the run (ADR 0068 D6): each entry is a type description that
/// holds type parameters, with the descriptor of each, by position. One table for the process,
/// so a type gets the same descriptor in every task's thread. An entry's key is a few words,
/// so interning costs the same at every depth of a polymorphic recursion; its memory is the
/// process's, which `--max-memory` counts (ADR 0061).
struct Composites {
    entries: Vec<(usize, Vec<i64>)>,
    index: BTreeMap<(usize, Vec<i64>), usize>,
}

static COMPOSITES: Mutex<Composites> = Mutex::new(Composites {
    entries: Vec::new(),
    index: BTreeMap::new(),
});

/// The descriptor of the type described at `ty`, whose type parameters have the descriptors
/// that the list `params` holds, by position: interned, so an immediate word.
pub fn composite(ty: i64, params: i64) -> i64 {
    let key = (
        usize::try_from(ty).unwrap_or(usize::MAX),
        values::list_items(params),
    );
    let Ok(mut table) = COMPOSITES.lock() else {
        fault();
        return Descriptor::Structural(0).word();
    };
    let entry = match table.index.get(&key) {
        Some(entry) => *entry,
        None => {
            let entry = table.entries.len();
            table.entries.push(key.clone());
            table.index.insert(key, entry);
            entry
        }
    };
    Descriptor::Composite(entry).word()
}

/// The type description and parameter descriptors of a composite entry.
pub(crate) fn entry(entry: usize) -> Option<(usize, Vec<i64>)> {
    COMPOSITES.lock().ok()?.entries.get(entry).cloned()
}

/// How a value of a type parameter is written inside a structure, by its descriptor.
pub(crate) enum Written {
    /// An integer, in decimal.
    Int,
    /// A text, quoted.
    Text,
    /// An `F64`, by its shortest round-trip text.
    F64,
    /// An `F32`, by its shortest round-trip text (ADR 0120 rule 5).
    F32,
    /// By the type description at this index, with these parameter descriptors.
    Typed(usize, Vec<i64>),
}

/// How the descriptor `desc` says to write its values, or `None` for a word that is no
/// descriptor.
pub(crate) fn shape_of(desc: i64) -> Option<Written> {
    Some(match Descriptor::from_word(desc)? {
        Descriptor::Int | Descriptor::Fixed(_) => Written::Int,
        Descriptor::Text => Written::Text,
        Descriptor::F64 => Written::F64,
        Descriptor::F32 => Written::F32,
        Descriptor::Sum(ty) | Descriptor::Structural(ty) | Descriptor::Decimal(ty) => {
            Written::Typed(ty, Vec::new())
        }
        Descriptor::Composite(index) => {
            let (ty, params) = entry(index)?;
            Written::Typed(ty, params)
        }
    })
}

/// The order of `a` and `b` by the descriptor `desc`, or `None` with a fault when `desc` gives
/// no order or does not fit them.
fn order(desc: i64, a: i64, b: i64) -> Option<Ordering> {
    let found = match Descriptor::from_word(desc) {
        // The values of one decimal type share their scale: their coefficients order them.
        Some(Descriptor::Int | Descriptor::Decimal(_)) if is_int(a) && is_int(b) => {
            Some(integer_order(a, b))
        }
        Some(Descriptor::Fixed(int)) if in_range(a, int) && in_range(b, int) => {
            Some(integer_order(a, b))
        }
        Some(Descriptor::Text) if values::is_text(a) && values::is_text(b) => {
            Some(values::with_texts(a, b, |x, y| x.cmp(y)))
        }
        Some(Descriptor::Sum(_)) if values::is_data(a) && values::is_data(b) => {
            Some(tag(a).cmp(&tag(b)))
        }
        // IEEE totalOrder on canonical values (ADR 0114 rule 5.2).
        Some(Descriptor::F64) if values::is_f64(a) && values::is_f64(b) => Some(
            una_core::float::total_cmp(values::f64_value(a), values::f64_value(b)),
        ),
        // An `F32` word is the tagged key of totalOrder (ADR 0120 rule 10).
        Some(Descriptor::F32) if a & 1 == 1 && b & 1 == 1 => Some(a.cmp(&b)),
        _ => None,
    };
    if found.is_none() {
        fault();
    }
    found
}

#[cfg(test)]
thread_local! {
    /// The integers that this thread converted to compare or to test a range, which shows the
    /// tests the path taken.
    static CONVERTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The integer of a word, for the comparisons that a tagged word does not decide.
fn converted(word: i64) -> BigInt {
    #[cfg(test)]
    CONVERTED.with(|count| count.set(count.get() + 1));
    int_value(word)
}

/// The order of two integers. A tagged word is `2x + 1`, so two of them are ordered as their
/// integers are, with no conversion (#3526).
fn integer_order(a: i64, b: i64) -> Ordering {
    if a & b & 1 == 1 {
        a.cmp(&b)
    } else {
        converted(a).cmp(&converted(b))
    }
}

/// Whether `word` is an integer: a tagged one, or a handle to a big one.
fn is_int(word: i64) -> bool {
    word & 1 == 1 || values::is_big_int(word)
}

/// Whether `word` is an integer in the range of `int`.
pub(crate) fn in_range(word: i64, int: una_core::IntType) -> bool {
    if word & 1 == 1 {
        return (int.least()..=int.greatest()).contains(&i128::from(word >> 1));
    }
    is_int(word) && {
        let value = converted(word);
        BigInt::from(int.least()) <= value && value <= BigInt::from(int.greatest())
    }
}

fn ordering(order: Ordering) -> i64 {
    match order {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

/// `a` compared with `b`: -1, 0 or 1 (`<`, `<=`, `>`, `>=` on a `T: Ord`).
pub fn compare(desc: i64, a: i64, b: i64) -> i64 {
    order(desc, a, b).map_or(0, ordering)
}

/// 1 when `a == b`, else 0, on a `T: Eq`: structural equality, as on every type
/// (`spec/20 §1` rule 5), checked against the descriptor, at `site` within the memory budget.
pub fn equal(site: i64, desc: i64, a: i64, b: i64) -> i64 {
    i64::from(equal_at(site, desc, a, b) == Some(true))
}

/// `equal`, or `None` when its structural comparison stopped the run or the task at `site`.
fn equal_at(site: i64, desc: i64, a: i64, b: i64) -> Option<bool> {
    match Descriptor::from_word(desc) {
        Some(Descriptor::Structural(_) | Descriptor::Composite(_)) => values::equal_at(site, a, b),
        _ => Some(order(desc, a, b).is_none_or(Ordering::is_eq)),
    }
}

/// `x.to_int()` on a `T: Integer`: the value as an `Int`, retained.
pub fn to_int(desc: i64, x: i64) -> i64 {
    let fits = match Descriptor::from_word(desc) {
        Some(Descriptor::Int) => is_int(x),
        Some(Descriptor::Fixed(int)) => in_range(x, int),
        _ => false,
    };
    if !fits {
        fault();
    }
    retain(x);
    x
}

/// `x` written as text by interpolation, on a `T: Eq` (`spec/11 §5`, ADR 0068): an integer
/// in decimal, a `Text` as it is, any other value in its Una form, by the type description that
/// its descriptor carries. A new reference.
pub fn write(site: i64, desc: i64, x: i64) -> i64 {
    match Descriptor::from_word(desc) {
        Some(Descriptor::Int | Descriptor::Fixed(_)) => runtime::int_text(site, x),
        Some(Descriptor::Text) => {
            retain(x);
            x
        }
        Some(Descriptor::F64) => values::text_word(una_core::float::render(values::f64_value(x))),
        Some(Descriptor::F32) => values::text_word(una_core::float32::render(values::f32_value(x))),
        Some(Descriptor::Sum(ty) | Descriptor::Structural(ty) | Descriptor::Decimal(ty)) => {
            runtime::written(site, ty, x, &[])
        }
        Some(Descriptor::Composite(index)) => match entry(index) {
            Some((ty, params)) => runtime::written(site, ty, x, &params),
            None => {
                fault();
                values::text_word(String::new())
            }
        },
        None => {
            fault();
            values::text_word(String::new())
        }
    }
}

/// `min(a, b)` of the prelude of edition 0.2 (`spec/20 §6`): `a` when they are equal, retained.
pub fn min(desc: i64, a: i64, b: i64) -> i64 {
    let least = if compare(desc, b, a) < 0 { b } else { a };
    retain(least);
    least
}

/// `max(a, b)` of the prelude of edition 0.2: `a` when they are equal, retained.
pub fn max(desc: i64, a: i64, b: i64) -> i64 {
    let greatest = if compare(desc, b, a) > 0 { b } else { a };
    retain(greatest);
    greatest
}

/// `contains(xs, item)` of the prelude of edition 0.2, at `site` within the memory budget.
/// The list is read in place, item by item, and the search stops at the first equal item:
/// time O(size(xs)), extra space O(1) (`spec/14 §5`, #3087).
pub fn contains(site: i64, desc: i64, xs: i64, item: i64) -> i64 {
    let mut index = 0;
    while let Some(x) = values::list_item(xs, index) {
        match equal_at(site, desc, x, item) {
            Some(true) => return 1,
            Some(false) => {}
            None => return 0,
        }
        index += 1;
    }
    0
}

/// `sum(xs)` of the prelude of edition 0.2: the values of the elements added as `Int`. The
/// list is read in place, item by item: time O(size(xs)), extra space O(d), d the limbs of the
/// result (`spec/14 §5`, #3087).
pub fn sum(desc: i64, xs: i64) -> i64 {
    let mut total = BigInt::default();
    let mut index = 0;
    while let Some(x) = values::list_item(xs, index) {
        let value = to_int(desc, x);
        total += int_value(value);
        values::release(value);
        index += 1;
    }
    int_word(&total)
}

#[cfg(test)]
thread_local! {
    /// The lists that this thread sorted by their words, which shows the tests the path taken.
    static WORD_SORTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether [`order`] gives every two of `items` the order of their words, with no fault: each
/// item is a tagged integer that fits `desc`. A tagged word is `2x + 1`, so words are ordered as
/// their integers are, and equal integers are the same word. O(size(items)).
fn ordered_as_words(desc: i64, items: &[i64]) -> bool {
    let tagged = |word: &i64| word & 1 == 1;
    match Descriptor::from_word(desc) {
        Some(Descriptor::Int | Descriptor::Decimal(_)) => items.iter().all(tagged),
        Some(Descriptor::Fixed(int)) => items.iter().all(|x| tagged(x) && in_range(*x, int)),
        _ => false,
    }
}

/// `sort(xs)` of the prelude of edition 0.2: a new list of the elements in ascending order,
/// equal elements in the order of `xs` (stable).
///
/// O(n log n) comparisons, and O(n) when `xs` is in order, in O(n) space. When every item is an
/// integer held in its own word, one pass over the list finds it, and each comparison is of two
/// words (#3609).
pub fn sort(desc: i64, xs: i64) -> i64 {
    let mut items = values::list_items(xs);
    if ordered_as_words(desc, &items) {
        #[cfg(test)]
        WORD_SORTS.with(|count| count.set(count.get() + 1));
        items.sort();
    } else {
        items.sort_by(|a, b| order(desc, *a, *b).unwrap_or(Ordering::Equal));
    }
    let list = values::list();
    for item in items {
        values::push(list, item);
    }
    list
}

#[cfg(test)]
mod tests {
    use una_core::IntType;

    use super::*;

    fn ints(values: &[i64]) -> Vec<i64> {
        values.iter().map(|v| int_word(&BigInt::from(*v))).collect()
    }

    #[test]
    fn generic_contains_and_sum_read_the_list_in_place_at_every_size() {
        // #3087, ADR 0132 rule 17: the generic `contains` (extra space O(1)) and `sum` (O(d))
        // of edition 0.2 read the list in place, so the words copied out of lists stay the same
        // at 1,000 and 10,000 items, where a snapshot copied n. The twin: `sort`, whose space
        // is O(n), copies the n words.
        let int = Descriptor::Int.word();
        for size in [1_000_i64, 10_000] {
            let xs = values::list();
            for value in ints(&(0..size).rev().collect::<Vec<_>>()) {
                values::push(xs, value);
                values::release(value);
            }
            let before = (values::snapshot_words(), values::copies(), values::faults());
            let (last, absent) = (int_word(&BigInt::from(0)), int_word(&BigInt::from(size)));
            assert_eq!(contains(0, int, xs, int_word(&BigInt::from(size - 1))), 1);
            assert_eq!(contains(0, int, xs, last), 1);
            assert_eq!(contains(0, int, xs, absent), 0);
            let total = sum(int, xs);
            assert_eq!(int_value(total), BigInt::from(size * (size - 1) / 2));
            values::release(total);
            assert_eq!(
                (values::snapshot_words(), values::copies(), values::faults()),
                before,
                "the generic contains or sum copied a list of {size} items"
            );
            let sorted = sort(int, xs);
            assert_eq!(
                values::snapshot_words(),
                before.0 + usize::try_from(size).unwrap()
            );
            values::release(sorted);
            values::release(xs);
        }
    }

    /// #3526: tagged words are ordered as their integers are, for every pair of the ends of the
    /// tagged range, of the values beside them and of small values, and only they skip the
    /// conversion.
    #[test]
    fn integers_are_ordered_as_words_when_both_are_tagged_3526() {
        let (least, greatest) = (-(1_i64 << 62), (1_i64 << 62) - 1);
        let values = [
            i64::MIN,
            least - 1,
            least,
            least + 1,
            -300,
            -1,
            0,
            1,
            300,
            greatest - 1,
            greatest,
            greatest + 1,
            i64::MAX,
        ];
        let int = Descriptor::Int.word();
        let fixed = Descriptor::Fixed(IntType::I64).word();
        let before = values::faults();
        for (a, x) in values.iter().zip(ints(&values)) {
            for (b, y) in values.iter().zip(ints(&values)) {
                let count = CONVERTED.with(std::cell::Cell::get);
                assert_eq!(compare(int, x, y), ordering(a.cmp(b)), "{a} and {b}");
                let tagged = (least..=greatest).contains(a) && (least..=greatest).contains(b);
                assert_eq!(
                    CONVERTED.with(std::cell::Cell::get) - count,
                    if tagged { 0 } else { 2 },
                    "{a} and {b}"
                );
                // As `I64`, which holds every value here: the range test converts each handle
                // once more, and no tagged word.
                let count = CONVERTED.with(std::cell::Cell::get);
                assert_eq!(compare(fixed, x, y), ordering(a.cmp(b)), "{a} and {b}");
                let handles = [x, y].iter().filter(|word| **word & 1 == 0).count();
                assert_eq!(
                    CONVERTED.with(std::cell::Cell::get) - count,
                    if tagged { 0 } else { 2 + handles },
                    "{a} and {b} as I64"
                );
                assert_eq!(int_value(min(int, x, y)), BigInt::from(*a.min(b)));
                assert_eq!(int_value(max(int, x, y)), BigInt::from(*a.max(b)));
            }
        }
        assert_eq!(values::faults(), before);
    }

    /// #3609: a list of tagged integers is sorted by its words, one that holds a big integer by
    /// its values, and both give the ascending order of the integers, at both ends of the tagged
    /// range and with repeated values.
    #[test]
    fn integers_are_sorted_as_words_when_all_are_tagged_3609() {
        let (least, greatest) = (-(1_i64 << 62), (1_i64 << 62) - 1);
        let small = [
            300,
            least,
            0,
            greatest,
            -1,
            least + 1,
            1,
            greatest - 1,
            -300,
            0,
        ];
        let mixed = [
            greatest + 1,
            0,
            greatest,
            i64::MIN,
            greatest + 1,
            least,
            least - 1,
            i64::MAX,
            -1,
        ];
        let before = values::faults();
        for desc in [
            Descriptor::Int.word(),
            Descriptor::Fixed(IntType::I64).word(),
        ] {
            for (items, by_words) in [(&small[..], 1), (&mixed[..], 0), (&small[..0], 1)] {
                let xs = values::list();
                for word in ints(items) {
                    values::push(xs, word);
                    values::release(word);
                }
                let count = WORD_SORTS.with(std::cell::Cell::get);
                let sorted = sort(desc, xs);
                assert_eq!(
                    WORD_SORTS.with(std::cell::Cell::get) - count,
                    by_words,
                    "{items:?}"
                );
                let shown: Vec<BigInt> = values::list_items(sorted)
                    .into_iter()
                    .map(int_value)
                    .collect();
                let mut expected = items.to_vec();
                expected.sort_unstable();
                let expected: Vec<BigInt> = expected.into_iter().map(BigInt::from).collect();
                assert_eq!(shown, expected, "{items:?}");
                values::release(sorted);
                values::release(xs);
            }
        }
        assert_eq!(values::faults(), before);
    }

    /// #3609: an item that its descriptor does not fit keeps a sort on the path that counts the
    /// fault.
    #[test]
    fn a_sort_of_items_outside_their_type_still_counts_its_fault_3609() {
        let xs = values::list();
        for word in ints(&[300, 1]) {
            values::push(xs, word);
        }
        let (before, count) = (values::faults(), WORD_SORTS.with(std::cell::Cell::get));
        let sorted = sort(Descriptor::Fixed(IntType::U8).word(), xs);
        assert!(values::faults() > before);
        assert_eq!(WORD_SORTS.with(std::cell::Cell::get), count);
        assert_eq!(values::list_items(sorted), values::list_items(xs));
        values::release(sorted);
        values::release(xs);
    }

    /// #3526: the range test of a fixed-width type gives the same answer on a tagged word as on
    /// the integer, at both ends of every type and one step outside them.
    #[test]
    fn a_word_is_in_range_exactly_when_its_integer_is_3526() {
        for int in IntType::ALL {
            let (least, greatest) = (int.least(), int.greatest());
            for value in [
                least - 1,
                least,
                least + 1,
                0,
                greatest - 1,
                greatest,
                greatest + 1,
            ] {
                let word = int_word(&BigInt::from(value));
                let count = CONVERTED.with(std::cell::Cell::get);
                assert_eq!(
                    in_range(word, int),
                    least <= value && value <= greatest,
                    "{value} in {int:?}"
                );
                assert_eq!(
                    CONVERTED.with(std::cell::Cell::get) - count,
                    usize::from(word & 1 == 0),
                    "{value} in {int:?}"
                );
            }
        }
    }

    #[test]
    fn each_descriptor_compares_its_values_and_a_wrong_one_is_a_fault() {
        let int = Descriptor::Int.word();
        let u8 = Descriptor::Fixed(IntType::U8).word();
        let text = Descriptor::Text.word();
        let sum = Descriptor::Sum(0).word();
        let structural = Descriptor::Structural(0).word();
        let (small, large) = (int_word(&BigInt::from(3)), int_word(&BigInt::from(300)));
        let (apple, pear) = (values::text_literal("apple"), values::text_literal("pear"));
        let (low, high) = (values::data(0), values::data(2));
        let before = values::faults();
        assert_eq!(compare(int, small, large), -1);
        assert_eq!(compare(text, pear, apple), 1);
        assert_eq!(compare(sum, high, low), 1);
        assert_eq!(equal(0, structural, low, values::data(0)), 1);
        assert_eq!(values::faults(), before);
        // A wrong descriptor never passes silently: the value is outside `U8`, the words are
        // no texts, the texts are no variants, and a structural descriptor gives no order.
        assert_eq!(compare(u8, small, large), 0);
        assert_eq!(values::faults(), before + 1);
        assert_eq!(compare(text, small, large), 0);
        assert_eq!(compare(sum, apple, pear), 0);
        assert_eq!(compare(structural, small, large), 0);
        let converted = to_int(u8, large);
        values::release(converted);
        assert_eq!(values::faults(), before + 5);
    }

    #[test]
    fn a_text_read_in_place_counts_a_fault_for_a_freed_text() {
        let (live, dead) = (
            values::text_word("ab".to_owned()),
            values::text_word("a".to_owned()),
        );
        values::release(dead);
        let before = values::faults();
        assert_eq!(values::starts_with(live, live), 1);
        assert_eq!(values::faults(), before);
        // A freed handle reads as the empty text and is counted, as `text_value` counted it.
        assert_eq!(values::starts_with(live, dead), 1);
        assert_eq!(values::faults(), before + 1);
        assert_eq!(values::text_equal(dead, dead), 1);
        assert_eq!(values::faults(), before + 3);
        values::release(live);
    }

    #[test]
    fn a_composite_is_the_same_word_in_every_thread() {
        // ADR 0068 D6: the table is the process's, so tasks agree on a type's descriptor, and
        // a deeper composite costs one entry more.
        let build = || {
            let params = values::list();
            values::push(params, Descriptor::Int.word());
            let word = composite(7, params);
            values::release(params);
            let deeper = values::list();
            values::push(deeper, word);
            let nested = composite(7, deeper);
            values::release(deeper);
            (word, nested)
        };
        let here = build();
        let there: Vec<(i64, i64)> = (0..4)
            .map(|_| std::thread::spawn(build))
            .map(|handle| handle.join().unwrap_or_default())
            .collect();
        assert!(there.iter().all(|pair| *pair == here), "{here:?} {there:?}");
        assert_ne!(here.0, here.1);
        assert!(matches!(
            Descriptor::from_word(here.1),
            Some(Descriptor::Composite(_))
        ));
    }

    #[test]
    fn sort_is_ascending_and_stable_by_its_descriptor() {
        let xs = values::list();
        for word in ints(&[3, -1, 2, -1]) {
            values::push(xs, word);
        }
        let sorted = sort(Descriptor::Int.word(), xs);
        let shown: Vec<BigInt> = values::list_items(sorted)
            .into_iter()
            .map(int_value)
            .collect();
        assert_eq!(shown, [-1, -1, 2, 3].map(BigInt::from));
        let total = sum(Descriptor::Int.word(), sorted);
        assert_eq!(int_value(total), BigInt::from(3));
    }
}
