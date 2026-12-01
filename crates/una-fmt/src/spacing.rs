//! Spacing between the tokens of a line (ADR 0020, rule 3).

use una_syntax::{Interner, Keyword, TokenKind};

/// Whether a token ends an operand, which makes a following `-` binary.
fn ends_operand(kind: &TokenKind) -> bool {
    match kind {
        TokenKind::LowerIdent(_)
        | TokenKind::UpperIdent(_)
        | TokenKind::Reserved(_)
        | TokenKind::CapRef(_)
        | TokenKind::Int(_)
        | TokenKind::Float(_)
        | TokenKind::TextEnd
        | TokenKind::RParen
        | TokenKind::RBracket => true,
        TokenKind::Keyword(keyword) => matches!(
            keyword,
            Keyword::True
                | Keyword::False
                | Keyword::Unit
                | Keyword::Result
                | Keyword::It
                | Keyword::Error
        ),
        _ => false,
    }
}

fn is_level(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Keyword(
            Keyword::Public
                | Keyword::Internal
                | Keyword::Confidential
                | Keyword::Secret
                | Keyword::Restricted
        )
    )
}

/// The spacing context of one line.
pub(crate) struct Spacer<'a> {
    /// The names of the line's words, to recognize its contextual keywords.
    interner: &'a Interner,
    /// Whether the line is an import, which keeps a space before its `(`.
    import: bool,
    /// Whether the previous token is a unary `-`.
    unary: bool,
    /// Whether the token before the previous one ends an operand.
    before_operand: bool,
    /// Whether the token before the previous one is `for`.
    before_for: bool,
}

impl<'a> Spacer<'a> {
    /// The context of a line starting with `first`.
    pub(crate) fn new(first: &TokenKind, interner: &'a Interner) -> Spacer<'a> {
        Spacer {
            interner,
            import: matches!(first, TokenKind::Keyword(Keyword::Import)),
            unary: matches!(first, TokenKind::Minus),
            before_operand: false,
            before_for: false,
        }
    }

    /// Whether one space separates `previous` from `next`, the next token of the line.
    pub(crate) fn space(&mut self, previous: &TokenKind, next: &TokenKind) -> bool {
        let space = self.decide(previous, next);
        let operand = ends_operand(previous) && !self.introduces_operand(previous);
        self.unary = matches!(next, TokenKind::Minus) && !operand;
        self.before_operand = operand;
        self.before_for = matches!(previous, TokenKind::Keyword(Keyword::For));
        space
    }

    /// Whether `previous`, a word the lexer gives as a name, is a contextual keyword followed
    /// by an expression (`spec/01 §5`), so that a `-` after it is unary: `until` right after
    /// `for` (`spec/26 §4`), and `decreases` (`spec/26 §4`), `within` (`spec/26 §7`, `spec/27
    /// §5`) and `most` (`spec/27 §7`) right after an operand, where a name cannot stand. Each
    /// word elsewhere is a name, an operand. O(1) per token.
    fn introduces_operand(&self, previous: &TokenKind) -> bool {
        let TokenKind::LowerIdent(word) = previous else {
            return false;
        };
        match self.interner.resolve(*word) {
            "until" => self.before_for,
            "decreases" | "within" | "most" => self.before_operand,
            _ => false,
        }
    }

    fn decide(&self, previous: &TokenKind, next: &TokenKind) -> bool {
        use TokenKind as T;
        match (previous, next) {
            // Inside a text literal, outside its interpolations.
            (T::TextStart | T::TextChunk(_), _) | (_, T::TextChunk(_) | T::TextEnd) => false,
            (T::InterpEnd, T::InterpStart) | (_, T::InterpStart) => false,
            (T::InterpStart, _) | (_, T::InterpEnd) => false,
            (T::LParen | T::LBracket | T::Dot, _) => false,
            (_, T::RParen | T::RBracket | T::Comma | T::Colon | T::Dot) => false,
            (T::DotDot | T::DotDotLt, _) | (_, T::DotDot | T::DotDotLt) => false,
            (T::Minus, T::Minus) => true,
            (T::Minus, _) if self.unary => false,
            (T::LowerIdent(_), T::LParen) if self.import => true,
            (
                T::LowerIdent(_)
                | T::UpperIdent(_)
                | T::Reserved(_)
                | T::RParen
                | T::RBracket
                | T::Keyword(Keyword::Fn | Keyword::Checked | Keyword::Old),
                T::LParen,
            ) => false,
            (T::LowerIdent(_) | T::UpperIdent(_) | T::Reserved(_), T::LBracket) => false,
            // A narrowed rebinding, `@x = @y[ops]` (edition 0.3).
            (T::CapRef(_), T::LBracket) => false,
            (level, T::LBracket) if is_level(level) => false,
            _ => true,
        }
    }
}
