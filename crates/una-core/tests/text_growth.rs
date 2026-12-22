//! `Text::growth` against the counting allocator of `una` (ADR 0061 rule 4, #3258): over
//! thousands of appends in place, to texts held alone or shared, with and without an index of
//! positions, built at its collected capacity, the bytes the allocator counts are exactly those
//! `growth` reports, with the block of a copy. The memory budget reserves `growth` before an
//! append, so a difference either way is a wrong reservation.
//!
//! The file holds one test, so no other test allocates while it measures. Its inputs come from
//! a fixed seed: every run checks the same appends.

use std::alloc::System;
use std::rc::Rc;

use cap::Cap;
use una_core::Text;

#[global_allocator]
static ALLOCATOR: Cap<System> = Cap::new(System, usize::MAX);

/// The bytes of the reference-counted block of a copy: two counts and the text.
const BLOCK: usize = std::mem::size_of::<Text>() + 2 * std::mem::size_of::<usize>();

/// A xorshift generator: deterministic, with no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A number below `n`, 0 when `n` is 0.
    fn below(&mut self, n: u64) -> u64 {
        self.next().checked_rem(n).unwrap_or(0)
    }

    fn index(&mut self, n: usize) -> usize {
        usize::try_from(self.below(n as u64)).unwrap_or(0)
    }
}

/// Scalar values of 1, 2, 3 and 4 bytes.
const SCALARS: [&str; 5] = ["a", "é", "€", "𝄞", "z"];

/// The scalar value at `at` of [`SCALARS`], `a` past its end.
fn scalar(at: usize) -> &'static str {
    SCALARS.get(at).copied().unwrap_or("a")
}

/// A text of up to `max` scalar values: ASCII only, mixed, multi-byte only, or one multi-byte
/// scalar value and ASCII after it.
fn random_text(rng: &mut Rng, max: usize) -> String {
    let n = rng.index(max + 1);
    let mode = rng.below(4);
    let mut text = String::new();
    for i in 0..n {
        text.push_str(match mode {
            0 => "a",
            1 => scalar(rng.index(SCALARS.len())),
            2 => scalar(1 + rng.index(3)),
            _ if i == 0 => "é",
            _ => "a",
        });
    }
    text
}

#[test]
fn growth_is_what_the_counting_allocator_counts() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut appends, mut indexed, mut shared, mut entries_added) = (0usize, 0usize, 0, 0);
    for _ in 0..4_000 {
        let start = random_text(&mut rng, 700);
        // A buffer with room left over, as a text that grew before.
        let mut buffer = String::with_capacity(start.len() + rng.index(64));
        buffer.push_str(&start);
        let mut text = Rc::new(Text::new(buffer));
        let build = rng.below(2) == 0;
        for step in 0..12 {
            // The index is built midway, at the capacity its collection gives, which can
            // exceed its length.
            if build && step == rng.below(4) && text.scalars() > 0 {
                let _ = text.offset(rng.index(text.scalars()));
            }
            let parts: Vec<Text> = (0..1 + rng.below(3))
                .map(|_| {
                    let max = if rng.below(5) == 0 { 300 } else { 70 };
                    Text::new(random_text(&mut rng, max))
                })
                .collect();
            let bytes: usize = parts.iter().map(|part| part.len()).sum();
            let scalars: usize = parts.iter().map(Text::scalars).sum();
            let share = rng.below(3) == 0;
            let holder = share.then(|| Rc::clone(&text));
            let entries = text.index_bytes() / 8;
            let counted = text
                .growth(bytes, scalars, share)
                .map(|growth| growth + if share { BLOCK } else { 0 });
            let before = ALLOCATOR.allocated();
            {
                let out = Rc::make_mut(&mut text);
                out.reserve(bytes, scalars);
                for part in &parts {
                    out.push_str(part.as_str());
                }
            }
            let after = ALLOCATOR.allocated();
            drop(holder);
            assert_eq!(
                counted,
                after.checked_sub(before),
                "an append of {bytes} bytes, {scalars} scalar values, shared {share}, to a text \
                 of {} bytes with {entries} index entries",
                text.len() - bytes,
            );
            appends += 1;
            if entries > 0 {
                indexed += 1;
                entries_added += text.index_bytes() / 8 - entries;
            }
            shared += usize::from(share);
        }
    }
    // The appends cover every case: indexed, shared, and an index that grew.
    assert_eq!(appends, 48_000);
    assert!(indexed > 10_000, "{indexed} appends to an indexed text");
    assert!(shared > 10_000, "{shared} appends to a shared text");
    assert!(entries_added > 1_000, "{entries_added} index entries added");
}
