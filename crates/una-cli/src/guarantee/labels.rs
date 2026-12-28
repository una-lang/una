//! The labels that a definition of a snapshot's `context` writes, each with its position
//! (`spec/33 §6` rule 5): in the fields of a kind, in an alias and in the operations of a
//! capability.
//!
//! It reads the forms of `una.core/1` and refuses any other, so a definition that it does not
//! know is never one with no label. Linear in the size of the definition times the length of a
//! position, which the nesting limit of the reader bounds.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use super::document::LabelFact;
use super::step;

/// What a label at a position bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bounds {
    /// What is read there: a higher label opens no flow.
    Read,
    /// What is given there, or both, as in a function type: either direction may open one.
    Given,
    /// What an operation accepts.
    Accepted,
}

/// A label at one position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// `None` for an operation without `accepts`, which takes every label.
    pub(crate) label: Option<LabelFact>,
    pub(crate) bounds: Bounds,
}

impl Place {
    /// Whether the definition says more here than a definition without labels does.
    pub(crate) fn restricts(&self) -> bool {
        match (&self.label, self.bounds) {
            (None, _) => false,
            // The lowest label is the strictest `accepts`.
            (Some(_), Bounds::Accepted) => true,
            (Some(label), Bounds::Read | Bounds::Given) => {
                label.level > 0 || !label.categories.is_empty() || !label.symbols.is_empty()
            }
        }
    }
}

/// The labels of a definition by position, or `None` when it is not of the form `una.core/1`
/// gives an alias, a kind or a capability.
///
/// A position is the field, as `phone`, or as `Card.number` in a kind of several variants;
/// `target` for an alias; and for an operation, `ask(file)` for a parameter, `ask()` for the
/// result and `ask accepts`. Inside a type, `[0]` is an argument of its kind, `.0` an item of a
/// tuple, `(0)` a parameter of a function type, `()` its result, and `uses @c.op` what an
/// operation of its `uses` gives.
pub(crate) fn places(definition: &Value) -> Option<BTreeMap<String, Place>> {
    let mut walk = Walk::default();
    match text(definition, "kind")? {
        "alias" => walk.ty("target".to_owned(), definition.get("target")?, Bounds::Read)?,
        "data" => {
            let record = definition.get("record")?.as_bool()?;
            for variant in items(definition, "variants")? {
                let name = text(variant, "name")?;
                for field in items(variant, "fields")? {
                    let (field, ty) = binder(field)?;
                    let at = if record {
                        field.to_owned()
                    } else {
                        format!("{name}.{field}")
                    };
                    walk.ty(at, ty, Bounds::Read)?;
                }
            }
        }
        "cap" => {
            for op in items(definition, "ops")? {
                let name = text(op, "name")?;
                for param in items(op, "params")? {
                    let (param, ty) = binder(param)?;
                    walk.ty(format!("{name}({param})"), ty, Bounds::Given)?;
                }
                walk.ty(format!("{name}()"), op.get("result")?, Bounds::Read)?;
                let accepts = match op.get("accepts")? {
                    Value::Null => None,
                    accepts => Some(label(accepts)?),
                };
                walk.add(format!("{name} accepts"), accepts, Bounds::Accepted)?;
            }
        }
        _ => return None,
    }
    Some(walk.places)
}

#[derive(Default)]
struct Walk {
    places: BTreeMap<String, Place>,
}

impl Walk {
    /// Adds a label, or gives `None` when the position has one, which would hide it.
    fn add(&mut self, at: String, label: Option<LabelFact>, bounds: Bounds) -> Option<()> {
        step(1);
        let before = self.places.insert(at, Place { label, bounds });
        before.is_none().then_some(())
    }

    /// Adds the labels of the type `ty`.
    fn ty(&mut self, at: String, ty: &Value, bounds: Bounds) -> Option<()> {
        self.add(at.clone(), Some(label(ty.get("label")?)?), bounds)?;
        match text(ty, "kind")? {
            "base" => {
                let base = ty.get("base")?;
                match text(base, "kind")? {
                    "named" => {
                        for (index, arg) in items(base, "args")?.iter().enumerate() {
                            self.ty(format!("{at}[{index}]"), arg, bounds)?;
                        }
                    }
                    "tuple" => {
                        for (index, item) in items(base, "value")?.iter().enumerate() {
                            self.ty(format!("{at}.{index}"), item, bounds)?;
                        }
                    }
                    _ => {}
                }
            }
            "fn" => {
                for (index, param) in items(ty, "params")?.iter().enumerate() {
                    self.ty(format!("{at}({index})"), param, Bounds::Given)?;
                }
                self.ty(format!("{at}()"), ty.get("result")?, Bounds::Given)?;
                for entry in items(ty, "uses")? {
                    self.uses(&at, entry)?;
                }
            }
            _ => return None,
        }
        Some(())
    }

    /// Adds the label that each operation of a function type's `uses` entry gives, `public`
    /// when it writes none.
    fn uses(&mut self, at: &str, entry: &Value) -> Option<()> {
        let binding = text(entry, "cap")?;
        let mut gives: BTreeMap<&str, &Value> = BTreeMap::new();
        if entry.get("gives").is_some() {
            for given in items(entry, "gives")? {
                let before = gives.insert(text(given, "op")?, given.get("label")?);
                if before.is_some() {
                    return None;
                }
            }
        }
        for op in items(entry, "ops")? {
            let op = op.as_str()?;
            let label = match gives.remove(op) {
                Some(written) => label(written)?,
                None => fact(0, Vec::new(), Vec::new()),
            };
            let at = format!("{at} uses @{binding}.{op}");
            self.add(at, Some(label), Bounds::Given)?;
        }
        gives.is_empty().then_some(())
    }
}

fn text<'v>(value: &'v Value, key: &str) -> Option<&'v str> {
    value.get(key)?.as_str()
}

fn items<'v>(value: &'v Value, key: &str) -> Option<&'v Vec<Value>> {
    value.get(key)?.as_array()
}

/// A field or a parameter: its name and its type.
fn binder(value: &Value) -> Option<(&str, &Value)> {
    match value.as_array()?.as_slice() {
        [name, ty] => Some((name.as_str()?, ty)),
        _ => None,
    }
}

/// A label as `una.core/1` writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    level: String,
    categories: Vec<String>,
    symbols: Vec<String>,
}

fn label(value: &Value) -> Option<LabelFact> {
    let written = Written::deserialize(value).ok()?;
    let level = LEVELS.iter().position(|level| *level == written.level)?;
    let level = u8::try_from(level).ok()?;
    Some(fact(level, written.categories, written.symbols))
}

/// The levels in their order (`spec/07 §2`).
const LEVELS: [&str; 5] = ["public", "internal", "confidential", "secret", "restricted"];

/// A label with its text, as the language writes it: `secret[PII]`, `internal + label(T)`.
fn fact(level: u8, categories: Vec<String>, symbols: Vec<String>) -> LabelFact {
    let mut parts = Vec::new();
    if level > 0 || !categories.is_empty() || symbols.is_empty() {
        let name = LEVELS.get(usize::from(level)).copied().unwrap_or("?");
        parts.push(if categories.is_empty() {
            name.to_owned()
        } else {
            format!("{name}[{}]", categories.join(", "))
        });
    }
    parts.extend(symbols.iter().map(|symbol| format!("label({symbol})")));
    LabelFact {
        level,
        categories,
        symbols,
        text: parts.join(" + "),
    }
}
