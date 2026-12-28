//! The snapshot header shared by `una.guarantee-snapshot/1` (ADR 0128 rule 2) and
//! `una.quality-snapshot/1` (`spec/32 §17.2`): `schema`, `tool`, `package`, `source_digest`,
//! `date` and `symbols`, each symbol with its kind, qualified name and body fingerprint.
//!
//! Both documents are written through [`Document`], which writes the header's keys itself and
//! asks the document's own keys ([`OwnKeys`]) only at the places `§17.2` gives them: `config`
//! after `package`, `mode` after `source_digest`, a symbol's own keys after its fingerprint, and
//! the rest after `symbols`. So neither document can write the shared keys differently, and the
//! pinned test below fixes their bytes (ADR 0128 rule 29).
//!
//! The forms the accepted text leaves open are fixed here and recorded in the pull request of
//! #2569: `tool` is `{ version, solver }`, with `solver` the SHA-256 of the solver library linked
//! into `una` (ADR 0124 rule 20) or `null`; a symbol is `{ kind, name, fingerprint }`; symbols
//! are sorted by qualified name; digests are lowercase hex; the JSON is compact.

use std::fmt;

use serde::ser::{SerializeMap, SerializeSeq, Serializer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::identity::{Fingerprint, SymbolKind};

/// The document a header heads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schema {
    /// `una.guarantee-snapshot/1`, the baseline of `una diff` (ADR 0128 rule 2).
    Guarantee,
    /// `una.quality-snapshot/1`, the baseline of `una quality` (`spec/32 §17.2`).
    Quality,
}

impl Schema {
    /// The value of the document's `schema` key.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Schema::Guarantee => "una.guarantee-snapshot/1",
            Schema::Quality => "una.quality-snapshot/1",
        }
    }
}

/// The tool that wrote the snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// The version of `una`.
    pub version: String,
    /// The SHA-256 of the solver library linked into `una`, in hex (ADR 0124 rule 20); `None`
    /// in a build without the solver.
    pub solver: Option<String>,
}

/// The package the snapshot is of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageId {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its edition.
    pub edition: String,
}

/// One symbol of the header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolEntry {
    /// Its kind.
    pub kind: SymbolKind,
    /// Its qualified name (`spec/32 §3` rule 4).
    pub name: String,
    /// The fingerprint of its body.
    pub fingerprint: Fingerprint,
}

/// Why a header could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeaderError {
    /// The date is not a day written `YYYY-MM-DD`.
    Date(String),
    /// The source digest is not 64 lowercase hexadecimal digits.
    SourceDigest(String),
    /// Two symbols have one qualified name.
    DuplicateSymbol(String),
    /// Two source files have one path.
    DuplicatePath(String),
    /// A source path is empty or holds a control character, so its line in the digested list
    /// would be ambiguous.
    Path(String),
}

impl fmt::Display for HeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HeaderError::Date(date) => {
                write!(f, "the date `{date}` is not a day written YYYY-MM-DD")
            }
            HeaderError::SourceDigest(digest) => {
                write!(f, "the source digest `{digest}` is not a SHA-256 in hex")
            }
            HeaderError::DuplicateSymbol(name) => {
                write!(f, "two symbols are named `{name}`")
            }
            HeaderError::DuplicatePath(path) => write!(f, "two source files are at `{path}`"),
            HeaderError::Path(path) => write!(f, "the source path {path:?} cannot be digested"),
        }
    }
}

impl std::error::Error for HeaderError {}

/// The shared header of a snapshot. Its symbols are sorted by qualified name, and no two have
/// one name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    tool: Tool,
    package: PackageId,
    source_digest: String,
    date: String,
    symbols: Vec<SymbolEntry>,
}

/// Whether `date` is a day of the Gregorian calendar written `YYYY-MM-DD`: `2026-02-30` is not.
pub(crate) fn is_date(date: &str) -> bool {
    let bytes = date.as_bytes();
    let shape = bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        });
    if !shape {
        return false;
    }
    let number = |range: std::ops::Range<usize>| -> u32 {
        date.get(range).and_then(|n| n.parse().ok()).unwrap_or(0)
    };
    let (year, month, day) = (number(0..4), number(5..7), number(8..10));
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    (1..=days).contains(&day)
}

fn is_sha256_hex(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Header {
    /// A header. `date` is the run's date (`--date`, or the day the run starts); `source_digest`
    /// comes from [`source_digest`].
    ///
    /// # Errors
    ///
    /// A malformed date or source digest, or two symbols with one qualified name.
    pub fn new(
        tool: Tool,
        package: PackageId,
        source_digest: String,
        date: String,
        mut symbols: Vec<SymbolEntry>,
    ) -> Result<Header, HeaderError> {
        if !is_date(&date) {
            return Err(HeaderError::Date(date));
        }
        if !is_sha256_hex(&source_digest) {
            return Err(HeaderError::SourceDigest(source_digest));
        }
        symbols.sort_by(|a, b| a.name.cmp(&b.name));
        for pair in symbols.windows(2) {
            if let [a, b] = pair
                && a.name == b.name
            {
                return Err(HeaderError::DuplicateSymbol(a.name.clone()));
            }
        }
        Ok(Header {
            tool,
            package,
            source_digest,
            date,
            symbols,
        })
    }

    /// The tool.
    #[must_use]
    pub fn tool(&self) -> &Tool {
        &self.tool
    }

    /// The package.
    #[must_use]
    pub fn package(&self) -> &PackageId {
        &self.package
    }

    /// The source digest.
    #[must_use]
    pub fn source_digest(&self) -> &str {
        &self.source_digest
    }

    /// The date.
    #[must_use]
    pub fn date(&self) -> &str {
        &self.date
    }

    /// The symbols, sorted by qualified name.
    #[must_use]
    pub fn symbols(&self) -> &[SymbolEntry] {
        &self.symbols
    }

    /// The header alone as a compact JSON document of `schema`: the bytes every snapshot of that
    /// schema starts its shared keys with.
    ///
    /// # Errors
    ///
    /// An error of the JSON writer.
    pub fn to_json(&self, schema: Schema) -> serde_json::Result<String> {
        serde_json::to_string(&Document {
            schema,
            header: self,
            own: &NoOwnKeys,
        })
    }
}

/// The keys a document adds to the header, each written at its place. Every method writes
/// nothing by default.
pub trait OwnKeys {
    /// The keys after `package`: `config` in `una.quality-snapshot/1`.
    ///
    /// # Errors
    ///
    /// An error of the serializer.
    fn after_package<M: SerializeMap>(&self, _map: &mut M) -> Result<(), M::Error> {
        Ok(())
    }

    /// The keys after `source_digest`: `mode` in `una.quality-snapshot/1`.
    ///
    /// # Errors
    ///
    /// An error of the serializer.
    fn after_source_digest<M: SerializeMap>(&self, _map: &mut M) -> Result<(), M::Error> {
        Ok(())
    }

    /// A symbol's own keys, after its `fingerprint`: its observations in
    /// `una.quality-snapshot/1`.
    ///
    /// # Errors
    ///
    /// An error of the serializer.
    fn symbol_keys<M: SerializeMap>(
        &self,
        _symbol: &SymbolEntry,
        _map: &mut M,
    ) -> Result<(), M::Error> {
        Ok(())
    }

    /// The keys after `symbols`: what `una.guarantee-snapshot/1` adds (ADR 0128 rule 2).
    ///
    /// # Errors
    ///
    /// An error of the serializer.
    fn after_symbols<M: SerializeMap>(&self, _map: &mut M) -> Result<(), M::Error> {
        Ok(())
    }
}

/// No keys of a document's own: the header alone.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoOwnKeys;

impl OwnKeys for NoOwnKeys {}

/// A snapshot document: the header's keys, with the document's own keys at their places.
pub struct Document<'a, O: OwnKeys> {
    /// The document's schema.
    pub schema: Schema,
    /// The shared header.
    pub header: &'a Header,
    /// The document's own keys.
    pub own: &'a O,
}

impl<O: OwnKeys> Serialize for Document<'_, O> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let header = self.header;
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("schema", self.schema.as_str())?;
        map.serialize_entry("tool", &header.tool)?;
        map.serialize_entry("package", &header.package)?;
        self.own.after_package(&mut map)?;
        map.serialize_entry("source_digest", &header.source_digest)?;
        self.own.after_source_digest(&mut map)?;
        map.serialize_entry("date", &header.date)?;
        map.serialize_entry(
            "symbols",
            &Symbols {
                symbols: &header.symbols,
                own: self.own,
            },
        )?;
        self.own.after_symbols(&mut map)?;
        map.end()
    }
}

struct Symbols<'a, O: OwnKeys> {
    symbols: &'a [SymbolEntry],
    own: &'a O,
}

impl<O: OwnKeys> Serialize for Symbols<'_, O> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.symbols.len()))?;
        for symbol in self.symbols {
            seq.serialize_element(&OneSymbol {
                symbol,
                own: self.own,
            })?;
        }
        seq.end()
    }
}

struct OneSymbol<'a, O: OwnKeys> {
    symbol: &'a SymbolEntry,
    own: &'a O,
}

impl<O: OwnKeys> Serialize for OneSymbol<'_, O> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("kind", &self.symbol.kind)?;
        map.serialize_entry("name", &self.symbol.name)?;
        map.serialize_entry("fingerprint", &self.symbol.fingerprint)?;
        self.own.symbol_keys(self.symbol, &mut map)?;
        map.end()
    }
}

/// The `source_digest` of a package (`spec/32 §17.2`): the SHA-256, in hex, of the lines
/// `<SHA-256 of the file in hex>  <path>\n`, sorted by path, with each path relative to the
/// package root and written with `/`. This is the output of `sha256sum` over the sorted files,
/// so a reader can recompute it with standard tools. O(M log M) for M files, plus the bytes
/// hashed.
///
/// # Errors
///
/// An empty path, a path with a control character, or two files with one path: each would make
/// the digested list ambiguous, so none is digested.
pub fn source_digest(files: &[(String, [u8; 32])]) -> Result<String, HeaderError> {
    let mut sorted: Vec<&(String, [u8; 32])> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (path, _) in &sorted {
        if path.is_empty() || path.chars().any(char::is_control) {
            return Err(HeaderError::Path(path.clone()));
        }
    }
    for pair in sorted.windows(2) {
        if let [a, b] = pair
            && a.0 == b.0
        {
            return Err(HeaderError::DuplicatePath(a.0.clone()));
        }
    }
    let mut hasher = Sha256::new();
    for (path, digest) in &sorted {
        hasher.update(Fingerprint(*digest).hex().as_bytes());
        hasher.update(b"  ");
        hasher.update(path.as_bytes());
        hasher.update(b"\n");
    }
    Ok(Fingerprint(hasher.finalize().into()).hex())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use serde::ser::SerializeMap;
    use sha2::{Digest, Sha256};

    use super::{
        Document, Header, HeaderError, OwnKeys, PackageId, Schema, SymbolEntry, Tool, source_digest,
    };
    use crate::snapshot::identity::{Fingerprint, SymbolKind};

    fn entry(kind: SymbolKind, name: &str, byte: u8) -> SymbolEntry {
        SymbolEntry {
            kind,
            name: name.to_owned(),
            fingerprint: Fingerprint([byte; 32]),
        }
    }

    fn files() -> Vec<(String, [u8; 32])> {
        vec![
            ("src/b.una".to_owned(), Sha256::digest(b"b\n").into()),
            ("src/a.una".to_owned(), Sha256::digest(b"a\n").into()),
        ]
    }

    /// The digest of `files()`, computed outside Rust: `shasum -a 256 src/a.una src/b.una >
    /// list.txt; shasum -a 256 list.txt`, with `src/a.una` holding `a\n` and `src/b.una`
    /// holding `b\n`.
    const FILES_DIGEST: &str = "a3adab8b5cfd501b0baf3689b327891343f7f7d70f3f2c4db61643e3bcf8758d";

    fn header() -> Header {
        Header::new(
            Tool {
                version: "0.6.2".to_owned(),
                solver: None,
            },
            PackageId {
                name: "billing".to_owned(),
                version: "1.0.0".to_owned(),
                edition: "0.5".to_owned(),
            },
            source_digest(&files()).unwrap(),
            "2026-12-09".to_owned(),
            vec![
                entry(SymbolKind::Lambda, "billing.refunds.issue#1", 0x22),
                entry(SymbolKind::Function, "billing.refunds.issue", 0x11),
                entry(
                    SymbolKind::HandlerOperation,
                    "billing.ledger.memory.credit",
                    0x33,
                ),
                entry(SymbolKind::Predicate, "billing.refunds.is_support", 0x44),
            ],
        )
        .unwrap()
    }

    #[test]
    fn the_source_digest_is_sha256sum_over_the_sorted_files() {
        assert_eq!(source_digest(&files()).unwrap(), FILES_DIGEST);
        let mut reversed = files();
        reversed.reverse();
        assert_eq!(source_digest(&reversed).unwrap(), FILES_DIGEST);
    }

    #[test]
    fn an_ambiguous_source_list_is_refused() {
        let digest: [u8; 32] = Sha256::digest(b"a\n").into();
        assert_eq!(
            source_digest(&[("src/a\n.una".to_owned(), digest)]),
            Err(HeaderError::Path("src/a\n.una".to_owned()))
        );
        assert_eq!(
            source_digest(&[(String::new(), digest)]),
            Err(HeaderError::Path(String::new()))
        );
        assert_eq!(
            source_digest(&[
                ("src/a.una".to_owned(), digest),
                ("src/a.una".to_owned(), digest)
            ]),
            Err(HeaderError::DuplicatePath("src/a.una".to_owned()))
        );
    }

    fn hex(byte: &str) -> String {
        byte.repeat(32)
    }

    /// ADR 0128 rule 29: the shared header, pinned. A change of these bytes is a change of both
    /// snapshot formats, `una.guarantee-snapshot/1` and `una.quality-snapshot/1`, and needs a
    /// new schema version.
    #[test]
    fn the_shared_header_is_pinned() {
        let (h11, h22, h33, h44) = (hex("11"), hex("22"), hex("33"), hex("44"));
        let symbols = [
            format!(
                r#"{{"kind":"handler_operation","name":"billing.ledger.memory.credit","fingerprint":"{h33}"}}"#
            ),
            format!(
                r#"{{"kind":"predicate","name":"billing.refunds.is_support","fingerprint":"{h44}"}}"#
            ),
            format!(r#"{{"kind":"function","name":"billing.refunds.issue","fingerprint":"{h11}"}}"#),
            format!(r#"{{"kind":"lambda","name":"billing.refunds.issue#1","fingerprint":"{h22}"}}"#),
        ]
        .join(",");
        let body = [
            r#""tool":{"version":"0.6.2","solver":null}"#.to_owned(),
            r#""package":{"name":"billing","version":"1.0.0","edition":"0.5"}"#.to_owned(),
            format!(r#""source_digest":"{FILES_DIGEST}""#),
            r#""date":"2026-12-09""#.to_owned(),
            format!(r#""symbols":[{symbols}]}}"#),
        ]
        .join(",");
        assert_eq!(
            header().to_json(Schema::Guarantee).unwrap(),
            format!(r#"{{"schema":"una.guarantee-snapshot/1",{body}"#)
        );
        assert_eq!(
            header().to_json(Schema::Quality).unwrap(),
            format!(r#"{{"schema":"una.quality-snapshot/1",{body}"#)
        );
    }

    #[test]
    fn a_linked_solver_is_named_by_its_digest() {
        let mut tool = header().tool().clone();
        tool.solver = Some(hex("ab"));
        let header = Header::new(
            tool,
            header().package().clone(),
            FILES_DIGEST.to_owned(),
            "2026-12-09".to_owned(),
            Vec::new(),
        )
        .unwrap();
        let json = header.to_json(Schema::Guarantee).unwrap();
        assert!(json.contains(&format!(
            r#""tool":{{"version":"0.6.2","solver":"{}"}}"#,
            hex("ab")
        )));
        assert!(json.ends_with(r#""symbols":[]}"#));
    }

    /// The own keys of a document go where `spec/32 §17.2` puts them, and the header's keys keep
    /// their order and bytes around them.
    #[test]
    fn own_keys_are_written_at_their_places() {
        struct Quality;
        impl OwnKeys for Quality {
            fn after_package<M: SerializeMap>(&self, map: &mut M) -> Result<(), M::Error> {
                map.serialize_entry("config", "c")
            }
            fn after_source_digest<M: SerializeMap>(&self, map: &mut M) -> Result<(), M::Error> {
                map.serialize_entry("mode", "fast")
            }
            fn symbol_keys<M: SerializeMap>(
                &self,
                symbol: &SymbolEntry,
                map: &mut M,
            ) -> Result<(), M::Error> {
                map.serialize_entry("observations", &symbol.name.len())
            }
        }
        let header = Header::new(
            header().tool().clone(),
            header().package().clone(),
            FILES_DIGEST.to_owned(),
            "2026-12-09".to_owned(),
            vec![entry(SymbolKind::Function, "m.f", 0x11)],
        )
        .unwrap();
        let json = serde_json::to_string(&Document {
            schema: Schema::Quality,
            header: &header,
            own: &Quality,
        })
        .unwrap();
        let keys: Vec<usize> = [
            r#""schema""#,
            r#""tool""#,
            r#""package""#,
            r#""config""#,
            r#""source_digest""#,
            r#""mode""#,
            r#""date""#,
            r#""symbols""#,
        ]
        .iter()
        .map(|key| json.find(key).unwrap())
        .collect();
        assert!(keys.windows(2).all(|w| w[0] < w[1]), "{json}");
        assert!(json.ends_with(&format!(
            r#""symbols":[{{"kind":"function","name":"m.f","fingerprint":"{}","observations":3}}]}}"#,
            hex("11")
        )));
    }

    #[test]
    fn two_writes_give_the_same_bytes() {
        let first = header().to_json(Schema::Guarantee).unwrap();
        let mut symbols = header().symbols().to_vec();
        symbols.reverse();
        let again = Header::new(
            header().tool().clone(),
            header().package().clone(),
            header().source_digest().to_owned(),
            header().date().to_owned(),
            symbols,
        )
        .unwrap()
        .to_json(Schema::Guarantee)
        .unwrap();
        assert_eq!(first, again);
    }

    #[test]
    fn a_date_is_a_day_of_the_calendar() {
        for date in ["2026-12-24", "2024-02-29", "2000-02-29", "2026-04-30"] {
            assert!(super::is_date(date), "{date}");
        }
        for date in [
            "2026-02-29",
            "1900-02-29",
            "2026-04-31",
            "2026-13-01",
            "2026-00-10",
            "2026-01-00",
            "2026-1-09",
            "2026-01-091",
            "2026/01/09",
            "",
        ] {
            assert!(!super::is_date(date), "{date}");
        }
    }

    #[test]
    fn a_malformed_header_is_refused() {
        let make = |digest: &str, date: &str, symbols| {
            Header::new(
                header().tool().clone(),
                header().package().clone(),
                digest.to_owned(),
                date.to_owned(),
                symbols,
            )
        };
        assert_eq!(
            make(FILES_DIGEST, "2026-1-09", Vec::new()),
            Err(HeaderError::Date("2026-1-09".to_owned()))
        );
        assert_eq!(
            make(&FILES_DIGEST.to_uppercase(), "2026-12-09", Vec::new()),
            Err(HeaderError::SourceDigest(FILES_DIGEST.to_uppercase()))
        );
        assert_eq!(
            make(
                FILES_DIGEST,
                "2026-12-09",
                vec![
                    entry(SymbolKind::Function, "m.f", 1),
                    entry(SymbolKind::Lambda, "m.f", 2)
                ]
            ),
            Err(HeaderError::DuplicateSymbol("m.f".to_owned()))
        );
    }
}
