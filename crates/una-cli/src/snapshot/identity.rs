//! Symbol identity (`spec/32 §3` rule 4, ADR 0128 rule 7): which symbol of a baseline is which
//! symbol of the current package.
//!
//! A symbol is its qualified name; a lambda is `m.f#k`. Matching takes four steps:
//! 1. equal qualified names match (`same`);
//! 2. among the unmatched, a pair whose body fingerprints are equal, and unique on each side,
//!    match as `renamed`;
//! 3. among the rest, a new function whose fingerprint equals that of a contiguous run of `let`s
//!    removed from a matched function is `extracted_from` it, labeled `heuristic`;
//! 4. the rest are `new` or `removed`.
//!
//! An ambiguous fingerprint matches nothing, so an ambiguity can only add `new` and `removed`
//! entries, which the guarantee diff reports, never hide a change (ADR 0128 rule 7). Two readings
//! that the accepted text leaves open are taken in the strict direction, and recorded in the pull
//! request of #2569:
//! - uniqueness is counted over every symbol of a side, matched by name or not;
//! - steps 2 and 3 need equal kinds: a function and a predicate with one body do not match.
//!
//! This module computes no fingerprint: it matches the ones it is given, so it is the same for the
//! guarantee diff and for Una Quality. Cost: O((V + R) log (V + R)) time and O(V + R) space for V
//! symbols and R let-run fingerprints in all; no pass compares symbols pairwise.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Serialize, Serializer};

/// A SHA-256 digest: a body fingerprint, or the fingerprint of a run of `let`s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fingerprint(pub [u8; 32]);

impl Fingerprint {
    /// The digest as 64 lowercase hexadecimal digits, as documents write it.
    #[must_use]
    pub fn hex(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::with_capacity(64);
        for byte in self.0 {
            // Writing to a `String` cannot fail.
            let _ = write!(out, "{byte:02x}");
        }
        out
    }

    /// The digest that [`Fingerprint::hex`] writes as `text`, or `None` for any other text.
    #[must_use]
    pub fn from_hex(text: &str) -> Option<Fingerprint> {
        let digit = |byte: u8| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        };
        if text.len() != 64 {
            return None;
        }
        let mut out = [0; 32];
        for (slot, [high, low]) in out.iter_mut().zip(text.as_bytes().as_chunks::<2>().0) {
            *slot = digit(*high)? * 16 + digit(*low)?;
        }
        Some(Fingerprint(out))
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex())
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.hex())
    }
}

/// The kind of a symbol with a body (`spec/32 §1` rule 2: handlers' operations are functions,
/// and a lambda is a unit of its own).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SymbolKind {
    /// A `fun` declaration.
    Function,
    /// An operation of a `handler` declaration.
    HandlerOperation,
    /// A `pred` declaration, `reflect` or `opaque`.
    Predicate,
    /// A lambda, `m.f#k`.
    Lambda,
}

impl SymbolKind {
    /// The name documents write: `function`, `handler_operation`, `predicate` or `lambda`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            SymbolKind::Function => "function",
            SymbolKind::HandlerOperation => "handler_operation",
            SymbolKind::Predicate => "predicate",
            SymbolKind::Lambda => "lambda",
        }
    }

    /// The kind whose name documents write as `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<SymbolKind> {
        [
            SymbolKind::Function,
            SymbolKind::HandlerOperation,
            SymbolKind::Predicate,
            SymbolKind::Lambda,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == name)
    }
}

impl Serialize for SymbolKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// One symbol of one side, as matching reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    /// Its kind.
    pub kind: SymbolKind,
    /// Its qualified name: `m.f`, or `m.f#k` for the `k`-th lambda of `m.f` in source order.
    pub name: String,
    /// The fingerprint of its body (`spec/32 §3` rule 4 step 2).
    pub fingerprint: Fingerprint,
    /// The fingerprints of the contiguous runs of `let`s of its body that step 3 compares, one
    /// for each run: `a * b` and `c * d` have one fingerprint, twice here. Empty for a symbol
    /// nothing can be extracted from.
    pub runs: Vec<Fingerprint>,
}

/// The side of a comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The baseline.
    Baseline,
    /// The current package.
    Current,
}

/// How a symbol was matched (`spec/32 §16`: `match`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchKind {
    /// Equal qualified names (step 1).
    Same,
    /// Equal and unique body fingerprints (step 2).
    Renamed,
    /// A new function whose body is a run of `let`s removed from the baseline symbol at index
    /// `from` (step 3). Heuristic: the guarantee diff never calls a contract `unchanged` on it
    /// (ADR 0128 rule 7).
    ExtractedFrom {
        /// The index, in the baseline, of the function it was extracted from.
        from: usize,
    },
    /// A current symbol with no baseline counterpart (step 4).
    New,
    /// A baseline symbol with no current counterpart (step 4).
    Removed,
}

impl MatchKind {
    /// The name documents write: `same`, `renamed`, `extracted_from`, `new` or `removed`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            MatchKind::Same => "same",
            MatchKind::Renamed => "renamed",
            MatchKind::ExtractedFrom { .. } => "extracted_from",
            MatchKind::New => "new",
            MatchKind::Removed => "removed",
        }
    }

    /// Whether the match is `heuristic` (`spec/32 §2` rule 4); every other match is `exact`.
    #[must_use]
    pub fn is_heuristic(self) -> bool {
        matches!(self, MatchKind::ExtractedFrom { .. })
    }
}

/// One entry of the matching: a pair, or one side alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    /// The index of the baseline symbol: `None` for `new` and `extracted_from`.
    pub baseline: Option<usize>,
    /// The index of the current symbol: `None` for `removed`.
    pub current: Option<usize>,
    /// How they were matched.
    pub kind: MatchKind,
}

/// Why a matching could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityError {
    /// Two symbols of one side have the same qualified name, so a name identifies nothing.
    DuplicateName {
        /// The side.
        side: Side,
        /// The name.
        name: String,
    },
}

impl fmt::Display for IdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IdentityError::DuplicateName { side, name } => {
                let side = match side {
                    Side::Baseline => "baseline",
                    Side::Current => "current package",
                };
                write!(f, "the {side} has two symbols named `{name}`")
            }
        }
    }
}

impl std::error::Error for IdentityError {}

/// How many symbols of one side have a `(kind, fingerprint)`, and the first of them.
#[derive(Clone, Copy)]
struct Occurrence {
    count: usize,
    index: usize,
}

fn by_name(symbols: &[Symbol], side: Side) -> Result<BTreeMap<&str, usize>, IdentityError> {
    let mut names = BTreeMap::new();
    for (index, symbol) in symbols.iter().enumerate() {
        if names.insert(symbol.name.as_str(), index).is_some() {
            return Err(IdentityError::DuplicateName {
                side,
                name: symbol.name.clone(),
            });
        }
    }
    Ok(names)
}

fn occurrences(symbols: &[Symbol]) -> BTreeMap<(SymbolKind, Fingerprint), Occurrence> {
    let mut seen: BTreeMap<(SymbolKind, Fingerprint), Occurrence> = BTreeMap::new();
    for (index, symbol) in symbols.iter().enumerate() {
        seen.entry((symbol.kind, symbol.fingerprint))
            .and_modify(|o| o.count += 1)
            .or_insert(Occurrence { count: 1, index });
    }
    seen
}

/// How many of `runs` have each fingerprint.
fn counts(runs: &[Fingerprint]) -> BTreeMap<Fingerprint, usize> {
    let mut counts = BTreeMap::new();
    for run in runs {
        *counts.entry(*run).or_insert(0) += 1;
    }
    counts
}

/// The index of the one symbol with this kind and fingerprint, if exactly one has them.
fn unique(
    seen: &BTreeMap<(SymbolKind, Fingerprint), Occurrence>,
    kind: SymbolKind,
    fingerprint: Fingerprint,
) -> Option<usize> {
    seen.get(&(kind, fingerprint))
        .filter(|o| o.count == 1)
        .map(|o| o.index)
}

/// Matches the symbols of `current` against those of `baseline` (`spec/32 §3` rule 4).
///
/// Every symbol of each side appears in exactly one entry. Entries with a current symbol come
/// first, ordered by its qualified name, then the `removed` ones, ordered by theirs: the output
/// depends on the symbols, not on the order they are given in.
///
/// # Errors
///
/// [`IdentityError::DuplicateName`] when a side has two symbols with one qualified name.
pub fn match_symbols(baseline: &[Symbol], current: &[Symbol]) -> Result<Vec<Match>, IdentityError> {
    let baseline_names = by_name(baseline, Side::Baseline)?;
    by_name(current, Side::Current)?;

    // For each current symbol, its baseline counterpart and how it was found.
    let mut found: Vec<Option<(Option<usize>, MatchKind)>> = vec![None; current.len()];
    let mut taken: Vec<bool> = vec![false; baseline.len()];

    // Step 1: equal qualified names.
    for (slot, symbol) in found.iter_mut().zip(current) {
        if let Some(&b) = baseline_names.get(symbol.name.as_str()) {
            *slot = Some((Some(b), MatchKind::Same));
            if let Some(t) = taken.get_mut(b) {
                *t = true;
            }
        }
    }

    // Step 2: equal fingerprints, unique on each side over every symbol of the side.
    let baseline_seen = occurrences(baseline);
    let current_seen = occurrences(current);
    for (slot, symbol) in found.iter_mut().zip(current) {
        if slot.is_some() || unique(&current_seen, symbol.kind, symbol.fingerprint).is_none() {
            continue;
        }
        let Some(b) = unique(&baseline_seen, symbol.kind, symbol.fingerprint) else {
            continue;
        };
        if let Some(t) = taken.get_mut(b).filter(|t| !**t) {
            *t = true;
            *slot = Some((Some(b), MatchKind::Renamed));
        }
    }

    // Step 3: the runs of `let`s each matched symbol lost, by fingerprint: those it has fewer
    // of than before, since another run of its body may have the same one. A run lost by two
    // matched symbols is ambiguous and matches nothing.
    let mut lost: BTreeMap<Fingerprint, Occurrence> = BTreeMap::new();
    for (slot, symbol) in found.iter().zip(current) {
        let Some((Some(b), MatchKind::Same | MatchKind::Renamed)) = slot else {
            continue;
        };
        let Some(old) = baseline.get(*b) else {
            continue;
        };
        let kept = counts(&symbol.runs);
        for (run, before) in counts(&old.runs) {
            if before <= kept.get(&run).copied().unwrap_or(0) {
                continue;
            }
            lost.entry(run)
                .and_modify(|o| o.count += 1)
                .or_insert(Occurrence {
                    count: 1,
                    index: *b,
                });
        }
    }
    for (slot, symbol) in found.iter_mut().zip(current) {
        if slot.is_some() || symbol.kind != SymbolKind::Function {
            continue;
        }
        // The new function's fingerprint must be its own: unique on its side, and no baseline
        // function has it (that would be an ambiguous rename, which matches nothing).
        if unique(&current_seen, symbol.kind, symbol.fingerprint).is_none()
            || baseline_seen.contains_key(&(symbol.kind, symbol.fingerprint))
        {
            continue;
        }
        if let Some(source) = lost.get(&symbol.fingerprint).filter(|o| o.count == 1) {
            *slot = Some((None, MatchKind::ExtractedFrom { from: source.index }));
        }
    }

    // Step 4: the rest.
    let mut matches: Vec<Match> = found
        .into_iter()
        .enumerate()
        .map(|(c, slot)| {
            let (b, kind) = slot.unwrap_or((None, MatchKind::New));
            Match {
                baseline: b,
                current: Some(c),
                kind,
            }
        })
        .collect();
    matches.extend(
        taken
            .iter()
            .enumerate()
            .filter(|(_, t)| !**t)
            .map(|(b, _)| Match {
                baseline: Some(b),
                current: None,
                kind: MatchKind::Removed,
            }),
    );
    matches.sort_by(|x, y| {
        let key = |m: &Match| (m.current.is_none(), name_of(m, baseline, current));
        key(x).cmp(&key(y))
    });
    Ok(matches)
}

/// The qualified name an entry is ordered by: its current symbol's, or its baseline symbol's
/// when it is `removed`.
fn name_of<'a>(m: &Match, baseline: &'a [Symbol], current: &'a [Symbol]) -> &'a str {
    match (m.current, m.baseline) {
        (Some(c), _) => current.get(c).map_or("", |s| s.name.as_str()),
        (None, Some(b)) => baseline.get(b).map_or("", |s| s.name.as_str()),
        (None, None) => "",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::{
        Fingerprint, IdentityError, Match, MatchKind, Side, Symbol, SymbolKind, match_symbols,
    };

    fn fp(n: u64) -> Fingerprint {
        let mut bytes = [0u8; 32];
        bytes[..8].copy_from_slice(&n.to_be_bytes());
        Fingerprint(bytes)
    }

    fn fun(name: &str, body: u64) -> Symbol {
        Symbol {
            kind: SymbolKind::Function,
            name: name.to_owned(),
            fingerprint: fp(body),
            runs: Vec::new(),
        }
    }

    fn with_runs(mut symbol: Symbol, runs: &[u64]) -> Symbol {
        symbol.runs = runs.iter().map(|&r| fp(r)).collect();
        symbol
    }

    /// The matching as `(baseline name, current name, match)`, for assertions that do not
    /// depend on indices.
    fn named<'a>(
        baseline: &'a [Symbol],
        current: &'a [Symbol],
        matches: &[Match],
    ) -> Vec<(Option<&'a str>, Option<&'a str>, &'static str)> {
        matches
            .iter()
            .map(|m| {
                let b = match m.kind {
                    MatchKind::ExtractedFrom { from } => Some(baseline[from].name.as_str()),
                    _ => m.baseline.map(|b| baseline[b].name.as_str()),
                };
                (
                    b,
                    m.current.map(|c| current[c].name.as_str()),
                    m.kind.as_str(),
                )
            })
            .collect()
    }

    #[test]
    fn equal_names_match_whatever_the_body() {
        let baseline = [fun("billing.refunds.issue", 1)];
        let current = [fun("billing.refunds.issue", 2)];
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(
            named(&baseline, &current, &matches),
            [(
                Some("billing.refunds.issue"),
                Some("billing.refunds.issue"),
                "same"
            )]
        );
        assert!(!matches[0].kind.is_heuristic());
    }

    #[test]
    fn a_unique_equal_fingerprint_matches_as_renamed() {
        // A function moved to another module keeps its identity (ADR 0128 rule 7).
        let baseline = [fun("billing.refunds.issue", 7), fun("billing.util.log", 8)];
        let current = [fun("billing.payouts.issue", 7), fun("billing.util.log", 8)];
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(
            named(&baseline, &current, &matches),
            [
                (
                    Some("billing.refunds.issue"),
                    Some("billing.payouts.issue"),
                    "renamed"
                ),
                (Some("billing.util.log"), Some("billing.util.log"), "same"),
            ]
        );
    }

    #[test]
    fn a_fingerprint_shared_on_the_baseline_matches_nothing() {
        let baseline = [fun("m.a", 5), fun("m.b", 5)];
        let current = [fun("m.c", 5)];
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(
            named(&baseline, &current, &matches),
            [
                (None, Some("m.c"), "new"),
                (Some("m.a"), None, "removed"),
                (Some("m.b"), None, "removed"),
            ]
        );
    }

    #[test]
    fn a_fingerprint_shared_on_the_current_side_matches_nothing() {
        let baseline = [fun("m.a", 5)];
        let current = [fun("m.b", 5), fun("m.c", 5)];
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(
            named(&baseline, &current, &matches),
            [
                (None, Some("m.b"), "new"),
                (None, Some("m.c"), "new"),
                (Some("m.a"), None, "removed"),
            ]
        );
    }

    #[test]
    fn uniqueness_counts_symbols_matched_by_name() {
        // `m.keep` matches by name, and its body is that of `m.old`: the fingerprint is shared on
        // the baseline, so `m.new` is not a rename of `m.old` (the strict reading).
        let baseline = [fun("m.keep", 5), fun("m.old", 5)];
        let current = [fun("m.keep", 5), fun("m.new", 5)];
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(
            named(&baseline, &current, &matches),
            [
                (Some("m.keep"), Some("m.keep"), "same"),
                (None, Some("m.new"), "new"),
                (Some("m.old"), None, "removed"),
            ]
        );
    }

    #[test]
    fn a_rename_needs_equal_kinds() {
        let baseline = [Symbol {
            kind: SymbolKind::Predicate,
            ..fun("m.is_small", 9)
        }];
        let current = [fun("m.small", 9)];
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(
            named(&baseline, &current, &matches),
            [
                (None, Some("m.small"), "new"),
                (Some("m.is_small"), None, "removed"),
            ]
        );
    }

    #[test]
    fn lambdas_match_by_name_and_by_fingerprint() {
        let lambda = |name: &str, body| Symbol {
            kind: SymbolKind::Lambda,
            ..fun(name, body)
        };
        let baseline = [fun("m.f", 1), lambda("m.f#1", 2), lambda("m.f#2", 3)];
        // `m.f` renamed to `m.g`: its lambdas follow by fingerprint.
        let current = [fun("m.g", 1), lambda("m.g#1", 2), lambda("m.g#2", 3)];
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(
            named(&baseline, &current, &matches),
            [
                (Some("m.f"), Some("m.g"), "renamed"),
                (Some("m.f#1"), Some("m.g#1"), "renamed"),
                (Some("m.f#2"), Some("m.g#2"), "renamed"),
            ]
        );
    }

    #[test]
    fn a_function_made_of_a_removed_run_is_extracted_from_it() {
        let baseline = [with_runs(fun("m.big", 1), &[10, 11, 12])];
        let current = [with_runs(fun("m.big", 2), &[10, 12]), fun("m.helper", 11)];
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(
            named(&baseline, &current, &matches),
            [
                (Some("m.big"), Some("m.big"), "same"),
                (Some("m.big"), Some("m.helper"), "extracted_from"),
            ]
        );
        let extracted = matches.iter().find(|m| m.current == Some(1)).unwrap();
        assert_eq!(extracted.baseline, None);
        assert!(extracted.kind.is_heuristic());
    }

    #[test]
    fn a_run_still_present_is_not_extracted() {
        // The run is still in `m.big`: the new function copies it, it does not extract it.
        let baseline = [with_runs(fun("m.big", 1), &[10, 11])];
        let current = [with_runs(fun("m.big", 2), &[10, 11]), fun("m.copy", 11)];
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(
            named(&baseline, &current, &matches),
            [
                (Some("m.big"), Some("m.big"), "same"),
                (None, Some("m.copy"), "new"),
            ]
        );
    }

    #[test]
    fn a_run_with_an_equal_one_left_behind_is_extracted_only_when_one_went() {
        // `m.big` computed `a * b` and `c * d`, which have one fingerprint.
        let baseline = [with_runs(fun("m.big", 1), &[10, 10, 11])];
        let cases: [(&[u64], MatchKind); 3] = [
            (&[10], MatchKind::ExtractedFrom { from: 0 }),
            (&[10, 10], MatchKind::New),
            (&[10, 10, 10], MatchKind::New),
        ];
        for (left, kind) in cases {
            let current = [with_runs(fun("m.big", 2), left), fun("m.helper", 10)];
            let matches = match_symbols(&baseline, &current).unwrap();
            assert_eq!(matches[1].kind, kind, "{left:?}");
            assert_eq!(matches[1].baseline, None);
        }
    }

    #[test]
    fn a_run_removed_from_two_functions_matches_nothing() {
        let baseline = [
            with_runs(fun("m.a", 1), &[10]),
            with_runs(fun("m.b", 2), &[10]),
        ];
        let current = [fun("m.a", 3), fun("m.b", 4), fun("m.helper", 10)];
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(matches[2].kind, MatchKind::New);
    }

    #[test]
    fn a_new_lambda_is_never_extracted() {
        let baseline = [with_runs(fun("m.big", 1), &[10])];
        let current = [
            fun("m.big", 2),
            Symbol {
                kind: SymbolKind::Lambda,
                ..fun("m.big#1", 10)
            },
        ];
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(matches[1].kind, MatchKind::New);
    }

    #[test]
    fn an_extraction_whose_body_a_baseline_function_has_is_not_matched() {
        // `m.dup` on the baseline has the helper's body: the helper is an ambiguous rename, not
        // an extraction.
        let baseline = [
            with_runs(fun("m.big", 1), &[10]),
            fun("m.dup", 10),
            fun("m.dup2", 10),
        ];
        let current = [fun("m.big", 2), fun("m.helper", 10)];
        let matches = match_symbols(&baseline, &current).unwrap();
        let helper = matches.iter().find(|m| m.current == Some(1)).unwrap();
        assert_eq!(helper.kind, MatchKind::New);
    }

    #[test]
    fn a_duplicate_name_is_an_error() {
        let symbols = [fun("m.f", 1), fun("m.f", 2)];
        assert_eq!(
            match_symbols(&symbols, &[]),
            Err(IdentityError::DuplicateName {
                side: Side::Baseline,
                name: "m.f".to_owned(),
            })
        );
        assert_eq!(
            match_symbols(&[], &symbols),
            Err(IdentityError::DuplicateName {
                side: Side::Current,
                name: "m.f".to_owned(),
            })
        );
    }

    #[test]
    fn the_output_does_not_depend_on_the_input_order() {
        let baseline = vec![
            fun("m.a", 1),
            fun("m.b", 2),
            fun("m.c", 3),
            with_runs(fun("m.d", 4), &[40]),
        ];
        let current = vec![
            fun("m.z", 2),
            fun("m.a", 9),
            fun("m.d", 5),
            fun("m.helper", 40),
            fun("m.e", 6),
        ];
        let forward = match_symbols(&baseline, &current).unwrap();
        let mut baseline_rev = baseline.clone();
        baseline_rev.reverse();
        let mut current_rev = current.clone();
        current_rev.reverse();
        let backward = match_symbols(&baseline_rev, &current_rev).unwrap();
        assert_eq!(
            named(&baseline, &current, &forward),
            named(&baseline_rev, &current_rev, &backward)
        );
        assert_eq!(
            named(&baseline, &current, &forward),
            [
                (Some("m.a"), Some("m.a"), "same"),
                (Some("m.d"), Some("m.d"), "same"),
                (None, Some("m.e"), "new"),
                (Some("m.d"), Some("m.helper"), "extracted_from"),
                (Some("m.b"), Some("m.z"), "renamed"),
                (Some("m.c"), None, "removed"),
            ]
        );
    }

    #[test]
    fn fingerprints_print_as_lowercase_hex() {
        let mut bytes = [0u8; 32];
        bytes[0] = 0xab;
        bytes[31] = 0x0f;
        let hex = Fingerprint(bytes).hex();
        assert_eq!(hex.len(), 64);
        assert!(hex.starts_with("ab00"));
        assert!(hex.ends_with("000f"));
    }

    /// ADR 0128, Complexity: matching is O(V log V). With V = 100 000 a pairwise scan would take
    /// 10^10 comparisons per case, so a quadratic matching does not finish this test.
    #[test]
    fn matching_scales_to_many_symbols() {
        let v: u64 = 100_000;
        // Every symbol renamed.
        let baseline: Vec<Symbol> = (0..v).map(|i| fun(&format!("old.f{i}"), i)).collect();
        let current: Vec<Symbol> = (0..v).map(|i| fun(&format!("new.f{i}"), i)).collect();
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(matches.len(), 100_000);
        assert!(matches.iter().all(|m| m.kind == MatchKind::Renamed));

        // Every symbol shares one fingerprint: nothing matches.
        let baseline: Vec<Symbol> = (0..v).map(|i| fun(&format!("old.f{i}"), 0)).collect();
        let current: Vec<Symbol> = (0..v).map(|i| fun(&format!("new.f{i}"), 0)).collect();
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(matches.len(), 200_000);
        assert!(
            matches
                .iter()
                .all(|m| matches!(m.kind, MatchKind::New | MatchKind::Removed))
        );

        // Every function lost a run that a new function now holds.
        let baseline: Vec<Symbol> = (0..v)
            .map(|i| with_runs(fun(&format!("m.f{i}"), i), &[v + i]))
            .collect();
        let mut current: Vec<Symbol> = (0..v).map(|i| fun(&format!("m.f{i}"), 2 * v + i)).collect();
        current.extend((0..v).map(|i| fun(&format!("m.helper{i}"), v + i)));
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(
            matches
                .iter()
                .filter(|m| matches!(m.kind, MatchKind::ExtractedFrom { .. }))
                .count(),
            100_000
        );
    }
}
