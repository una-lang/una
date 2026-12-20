//! The canonical text of a file: lines, indentation, spacing, blank lines and comments
//! (ADR 0020, rules 1 to 3, 7, 8 and 9), and, in edition 0.4, the soft wrapping of long lines
//! (ADR 0125 and its amendment of 2026-10-25).

use una_syntax::ast::File;
use una_syntax::{Comment, Interner, KeywordSet, Lexed, SourceFile, Token, TokenKind};

use crate::lines::{Line, SourceLines, logical_lines};
use crate::rewrite::{Constructors, Region, Reordered, Rewrites, collect};
use crate::spacing::Spacer;

/// The canonical form of a file that lexed and parsed without errors (ADR 0020), on its own:
/// constructors of other modules keep their order.
///
/// The file's edition is the keyword set it was lexed with (`lexed.keywords`): only edition 0.4
/// wraps long lines (ADR 0125, amendment of 2026-10-25).
///
/// Formatting the result again gives the same text.
pub fn format(source: &SourceFile, lexed: &Lexed, file: &File, interner: &Interner) -> String {
    format_with(source, lexed, file, interner, &Constructors::default())
}

/// The canonical form of a file of a package whose modules declare `constructors`, so that the
/// arguments of an imported constructor follow the declaration of its fields too (ADR 0020
/// rule 6).
///
/// The file's edition is the keyword set it was lexed with (`lexed.keywords`): only edition 0.4
/// wraps long lines (ADR 0125, amendment of 2026-10-25).
///
/// Formatting the result again, with the same constructors, gives the same text.
pub fn format_with(
    source: &SourceFile,
    lexed: &Lexed,
    file: &File,
    interner: &Interner,
    constructors: &Constructors,
) -> String {
    format_reporting(source, lexed, file, interner, constructors).0
}

/// [`format_with`], with the constructors whose arguments the canonical form puts in the order
/// of their fields, in source order, for the message of U7001 ([`crate::differences_with`],
/// ADR 0020, amendment of 2026-12-04, item 6).
pub fn format_reporting(
    source: &SourceFile,
    lexed: &Lexed,
    file: &File,
    interner: &Interner,
    constructors: &Constructors,
) -> (String, Vec<Reordered>) {
    let lines = logical_lines(&lexed.tokens);
    let rewrites = collect(
        file,
        &lexed.tokens,
        &lexed.comments,
        &lines,
        interner,
        constructors,
        lexed.keywords,
    );
    let layout = Layout {
        text: source.text(),
        source: SourceLines::new(source.text(), source.line_starts()),
        tokens: &lexed.tokens,
        code_tokens: lexed
            .tokens
            .iter()
            .enumerate()
            .filter(|(_, token)| !is_layout(&token.kind))
            .map(|(index, _)| index)
            .collect(),
        comments: &lexed.comments,
        lines: &lines,
        rewrites: &rewrites,
        soft_wrap: lexed.keywords >= KeywordSet::V0_4,
        strict: lexed.keywords >= KeywordSet::V0_3,
        interner,
    };
    let text = layout.render(file, interner);
    let mut reordered = rewrites.reordered;
    // An inner constructor is found before the one that holds it.
    reordered.sort_by_key(|constructor| constructor.start);
    (text, reordered)
}

/// One line of code in the output: a logical line, or several merged (ADR 0020 rule 4).
#[derive(Debug)]
struct Output {
    first_line: usize,
    last_line: usize,
    depth: usize,
    /// Where its first token starts and its last token ends.
    start: usize,
    end: usize,
    /// Whether it is the `=` line of a long-form function.
    equals: bool,
    /// The comments inside it, which keep its line breaks (ADR 0020 rule 2).
    inside: Vec<usize>,
    /// The comment at its end.
    trailing: Option<usize>,
}

/// A top-level item: the module header, an import, a declaration, or the comments after the
/// last declaration.
#[derive(Debug, PartialEq, Eq)]
enum ItemKind {
    Header,
    Import(String),
    Decl,
    End,
}

/// The order of an element inside its item: comments on their own lines by offset, the lines
/// of an output by its start and their rank.
type Key = (usize, usize, usize);

#[derive(Debug)]
struct Item {
    kind: ItemKind,
    start: usize,
    elements: Vec<(Key, Element)>,
}

/// A printed line.
#[derive(Debug)]
struct Element {
    depth: usize,
    /// Blank source lines right before it.
    blank: usize,
    equals: bool,
    text: String,
}

/// The soft target of a printed line, in Unicode scalar values, its indentation included
/// (ADR 0125 rule 1).
const WIDTH: usize = 100;

/// A token of a logical line that may wrap, as it is printed.
struct Piece<'t> {
    text: &'t str,
    /// Whether a space separates it from the token before it on the same line.
    space: bool,
    /// Its width in Unicode scalar values.
    width: usize,
    role: Role,
}

/// What a token is to wrapping. A group is a pair of `(` and `)`, or `[` and `]`, outside text
/// interpolation, numbered from 0 in the order of its opener; its level is the number of groups
/// of the logical line that hold it, itself included, so an outermost group has level 1.
#[derive(Clone, Copy)]
enum Role {
    Plain,
    /// The closer of `group`.
    Close {
        group: usize,
        level: usize,
    },
    /// A comma between the arguments or elements of `group`: a separator.
    Separator {
        group: usize,
        level: usize,
    },
}

struct Layout<'a> {
    text: &'a str,
    source: SourceLines<'a>,
    tokens: &'a [Token],
    /// The indices of the tokens that are not layout, in order.
    code_tokens: Vec<usize>,
    comments: &'a [Comment],
    lines: &'a [Line],
    rewrites: &'a Rewrites,
    /// Whether long lines wrap at their separators, the canonical form of edition 0.4 only
    /// (ADR 0125, amendment of 2026-10-25). Editions 0.1 to 0.3 keep each logical line without
    /// comments on one line, whatever its width.
    soft_wrap: bool,
    /// Whether a line with kept breaks prints a reordered constructor by ADR 0020, amendment
    /// of 2026-12-04, item 3: editions 0.3 and later, where a comment no longer exempts a
    /// constructor from declaration order. In editions 0.1 and 0.2 no reordering reaches such
    /// a line.
    strict: bool,
    /// The names of the file's words, for the spacing of contextual keywords.
    interner: &'a Interner,
}

/// The printed lines of a logical line with kept breaks, built token by token and comment by
/// comment (ADR 0020 rules 2 and 9, amendment of 2026-12-04, item 3).
struct Printer<'a> {
    lines: Vec<String>,
    spacer: Option<Spacer<'a>>,
    previous: Option<&'a TokenKind>,
    /// The source line of the last token or comment printed on the current line.
    source_line: Option<usize>,
    /// Whether the current line ends with a comment, so that nothing more goes on it.
    commented: bool,
}

impl<'a> Printer<'a> {
    fn new() -> Printer<'a> {
        Printer {
            lines: vec![String::new()],
            spacer: None,
            previous: None,
            source_line: None,
            commented: false,
        }
    }

    /// Starts a new printed line, unless the current one is empty.
    fn newline(&mut self) {
        if self.lines.last().is_some_and(|line| !line.is_empty()) {
            self.lines.push(String::new());
        }
        self.commented = false;
    }

    /// Appends `text` to the current line, after one space when `space` and the line is not
    /// empty.
    fn push(&mut self, space: bool, text: &str) {
        match self.lines.last_mut() {
            Some(line) => {
                if space && !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(text);
            }
            None => self.lines.push(text.to_owned()),
        }
    }

    /// Appends a token, with the space of ADR 0020 rule 3 unless it starts its line.
    fn token(&mut self, kind: &'a TokenKind, text: &str, interner: &'a Interner) {
        if self.commented {
            self.newline();
        }
        let space = match (self.previous, self.spacer.as_mut()) {
            (Some(previous), Some(spacer)) => spacer.space(previous, kind),
            _ => {
                self.spacer = Some(Spacer::new(kind, interner));
                false
            }
        };
        self.previous = Some(kind);
        self.push(space, text);
    }

    /// Appends a comment, after one space unless it starts its line; it ends its line.
    fn comment(&mut self, text: &str) {
        if self.commented {
            self.newline();
        }
        self.push(true, text);
        self.commented = true;
    }
}

fn is_layout(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent | TokenKind::Eof
    )
}

impl<'a> Layout<'a> {
    fn token_text(&self, index: usize) -> &str {
        self.tokens
            .get(index)
            .and_then(|token| self.text.get(token.span.start..token.span.end))
            .unwrap_or("")
    }

    fn comment_text(&self, index: usize) -> &str {
        self.comments
            .get(index)
            .and_then(|comment| self.text.get(comment.span.start..comment.span.end))
            .unwrap_or("")
            .trim_end()
    }

    fn comment_start(&self, index: usize) -> usize {
        self.comments
            .get(index)
            .map_or(0, |comment| comment.span.start)
    }

    fn start_of(&self, token: usize) -> usize {
        self.tokens.get(token).map_or(0, |token| token.span.start)
    }

    fn end_of(&self, token: usize) -> usize {
        self.tokens.get(token).map_or(0, |token| token.span.end)
    }

    /// The lines of code, with the merges of the rewrites applied.
    fn outputs(&self) -> Vec<Output> {
        let mut outputs = Vec::new();
        let mut index = 0;
        while let Some(first) = self.lines.get(index) {
            let last_line = self.rewrites.merges.get(&index).copied().unwrap_or(index);
            let last = self.lines.get(last_line).unwrap_or(first);
            outputs.push(Output {
                first_line: index,
                last_line,
                depth: first.depth,
                start: self.start_of(first.first),
                end: self.end_of(last.last),
                equals: last_line == index
                    && first.first == first.last
                    && matches!(
                        self.tokens.get(first.first).map(|token| &token.kind),
                        Some(TokenKind::Eq)
                    ),
                inside: Vec::new(),
                trailing: None,
            });
            index = last_line + 1;
        }
        outputs
    }

    /// The last token that is not layout and ends at or before `offset`.
    fn token_before(&self, offset: usize) -> Option<usize> {
        let position = self
            .code_tokens
            .partition_point(|&index| self.end_of(index) <= offset);
        self.code_tokens.get(position.checked_sub(1)?).copied()
    }

    fn render(&self, file: &File, interner: &Interner) -> String {
        let mut outputs = self.outputs();
        // Comments on their own lines, between outputs: (comment, output before, output after).
        let mut own_lines = Vec::new();
        for (index, comment) in self.comments.iter().enumerate() {
            let offset = comment.span.start;
            let after = outputs.partition_point(|output| output.start < offset);
            let previous = after.checked_sub(1);
            if let Some(output) = previous.and_then(|previous| outputs.get_mut(previous)) {
                if offset < output.end {
                    output.inside.push(index);
                    continue;
                }
                let same_line = self.token_before(offset).is_some_and(|token| {
                    self.source.line(self.start_of(token)) == self.source.line(offset)
                });
                if same_line {
                    output.trailing = Some(index);
                    continue;
                }
            }
            own_lines.push((index, previous, (after < outputs.len()).then_some(after)));
        }
        let mut items = self.items(file, interner);
        let item_of = |items: &[Item], offset: usize| {
            items
                .partition_point(|item| item.start <= offset)
                .saturating_sub(1)
        };
        for output in &outputs {
            let item = item_of(&items, output.start);
            let elements = self.code_elements(output);
            if let Some(item) = items.get_mut(item) {
                item.elements.extend(elements);
            }
        }
        let mut end = Item {
            kind: ItemKind::End,
            start: usize::MAX,
            elements: Vec::new(),
        };
        for (comment, previous, next) in own_lines {
            let offset = self.comment_start(comment);
            let depth_of = |output: Option<usize>| {
                output
                    .and_then(|output| outputs.get(output))
                    .map_or(0, |output| output.depth)
            };
            let (low, high) = {
                let (before, after) = (depth_of(previous), depth_of(next));
                (before.min(after), before.max(after))
            };
            // The level nearest to the comment's column, ties deeper.
            let depth = self.source.column(offset).div_ceil(2).clamp(low, high);
            let element = Element {
                depth,
                blank: self.source.blank_before(self.source.line(offset)),
                equals: false,
                text: self.comment_text(comment).to_owned(),
            };
            let start_of = |output: Option<usize>| {
                output
                    .and_then(|output| outputs.get(output))
                    .map(|output| output.start)
            };
            let target = match (start_of(previous), start_of(next)) {
                (None, _) => Some(0),
                (Some(before), None) => (depth > 0).then(|| item_of(&items, before)),
                (Some(before), Some(after)) => {
                    let (before, after) = (item_of(&items, before), item_of(&items, after));
                    Some(if before == after || depth > 0 {
                        before
                    } else {
                        after
                    })
                }
            };
            match target.and_then(|item| items.get_mut(item)) {
                Some(item) => item.elements.push(((offset, 0, 0), element)),
                None => end.elements.push(((offset, 0, 0), element)),
            }
        }
        for item in &mut items {
            item.elements.sort_by_key(|(key, _)| *key);
        }
        // Imports sorted by module path, stably.
        let imports: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|(_, item)| matches!(item.kind, ItemKind::Import(_)))
            .map(|(index, _)| index)
            .collect();
        if let (Some(&first), Some(&last)) = (imports.first(), imports.last())
            && let Some(slice) = items.get_mut(first..=last)
        {
            slice.sort_by(|left, right| match (&left.kind, &right.kind) {
                (ItemKind::Import(left), ItemKind::Import(right)) => left.cmp(right),
                _ => std::cmp::Ordering::Equal,
            });
        }
        if !end.elements.is_empty() {
            end.elements.sort_by_key(|(key, _)| *key);
            items.push(end);
        }
        Self::print(&items)
    }

    /// The top-level items of `file`, in source order.
    fn items(&self, file: &File, interner: &Interner) -> Vec<Item> {
        let mut items = Vec::new();
        if let Some(header) = &file.module {
            items.push(Item {
                kind: ItemKind::Header,
                start: header.span.start,
                elements: Vec::new(),
            });
        }
        for import in &file.imports {
            let path: Vec<&str> = import
                .module
                .segments
                .iter()
                .map(|segment| interner.resolve(segment.name))
                .collect();
            items.push(Item {
                kind: ItemKind::Import(path.join(".")),
                start: import.span.start,
                elements: Vec::new(),
            });
        }
        for decl in &file.decls {
            items.push(Item {
                kind: ItemKind::Decl,
                start: decl.span.start,
                elements: Vec::new(),
            });
        }
        items
    }

    /// The printed lines of an output: one line, or, when comments sit inside it, one line per
    /// source line, continuation lines one level deeper (ADR 0020 rules 2, 3 and 9). In edition
    /// 0.4 a comment at its end keeps its source line breaks too, and a line without comments
    /// wraps at its separators (ADR 0125 rules 1 to 4, amendment of 2026-10-25).
    fn code_elements(&self, output: &Output) -> Vec<(Key, Element)> {
        // A comment inside the line keeps its source line breaks (ADR 0020 rule 2). In edition
        // 0.4 so does a comment at its end, so that a comment after a wrapped call never joins
        // the call back into one line (ADR 0125 rule 4).
        let keeps_breaks =
            !output.inside.is_empty() || (self.soft_wrap && output.trailing.is_some());
        // The tokens in printing order, and where each logical line after the first starts in
        // it. Lines that rule 4 merges are joined: the breaks kept are those inside a logical
        // line, never the ones a merge removes (#2661). In editions 0.1 and 0.2 a comment inside
        // the line blocks every merge and every reordering already (`rewrite.rs`). From edition
        // 0.3 a line with kept breaks is printed by `kept_lines`, which reorders a constructor
        // by ADR 0020's amendment of 2026-12-04, item 3; this sequence then serves only lines
        // without kept breaks.
        let mut sequence = Vec::new();
        let mut joins = Vec::new();
        for line in self
            .lines
            .get(output.first_line..=output.last_line)
            .unwrap_or_default()
        {
            if !sequence.is_empty() {
                joins.push(sequence.len());
            }
            self.emit(line.first, line.last, keeps_breaks, &mut sequence);
        }
        // Each physical line: its source line and its text.
        let mut physical: Vec<(usize, String)> = Vec::new();
        let mut spacer: Option<Spacer> = None;
        let mut previous: Option<&TokenKind> = None;
        for (position, &index) in sequence.iter().enumerate() {
            let Some(token) = self.tokens.get(index) else {
                continue;
            };
            let line = self.source.line(token.span.start);
            let space = match (previous, spacer.as_mut()) {
                (Some(previous), Some(spacer)) => spacer.space(previous, &token.kind),
                _ => {
                    spacer = Some(Spacer::new(&token.kind, self.interner));
                    false
                }
            };
            let breaks = keeps_breaks
                && !joins.contains(&position)
                && physical.last().is_some_and(|(last, _)| *last != line);
            match physical.last_mut() {
                Some((last, text)) if !breaks => {
                    // A merged line continues on the source line of its last token, where the
                    // next break is measured from.
                    *last = line;
                    if space {
                        text.push(' ');
                    }
                    text.push_str(self.token_text(index));
                }
                _ => physical.push((line, self.token_text(index).to_owned())),
            }
            previous = Some(&token.kind);
        }
        for &comment in &output.inside {
            let line = self.source.line(self.comment_start(comment));
            match physical.iter_mut().find(|(source, _)| *source == line) {
                Some((_, text)) => {
                    text.push(' ');
                    text.push_str(self.comment_text(comment));
                }
                None => physical.push((line, self.comment_text(comment).to_owned())),
            }
        }
        physical.sort_by_key(|(line, _)| *line);
        if let (Some(comment), Some((_, text))) = (output.trailing, physical.last_mut()) {
            text.push(' ');
            text.push_str(self.comment_text(comment));
        }
        let blank = self.source.blank_before(self.source.line(output.start));
        // Edition 0.4: a line without comments wraps at its separators (ADR 0125). Without a
        // comment, `physical` is one line. From edition 0.3, a line with kept breaks is printed
        // token by token, so that a constructor out of order is reordered on it (ADR 0020,
        // amendment of 2026-12-04, items 1 and 3).
        let wrapped = if self.soft_wrap && !keeps_breaks {
            self.wrap(output.depth, &sequence)
        } else if self.strict && keeps_breaks {
            Some(
                self.kept_lines(output)
                    .into_iter()
                    .enumerate()
                    .map(|(rank, text)| (text, output.depth + usize::from(rank > 0)))
                    .collect(),
            )
        } else {
            None
        };
        let printed: Vec<(String, usize)> = match wrapped {
            Some(lines) => lines,
            None => physical
                .into_iter()
                .enumerate()
                .map(|(rank, (_, text))| (text, output.depth + usize::from(rank > 0)))
                .collect(),
        };
        printed
            .into_iter()
            .enumerate()
            .map(|(rank, (text, depth))| {
                let element = Element {
                    depth,
                    blank: if rank == 0 { blank } else { 0 },
                    equals: output.equals,
                    text,
                };
                ((output.start, 1, rank), element)
            })
            .collect()
    }

    /// The printed lines of the logical line `sequence`, which holds no comment, at `depth`,
    /// wrapped at its separators (ADR 0125, amendment of 2026-10-25), or `None` when it fits
    /// within [`WIDTH`] or has no separator. Each token is read once, so building the pieces is
    /// linear in the line's length; [`break_line`] is too.
    fn wrap(&self, depth: usize, sequence: &[usize]) -> Option<Vec<(String, usize)>> {
        let mut pieces = Vec::with_capacity(sequence.len());
        let mut spacer: Option<Spacer> = None;
        let mut previous: Option<&TokenKind> = None;
        // The delimiter groups open at this token, outermost first, by id.
        let mut open: Vec<usize> = Vec::new();
        let mut groups = 0usize;
        let mut interpolation = 0usize;
        for &index in sequence {
            // INVARIANT: `emit` gives indices of `self.tokens` only; a missing token would print
            // nothing in `code_elements` either.
            let Some(token) = self.tokens.get(index) else {
                continue;
            };
            let space = match (previous, spacer.as_mut()) {
                (Some(previous), Some(spacer)) => spacer.space(previous, &token.kind),
                _ => {
                    spacer = Some(Spacer::new(&token.kind, self.interner));
                    false
                }
            };
            previous = Some(&token.kind);
            let role = match token.kind {
                TokenKind::InterpStart => {
                    interpolation += 1;
                    Role::Plain
                }
                TokenKind::InterpEnd => {
                    interpolation = interpolation.saturating_sub(1);
                    Role::Plain
                }
                // A text literal holds no line break, so nothing inside an interpolation wraps,
                // and its brackets balance on their own.
                _ if interpolation > 0 => Role::Plain,
                TokenKind::LParen | TokenKind::LBracket => {
                    open.push(groups);
                    groups += 1;
                    Role::Plain
                }
                TokenKind::RParen | TokenKind::RBracket => match open.pop() {
                    Some(group) => Role::Close {
                        group,
                        level: open.len() + 1,
                    },
                    None => Role::Plain,
                },
                TokenKind::Comma => match open.last() {
                    Some(&group) => Role::Separator {
                        group,
                        level: open.len(),
                    },
                    None => Role::Plain,
                },
                _ => Role::Plain,
            };
            let text = self.token_text(index);
            pieces.push(Piece {
                text,
                space,
                width: text.chars().count(),
                role,
            });
        }
        break_line(&pieces, groups, depth, &mut 0)
    }

    /// Appends the tokens `first..=last` in printing order: dropped tokens left out and
    /// regions in canonical order. When the source line breaks are kept (`keeps_breaks`), a
    /// region that spans more than one source line keeps its source order (#2661).
    fn emit(&self, first: usize, last: usize, keeps_breaks: bool, sequence: &mut Vec<usize>) {
        self.emit_part(first, last, None, keeps_breaks, sequence);
    }

    /// Like [`Self::emit`], inside the region that starts at `expanding`, whose first part
    /// starts at the same token and must not expand it again.
    fn emit_part(
        &self,
        first: usize,
        last: usize,
        expanding: Option<usize>,
        keeps_breaks: bool,
        sequence: &mut Vec<usize>,
    ) {
        let mut index = first;
        while index <= last {
            if self.rewrites.dropped.contains(&index) {
                index += 1;
                continue;
            }
            if let Some(region) = self
                .rewrites
                .regions
                .get(&index)
                .filter(|_| expanding != Some(index))
                .filter(|region| {
                    !keeps_breaks
                        || self.source.line(self.start_of(index))
                            == self.source.line(self.start_of(region.last))
                })
            {
                for (position, &(low, high)) in region.parts.iter().enumerate() {
                    if let Some(&comma) = position
                        .checked_sub(1)
                        .and_then(|separator| region.separators.get(separator))
                    {
                        sequence.push(comma);
                    }
                    self.emit_part(low, high, Some(index), keeps_breaks, sequence);
                }
                index = region.last + 1;
                continue;
            }
            sequence.push(index);
            index += 1;
        }
    }

    /// The printed lines of `output`, a line with kept breaks of edition 0.3 or later: its
    /// tokens and comments on their source lines, as rule 2 and rule 9 keep them, with every
    /// region in canonical order. A constructor whose parentheses sit on one source line is
    /// reordered in place; any other is printed one argument per line (ADR 0020, amendment of
    /// 2026-12-04, item 3). The comment at its end ends its last line. Each token and comment
    /// is printed once; finding the owner of a comment is a binary search: O(t + c log t).
    fn kept_lines(&self, output: &Output) -> Vec<String> {
        let mut printer = Printer::new();
        let mut first = true;
        for line in self
            .lines
            .get(output.first_line..=output.last_line)
            .unwrap_or_default()
        {
            // A merged line joins the one before it (ADR 0020 rule 4): no break there.
            if !first {
                printer.source_line = Some(self.source.line(self.start_of(line.first)));
            }
            first = false;
            self.walk(line.first, line.last, None, &mut printer);
        }
        if let Some(comment) = output.trailing {
            printer.comment(self.comment_text(comment));
        }
        printer.lines.retain(|line| !line.is_empty());
        printer.lines
    }

    /// Prints the tokens `first..=last` with the comments between them, breaking where the
    /// source breaks, and every region in canonical order. `expanding` is the region whose first
    /// part starts at `first` and must not expand again.
    fn walk(&self, first: usize, last: usize, expanding: Option<usize>, printer: &mut Printer<'a>) {
        let mut index = first;
        // The end of the last token walked in source order: the comments after it and before
        // the next token are printed before that token.
        let mut previous_end: Option<usize> = None;
        while index <= last {
            let Some(token) = self.tokens.get(index) else {
                break;
            };
            if is_layout(&token.kind) || self.rewrites.dropped.contains(&index) {
                index += 1;
                continue;
            }
            let region = self
                .rewrites
                .regions
                .get(&index)
                .filter(|_| expanding != Some(index));
            // The comments inside a constructor printed one argument per line are its own.
            if let Some(end) = previous_end
                && region.is_none_or(|region| self.splits(index, region).is_none())
            {
                self.comments_between(end, token.span.start, printer);
            }
            if let Some(region) = region
                && let Some(next) = self.walk_region(index, region, printer)
            {
                previous_end = Some(self.end_of(next - 1));
                index = next;
                continue;
            }
            self.print_token(index, printer);
            previous_end = Some(token.span.end);
            index += 1;
        }
    }

    /// Prints the token `index`, on a new line when its source line differs from the last one
    /// printed (ADR 0020 rule 2).
    fn print_token(&self, index: usize, printer: &mut Printer<'a>) {
        let Some(token) = self.tokens.get(index) else {
            return;
        };
        let line = self.source.line(token.span.start);
        if printer.source_line.is_some_and(|previous| previous != line) {
            printer.newline();
        }
        printer.token(&token.kind, self.token_text(index), self.interner);
        printer.source_line = Some(line);
    }

    /// Prints the comments that start in `start..end`, each on its source line.
    fn comments_between(&self, start: usize, end: usize, printer: &mut Printer<'_>) {
        let from = self
            .comments
            .partition_point(|comment| comment.span.start < start);
        for (index, comment) in self.comments.iter().enumerate().skip(from) {
            if comment.span.start >= end {
                break;
            }
            let line = self.source.line(comment.span.start);
            if printer.source_line.is_some_and(|previous| previous != line) {
                printer.newline();
            }
            printer.comment(self.comment_text(index));
            printer.source_line = Some(line);
        }
    }

    /// Prints the region that starts at the token `index`, and returns the token after what it
    /// printed, or `None` when the region is printed as the source has it: an import whose
    /// names span source lines keeps their order (#2661, una#2664).
    fn walk_region(
        &self,
        index: usize,
        region: &Region,
        printer: &mut Printer<'a>,
    ) -> Option<usize> {
        match self.splits(index, region) {
            Some((opener, closer)) => {
                self.one_argument_per_line(index, region, opener, closer, printer);
                Some(closer + 1)
            }
            None if self.one_line(index, region.last) => {
                // In place: the region's tokens sit on one source line, with no comment
                // between them.
                for (position, &(low, high)) in region.parts.iter().enumerate() {
                    if let Some(&comma) = position
                        .checked_sub(1)
                        .and_then(|separator| region.separators.get(separator))
                    {
                        self.print_token(comma, printer);
                    }
                    self.walk(low, high, Some(index), printer);
                }
                Some(region.last + 1)
            }
            None => None,
        }
    }

    /// Whether the tokens `from` and `to` start on one source line.
    fn one_line(&self, from: usize, to: usize) -> bool {
        self.source.line(self.start_of(from)) == self.source.line(self.start_of(to))
    }

    /// The opener and the closer of the constructor whose arguments are the region at `index`,
    /// when it is printed one argument per line: its parentheses sit on two source lines, or a
    /// comment lies between them (ADR 0020, amendment of 2026-12-04, item 3). A comment runs to
    /// the end of its line, so one between them puts them on two lines.
    fn splits(&self, index: usize, region: &Region) -> Option<(usize, usize)> {
        if !region.constructor {
            return None;
        }
        let opener = self.code_before(index)?;
        let closer = self.code_after(region.last)?;
        let parenthesized = matches!(
            self.tokens.get(opener).map(|t| &t.kind),
            Some(TokenKind::LParen)
        ) && matches!(
            self.tokens.get(closer).map(|t| &t.kind),
            Some(TokenKind::RParen)
        );
        (parenthesized && !self.one_line(opener, closer)).then_some((opener, closer))
    }

    /// Prints the constructor whose arguments are the region at `index`, between the tokens
    /// `opener` and `closer`, one argument per line in the order of its fields, each with the
    /// comments it owns (ADR 0020, amendment of 2026-12-04, items 2 and 3). The opener is
    /// printed already; this prints through the closer.
    fn one_argument_per_line(
        &self,
        index: usize,
        region: &Region,
        opener: usize,
        closer: usize,
        printer: &mut Printer<'a>,
    ) {
        // The arguments in source order, each with its range: its tokens and, but for the
        // last, the comma after it (item 2).
        let mut source: Vec<(usize, usize)> = region.parts.clone();
        source.sort_unstable();
        let count = source.len();
        let range_end =
            |position: usize, high: usize| region.separators.get(position).copied().unwrap_or(high);
        let owner = |token: usize| {
            let position = source
                .partition_point(|&(low, _)| low <= token)
                .checked_sub(1)?;
            let (_, high) = *source.get(position)?;
            (token <= range_end(position, high)).then_some(position)
        };
        let mut opener_comment = None;
        let mut before: Vec<Vec<usize>> = vec![Vec::new(); count];
        let mut after: Vec<Vec<usize>> = vec![Vec::new(); count];
        let mut closing = Vec::new();
        let (start, end) = (self.end_of(opener), self.start_of(closer));
        let from = self
            .comments
            .partition_point(|comment| comment.span.start < start);
        for (comment, item) in self.comments.iter().enumerate().skip(from) {
            let offset = item.span.start;
            if offset >= end {
                break;
            }
            // A comment between an argument's first and last tokens is part of its text.
            let inside = source
                .iter()
                .any(|&(low, high)| self.start_of(low) < offset && offset < self.end_of(high));
            if inside {
                continue;
            }
            let line = self.source.line(offset);
            let previous = self
                .token_before(offset)
                .filter(|&token| self.source.line(self.start_of(token)) == line);
            match previous {
                // An end-of-line comment belongs to the range of the token before it.
                Some(token) if token == opener => opener_comment = Some(comment),
                // The ranges tile the tokens between the parentheses, so every token has an
                // owner; a comment is never dropped, so one without would go before the closer.
                Some(token) => match owner(token).and_then(|position| after.get_mut(position)) {
                    Some(owned) => owned.push(comment),
                    None => closing.push(comment),
                },
                // A comment line belongs to the range of the token after it.
                None => match self.code_from(offset) {
                    Some(token) if token == closer => closing.push(comment),
                    Some(token) => {
                        match owner(token).and_then(|position| before.get_mut(position)) {
                            Some(owned) => owned.push(comment),
                            None => closing.push(comment),
                        }
                    }
                    None => closing.push(comment),
                },
            }
        }
        if let Some(comment) = opener_comment {
            printer.comment(self.comment_text(comment));
        }
        printer.newline();
        let mut last_commented = false;
        for (position, &(low, high)) in region.parts.iter().enumerate() {
            let Some(own) = source.iter().position(|&(first, _)| first == low) else {
                continue;
            };
            for &comment in before.get(own).into_iter().flatten() {
                printer.newline();
                printer.comment(self.comment_text(comment));
            }
            printer.newline();
            printer.source_line = Some(self.source.line(self.start_of(low)));
            self.walk(low, high, Some(index), printer);
            if position + 1 < count
                && let Some(&comma) = region.separators.get(position)
                && let Some(token) = self.tokens.get(comma)
            {
                printer.token(&token.kind, self.token_text(comma), self.interner);
            }
            let comments = after.get(own).map(Vec::as_slice).unwrap_or_default();
            for (rank, &comment) in comments.iter().enumerate() {
                if rank > 0 {
                    printer.newline();
                }
                printer.comment(self.comment_text(comment));
            }
            last_commented = !comments.is_empty();
            if position + 1 < count {
                printer.newline();
            }
        }
        if last_commented || !closing.is_empty() {
            for &comment in &closing {
                printer.newline();
                printer.comment(self.comment_text(comment));
            }
            printer.newline();
        }
        if let Some(token) = self.tokens.get(closer) {
            printer.token(&token.kind, self.token_text(closer), self.interner);
        }
        printer.source_line = Some(self.source.line(self.start_of(closer)));
    }

    /// The last token before `index` that is not layout.
    fn code_before(&self, index: usize) -> Option<usize> {
        let position = self.code_tokens.partition_point(|&token| token < index);
        self.code_tokens.get(position.checked_sub(1)?).copied()
    }

    /// The first token after `index` that is not layout.
    fn code_after(&self, index: usize) -> Option<usize> {
        let position = self.code_tokens.partition_point(|&token| token <= index);
        self.code_tokens.get(position).copied()
    }

    /// The first token that is not layout and starts at or after `offset`.
    fn code_from(&self, offset: usize) -> Option<usize> {
        let position = self
            .code_tokens
            .partition_point(|&token| self.start_of(token) < offset);
        self.code_tokens.get(position).copied()
    }

    /// Prints the items with the blank lines of ADR 0020 rule 8.
    fn print(items: &[Item]) -> String {
        let mut out = String::new();
        let mut previous: Option<&ItemKind> = None;
        for item in items {
            let mut before: Option<&Element> = None;
            for (_, element) in &item.elements {
                let blank = match (before, previous) {
                    (None, None) => 0,
                    (None, Some(ItemKind::Import(_)))
                        if matches!(item.kind, ItemKind::Import(_)) =>
                    {
                        0
                    }
                    (None, Some(_)) if item.kind == ItemKind::End => element.blank.min(1),
                    (None, Some(_)) => 1,
                    (Some(before), _) => {
                        if before.equals || element.equals || element.depth > before.depth {
                            0
                        } else {
                            element.blank.min(1)
                        }
                    }
                };
                for _ in 0..blank {
                    out.push('\n');
                }
                out.push_str(&"  ".repeat(element.depth));
                out.push_str(&element.text);
                out.push('\n');
                before = Some(element);
            }
            if !item.elements.is_empty() {
                previous = Some(&item.kind);
            }
        }
        out
    }
}

/// Breaks the logical line `pieces`, at indentation level `depth`, whose groups are numbered
/// `0..groups`, into printed lines with their indentation levels (ADR 0125, amendment of
/// 2026-10-25), or gives `None` when it fits within [`WIDTH`] or has no separator. `work`
/// counts the pieces examined.
///
/// A printed line starts at the start of the logical line, after a chosen separator, or at the
/// closer of a wrapped group, and runs to the closer of the next wrapped group or to the end of
/// the logical line: its measured text is all of that, closers and the tail after the last
/// separator included, plus two scalars per indentation level. When that is wider than
/// [`WIDTH`], the line ends instead at a separator: the outermost one (the lowest level) whose
/// line up to and including it fits, the latest such one on a tie, and, when none fits, the
/// first one. Its group is then wrapped. A line after a separator of level `l` is indented
/// `depth + l`; the closer of a wrapped group of level `l` starts a line indented
/// `depth + l - 1`, that of its opener's line when no outer group wraps.
///
/// Every token of a file without errors is at least one scalar wide, so the scan of a line
/// stops at most [`WIDTH`] + 1 pieces after the start of the line or at the separator it
/// chooses, and the next line reads again only the pieces past that separator: at most
/// `n + (WIDTH + 2) * lines` pieces for `n` pieces, linear in the length of the line, with
/// [`WIDTH`] a constant.
fn break_line(
    pieces: &[Piece<'_>],
    groups: usize,
    depth: usize,
    work: &mut usize,
) -> Option<Vec<(String, usize)>> {
    // `before[i]`: the width of the pieces before piece `i`, each with its space.
    let mut before = Vec::with_capacity(pieces.len() + 1);
    let mut total = 0usize;
    before.push(total);
    for piece in pieces {
        total += piece.width + usize::from(piece.space);
        before.push(total);
    }
    // The width of the pieces `first..=last` printed on one line, without the space before
    // `first`.
    let span = |first: usize, last: usize| -> usize {
        let start = before.get(first).copied().unwrap_or(total);
        let end = before.get(last + 1).copied().unwrap_or(total);
        let space = pieces.get(first).is_some_and(|piece| piece.space);
        end.saturating_sub(start).saturating_sub(usize::from(space))
    };
    let last = pieces.len().checked_sub(1)?;
    let separated = pieces
        .iter()
        .any(|piece| matches!(piece.role, Role::Separator { .. }));
    if !separated || 2 * depth + span(0, last) <= WIDTH {
        return None;
    }
    // Whether each group is wrapped: one of its separators ended a line.
    let mut wrapped = vec![false; groups];
    let mut lines = Vec::new();
    let mut start = 0;
    let mut indent = depth;
    while let Some(first) = pieces.get(start) {
        if let Role::Close { level, .. } = first.role
            && closes_wrapped(first.role, &wrapped)
        {
            indent = depth + level - 1;
        }
        // Where the line ends unless it breaks: the closer of the next wrapped group, or the
        // end of the logical line.
        let mut end = pieces.len();
        // Separators as (piece, group, level): the outermost latest one that fits, and the
        // first one.
        let mut best: Option<(usize, usize, usize)> = None;
        let mut first_separator: Option<(usize, usize, usize)> = None;
        let mut over = false;
        let mut index = start;
        while let Some(piece) = pieces.get(index) {
            *work += 1;
            if index > start && closes_wrapped(piece.role, &wrapped) {
                end = index;
                break;
            }
            // Widths only grow along the line: once past the target, no later separator fits.
            if 2 * indent + span(start, index) > WIDTH {
                over = true;
                if first_separator.is_some() {
                    break;
                }
            }
            if let Role::Separator { group, level } = piece.role {
                let candidate = (index, group, level);
                if first_separator.is_none() {
                    first_separator = Some(candidate);
                }
                if over {
                    break;
                }
                if best.is_none_or(|(_, _, outer)| level <= outer) {
                    best = Some(candidate);
                }
            }
            index += 1;
        }
        let chosen = if over { best.or(first_separator) } else { None };
        match chosen {
            Some((separator, group, level)) => {
                if let Some(flag) = wrapped.get_mut(group) {
                    *flag = true;
                }
                lines.push((render(pieces, start, separator + 1), indent));
                start = separator + 1;
                indent = depth + level;
            }
            None => {
                lines.push((render(pieces, start, end), indent));
                start = end;
            }
        }
    }
    Some(lines)
}

/// Whether `role` is the closer of a wrapped group.
fn closes_wrapped(role: Role, wrapped: &[bool]) -> bool {
    matches!(role, Role::Close { group, .. } if wrapped.get(group).copied().unwrap_or(false))
}

/// The pieces `first..end` printed on one line.
fn render(pieces: &[Piece<'_>], first: usize, end: usize) -> String {
    let mut line = String::new();
    for (index, piece) in pieces.iter().enumerate().take(end).skip(first) {
        if index > first && piece.space {
            line.push(' ');
        }
        line.push_str(piece.text);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::{Piece, Role, WIDTH, break_line};

    /// `f(x0, x1, ...)` with `n` arguments: its pieces and its number of groups.
    fn long_list(n: usize) -> (Vec<Piece<'static>>, usize) {
        let mut pieces = vec![
            Piece {
                text: "f",
                space: false,
                width: 1,
                role: Role::Plain,
            },
            Piece {
                text: "(",
                space: false,
                width: 1,
                role: Role::Plain,
            },
        ];
        for index in 0..n {
            pieces.push(Piece {
                text: "item",
                space: index > 0,
                width: 4,
                role: Role::Plain,
            });
            if index + 1 < n {
                pieces.push(Piece {
                    text: ",",
                    space: false,
                    width: 1,
                    role: Role::Separator { group: 0, level: 1 },
                });
            }
        }
        pieces.push(Piece {
            text: ")",
            space: false,
            width: 1,
            role: Role::Close { group: 0, level: 1 },
        });
        (pieces, 1)
    }

    /// `f(a, f(a, ... f(a, b) ...))` nested `n` deep: its pieces and its number of groups.
    fn deep_nesting(n: usize) -> (Vec<Piece<'static>>, usize) {
        let mut pieces = Vec::new();
        for level in 1..=n {
            pieces.push(Piece {
                text: "f",
                space: level > 1,
                width: 1,
                role: Role::Plain,
            });
            pieces.push(Piece {
                text: "(",
                space: false,
                width: 1,
                role: Role::Plain,
            });
            pieces.push(Piece {
                text: "a",
                space: false,
                width: 1,
                role: Role::Plain,
            });
            pieces.push(Piece {
                text: ",",
                space: false,
                width: 1,
                role: Role::Separator {
                    group: level - 1,
                    level,
                },
            });
        }
        pieces.push(Piece {
            text: "b",
            space: true,
            width: 1,
            role: Role::Plain,
        });
        for level in (1..=n).rev() {
            pieces.push(Piece {
                text: ")",
                space: false,
                width: 1,
                role: Role::Close {
                    group: level - 1,
                    level,
                },
            });
        }
        (pieces, n)
    }

    /// The pieces examined to break `pieces`, and the printed lines.
    fn counted(pieces: &[Piece<'_>], groups: usize) -> (usize, Vec<(String, usize)>) {
        let mut work = 0;
        let lines = break_line(pieces, groups, 0, &mut work).unwrap();
        (work, lines)
    }

    #[test]
    fn breaking_a_line_examines_a_linear_number_of_pieces() {
        // ADR 0125 rule 6, amendment of 2026-10-25: counted work, not wall-clock time. Each
        // shape at 16 times the size takes at most 16 times the work, and never more than the
        // bound `n + (WIDTH + 2) * lines` that the scan guarantees.
        for shape in [long_list, deep_nesting] {
            let mut previous: Option<(usize, usize)> = None;
            for size in [256, 4_096, 65_536] {
                let (pieces, groups) = shape(size);
                let (work, lines) = counted(&pieces, groups);
                assert!(
                    work <= pieces.len() + (WIDTH + 2) * lines.len(),
                    "{work} pieces examined for {} pieces in {} lines",
                    pieces.len(),
                    lines.len()
                );
                let printed: usize = lines.iter().map(|(text, _)| text.len()).sum();
                assert!(printed <= pieces.len() * 5, "{printed}");
                if let Some((small, small_pieces)) = previous {
                    assert!(
                        work * small_pieces <= small * pieces.len() * 2,
                        "work grew from {small} to {work}"
                    );
                }
                previous = Some((work, pieces.len()));
            }
        }
    }

    #[test]
    fn a_long_list_fills_its_lines_and_closes_at_its_opener() {
        let (pieces, groups) = long_list(100);
        let (_, lines) = counted(&pieces, groups);
        assert!(
            lines
                .iter()
                .all(|(text, depth)| 2 * depth + text.chars().count() <= WIDTH)
        );
        assert_eq!(lines.first().map(|(_, depth)| *depth), Some(0));
        assert_eq!(lines.last(), Some(&(")".to_owned(), 0)));
        assert!(
            lines
                .iter()
                .skip(1)
                .rev()
                .skip(1)
                .all(|(_, depth)| *depth == 1)
        );
    }

    #[test]
    fn deep_nesting_breaks_the_outermost_group_first() {
        // Each line ends at its outermost separator that fits, so the next line holds the next
        // level, one level deeper, until the rest fits; then every wrapped group closes on a
        // line of its own, at its opener's level.
        let (pieces, groups) = deep_nesting(30);
        let (_, lines) = counted(&pieces, groups);
        let innermost = format!("{}b{}", "f(a, ".repeat(9), ")".repeat(9));
        let expected: Vec<(String, usize)> = (0..21)
            .map(|level| ("f(a,".to_owned(), level))
            .chain(std::iter::once((innermost, 21)))
            .chain((0..21).rev().map(|level| (")".to_owned(), level)))
            .collect();
        assert_eq!(lines, expected);
    }
}
