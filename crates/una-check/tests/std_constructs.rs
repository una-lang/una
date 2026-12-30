//! The standard modules hold no task construct (#1148, ADR 0116 P9, until #1166).
//!
//! The residue label `L_res` counts the `tasks` statements and races of the package's own
//! modules precisely. Those of the standard modules are not recorded in a package's findings, so
//! the checker counts a reachable standard function that holds one as `⊤`, failing closed. This
//! test keeps that rule from ever applying unseen: a standard module that gains a `tasks`
//! statement or a `first of` fails it, and the change then needs #1166, which makes such
//! constructs feed `L_res` precisely.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[test]
fn no_standard_module_holds_a_tasks_statement_or_a_first_of() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/std");
    let mut scanned = 0;
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("una") {
            continue;
        }
        scanned += 1;
        let text = std::fs::read_to_string(&path).unwrap();
        for (number, line) in text.lines().enumerate() {
            // Code only: a comment may name the constructs.
            let code = line.split("--").next().unwrap_or("");
            let words: Vec<&str> = code.split_whitespace().collect();
            let tasks = words.first() == Some(&"tasks");
            let first_of = words.windows(2).any(|pair| pair == ["first", "of"]);
            if tasks || first_of {
                found.push(format!("{}:{}: {line}", path.display(), number + 1));
            }
        }
    }
    assert!(
        scanned >= 5,
        "only {scanned} standard modules found in {}",
        dir.display()
    );
    assert!(
        found.is_empty(),
        "a standard module holds a task construct, which L_res counts only as top until #1166:\n{}",
        found.join("\n")
    );
}

/// The standard modules hold no timing construct that a predicate could reach unseen (#2864,
/// `spec/03 §4`): the check of predicate bodies reads the `within`, `first of`, `for ever
/// within` and `limiter` sites from the package's findings, which do not record those of the
/// standard modules. A standard module that gains a `within` or installs `limiter` fails this
/// test, and the check of predicate bodies then needs those sites too.
#[test]
fn no_standard_module_holds_a_within_or_installs_a_limiter() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/std");
    let mut scanned = 0;
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("una") {
            continue;
        }
        scanned += 1;
        let text = std::fs::read_to_string(&path).unwrap();
        for (number, line) in text.lines().enumerate() {
            // Code only: a comment may name the constructs.
            let code = line.split("--").next().unwrap_or("");
            let words: Vec<&str> = code
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .filter(|word| !word.is_empty())
                .collect();
            let within = words.contains(&"within");
            // `limiter` named anywhere but its own declaration, `handler limiter`, which
            // installs nothing: an installation names it as `with @gate = limiter(...)`.
            let installs = words.contains(&"limiter")
                && !words.windows(2).any(|pair| pair == ["handler", "limiter"]);
            if within || installs {
                found.push(format!("{}:{}: {line}", path.display(), number + 1));
            }
        }
    }
    assert!(
        scanned >= 5,
        "only {scanned} standard modules found in {}",
        dir.display()
    );
    assert!(
        found.is_empty(),
        "a standard module holds a timing construct, which the check of predicate bodies does not see (#2864):\n{}",
        found.join("\n")
    );
}

/// The forms of the parameter types of the generic functions in `text`, the source of a standard
/// module, that hold a type parameter outside a function type, each type parameter written `_`,
/// with the functions that have them.
fn generic_forms(text: &str, forms: &mut BTreeMap<String, BTreeSet<String>>) {
    let code: Vec<&str> = text
        .lines()
        .map(|line| line.split("--").next().unwrap_or(""))
        .collect();
    // A declaration starts at a line that is not indented and does not close a header.
    let mut declarations: Vec<String> = Vec::new();
    for line in code {
        match declarations.last_mut() {
            Some(last) if line.starts_with([' ', ')', '=', ']']) => {
                last.push(' ');
                last.push_str(line.trim());
            }
            _ => declarations.push(line.to_owned()),
        }
    }
    for declaration in &declarations {
        let header = declaration.strip_prefix("pub ").unwrap_or(declaration);
        let Some((name, rest)) = header.split_once('[') else {
            continue;
        };
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let Some((generics, rest)) = rest.split_once("](") else {
            continue;
        };
        let generics: Vec<&str> = generics
            .split(',')
            .map(|one| one.split(':').next().unwrap_or("").trim())
            .collect();
        for param in parameters(rest) {
            let Some((_, ty)) = param.split_once(':') else {
                continue;
            };
            let ty = ty.trim();
            if ty.starts_with("fn(") {
                continue;
            }
            let form = form_of(ty, &generics);
            if form.contains('_') {
                forms.entry(form).or_default().insert(name.to_owned());
            }
        }
    }
}

/// The parameters at the start of `rest`, the text after the `(` of a header.
fn parameters(rest: &str) -> Vec<String> {
    let mut depth = 0;
    let mut params = vec![String::new()];
    for c in rest.chars() {
        match c {
            ')' if depth == 0 => break,
            ',' if depth == 0 => {
                params.push(String::new());
                continue;
            }
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if let Some(last) = params.last_mut() {
            last.push(c);
        }
    }
    params
}

/// `ty` with each name in `generics` written `_`.
fn form_of(ty: &str, generics: &[&str]) -> String {
    let mut form = String::new();
    let mut word = String::new();
    for c in ty.chars().chain([' ']) {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        form.push_str(if generics.contains(&word.as_str()) {
            "_"
        } else {
            &word
        });
        word.clear();
        form.push(c);
    }
    form.trim_end().to_owned()
}

/// Where the type parameters of the standard functions are in the types of their parameters
/// (`spec/07 §7` rule 2): alone, or the argument of a list, a dense value or a kind, or the
/// arguments of the entries of a list. A map and a hash map are parameters of `update` alone. A
/// new form needs its case in the check of the arguments of a call, and is then added here.
#[test]
fn the_type_parameters_of_the_standard_functions_are_in_the_known_forms() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/std");
    let mut forms = BTreeMap::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) == Some("una") {
            generic_forms(&std::fs::read_to_string(&path).unwrap(), &mut forms);
        }
    }
    let known = [
        "Array[_]",
        "HashMap[_, _]",
        "List[Entry[_, _]]",
        "List[_]",
        "Lu[_]",
        "Map[_, _]",
        "Matrix[_]",
        "Option[_]",
        "Result[_, _]",
        "Tensor[_]",
        "_",
    ];
    let found: Vec<&str> = forms.keys().map(String::as_str).collect();
    assert_eq!(found, known, "{forms:?}");
    let update = BTreeSet::from(["update".to_owned()]);
    assert_eq!(forms.get("Map[_, _]"), Some(&update));
    assert_eq!(forms.get("HashMap[_, _]"), Some(&update));
}
