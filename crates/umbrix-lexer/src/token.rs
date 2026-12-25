use std::fmt;
use umbrix_ast::Span;

/// Fragment of an interpolated text.
#[derive(Debug, Clone, PartialEq)]
pub enum TemplatePiece {
    Text(String),
    Expr {
        /// Source code of the expression between braces.
        code: String,
        /// Where it starts, unless the code was escaped: then its columns do not match
        /// the ones of the file.
        at: Option<Span>,
        /// What follows the colon in `{precio:.2}`.
        format: Option<String>,
    },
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
    Null,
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
    Question,         // ?
    QuestionDot,      // ?.
    Bar,              // |
    Dot,              // .
    DotDot,     // ..
    DotDotEq,   // ..=
    DotDotDot,  // ...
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
            TokenKind::Def => write!(f, "fijo"),
            TokenKind::Var => write!(f, "dato"),
            TokenKind::Act => write!(f, "accion"),
            TokenKind::Give => write!(f, "dar"),
            TokenKind::Say => write!(f, "decir"),
            TokenKind::When => write!(f, "si"),
            TokenKind::Else => write!(f, "sino"),
            TokenKind::Loop => write!(f, "bucle"),
            TokenKind::In => write!(f, "en"),
            TokenKind::While => write!(f, "mientras"),
            TokenKind::Stop => write!(f, "parar"),
            TokenKind::Skip => write!(f, "seguir"),
            TokenKind::True => write!(f, "verdadero"),
            TokenKind::False => write!(f, "falso"),
            TokenKind::Null => write!(f, "nulo"),
            TokenKind::Or => write!(f, "si_falla"),
            TokenKind::Shape => write!(f, "estructura"),
            TokenKind::Match => write!(f, "segun"),
            TokenKind::Bridge => write!(f, "puente"),
            TokenKind::Use => write!(f, "usar"),
            TokenKind::Spawn => write!(f, "paralelo"),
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
            TokenKind::Question => write!(f, "?"),
            TokenKind::QuestionDot => write!(f, "?."),
            TokenKind::Bar => write!(f, "|"),
            TokenKind::Dot => write!(f, "."),
            TokenKind::DotDot => write!(f, ".."),
            TokenKind::DotDotEq => write!(f, "..="),
            TokenKind::DotDotDot => write!(f, "..."),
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
    /// A text written right after a name, without a space: `html"<p>{x}</p>"`. The name is
    /// the action that receives it.
    pub is_tagged: bool,
}

impl Token {
    pub fn new(kind: TokenKind, span: Span) -> Self {
        Self {
            kind,
            span,
            is_tagged: false,
        }
    }
}
