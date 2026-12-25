use std::fmt;
use umbrix_ast::Span;

/// Fragment of an interpolated text.
#[derive(Debug, Clone, PartialEq)]
pub enum TemplatePiece {
    Text(String),
    /// Source code of the expression between braces.
    Expr(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Literals
    Int(i64),
    Float(f64),
    Text(String),
    /// Text with `{...}` interpolations
    TemplateText(Vec<TemplatePiece>),
    Ident(String),

    // Original Umbrix Keywords
    Def,
    Var,
    Act,
    Give,
    Say,
    When,
    Else,
    Loop,
    In,
    While,
    Stop,
    Skip,
    True,
    False,
    Or,
    Shape,
    Match,
    Bridge,
    Use,
    Spawn,

    // Operators
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    Eq,
    EqEq,
    Bang,
    BangEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    AndAnd,
    OrOr,
    Arrow,      // ->
    FatArrow,   // =>
    Pipe,             // |>
    QuestionQuestion, // ??
    Dot,              // .
    DotDot,     // ..
    Backslash,  // \
    Underscore, // _

    // Delimiters & Punctuation
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Semicolon,

    Eof,
}

impl fmt::Display for TokenKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenKind::Int(v) => write!(f, "{}", v),
            TokenKind::Float(v) => write!(f, "{}", v),
            TokenKind::Text(s) => write!(f, "\"{}\"", s),
            TokenKind::TemplateText(_) => write!(f, "texto"),
            TokenKind::Ident(s) => write!(f, "{}", s),
            TokenKind::Def => write!(f, "def"),
            TokenKind::Var => write!(f, "var"),
            TokenKind::Act => write!(f, "act"),
            TokenKind::Give => write!(f, "give"),
            TokenKind::Say => write!(f, "say"),
            TokenKind::When => write!(f, "when"),
            TokenKind::Else => write!(f, "else"),
            TokenKind::Loop => write!(f, "loop"),
            TokenKind::In => write!(f, "in"),
            TokenKind::While => write!(f, "while"),
            TokenKind::Stop => write!(f, "stop"),
            TokenKind::Skip => write!(f, "skip"),
            TokenKind::True => write!(f, "true"),
            TokenKind::False => write!(f, "false"),
            TokenKind::Or => write!(f, "or"),
            TokenKind::Shape => write!(f, "shape"),
            TokenKind::Match => write!(f, "match"),
            TokenKind::Bridge => write!(f, "bridge"),
            TokenKind::Use => write!(f, "use"),
            TokenKind::Spawn => write!(f, "spawn"),
            TokenKind::Plus => write!(f, "+"),
            TokenKind::Minus => write!(f, "-"),
            TokenKind::Star => write!(f, "*"),
            TokenKind::Slash => write!(f, "/"),
            TokenKind::Percent => write!(f, "%"),
            TokenKind::PlusEq => write!(f, "+="),
            TokenKind::MinusEq => write!(f, "-="),
            TokenKind::StarEq => write!(f, "*="),
            TokenKind::SlashEq => write!(f, "/="),
            TokenKind::PercentEq => write!(f, "%="),
            TokenKind::Eq => write!(f, "="),
            TokenKind::EqEq => write!(f, "=="),
            TokenKind::Bang => write!(f, "!"),
            TokenKind::BangEq => write!(f, "!="),
            TokenKind::Lt => write!(f, "<"),
            TokenKind::LtEq => write!(f, "<="),
            TokenKind::Gt => write!(f, ">"),
            TokenKind::GtEq => write!(f, ">="),
            TokenKind::AndAnd => write!(f, "&&"),
            TokenKind::OrOr => write!(f, "||"),
            TokenKind::Arrow => write!(f, "->"),
            TokenKind::FatArrow => write!(f, "=>"),
            TokenKind::Pipe => write!(f, "|>"),
            TokenKind::QuestionQuestion => write!(f, "??"),
            TokenKind::Dot => write!(f, "."),
            TokenKind::DotDot => write!(f, ".."),
            TokenKind::Backslash => write!(f, "\\"),
            TokenKind::Underscore => write!(f, "_"),
            TokenKind::LParen => write!(f, "("),
            TokenKind::RParen => write!(f, ")"),
            TokenKind::LBrace => write!(f, "{{"),
            TokenKind::RBrace => write!(f, "}}"),
            TokenKind::LBracket => write!(f, "["),
            TokenKind::RBracket => write!(f, "]"),
            TokenKind::Comma => write!(f, ","),
            TokenKind::Colon => write!(f, ":"),
            TokenKind::Semicolon => write!(f, ";"),
            TokenKind::Eof => write!(f, "fin de archivo"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

impl Token {
    pub fn new(kind: TokenKind, span: Span) -> Self {
        Self { kind, span }
    }
}
