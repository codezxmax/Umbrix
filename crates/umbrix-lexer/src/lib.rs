pub mod token;

pub use token::{Token, TokenKind};
use umbrix_ast::{Diagnostic, DiagnosticKind, Span};

/// Private sentinel chars for escaped braces inside template strings.
pub const ESCAPED_LBRACE: char = '\u{E000}';
pub const ESCAPED_RBRACE: char = '\u{E001}';

pub struct Lexer<'a> {
    source: &'a str,
    chars: Vec<(usize, char)>,
    pos: usize,
    line: usize,
    col: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            source,
            chars: source.char_indices().collect(),
            pos: 0,
            line: 1,
            col: 1,
        }
    }

    pub fn tokenize(source: &'a str) -> Result<Vec<Token>, Vec<Diagnostic>> {
        let mut lexer = Lexer::new(source);
        lexer.lex_all()
    }

    pub fn lex_all(&mut self) -> Result<Vec<Token>, Vec<Diagnostic>> {
        let mut tokens = Vec::new();
        let mut errors = Vec::new();

        loop {
            self.skip_whitespace_and_comments(&mut errors);
            if self.is_eof() {
                let end = self.source.len();
                tokens.push(Token::new(
                    TokenKind::Eof,
                    Span::new(end, end, self.line, self.col),
                ));
                break;
            }

            match self.next_token() {
                Ok(tok) => tokens.push(tok),
                Err(diag) => errors.push(diag),
            }
        }

        if errors.is_empty() {
            Ok(tokens)
        } else {
            Err(errors)
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).map(|&(_, c)| c)
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).map(|&(_, c)| c)
    }

    fn current_byte_offset(&self) -> usize {
        self.chars
            .get(self.pos)
            .map(|&(idx, _)| idx)
            .unwrap_or(self.source.len())
    }

    fn advance(&mut self) -> Option<(usize, char)> {
        if let Some(&(idx, c)) = self.chars.get(self.pos) {
            self.pos += 1;
            if c == '\n' {
                self.line += 1;
                self.col = 1;
            } else {
                self.col += 1;
            }
            Some((idx, c))
        } else {
            None
        }
    }

    fn skip_whitespace_and_comments(&mut self, errors: &mut Vec<Diagnostic>) {
        loop {
            while let Some(c) = self.peek() {
                if c.is_whitespace() {
                    self.advance();
                } else {
                    break;
                }
            }

            // Umbrix block comment: ### ... ###
            if self.peek() == Some('#')
                && self.peek_at(1) == Some('#')
                && self.peek_at(2) == Some('#')
            {
                let start_offset = self.current_byte_offset();
                let start_line = self.line;
                let start_col = self.col;
                self.advance();
                self.advance();
                self.advance();

                let mut closed = false;
                while !self.is_eof() {
                    if self.peek() == Some('#')
                        && self.peek_at(1) == Some('#')
                        && self.peek_at(2) == Some('#')
                    {
                        self.advance();
                        self.advance();
                        self.advance();
                        closed = true;
                        break;
                    }
                    self.advance();
                }
                if !closed {
                    errors.push(Diagnostic::new(
                        DiagnosticKind::LexError,
                        "Comentario de bloque '###' sin cerrar",
                        Span::new(start_offset, self.current_byte_offset(), start_line, start_col),
                    ));
                }
                continue;
            }

            // Umbrix line comment: # ...
            if self.peek() == Some('#') {
                while let Some(c) = self.peek() {
                    if c == '\n' {
                        break;
                    }
                    self.advance();
                }
                continue;
            }

            break;
        }
    }

    fn next_token(&mut self) -> Result<Token, Diagnostic> {
        let start_offset = self.current_byte_offset();
        let start_line = self.line;
        let start_col = self.col;

        let (_, ch) = self.advance().unwrap();

        let kind = match ch {
            '+' => TokenKind::Plus,
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            '%' => TokenKind::Percent,
            '\\' => TokenKind::Backslash,
            '(' => TokenKind::LParen,
            ')' => TokenKind::RParen,
            '{' => TokenKind::LBrace,
            '}' => TokenKind::RBrace,
            '[' => TokenKind::LBracket,
            ']' => TokenKind::RBracket,
            ',' => TokenKind::Comma,
            ':' => TokenKind::Colon,
            ';' => TokenKind::Semicolon,
            '-' => {
                if self.peek() == Some('>') {
                    self.advance();
                    TokenKind::Arrow
                } else {
                    TokenKind::Minus
                }
            }
            '=' => {
                if self.peek() == Some('=') {
                    self.advance();
                    TokenKind::EqEq
                } else if self.peek() == Some('>') {
                    self.advance();
                    TokenKind::FatArrow
                } else {
                    TokenKind::Eq
                }
            }
            '!' => {
                if self.peek() == Some('=') {
                    self.advance();
                    TokenKind::BangEq
                } else {
                    TokenKind::Bang
                }
            }
            '<' => {
                if self.peek() == Some('=') {
                    self.advance();
                    TokenKind::LtEq
                } else {
                    TokenKind::Lt
                }
            }
            '>' => {
                if self.peek() == Some('=') {
                    self.advance();
                    TokenKind::GtEq
                } else {
                    TokenKind::Gt
                }
            }
            '&' => {
                if self.peek() == Some('&') {
                    self.advance();
                    TokenKind::AndAnd
                } else {
                    return Err(Diagnostic::new(
                        DiagnosticKind::LexError,
                        "Carácter inesperado '&'",
                        Span::new(start_offset, self.current_byte_offset(), start_line, start_col),
                    )
                    .with_hint("¿Quisiste escribir '&&'?"));
                }
            }
            '|' => {
                if self.peek() == Some('>') {
                    self.advance();
                    TokenKind::Pipe
                } else if self.peek() == Some('|') {
                    self.advance();
                    TokenKind::OrOr
                } else {
                    return Err(Diagnostic::new(
                        DiagnosticKind::LexError,
                        "Carácter inesperado '|'",
                        Span::new(start_offset, self.current_byte_offset(), start_line, start_col),
                    )
                    .with_hint("Usa '|>' para pipelines o '||' para OR lógico"));
                }
            }
            '?' => {
                if self.peek() == Some('?') {
                    self.advance();
                    TokenKind::QuestionQuestion
                } else {
                    return Err(Diagnostic::new(
                        DiagnosticKind::LexError,
                        "Carácter inesperado '?'",
                        Span::new(start_offset, self.current_byte_offset(), start_line, start_col),
                    )
                    .with_hint("Usa '??' para valor por defecto (ej. mapa[\"k\"] ?? \"defecto\")"));
                }
            }
            '.' => {
                if self.peek() == Some('.') {
                    self.advance();
                    TokenKind::DotDot
                } else {
                    TokenKind::Dot
                }
            }
            '"' => self.lex_string(start_offset, start_line, start_col)?,
            c if c.is_ascii_digit() => self.lex_number(c, start_offset, start_line, start_col)?,
            c if is_ident_start(c) => self.lex_ident(c),
            other => {
                return Err(Diagnostic::new(
                    DiagnosticKind::LexError,
                    format!("Carácter no reconocido '{}'", other),
                    Span::new(start_offset, self.current_byte_offset(), start_line, start_col),
                ));
            }
        };

        Ok(Token::new(
            kind,
            Span::new(start_offset, self.current_byte_offset(), start_line, start_col),
        ))
    }

    fn lex_string(
        &mut self,
        start_offset: usize,
        start_line: usize,
        start_col: usize,
    ) -> Result<TokenKind, Diagnostic> {
        let mut value = String::new();
        let mut has_interpolation = false;

        while let Some(c) = self.peek() {
            if c == '"' {
                self.advance();
                if has_interpolation {
                    return Ok(TokenKind::TemplateText(value));
                } else {
                    let clean = value
                        .replace(ESCAPED_LBRACE, "{")
                        .replace(ESCAPED_RBRACE, "}");
                    return Ok(TokenKind::Text(clean));
                }
            }
            if c == '\n' {
                return Err(Diagnostic::new(
                    DiagnosticKind::LexError,
                    "Texto sin cerrar antes del salto de línea",
                    Span::new(start_offset, self.current_byte_offset(), start_line, start_col),
                ));
            }
            if c == '\\' {
                self.advance();
                match self.advance().map(|(_, esc)| esc) {
                    Some('n') => value.push('\n'),
                    Some('r') => value.push('\r'),
                    Some('t') => value.push('\t'),
                    Some('\\') => value.push('\\'),
                    Some('"') => value.push('"'),
                    Some('{') => value.push(ESCAPED_LBRACE),
                    Some('}') => value.push(ESCAPED_RBRACE),
                    Some('0') => value.push('\0'),
                    Some(other) => {
                        return Err(Diagnostic::new(
                            DiagnosticKind::LexError,
                            format!("Secuencia de escape desconocida '\\{}'", other),
                            Span::new(
                                start_offset,
                                self.current_byte_offset(),
                                start_line,
                                start_col,
                            ),
                        ));
                    }
                    None => break,
                }
            } else {
                if c == '{' {
                    has_interpolation = true;
                }
                self.advance();
                value.push(c);
            }
        }

        Err(Diagnostic::new(
            DiagnosticKind::LexError,
            "Texto sin cerrar",
            Span::new(start_offset, self.current_byte_offset(), start_line, start_col),
        ))
    }

    fn lex_number(
        &mut self,
        first: char,
        start_offset: usize,
        start_line: usize,
        start_col: usize,
    ) -> Result<TokenKind, Diagnostic> {
        let mut raw = String::new();
        raw.push(first);
        let mut is_float = false;

        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                raw.push(c);
                self.advance();
            } else if c == '_' {
                self.advance();
            } else if c == '.' && !is_float && self.peek_at(1).is_some_and(|n| n.is_ascii_digit()) {
                is_float = true;
                raw.push('.');
                self.advance();
            } else {
                break;
            }
        }

        if is_float {
            raw.parse::<f64>().map(TokenKind::Float).map_err(|_| {
                Diagnostic::new(
                    DiagnosticKind::LexError,
                    format!("Número decimal inválido '{}'", raw),
                    Span::new(start_offset, self.current_byte_offset(), start_line, start_col),
                )
            })
        } else {
            raw.parse::<i64>().map(TokenKind::Int).map_err(|_| {
                Diagnostic::new(
                    DiagnosticKind::LexError,
                    format!("Número entero inválido '{}'", raw),
                    Span::new(start_offset, self.current_byte_offset(), start_line, start_col),
                )
            })
        }
    }

    fn lex_ident(&mut self, first: char) -> TokenKind {
        let mut ident = String::new();
        ident.push(first);

        while let Some(c) = self.peek() {
            if is_ident_continue(c) {
                ident.push(c);
                self.advance();
            } else {
                break;
            }
        }

        match ident.as_str() {
            "_" => TokenKind::Underscore,
            "def" | "fijo" => TokenKind::Def,
            "var" | "dato" => TokenKind::Var,
            "act" | "accion" => TokenKind::Act,
            "give" | "dar" => TokenKind::Give,
            "say" | "decir" => TokenKind::Say,
            "when" | "si" => TokenKind::When,
            "else" | "sino" => TokenKind::Else,
            "loop" | "bucle" => TokenKind::Loop,
            "in" | "en" => TokenKind::In,
            "while" | "mientras" => TokenKind::While,
            "stop" | "parar" => TokenKind::Stop,
            "skip" | "seguir" => TokenKind::Skip,
            "true" | "verdadero" => TokenKind::True,
            "false" | "falso" => TokenKind::False,
            "or" | "si_falla" => TokenKind::Or,
            "shape" | "estructura" => TokenKind::Shape,
            "match" | "segun" => TokenKind::Match,
            "bridge" | "puente" => TokenKind::Bridge,
            "use" | "usar" => TokenKind::Use,
            "spawn" | "paralelo" => TokenKind::Spawn,
            _ => TokenKind::Ident(ident),
        }
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexes_umbrix_keywords_and_pipeline() {
        let src = r#"
            # comentario
            def x = 10
            x |> map(\n => n * 2) |> say
        "#;
        let tokens = Lexer::tokenize(src).expect("should lex");
        let kinds: Vec<TokenKind> = tokens.into_iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            vec![
                TokenKind::Def,
                TokenKind::Ident("x".into()),
                TokenKind::Eq,
                TokenKind::Int(10),
                TokenKind::Ident("x".into()),
                TokenKind::Pipe,
                TokenKind::Ident("map".into()),
                TokenKind::LParen,
                TokenKind::Backslash,
                TokenKind::Ident("n".into()),
                TokenKind::FatArrow,
                TokenKind::Ident("n".into()),
                TokenKind::Star,
                TokenKind::Int(2),
                TokenKind::RParen,
                TokenKind::Pipe,
                TokenKind::Say,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn lexes_template_string_and_block_comment() {
        let src = "### bloque ###\nsay \"Hola {nombre}\"";
        let tokens = Lexer::tokenize(src).expect("should lex");
        assert!(matches!(tokens[0].kind, TokenKind::Say));
        assert!(matches!(tokens[1].kind, TokenKind::TemplateText(_)));
    }
}
