//! The representation of a text in both engines (`spec/22 §6` rule 1).

use std::cmp::Ordering;

/// How many scalar values apart the entries of a text's index are (`spec/22 §6` rule 1).
const STRIDE: usize = 64;

/// The capacity that a buffer of `len` items with room for `capacity` grows to so that
/// `additional` more fit: unchanged when they fit, else the larger of twice the capacity and
/// what is needed, in one growth. `None` when what is needed overflows.
fn grown(len: usize, capacity: usize, additional: usize) -> Option<usize> {
    let need = len.checked_add(additional)?;
    Some(if need > capacity {
        need.max(capacity.saturating_mul(2))
    } else {
        capacity
    })
}

/// A text (`spec/22 §6` rule 1): its UTF-8 bytes, with its count of scalar values and whether
/// every byte is ASCII, computed when it is made and updated when it grows, and the byte offset
/// of every 64th scalar value, built by the first positional operation on a text that is not
/// ASCII and extended when it grows. None of these is observable; they bound the cost: `.len`
/// is O(1), a position is O(1) once the index is built, in O(b) at most once, and an append
/// costs O(appended part).
#[derive(Clone, Debug)]
pub struct Text {
    text: String,
    scalars: usize,
    ascii: bool,
    index: std::cell::OnceCell<Vec<usize>>,
}

impl Text {
    /// The text of `text`, in O(b).
    pub fn new(text: String) -> Text {
        Text {
            scalars: text.chars().count(),
            ascii: text.is_ascii(),
            text,
            index: std::cell::OnceCell::new(),
        }
    }

    /// The text as a `str`.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The number of scalar values, `.len`: O(1).
    pub fn scalars(&self) -> usize {
        self.scalars
    }

    /// The bytes the text's buffer holds room for, at least its length: what an append in
    /// place may fill before the buffer grows (#3025).
    pub fn capacity(&self) -> usize {
        self.text.capacity()
    }

    /// The bytes that a copy of the index of positions allocates, 0 until a positional
    /// operation builds it: what a copy of the text allocates besides its buffer (#3025).
    pub fn index_bytes(&self) -> usize {
        self.index.get().map_or(0, |index| {
            index.len().saturating_mul(std::mem::size_of::<usize>())
        })
    }

    /// The heap bytes that [`Text::reserve`] of `bytes` bytes and `scalars` scalar values and
    /// the appends it makes room for allocate (#3258): what the buffer grows by, and, once a
    /// positional operation built the index, what the index grows by. When `copied`, the
    /// text is first copied, as `Rc::make_mut` copies a shared one: the copy's buffer and
    /// index are allocated at their exact lengths, so they count whole, grown from there.
    /// The block that holds the copy is the caller's. `None` when a size overflows. O(1).
    pub fn growth(&self, bytes: usize, scalars: usize, copied: bool) -> Option<usize> {
        let len = self.text.len();
        let capacity = if copied { len } else { self.text.capacity() };
        let kept = if copied { 0 } else { capacity };
        let mut size = grown(len, capacity, bytes)?.checked_sub(kept)?;
        if let Some(index) = self.index.get() {
            let capacity = if copied {
                index.len()
            } else {
                index.capacity()
            };
            let kept = if copied { 0 } else { capacity };
            let entries = grown(index.len(), capacity, self.entries_for(scalars))?;
            let grows = entries
                .checked_sub(kept)?
                .checked_mul(std::mem::size_of::<usize>())?;
            size = size.checked_add(grows)?;
        }
        Some(size)
    }

    /// Makes room for `bytes` more bytes of `scalars` more scalar values in one growth of the
    /// buffer, and of the index once it is built: each to the larger of twice its capacity
    /// and what is needed, so the appends that follow do not grow it again and an append
    /// stays O(length of its part) amortized (#3025). The growth is the one
    /// [`Text::growth`] counts, made exactly, never rounded up by the allocator's own policy
    /// (#3258).
    pub fn reserve(&mut self, bytes: usize, scalars: usize) {
        let len = self.text.len();
        if let Some(target) = grown(len, self.text.capacity(), bytes) {
            self.text.reserve_exact(target - len);
        }
        let entries = self.entries_for(scalars);
        if let Some(index) = self.index.get_mut()
            && let Some(target) = grown(index.len(), index.capacity(), entries)
        {
            index.reserve_exact(target - index.len());
        }
    }

    /// The entries that appending `scalars` scalar values adds to a built index: one for
    /// each position from the count up to the count plus `scalars` that is a multiple of the
    /// stride, as [`Text::push_str`] adds them.
    fn entries_for(&self, scalars: usize) -> usize {
        self.scalars
            .saturating_add(scalars)
            .div_ceil(STRIDE)
            .saturating_sub(self.scalars.div_ceil(STRIDE))
    }

    /// Appends `part` in place (#261), in O(length of `part`): the count and the flag are
    /// updated, and a built index extended, not recomputed (`spec/22 §6` rule 2).
    pub fn push_str(&mut self, part: &str) {
        if let Some(index) = self.index.get_mut() {
            let base = self.text.len();
            for (at, (offset, _)) in part.char_indices().enumerate() {
                if (self.scalars + at).is_multiple_of(STRIDE) {
                    index.push(base + offset);
                }
            }
        }
        self.scalars += part.chars().count();
        self.ascii &= part.is_ascii();
        self.text.push_str(part);
    }

    /// The byte offset of the scalar value at `position`, at most the count, which is the
    /// offset of the end: O(1) on an ASCII text, else O(1) after the index is built.
    pub fn offset(&self, position: usize) -> usize {
        if position >= self.scalars {
            return self.text.len();
        }
        if self.ascii {
            return position;
        }
        let index = self.index.get_or_init(|| {
            self.text
                .char_indices()
                .step_by(STRIDE)
                .map(|(offset, _)| offset)
                .collect()
        });
        let start = index.get(position / STRIDE).copied().unwrap_or(0);
        self.text
            .get(start..)
            .and_then(|rest| rest.char_indices().nth(position % STRIDE))
            .map_or(self.text.len(), |(offset, _)| start + offset)
    }

    /// The scalar values from `start` up to `end`: O(result) after the index.
    pub fn slice(&self, start: usize, end: usize) -> &str {
        let (from, to) = (self.offset(start), self.offset(end.max(start)));
        self.text.get(from..to).unwrap_or("")
    }

    /// The number of scalar values before the byte offset `byte`: O(1) on an ASCII text.
    pub fn scalars_before(&self, byte: usize) -> usize {
        if self.ascii {
            return byte;
        }
        self.text
            .get(..byte)
            .map_or(0, |before| before.chars().count())
    }
}

impl std::ops::Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl PartialEq for Text {
    fn eq(&self, other: &Text) -> bool {
        self.text == other.text
    }
}

impl Eq for Text {}

impl PartialOrd for Text {
    fn partial_cmp(&self, other: &Text) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

// UTF-8 byte order is the order of scalar values (`spec/03 §1`).
impl Ord for Text {
    fn cmp(&self, other: &Text) -> Ordering {
        self.text.cmp(&other.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The capacities of the buffer and, when built, of the index.
    fn capacities(text: &Text) -> (usize, Option<usize>) {
        (text.text.capacity(), text.index.get().map(Vec::capacity))
    }

    #[test]
    fn a_reservation_grows_the_buffer_and_the_index_by_what_growth_counts() {
        // #3258: a text of 6,400 scalar values of 2 bytes with its index built, 100 entries,
        // gains 16,384 scalar values, 256 entries. The buffer and the index each grow once,
        // to what is needed, and `growth` counts both, the index's 8 bytes per entry too.
        let mut text = Text::new("é".repeat(6_400));
        let _ = text.offset(1);
        if let Some(index) = text.index.get_mut() {
            index.shrink_to_fit();
        }
        let part = "é".repeat(16_384);
        let (buffer, index) = capacities(&text);
        let index = index.unwrap_or_default();
        assert_eq!(text.entries_for(16_384), 256);
        let counted = text.growth(part.len(), 16_384, false);
        let copied = text.growth(part.len(), 16_384, true);
        text.reserve(part.len(), 16_384);
        let (buffer_after, index_after) = capacities(&text);
        let index_after = index_after.unwrap_or_default();
        assert_eq!(buffer_after, 12_800 + 32_768);
        assert_eq!(index_after, 356);
        assert_eq!(
            counted,
            Some((buffer_after - buffer) + (index_after - index) * 8)
        );
        // A copy's buffer and index count whole, from their exact lengths.
        assert_eq!(copied, Some(buffer_after + index_after * 8));
        // The appends it made room for allocate nothing more.
        text.push_str(&part);
        assert_eq!(capacities(&text), (buffer_after, Some(index_after)));
        assert_eq!(text.index_bytes(), 356 * 8);
    }

    #[test]
    fn a_full_index_doubles_and_growth_counts_the_doubling() {
        // #3258: an index full at 100 entries that gains one, the scalar value at 6,400,
        // doubles to 200: 800 bytes, not the 8 of the entry added.
        let mut text = Text::new("é".repeat(6_400));
        let _ = text.offset(1);
        if let Some(index) = text.index.get_mut() {
            index.shrink_to_fit();
        }
        assert_eq!(capacities(&text).1, Some(100));
        let counted = text.growth(2, 1, false);
        text.reserve(2, 1);
        let (buffer, index) = capacities(&text);
        assert_eq!((buffer, index), (2 * 12_800, Some(200)));
        assert_eq!(counted, Some(12_800 + 100 * 8));
        // Without an index, only the buffer grows; an empty buffer grows to what is
        // needed, never to the allocator's minimum.
        let mut empty = Text::new(String::new());
        assert_eq!(empty.growth(1, 1, false), Some(1));
        empty.reserve(1, 1);
        assert_eq!(capacities(&empty), (1, None));
        // A part that fits the room left allocates nothing.
        let mut roomy = Text::new(String::with_capacity(16));
        assert_eq!(roomy.growth(16, 16, false), Some(0));
        roomy.reserve(16, 16);
        assert_eq!(capacities(&roomy), (16, None));
    }

    #[test]
    fn a_shared_text_counts_its_copy_from_the_index_length_not_its_capacity() {
        // #3258: the index of a text of 10 scalar values, built at the capacity its
        // collection gives, has 1 entry and room for 4; a copy, as `Rc::make_mut` makes one,
        // holds it at 1. Appending 60 scalar values adds the entry of position 64, so the
        // copy's index grows from 1 entry to 2, exactly: from its length, not from the
        // original's room, and never to the allocator's minimum of 4.
        let text = Text::new("é".repeat(10));
        let _ = text.offset(1);
        let (_, index) = capacities(&text);
        assert!(index.is_some_and(|room| room > 1), "index room {index:?}");
        assert_eq!(text.index_bytes(), 8);
        let part = "é".repeat(60);
        let counted = text.growth(part.len(), 60, true);
        let mut copy = text.clone();
        assert_eq!(capacities(&copy), (20, Some(1)));
        copy.reserve(part.len(), 60);
        assert_eq!(capacities(&copy), (140, Some(2)));
        assert_eq!(counted, Some(140 + 2 * 8));
        copy.push_str(&part);
        assert_eq!(capacities(&copy), (140, Some(2)));
    }

    #[test]
    fn positions_agree_with_the_scalar_values_however_the_text_was_built() {
        // An index built and then extended by appends gives the offsets of one built at once,
        // and both those of a plain scan, across ASCII and multi-byte scalar values.
        let parts = [
            "ab",
            "é",
            "日本",
            "",
            "x",
            "😀😀",
            "plain ascii text that is long",
        ];
        let mut grown = Text::new(String::new());
        let _ = grown.offset(0);
        for round in 0..40 {
            let part = parts[round % parts.len()];
            grown.push_str(part);
            if round % 7 == 0 {
                // Build the index midway, so later appends extend it.
                let _ = grown.offset(grown.scalars() / 2);
            }
        }
        let fresh = Text::new(grown.as_str().to_owned());
        let expected: Vec<usize> = grown
            .as_str()
            .char_indices()
            .map(|(offset, _)| offset)
            .chain([grown.as_str().len()])
            .collect();
        assert_eq!(grown.scalars(), fresh.scalars());
        assert_eq!(grown.scalars(), expected.len() - 1);
        for (position, offset) in expected.iter().enumerate() {
            assert_eq!(grown.offset(position), *offset, "grown at {position}");
            assert_eq!(fresh.offset(position), *offset, "fresh at {position}");
        }
        assert_eq!(grown.slice(1, 4), fresh.slice(1, 4));
        assert_eq!(grown.scalars_before(grown.offset(9)), 9);
    }
}
