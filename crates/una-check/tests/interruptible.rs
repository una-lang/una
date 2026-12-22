//! The interruptible operations (ADR 0116 rule 12, amendment of 2026-12-09, #2866; `spec/26 §7`
//! rule 3): the closed list that the checker's IF8 reads, tied to the waits that the two engines
//! cut at a deadline, and the messages of the U4001 it gives.
//!
//! The tie (Owner decision 72, Q6): every read of the covering deadline in `una-rt` (a call of
//! `deadline::left`) and in `una-interp` (the `for ever within` deadline's `left`, its `at`, and
//! the `within`s in progress) lies in a function that implements an operation of the list, and
//! every entry of the list is cut by both engines. An engine that starts to cut another wait
//! fails here until the list, and so the checker, counts it.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use una_check::{
    INTERRUPTIBLE, InterruptibleHome, ModuleInput, PackageInput, check_names, check_types,
};
use una_diag::Diagnostic;
use una_project::{Edition, Manifest, parse_manifest};
use una_syntax::ast::Level;
use una_syntax::{Interner, KeywordSet, SourceDb, lex_in, parse};

// ----- the table -----

/// One entry of the interruptible list, as the test compares it.
type Entry<'a> = (
    InterruptibleHome,
    &'a str,
    Option<&'a str>,
    &'a str,
    Level,
    bool,
);

#[test]
fn the_list_is_the_amendments() {
    let entries: Vec<Entry<'_>> = INTERRUPTIBLE
        .iter()
        .map(|e| {
            (
                e.home,
                e.capability,
                e.operation,
                e.failure,
                e.level,
                e.race,
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            (
                InterruptibleHome::Host,
                "Http",
                None,
                "HttpError.TimedOut",
                Level::Internal,
                false
            ),
            (
                InterruptibleHome::Limit,
                "Limit",
                Some("acquire"),
                "Limited.RateLimited",
                Level::Internal,
                true
            ),
            (
                InterruptibleHome::Host,
                "HttpServer",
                Some("next"),
                "ServeError.TimedOut",
                Level::Public,
                false
            ),
        ]
    );
}

// ----- the engines' deadline reads -----

/// The source files of `crate_dir`'s `src`, recursively, in a stable order.
fn sources(crate_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut pending = vec![crate_dir.join("src")];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// The name of the function whose `fn` line comes last before line `at` of `lines`.
fn enclosing(lines: &[&str], at: usize) -> String {
    lines[..at]
        .iter()
        .rev()
        .find_map(|line| {
            let line = line.trim_start();
            let rest = line
                .strip_prefix("pub(crate) fn ")
                .or_else(|| line.strip_prefix("pub fn "))
                .or_else(|| line.strip_prefix("fn "))?;
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            Some(name)
        })
        .unwrap_or_default()
}

/// Every `(file name, function)` of `crate_dir` with a line, outside a comment, that holds one
/// of `patterns`; `skip` names files left out (the module that defines the deadline itself).
fn reads(crate_dir: &Path, patterns: &[&str], skip: &[&str]) -> BTreeSet<(String, String)> {
    let mut found = BTreeSet::new();
    for path in sources(crate_dir) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if skip.contains(&name.as_str()) {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if patterns.iter().any(|p| code.contains(p)) {
                found.insert((name.clone(), enclosing(&lines, at)));
            }
        }
    }
    found
}

/// The workspace's `crates` directory.
fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// Whether `(capability, operation)` is an entry of the list.
fn listed(capability: &str, operation: &str) -> bool {
    INTERRUPTIBLE
        .iter()
        .any(|e| e.capability == capability && e.operation.is_none_or(|o| o == operation))
}

#[test]
fn every_deadline_read_of_the_engines_is_a_listed_operation() {
    // Each function that reads the covering deadline, and the operation it implements.
    let native: [(&str, &str, &str, &str); 3] = [
        ("host.rs", "http", "Http", "get"),
        ("host.rs", "limit_acquire", "Limit", "acquire"),
        ("serve.rs", "next", "HttpServer", "next"),
    ];
    let interpreted: [(&str, &str, &str, &str); 4] = [
        ("machine.rs", "http", "Http", "get"),
        ("machine.rs", "acquire", "Limit", "acquire"),
        ("serve.rs", "server_next", "HttpServer", "next"),
        // The time left before the `within`s in progress, which only the functions above call.
        ("machine.rs", "within_left", "", ""),
    ];
    let found_native = reads(
        &crates().join("una-rt"),
        &["deadline::left("],
        &["deadline.rs"],
    );
    let found_interpreted = reads(
        &crates().join("una-interp"),
        &[
            ".left(&self.run.clock)",
            "within_left()",
            "deadline.at)",
            "withins.iter()",
        ],
        &[],
    );
    let expected = |table: &[(&str, &str, &str, &str)]| -> BTreeSet<(String, String)> {
        table
            .iter()
            .map(|(file, function, _, _)| ((*file).to_owned(), (*function).to_owned()))
            .collect()
    };
    assert_eq!(
        found_native,
        expected(&native),
        "a function of `una-rt` reads the covering deadline: add its wait to the list of \
         ADR 0116 rule 12 (an amendment) and to `INTERRUPTIBLE`, or stop the read"
    );
    assert_eq!(
        found_interpreted,
        expected(&interpreted),
        "a function of `una-interp` reads the covering deadline: add its wait to the list of \
         ADR 0116 rule 12 (an amendment) and to `INTERRUPTIBLE`, or stop the read"
    );
    // Every function that cuts a wait implements a listed operation, and every listed
    // operation is cut by both engines.
    for (_, _, capability, operation) in native.iter().chain(&interpreted) {
        if !capability.is_empty() {
            assert!(listed(capability, operation), "{capability}.{operation}");
        }
    }
    for entry in &INTERRUPTIBLE {
        for table in [&native[..], &interpreted[..]] {
            assert!(
                table.iter().any(|(_, _, c, _)| *c == entry.capability),
                "no engine function cuts {}",
                entry.capability
            );
        }
    }
}

// ----- the checker's messages -----

/// The type check's diagnostics for `una.toml` with `edition` and one module `src/m.una`.
fn check(edition: &str, text: &str) -> Vec<Diagnostic> {
    let manifest =
        format!("[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"{edition}\"\n");
    let files = [("una.toml", manifest.as_str()), ("src/m.una", text)];
    let mut db = SourceDb::new();
    let mut interner = Interner::new();
    let mut manifest = None;
    let mut settings = Manifest::default();
    let mut modules = Vec::new();
    for (name, text) in files {
        let id = db.add(name, text.as_bytes());
        if name == "una.toml" {
            manifest = Some(id);
            settings = parse_manifest(text).0;
            continue;
        }
        let keywords = match settings.edition {
            Edition::V0_1 => KeywordSet::V0_1,
            Edition::V0_2 => KeywordSet::V0_2,
            Edition::V0_3 => KeywordSet::V0_3,
            Edition::V0_4 => KeywordSet::V0_4,
            Edition::V0_5 | Edition::V0_6 => KeywordSet::V0_5,
        };
        let lexed = lex_in(db.file(id), id, &mut interner, keywords);
        let parsed = parse(&lexed, id, &interner);
        let broken = !lexed.errors.is_empty() || !parsed.errors.is_empty();
        assert!(!broken, "{name} has syntax errors: {:?}", parsed.errors);
        modules.push((id, parsed.file, broken));
    }
    let input = PackageInput {
        sources: &db,
        interner: &interner,
        single: false,
        modules: modules
            .iter()
            .map(|(id, tree, broken)| ModuleInput {
                id: *id,
                tree,
                broken: *broken,
            })
            .collect(),
        manifest,
        settings: &settings,
        run: None,
        earlier_errors: false,
        locks: &[],
    };
    let mut all = check_names(&input);
    all.extend(check_types(&input).diagnostics);
    all
}

/// The messages of the U4001s of `diagnostics` that name `construct`.
fn deadline_errors(diagnostics: &[Diagnostic], construct: &str) -> Vec<String> {
    diagnostics
        .iter()
        .filter(|d| d.code.as_str() == "U4001" && d.message.contains(construct))
        .map(|d| d.message.clone())
        .collect()
}

const CRUNCH: &str = "crunch(key: secret Int) -> secret Int\n=\n  let edit acc: secret Int = 0\n  for i in 0..<key\n    acc = acc + 1\n  acc\n";

#[test]
fn a_cut_acquire_names_its_own_failure_and_the_declared_bound() {
    let text = format!(
        "module m\n\nimport std.limit (Limit, limiter)\nimport std.time (millisecond)\n\n{CRUNCH}\ntaken() -> internal Bool\n  uses @gate: Limit[acquire]\n=\n  let outcome = attempt @gate.acquire()\n  when outcome\n    is Ok(v) -> true\n    is Err(e) -> false\n\npub main() -> Unit\n  diverges\n=\n  for ever within 100 * millisecond\n    let key: secret Int = 1000\n    let spent = crunch(key)\n    let took = taken() with @gate = limiter(at_most: 1, per: 50 * millisecond, waiting: 4)\n    stop\n  unit\n"
    );
    let diagnostics = check("0.4", &text);
    let errors = deadline_errors(&diagnostics, "`for ever within`");
    assert_eq!(errors.len(), 1, "{diagnostics:?}");
    assert!(
        errors[0].contains("`Limit.acquire` fail with `RateLimited`"),
        "{errors:?}"
    );
    assert!(
        errors[0].contains("the `internal` that the failure"),
        "{errors:?}"
    );
    assert!(!errors[0].contains("TimedOut"), "{errors:?}");
}

#[test]
fn a_next_under_a_within_is_bounded_by_its_public_failure() {
    let text = "module m\n\nimport std.host (HttpServer)\nimport std.time (millisecond)\n\npub main() -> Unit\n  uses @server: HttpServer[next, reply, close]\n=\n  let got = attempt @server.next() within 100 * millisecond\n  @server.close()\n";
    let diagnostics = check("0.4", text);
    let errors = deadline_errors(&diagnostics, "`within`");
    assert_eq!(errors.len(), 1, "{diagnostics:?}");
    assert!(
        errors[0].contains("`HttpServer.next` fail with `TimedOut`"),
        "{errors:?}"
    );
    assert!(
        errors[0].contains("the `public` that the failure"),
        "{errors:?}"
    );
}

#[test]
fn a_package_capability_named_limit_is_not_on_the_list() {
    let text = format!(
        "module m\n\nimport std.time (millisecond)\n\ncapability Limit\n  op acquire() -> Unit\n\nhandler free() for Limit\n  op acquire() = unit\n\n{CRUNCH}\npoll(key: secret Int) -> Unit\n  uses @gate: Limit[acquire]\n  diverges\n=\n  for ever within 100 * millisecond\n    let spent = crunch(key)\n    @gate.acquire()\n    stop\n  unit\n\npub main() -> Unit\n  diverges\n=\n  let key: secret Int = 1000\n  poll(key) with @gate = free()\n"
    );
    let diagnostics = check("0.4", &text);
    assert!(
        deadline_errors(&diagnostics, "`for ever within`").is_empty(),
        "{diagnostics:?}"
    );
}

/// Owner decision 73 (#2866): a losing branch of `first of` cancels a waiting `acquire`. A
/// branch that installs its own `limiter` holds no effect in its effect set, so the race's timing
/// floor does not see the wait; the check of decision 72 applies at the race instead.
#[test]
fn a_race_that_can_cancel_acquire_is_bounded_by_its_failure_label() {
    let program = |label: &str| {
        format!(
            "module m\n\nimport std.limit (Limit, limiter)\nimport std.time (millisecond)\n\ncrunch(key: {label} Int) -> {label} Int\n=\n  let edit acc: {label} Int = 0\n  for i in 0..<key\n    acc = acc + 1\n  acc\n\ntaken() -> internal Bool\n  uses @gate: Limit[acquire]\n=\n  let first = attempt @gate.acquire()\n  let second = attempt @gate.acquire()\n  when second\n    is Ok(v) -> true\n    is Err(e) -> false\n\npaced() -> internal Bool\n=\n  let took = taken() with @gate = limiter(at_most: 1, per: 50 * millisecond, waiting: 4)\n  took\n\ncrunched(key: {label} Int) -> {label} Bool = crunch(key) > 0\n\npub race(key: {label} Int) -> {label} Bool\n=\n  first of\n    paced()\n    crunched(key)\n"
        )
    };
    let refused = check("0.4", &program("secret"));
    let errors = deadline_errors(&refused, "`first of`");
    assert_eq!(errors.len(), 1, "{refused:?}");
    assert!(
        errors[0].contains("can cancel `Limit.acquire` while it waits"),
        "{errors:?}"
    );
    let accepted = check("0.4", &program("internal"));
    assert!(
        deadline_errors(&accepted, "`first of`").is_empty(),
        "{accepted:?}"
    );
}

/// Review 1 of #2866, H1: the timing summaries (`types/timing.rs`, `Summaries`) carry the listed
/// operations each function reaches, not only those of `Http`, so a `within` whose expression
/// reaches `acquire` two calls down, through a `limiter` installed there, reports it. Before the
/// fix the summaries dropped every operation but those of `Http`, and IF8 never saw `acquire`.
/// The `internal` twin is accepted: the bound is the `internal` that `Limited` declares.
#[test]
fn a_within_whose_callee_performs_acquire_reports_it() {
    let program = |label: &str| {
        format!(
            "module m\n\nimport std.limit (Limit, limiter)\nimport std.time (millisecond)\n\ncrunch(key: {label} Int) -> {label} Int\n=\n  let edit acc: {label} Int = 0\n  for i in 0..<key\n    acc = acc + 1\n  acc\n\ntaken() -> internal Bool\n  uses @gate: Limit[acquire]\n=\n  let outcome = attempt @gate.acquire()\n  when outcome\n    is Ok(v) -> true\n    is Err(e) -> false\n\npaced() -> internal Bool\n=\n  let took = taken() with @gate = limiter(at_most: 1, per: 50 * millisecond, waiting: 4)\n  took\n\nouter(key: {label} Int) -> {label} Int\n=\n  let spent = crunch(key)\n  let took = paced()\n  spent\n\npub main() -> Unit\n=\n  let key: {label} Int = 1000\n  let got = outer(key) within 100 * millisecond\n    if error use 0\n  unit\n"
        )
    };
    let refused = check("0.4", &program("secret"));
    let errors = deadline_errors(&refused, "`within`");
    assert_eq!(errors.len(), 1, "{refused:?}");
    assert!(
        errors[0].contains("`Limit.acquire` fail with `RateLimited`"),
        "{errors:?}"
    );
    assert!(
        errors[0].contains("the `internal` that the failure"),
        "{errors:?}"
    );
    let accepted = check("0.4", &program("internal"));
    assert!(
        deadline_errors(&accepted, "`within`").is_empty(),
        "{accepted:?}"
    );
}

/// Review 2 of #2866, H2: a callee of a `within` that performs `acquire` in a lambda, or
/// directly, on a `limiter` it installs itself has no `uses` for `Limit`, so only the operations
/// recorded with their home function (`GraphEdge::home` in `types/timing.rs`) carry it into
/// the summaries and the search. Before the fix the callee reached the `limiter` handler and
/// `map`, never `Limit.acquire`, and IF8 was skipped. `map` runs the lambda twice under one
/// bucket of one token, so the second `acquire` waits for a refill, which the deadline cuts.
/// The `internal` twin is accepted: the bound is the `internal` that `Limited` declares.
#[test]
fn a_within_whose_callee_performs_acquire_in_a_lambda_under_its_own_limiter_reports_it() {
    let program = |label: &str, waits: &str| {
        format!(
            "module m\n\nimport std.limit (Limit, limiter)\nimport std.time (millisecond)\n\ncrunch(key: {label} Int) -> {label} Int\n=\n  let edit acc: {label} Int = 0\n  for i in 0..<key\n    acc = acc + 1\n  acc\n\npaced(key: {label} Int) -> {label} Int\n=\n  let spent = crunch(key)\n  let tries = {waits} with @gate = limiter(at_most: 1, per: 50 * millisecond, waiting: 4)\n  spent\n\npub main() -> Unit\n=\n  let key: {label} Int = 1000\n  let got = paced(key) within 100 * millisecond\n    if error use 0\n  unit\n"
        )
    };
    for waits in [
        "[1, 2].map(each: fn(n) -> attempt @gate.acquire())",
        "attempt @gate.acquire()",
    ] {
        let refused = check("0.4", &program("secret", waits));
        let errors = deadline_errors(&refused, "`within`");
        assert_eq!(errors.len(), 1, "{waits}: {refused:?}");
        assert!(
            errors[0].contains("`Limit.acquire` fail with `RateLimited`"),
            "{waits}: {errors:?}"
        );
        assert!(
            errors[0].contains("the `internal` that the failure"),
            "{waits}: {errors:?}"
        );
        let accepted = check("0.4", &program("internal", waits));
        assert!(
            deadline_errors(&accepted, "`within`").is_empty(),
            "{waits}: {accepted:?}"
        );
    }
}

/// Review 3 of #2866, H3: a call of a function value, or `map` applied to one, makes the timing
/// label `⊤`, and its interruptible operations are those of every lambda and every function
/// named as a value (`Summaries` and `timing_with` in `types/timing.rs`, the node `Λ` of
/// `via_reach`). Before the fix such a call carried no operation, so IF8 was skipped and the
/// deadline could cut the second `acquire` of `paced`, an ordinary function value since it binds
/// its own `limiter` and has no `uses` and no `fails`. Each form is refused at its construct:
/// the value named or wrapped in a lambda, `map` applied to it in a callee, a `first of` branch,
/// a `for ever within` body and a handler's operation that calls a value its parameter holds.
/// No `internal` twin of these can be accepted, since the call of a function value is `⊤`
/// whatever the key's label (IF5 item 4); the control is a package that performs `acquire` only
/// in a function called by name, so no lambda and no function named as a value reaches it: its
/// `within` over a function value is accepted.
#[test]
fn a_call_of_a_function_value_carries_the_operations_of_every_lambda_and_value() {
    let paced = "paced(key: Int) -> Int\n=\n  let tries = [1, 2].map(each: fn(n) -> attempt @gate.acquire()) with @gate = limiter(at_most: 1, per: 50 * millisecond, waiting: 4)\n  key\n";
    let timed = "timed(key: Int, step: fn(Int) -> Int) -> Unit\n=\n  let got = step(key) within 100 * millisecond\n    if error use 0\n  unit\n";
    let head = "module m\n\nimport std.limit (Limit, limiter)\nimport std.time (millisecond)\n\n";
    let refused: [(&str, String, &str); 6] = [
        (
            "a function named as a value",
            format!("{head}{paced}\n{timed}\npub main() -> Unit\n=\n  timed(1, step: paced)\n"),
            "`within`",
        ),
        (
            "a lambda that calls it",
            format!(
                "{head}{paced}\n{timed}\npub main() -> Unit\n=\n  timed(1, step: fn(k) -> paced(k))\n"
            ),
            "`within`",
        ),
        (
            "`map` applied to the value in a callee",
            format!(
                "{head}{paced}\nboth(key: Int, step: fn(Int) -> Int) -> Int\n=\n  let xs = [key].map(each: step)\n  key\n\ntimed(key: Int, step: fn(Int) -> Int) -> Unit\n=\n  let got = both(key, step: step) within 100 * millisecond\n    if error use 0\n  unit\n\npub main() -> Unit\n=\n  timed(1, step: paced)\n"
            ),
            "`within`",
        ),
        (
            "a branch of `first of`",
            format!(
                "{head}{paced}\nquick() -> Int = 0\n\nrace(key: Int, step: fn(Int) -> Int) -> Int\n=\n  first of\n    step(key)\n    quick()\n\npub main() -> Unit\n=\n  let won = race(1, step: paced)\n  unit\n"
            ),
            "`first of`",
        ),
        (
            "a `for ever within` body",
            format!(
                "{head}{paced}\npoll(key: Int, step: fn(Int) -> Int) -> Unit\n  diverges\n=\n  for ever within 100 * millisecond\n    let spent = step(key)\n    stop\n  unit\n\npub main() -> Unit\n  diverges\n=\n  poll(1, step: paced)\n"
            ),
            "`for ever within`",
        ),
        (
            "a handler's operation",
            format!(
                "{head}{paced}\nkind Holder\n  run: fn(Int) -> Int\n\ncapability Store\n  op get(key: Int) -> Int\n\nhandler held(h: Holder) for Store\n  op get(key) = h.run(key)\n\npoll(h: Holder) -> Unit\n  diverges\n=\n  for ever within 100 * millisecond\n    let got = @s.get(1) with @s = held(h: h)\n    stop\n  unit\n\npub main() -> Unit\n  diverges\n=\n  poll(Holder(run: paced))\n"
            ),
            "`for ever within`",
        ),
    ];
    for (form, text, construct) in &refused {
        let diagnostics = check("0.4", text);
        let errors = deadline_errors(&diagnostics, construct);
        assert_eq!(errors.len(), 1, "{form}: {diagnostics:?}");
        assert!(errors[0].contains("`Limit.acquire`"), "{form}: {errors:?}");
    }
    let control = format!(
        "{head}taken() -> Int\n=\n  let outcome = attempt @gate.acquire() with @gate = limiter(at_most: 1, per: 50 * millisecond, waiting: 4)\n  1\n\ndouble(n: Int) -> Int = n * 2\n\n{timed}\npub main() -> Unit\n=\n  let n = taken()\n  timed(1, step: double)\n"
    );
    let accepted = check("0.4", &control);
    assert!(
        deadline_errors(&accepted, "`within`").is_empty(),
        "{accepted:?}"
    );
}
