//! Formatter properties over every `.una` file of the repository (`compiler/testing.md §1`,
//! M2 acceptance): idempotence, round trip modulo spans and the formatter's own rewrites,
//! comments preserved, and canonical examples.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use pretty_assertions::assert_eq;
use una_syntax::ast::{
    Arg, Block, BlockExpr, Body, CapBindingValue, ClauseKind, DeclKind, ElseBranch,
    ExpectationKind, Expr, ExprKind, File, ForSource, HandlingKind, IfBlock, IsTarget, KindBody,
    LetValue, Literal, OpClauseKind, PatternKind, RequirementSource, Stmt, TextLit, TextPart,
    VariantExpr,
};
use una_syntax::{Interner, KeywordSet, SourceDb, TokenKind, dump, lex_in, parse};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Whether `path` is a regular file, not followed if it is a link: a FIFO, a socket or a device
/// named like a source would block or never end a read (#2369), so only regular files are read.
fn regular(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_file())
}

/// Whether `dir` is a cargo target directory, whatever its name (`CARGO_TARGET_DIR` may name
/// `target-1234/`): cargo writes `CACHEDIR.TAG` and `.rustc_info.json` at its root (#2369).
fn cargo_target(dir: &Path) -> bool {
    regular(&dir.join("CACHEDIR.TAG")) || regular(&dir.join(".rustc_info.json"))
}

/// Every regular `.una` file under `root` outside hidden directories and cargo target
/// directories, sorted. Links are not followed.
fn una_files_under(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, files: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "target" {
                continue;
            }
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                if !cargo_target(&path) {
                    walk(&path, files);
                }
            } else if kind.is_file() && name.ends_with(".una") {
                files.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(root, &mut files);
    files.sort();
    files
}

/// Every `.una` file of the repository, as [`una_files_under`] finds them.
fn una_files() -> Vec<PathBuf> {
    una_files_under(&repository())
}

/// A parsed text: its tree dump after `normalize`, its comments, and its canonical form; `None`
/// when it has syntax errors.
struct Parsed {
    tree: String,
    comments: Vec<String>,
    canonical: String,
}

/// The keywords of the edition of the package that holds `path`, by its nearest `una.toml`
/// (`spec/13 §7`); a single file is edition 0.1.
fn keywords_for(path: &Path) -> KeywordSet {
    // The search stops at the repository root: no manifest above the checkout gives an edition
    // to the repository's files (#1560).
    keywords_within(path, &repository())
}

/// [`keywords_for`] with the search stopping at `root`. A manifest is read only when it is a
/// regular file (#2369).
fn keywords_within(path: &Path, root: &Path) -> KeywordSet {
    for dir in path
        .ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(root))
    {
        // `ita.una` exists from edition 0.4 only (ADR 0122), so it names that edition or a later
        // one for the wrapping formatter (#1175); it comes first, as the package reads its
        // manifests.
        let ita = dir.join("ita.una");
        if let Some(text) = regular(&ita)
            .then(|| std::fs::read_to_string(&ita).ok())
            .flatten()
        {
            return if text.lines().any(|line| line.trim() == "edition 0.5") {
                KeywordSet::V0_5
            } else {
                KeywordSet::V0_4
            };
        }
        let manifest = dir.join("una.toml");
        if regular(&manifest) {
            let text = std::fs::read_to_string(manifest).unwrap_or_default();
            return if text.contains("edition = \"0.3\"") {
                KeywordSet::V0_3
            } else if text.contains("edition = \"0.2\"") {
                KeywordSet::V0_2
            } else {
                KeywordSet::V0_1
            };
        }
    }
    KeywordSet::V0_1
}

fn parse_text(bytes: &[u8], keywords: KeywordSet) -> Option<Parsed> {
    let mut db = SourceDb::new();
    let id = db.add("t.una", bytes);
    let mut interner = Interner::new();
    let lexed = lex_in(db.file(id), id, &mut interner, keywords);
    let parsed = parse(&lexed, id, &interner);
    if !lexed.errors.is_empty() || !parsed.errors.is_empty() {
        return None;
    }
    let text = db.file(id).text();
    let canonical = una_fmt::format(db.file(id), &lexed, &parsed.file, &interner);
    let mut file = parsed.file;
    normalize(&mut file, &interner);
    let mut comments: Vec<String> = lexed
        .comments
        .iter()
        .map(|comment| {
            text[comment.span.start..comment.span.end]
                .trim_end()
                .to_owned()
        })
        .collect();
    comments.sort();
    Some(Parsed {
        tree: dump(&file, &interner, text),
        comments,
        canonical,
    })
}

#[test]
fn every_file_is_formatted_idempotently_and_keeps_its_tree_and_comments() {
    let mut formatted = 0;
    let mut skipped = 0;
    for path in una_files() {
        let name = path
            .strip_prefix(repository())
            .unwrap()
            .display()
            .to_string();
        let keywords = keywords_for(&path);
        let Some(original) = parse_text(&std::fs::read(&path).unwrap(), keywords) else {
            skipped += 1;
            continue;
        };
        let again = parse_text(original.canonical.as_bytes(), keywords)
            .unwrap_or_else(|| panic!("{name}: the canonical form does not parse"));
        assert_eq!(
            again.canonical, original.canonical,
            "{name}: not idempotent"
        );
        assert_eq!(again.tree, original.tree, "{name}: the tree changed");
        assert_eq!(
            again.comments, original.comments,
            "{name}: comments changed"
        );
        if name.starts_with("examples/") {
            let text = std::fs::read_to_string(&path).unwrap();
            assert_eq!(original.canonical, text, "{name}: not canonical");
        }
        formatted += 1;
    }
    assert!(
        formatted >= 10 && skipped >= 10,
        "{formatted} formatted, {skipped} skipped"
    );
}

/// The comment that [`a_comment_anywhere_keeps_the_output_parsed_canonical_and_equal`] injects.
const INJECTED: &str = "-- injected";

/// The texts of `text` with one comment injected at a token boundary (#2661): after a token
/// that ends its source line, as a trailing comment; after a token inside a line, as a trailing
/// comment that breaks the line there; and on a line of its own before a line that starts with
/// a token. Only boundaries in one of `within`, byte ranges of `text`, are kept when it is
/// given; `stride` then keeps every `stride`-th candidate, so that the corpus runs in bounded
/// time (1 keeps them all).
fn injections(
    text: &str,
    keywords: KeywordSet,
    within: Option<&[(usize, usize)]>,
    stride: usize,
) -> Vec<String> {
    let mut db = SourceDb::new();
    let id = db.add("t.una", text.as_bytes());
    let mut interner = Interner::new();
    let lexed = lex_in(db.file(id), id, &mut interner, keywords);
    let indent_of = |offset: usize| {
        let start = text[..offset].rfind('\n').map_or(0, |line| line + 1);
        let width = text[start..].len() - text[start..].trim_start_matches(' ').len();
        (start, width)
    };
    let kept = |offset: usize| {
        within.is_none_or(|ranges| {
            ranges
                .iter()
                .any(|&(low, high)| low <= offset && offset <= high)
        })
    };
    let mut candidates = Vec::new();
    let mut previous_line_start = None;
    for token in &lexed.tokens {
        if matches!(
            token.kind,
            TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent | TokenKind::Eof
        ) {
            continue;
        }
        let (line_start, width) = indent_of(token.span.start);
        // A comment on its own line, before the first token of a source line.
        if previous_line_start != Some(line_start)
            && line_start + width == token.span.start
            && kept(line_start)
        {
            let mut injected = text.to_owned();
            injected.insert_str(line_start, &format!("{}{INJECTED}\n", " ".repeat(width)));
            candidates.push(injected);
        }
        previous_line_start = Some(line_start);
        let end = token.span.end;
        if !kept(end) {
            continue;
        }
        let rest = &text[end..];
        let ends_line = rest.trim_start_matches(' ').starts_with('\n') || rest.trim().is_empty();
        let mut injected = text.to_owned();
        if ends_line {
            if rest.trim_start_matches(' ').starts_with("--") {
                continue;
            }
            injected.insert_str(end, &format!(" {INJECTED}"));
        } else {
            injected.insert_str(end, &format!(" {INJECTED}\n{}  ", " ".repeat(width)));
        }
        candidates.push(injected);
    }
    candidates.into_iter().step_by(stride.max(1)).collect()
}

/// `tree` without the injected comment, each run of whitespace one space.
fn spaced(tree: &str) -> String {
    tree.replace(INJECTED, " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The first two arguments of a call, as byte ranges, and the end of the call.
type Swap = ((usize, usize), (usize, usize), usize);

/// Variants of `text` that are not canonical where rule 6 applies (#2661): every call of an
/// upper-case name whose two or more arguments are all labeled, outside a call already changed,
/// gets its first two arguments swapped, once on one line and once with a line break after the
/// comma between them. Each variant comes with the byte ranges of the source lines of the
/// calls it changed. Empty when the text has no such call.
fn deranged(text: &str, keywords: KeywordSet) -> Vec<(String, Vec<(usize, usize)>)> {
    let mut db = SourceDb::new();
    let id = db.add("t.una", text.as_bytes());
    let mut interner = Interner::new();
    let lexed = lex_in(db.file(id), id, &mut interner, keywords);
    let tokens: Vec<_> = lexed
        .tokens
        .iter()
        .filter(|token| {
            !matches!(
                token.kind,
                TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent | TokenKind::Eof
            )
        })
        .collect();
    // The first two arguments of each call changed, and the end of the call, as byte offsets.
    let mut swaps: Vec<Swap> = Vec::new();
    let mut index = 0;
    while index + 1 < tokens.len() {
        let call = matches!(tokens[index].kind, TokenKind::UpperIdent(_))
            && matches!(tokens[index + 1].kind, TokenKind::LParen);
        if !call
            || swaps
                .last()
                .is_some_and(|last| tokens[index].span.start < last.1.1)
        {
            index += 1;
            continue;
        }
        // The top-level arguments: (first token, last token) by position in `tokens`.
        let mut args = Vec::new();
        let mut depth = 0usize;
        let mut start = index + 2;
        let mut close = None;
        for (position, token) in tokens.iter().enumerate().skip(index + 2) {
            match token.kind {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::InterpStart => depth += 1,
                TokenKind::RParen if depth == 0 => {
                    args.push((start, position - 1));
                    close = Some(position);
                    break;
                }
                TokenKind::RParen | TokenKind::RBracket | TokenKind::InterpEnd => {
                    depth = depth.saturating_sub(1);
                }
                TokenKind::Comma if depth == 0 => {
                    args.push((start, position - 1));
                    start = position + 1;
                }
                _ => {}
            }
        }
        let labeled = |&(first, last): &(usize, usize)| {
            first < last
                && matches!(tokens[first].kind, TokenKind::LowerIdent(_))
                && matches!(tokens[first + 1].kind, TokenKind::Colon)
        };
        match (close, args.as_slice()) {
            (Some(close), [one, two, ..]) if args.iter().all(labeled) => {
                swaps.push((
                    (tokens[one.0].span.start, tokens[one.1].span.end),
                    (tokens[two.0].span.start, tokens[two.1].span.end),
                    tokens[close].span.end,
                ));
                index = two.1 + 1;
            }
            _ => index += 1,
        }
    }
    if swaps.is_empty() {
        return Vec::new();
    }
    [false, true]
        .into_iter()
        .map(|broken| {
            let mut out = text.to_owned();
            let mut ranges = Vec::new();
            // Swaps are disjoint and in order: each moves the offsets after it by its change.
            let mut shift = 0isize;
            for &((a, b), (c, d), close) in &swaps {
                let line_start = text[..a].rfind('\n').map_or(0, |line| line + 1);
                let width = text[line_start..].len() - text[line_start..].trim_start().len();
                let between = if broken {
                    format!(",\n{}", " ".repeat(width + 4))
                } else {
                    ", ".to_owned()
                };
                let new = format!("{}{between}{}", &text[c..d], &text[a..b]);
                let at = a.strict_add_signed(shift);
                out.replace_range(at..at + (d - a), &new);
                shift += new.len() as isize - (d - a) as isize;
                let end = close.strict_add_signed(shift);
                ranges.push((at - (a - line_start), end));
            }
            for range in &mut ranges {
                range.1 = out[range.1..]
                    .find('\n')
                    .map_or(out.len(), |line| range.1 + line);
            }
            (out, ranges)
        })
        .collect()
}

#[test]
fn a_comment_anywhere_keeps_the_output_parsed_canonical_and_equal() {
    // #2661: a comment injected at a token boundary of every file of the conformance corpus and
    // the examples that parses with it must format to a text that parses, formats to itself,
    // has the same tree modulo the rewrites of ADR 0020 (`normalize`) and keeps every comment.
    // `UNA_FMT_INJECT_STRIDE` sets the sampling stride (1: every boundary); the default keeps
    // the suite within seconds in an optimized test build.
    // A knob of this test only, never of the formatter.
    #[allow(clippy::disallowed_methods)]
    let stride: usize = std::env::var("UNA_FMT_INJECT_STRIDE")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(7);
    let mut checked = 0usize;
    let mut failures = Vec::new();
    for path in una_files() {
        let name = path
            .strip_prefix(repository())
            .unwrap()
            .display()
            .to_string();
        if !(name.starts_with("tests/conformance/") || name.starts_with("examples/")) {
            continue;
        }
        let keywords = keywords_for(&path);
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Some(original) = parse_text(text.as_bytes(), keywords) else {
            continue;
        };
        // The text itself, and the variants that rule 6 reorders, each with a comment injected
        // at every boundary.
        let mut cases = injections(&text, keywords, None, stride);
        for (variant, calls) in deranged(&text, keywords) {
            if parse_text(variant.as_bytes(), keywords).is_some() {
                cases.extend(injections(&variant, keywords, Some(&calls), 1));
            }
        }
        for injected in cases {
            // Only an injection that parses, and that the lexer reads as one more comment
            // (not text inside a literal), is a case.
            let Some(source) = parse_text(injected.as_bytes(), keywords) else {
                continue;
            };
            if source.comments.len() != original.comments.len() + 1
                || spaced(&source.tree) != spaced(&original.tree)
            {
                continue;
            }
            checked += 1;
            let failure = match parse_text(source.canonical.as_bytes(), keywords) {
                None => Some("the canonical form does not parse"),
                Some(again) if again.canonical != source.canonical => Some("not a fixpoint"),
                // The dump shows a capability operation's condition and label as their source
                // text (`una_syntax::dump`), which holds the injected comment and the line
                // break after it when the comment sits inside one: those are compared without
                // the comment and with each run of whitespace as one space.
                Some(again) if spaced(&again.tree) != spaced(&source.tree) => {
                    Some("the tree changed")
                }
                Some(again) if again.comments != source.comments => Some("comments changed"),
                Some(_) => None,
            };
            if let Some(failure) = failure {
                failures.push(format!(
                    "{name}: {failure}\n--- input\n{injected}\n--- output\n{}",
                    source.canonical
                ));
            }
        }
    }
    // `UNA_FMT_INJECT_REPORT` names a file that receives every failing case.
    #[allow(clippy::disallowed_methods)]
    let report = std::env::var("UNA_FMT_INJECT_REPORT");
    if let Ok(report) = report {
        std::fs::write(report, failures.join("\n=====\n")).unwrap();
    }
    assert!(checked >= 1000, "only {checked} injected cases parsed");
    assert!(
        failures.is_empty(),
        "{} of {checked} injected cases failed; the first:\n{}",
        failures.len(),
        failures.first().map_or("", String::as_str)
    );
}

// ----- normalization: the rewrites of ADR 0020 rules 4, 6 and 7, applied to both trees, so
// the comparison holds whether or not the formatter applied them -----

fn normalize(file: &mut File, interner: &Interner) {
    let name = |symbol| interner.resolve(symbol).to_owned();
    for import in &mut file.imports {
        import.names.sort_by_key(|ident| name(ident.name));
    }
    file.imports.sort_by_key(|import| {
        import
            .module
            .segments
            .iter()
            .map(|segment| name(segment.name))
            .collect::<Vec<_>>()
            .join(".")
    });
    let mut normalizer = Normalizer { interner };
    for decl in &mut file.decls {
        normalizer.decl(&mut decl.kind);
    }
}

struct Normalizer<'a> {
    interner: &'a Interner,
}

impl Normalizer<'_> {
    fn decl(&mut self, kind: &mut DeclKind) {
        match kind {
            DeclKind::Kind(kind) => {
                if let KindBody::Alias {
                    refinement: Some(refinement),
                    ..
                } = &mut kind.body
                {
                    self.expr(refinement);
                }
            }
            DeclKind::Predicate(predicate) => self.body(&mut predicate.body),
            DeclKind::Function(function) => {
                for clause in &mut function.clauses {
                    if let ClauseKind::Requires(expr) | ClauseKind::Ensures(expr) = &mut clause.kind
                    {
                        self.expr(expr);
                    }
                }
                self.body(&mut function.body);
            }
            DeclKind::Capability(capability) => {
                for op in &mut capability.ops {
                    for clause in &mut op.clauses {
                        if let OpClauseKind::Requires(expr) | OpClauseKind::Ensures(expr) =
                            &mut clause.kind
                        {
                            self.expr(expr);
                        }
                    }
                }
            }
            DeclKind::Handler(handler) => {
                for op in &mut handler.ops {
                    self.body(&mut op.body);
                }
            }
            DeclKind::Const(constant) => self.expr(&mut constant.value),
            DeclKind::Policy(policy) => self.text(&mut policy.purpose),
            DeclKind::Requirement(requirement) => {
                self.text(&mut requirement.text);
                if let RequirementSource::Policy(text)
                | RequirementSource::Regulation(text)
                | RequirementSource::Generated(text) = &mut requirement.source
                {
                    self.text(text);
                }
            }
            DeclKind::Example(example) => {
                self.text(&mut example.name);
                for given in &mut example.givens {
                    self.args(&mut given.handler.args);
                }
                self.expr(&mut example.action);
                for expectation in &mut example.expectations {
                    if let ExpectationKind::Holds(expr) = &mut expectation.kind {
                        self.expr(expr);
                    }
                }
            }
            DeclKind::Measure(_) => {}
        }
    }

    fn body(&mut self, body: &mut Body) {
        if let Body::Block(block) = body
            && let [Stmt::Handled(handled)] = block.stmts.as_slice()
            && handled.with.is_empty()
            && handled.within.is_none()
            && handled.handlings.is_empty()
        {
            *body = Body::Line(handled.expr.clone());
        }
        match body {
            Body::Line(expr) => self.expr(expr),
            Body::Block(block) => self.block(block),
        }
    }

    fn block(&mut self, block: &mut Block) {
        for stmt in &mut block.stmts {
            self.stmt(stmt);
        }
    }

    fn stmt(&mut self, stmt: &mut Stmt) {
        match stmt {
            Stmt::Let(stmt) => match &mut stmt.value {
                LetValue::Handled(handled) => {
                    self.expr(&mut handled.expr);
                    self.handlings(handled);
                }
                LetValue::BlockExpr(expr) => self.block_expr(expr),
            },
            Stmt::Assign(stmt) => {
                self.expr(&mut stmt.place);
                match &mut stmt.value {
                    LetValue::Handled(handled) => {
                        self.expr(&mut handled.expr);
                        self.handlings(handled);
                    }
                    LetValue::BlockExpr(expr) => self.block_expr(expr),
                }
            }
            Stmt::IfThen(stmt) => {
                self.expr(&mut stmt.condition);
                self.block(&mut stmt.block);
            }
            Stmt::For(stmt) => {
                self.source(&mut stmt.source);
                self.block(&mut stmt.block);
            }
            Stmt::Together(stmt) => {
                for branch in &mut stmt.body {
                    self.stmt(branch);
                }
            }
            Stmt::Handled(handled) => {
                self.expr(&mut handled.expr);
                self.handlings(handled);
            }
            Stmt::BlockExpr(expr) => self.block_expr(expr),
            Stmt::Stop(stmt) => {
                if let Some(condition) = &mut stmt.condition {
                    self.expr(condition);
                }
            }
            Stmt::Skip(_) => {}
            Stmt::Until(stmt) => {
                self.expr(&mut stmt.condition);
                self.expr(&mut stmt.measure);
                self.block(&mut stmt.block);
            }
            Stmt::Ever(stmt) => {
                if let Some(within) = &mut stmt.within {
                    self.expr(within);
                }
                self.block(&mut stmt.block);
                if let Some(on_stop) = &mut stmt.on_stop {
                    self.block(&mut on_stop.block);
                }
            }
            Stmt::OnStop(on_stop) => self.block(&mut on_stop.block),
            Stmt::Tasks(stmt) => {
                if let Some(bound) = &mut stmt.bound {
                    self.expr(bound);
                }
                self.block(&mut stmt.block);
            }
            Stmt::Start(stmt) => {
                self.expr(&mut stmt.handled.expr);
                self.handlings(&mut stmt.handled);
            }
        }
    }

    fn source(&mut self, source: &mut ForSource) {
        match source {
            ForSource::List(list) => self.expr(list),
            ForSource::Range { low, high, .. } => {
                self.expr(low);
                self.expr(high);
            }
        }
    }

    fn handlings(&mut self, handled: &mut una_syntax::ast::Handled) {
        for binding in &mut handled.with {
            if let CapBindingValue::Handler(call) = &mut binding.value {
                self.args(&mut call.args);
            }
        }
        if let Some(within) = &mut handled.within {
            self.expr(within);
        }
        for handling in &mut handled.handlings {
            match &mut handling.kind {
                HandlingKind::ErrorFail(variant) | HandlingKind::NoneFail(variant) => {
                    self.variant(variant);
                }
                HandlingKind::ErrorUse(expr) | HandlingKind::NoneUse(expr) => self.expr(expr),
                HandlingKind::ErrorPass => {}
            }
        }
    }

    fn block_expr(&mut self, expr: &mut BlockExpr) {
        match expr {
            BlockExpr::When(when) => {
                self.expr(&mut when.scrutinee);
                for arm in &mut when.arms {
                    if let PatternKind::Literal(Literal::Text(text)) = &mut arm.pattern.kind {
                        self.text(text);
                    }
                    self.body(&mut arm.body);
                }
            }
            BlockExpr::If(block) => self.if_block(block),
            BlockExpr::TogetherFor(together) => {
                self.source(&mut together.source);
                self.block(&mut together.block);
            }
            BlockExpr::FirstOf(first) => {
                for branch in &mut first.body {
                    self.stmt(branch);
                }
            }
        }
    }

    fn if_block(&mut self, block: &mut IfBlock) {
        self.expr(&mut block.condition);
        self.block(&mut block.then_block);
        match block.otherwise.as_mut() {
            ElseBranch::Block(otherwise) => self.block(otherwise),
            ElseBranch::If(next) => self.if_block(next),
        }
    }

    fn variant(&mut self, variant: &mut VariantExpr) {
        self.args(&mut variant.args);
        self.labeled(&mut variant.args);
    }

    fn args(&mut self, args: &mut [Arg]) {
        for arg in args {
            self.expr(&mut arg.value);
        }
    }

    /// Sorts arguments that are all labeled or punned, by label.
    fn labeled(&mut self, args: &mut [Arg]) {
        let label = |arg: &Arg| match (&arg.label, &arg.value.kind) {
            (Some(label), _) => Some(self.interner.resolve(label.name).to_owned()),
            (None, ExprKind::Name(pun)) => Some(self.interner.resolve(pun.name).to_owned()),
            _ => None,
        };
        if args.iter().all(|arg| label(arg).is_some()) {
            args.sort_by_key(label);
        }
    }

    fn text(&mut self, text: &mut TextLit) {
        for part in &mut text.parts {
            if let TextPart::Interpolation(expr) = part {
                self.expr(expr);
            }
        }
    }

    fn expr(&mut self, expr: &mut Expr) {
        match &mut expr.kind {
            ExprKind::IfLine {
                condition,
                then,
                otherwise,
            } => {
                self.expr(condition);
                self.expr(then);
                self.expr(otherwise);
            }
            ExprKind::Lambda { body, .. } => self.expr(body),
            ExprKind::Checked {
                value,
                predicate,
                failure,
            } => {
                self.expr(value);
                self.expr(predicate);
                self.variant(failure);
            }
            ExprKind::Old(operand) => self.expr(operand),
            ExprKind::Attempt { operand, within } => {
                self.expr(operand);
                if let Some(within) = within {
                    self.expr(within);
                }
            }
            ExprKind::Unary { operand, .. } | ExprKind::Paren(operand) => self.expr(operand),
            ExprKind::Fail(variant) => self.variant(variant),
            ExprKind::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::Is { value, target } => {
                self.expr(value);
                if let IsTarget::Literal(Literal::Text(text)) = target {
                    self.text(text);
                }
            }
            ExprKind::In { value, .. } | ExprKind::Field { target: value, .. } => {
                self.expr(value);
            }
            ExprKind::MethodCall { target, args, .. } => {
                self.expr(target);
                self.args(args);
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee);
                self.args(args);
                if matches!(callee.kind, ExprKind::UpperName(_)) {
                    self.labeled(args);
                }
            }
            ExprKind::CapOp { args, .. } => self.args(args),
            ExprKind::List(items) => {
                for item in items {
                    self.expr(item);
                }
            }
            ExprKind::Literal(Literal::Text(text)) => self.text(text),
            ExprKind::Name(_)
            | ExprKind::UpperName(_)
            | ExprKind::CapRef(_)
            | ExprKind::Result
            | ExprKind::It
            | ExprKind::Error
            | ExprKind::Literal(_) => {}
        }
    }
}

#[cfg(unix)]
#[test]
fn the_walk_reads_regular_files_only_and_skips_any_cargo_target_directory() {
    // #2369: a FIFO `ita.una` that another test left in a cargo target directory named
    // `target-2282/` blocked this suite in `open()` for 52 minutes. The walk skips every cargo
    // target directory, whatever its name, and lists only regular files; the manifest search
    // reads only a regular `ita.una` or `una.toml`. The checks run on a thread with a deadline,
    // so a read that blocks fails the test instead of hanging it.
    let root =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fmt-fifo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let fifo = |path: &Path| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .unwrap();
        assert!(made.success(), "mkfifo {}", path.display());
    };
    let source = root.join("pkg/src/m.una");
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    std::fs::write(&source, "module m\n").unwrap();
    fifo(&root.join("pkg/ita.una"));
    fifo(&root.join("pkg/src/fifo.una"));
    let target = root.join("target-2282");
    std::fs::create_dir_all(target.join("tmp")).unwrap();
    std::fs::write(
        target.join("CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    )
    .unwrap();
    std::fs::write(target.join("tmp/left.una"), "module left\n").unwrap();
    fifo(&target.join("tmp/ita.una"));
    let (sender, receiver) = std::sync::mpsc::channel();
    let walked = root.clone();
    let probe = source.clone();
    std::thread::spawn(move || {
        let files = una_files_under(&walked);
        let keywords = keywords_within(&probe, &walked);
        let _ = sender.send((files, keywords));
    });
    let (files, keywords) = receiver
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("the walk or the manifest search blocked on a FIFO");
    assert_eq!(files, [source]);
    // The FIFO `ita.una` is no manifest: the file keeps edition 0.1, as with no manifest.
    assert_eq!(keywords, KeywordSet::V0_1);
    let _ = std::fs::remove_dir_all(&root);
}
