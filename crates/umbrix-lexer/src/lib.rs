pub mod token;

pub use token::{TemplatePiece, Token, TokenKind};
use umbrix_ast::{Diagnostic, DiagnosticKind, Span};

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
            '+' => self.with_eq(TokenKind::PlusEq, TokenKind::Plus),
            '*' => self.with_eq(TokenKind::StarEq, TokenKind::Star),
            '/' => self.with_eq(TokenKind::SlashEq, TokenKind::Slash),
            '%' => self.with_eq(TokenKind::PercentEq, TokenKind::Percent),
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
                    self.with_eq(TokenKind::MinusEq, TokenKind::Minus)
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
            '"' if self.looking_at("\"\"") => {
                let at = Span::new(start_offset, start_offset + 3, start_line, start_col);
                self.lex_multiline(at)?
            }
            '"' => {
                let at = Span::new(start_offset, start_offset + 1, start_line, start_col);
                text_token(self.read_pieces(false, at)?)
            }
            '\'' if self.looking_at("''") => {
                let at = Span::new(start_offset, start_offset + 3, start_line, start_col);
                self.lex_raw_multiline(at)?
            }
            '\'' => {
                return Err(Diagnostic::new(
                    DiagnosticKind::LexError,
                    "Umbrix no usa comillas simples para los textos",
                    Span::new(start_offset, self.current_byte_offset(), start_line, start_col),
                )
                .with_hint("Escribe \"texto\", o '''texto''' para varias líneas tal cual (CSS, JSON...)"));
            }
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

    /// Consumes a following `=` to tell `+=` from `+`.
    fn with_eq(&mut self, compound: TokenKind, simple: TokenKind) -> TokenKind {
        if self.peek() == Some('=') && self.peek_at(1) != Some('=') {
            self.advance();
            compound
        } else {
            simple
        }
    }

    fn looking_at(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(i, c)| self.peek_at(i) == Some(c))
    }

    fn skip_chars(&mut self, n: usize) {
        for _ in 0..n {
            self.advance();
        }
    }

    /// Reads up to the closing quotes, separating literal text from `{...}`.
    fn read_pieces(&mut self, multiline: bool, at: Span) -> Result<Vec<TemplatePiece>, Diagnostic> {
        let fail = |msg: &str| Diagnostic::new(DiagnosticKind::LexError, msg, at);
        let mut pieces = Vec::new();
        let mut text = String::new();
        loop {
            if multiline && self.looking_at("\"\"\"") {
                self.skip_chars(3);
                break;
            }
            let Some((_, c)) = self.advance() else {
                return Err(fail("Texto sin cerrar"));
            };
            match c {
                '"' if !multiline => break,
                '\n' if !multiline => {
                    return Err(fail("Texto sin cerrar antes del salto de línea").with_hint(
                        "Para un texto de varias líneas usa tres comillas: \"\"\"...\"\"\"",
                    ));
                }
                '\\' => match self.advance().map(|(_, esc)| esc) {
                    Some('n') => text.push('\n'),
                    Some('r') => text.push('\r'),
                    Some('t') => text.push('\t'),
                    Some('0') => text.push('\0'),
                    Some(esc @ ('\\' | '"' | '{' | '}')) => text.push(esc),
                    Some(other) => {
                        return Err(fail(&format!(
                            "Secuencia de escape desconocida '\\{}'",
                            other
                        )));
                    }
                    None => return Err(fail("Texto sin cerrar")),
                },
                '{' => {
                    if !text.is_empty() {
                        pieces.push(TemplatePiece::Text(std::mem::take(&mut text)));
                    }
                    let mut code = String::new();
                    self.read_interpolation(&mut code, multiline)
                        .ok_or_else(|| {
                            fail("Interpolación '{...}' sin cerrar en cadena de texto").with_hint(
                                "Si '{' es texto literal (CSS, JSON...), escríbelo como '\\{' y '\\}'",
                            )
                        })?;
                    pieces.push(TemplatePiece::Expr(code));
                }
                other => text.push(other),
            }
        }
        if !text.is_empty() || pieces.is_empty() {
            pieces.push(TemplatePiece::Text(text));
        }
        Ok(pieces)
    }

    /// Copies the code of an interpolation, whose `{` was already consumed, up to its
    /// matching `}`. Texts inside may use plain quotes or, as older programs do, `\"`.
    fn read_interpolation(&mut self, out: &mut String, multiline: bool) -> Option<()> {
        let mut depth = 1;
        loop {
            let (_, c) = self.advance()?;
            match c {
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(());
                    }
                    out.push(c);
                }
                '{' => {
                    depth += 1;
                    out.push(c);
                }
                '"' => {
                    out.push(c);
                    self.copy_quoted(out)?;
                }
                '\\' => match self.peek() {
                    Some('"') => {
                        self.advance();
                        out.push('"');
                        self.copy_escaped_quoted(out)?;
                    }
                    Some('\\') => {
                        self.advance();
                        out.push('\\');
                    }
                    // A lambda: \x => ...
                    _ => out.push('\\'),
                },
                '\n' if !multiline => return None,
                other => out.push(other),
            }
        }
    }

    /// Copies a text as written, up to its closing quote, including nested interpolations.
    fn copy_quoted(&mut self, out: &mut String) -> Option<()> {
        // Depth 0 is the text itself; deeper levels are code inside its braces.
        let mut depth = 0;
        loop {
            let (_, c) = self.advance()?;
            out.push(c);
            match c {
                '"' if depth == 0 => return Some(()),
                '"' => self.copy_quoted(out)?,
                '\\' => out.push(self.advance()?.1),
                '{' => depth += 1,
                '}' if depth > 0 => depth -= 1,
                '\n' => return None,
                _ => {}
            }
        }
    }

    /// Copies a text delimited by `\"`, removing the extra level of escaping.
    fn copy_escaped_quoted(&mut self, out: &mut String) -> Option<()> {
        loop {
            let (_, c) = self.advance()?;
            if matches!(c, '"' | '\n') {
                return None;
            }
            out.push(c);
            if c != '\\' {
                continue;
            }
            match self.advance()?.1 {
                '"' => {
                    out.pop();
                    out.push('"');
                    return Some(());
                }
                // `\\` is one backslash for the inner text, which escapes what follows.
                '\\' => {
                    let (_, next) = self.advance()?;
                    out.push(if next == '\\' { self.advance()?.1 } else { next });
                }
                other => out.push(other),
            }
        }
    }

    /// `"""..."""`: several lines, with interpolation and without the common indentation.
    fn lex_multiline(&mut self, at: Span) -> Result<TokenKind, Diagnostic> {
        self.skip_chars(2);
        let start = self.pos;
        self.read_pieces(true, at)?;
        let raw: String = self.chars[start..self.pos - 3]
            .iter()
            .map(|&(_, c)| c)
            .collect();
        // Indentation belongs to the source, so it is removed before reading the pieces.
        let clean = dedent(&raw) + "\"\"\"";
        Lexer::new(&clean).read_pieces(true, at).map(text_token)
    }

    /// `'''...'''`: several lines exactly as written, without escapes or interpolation.
    fn lex_raw_multiline(&mut self, at: Span) -> Result<TokenKind, Diagnostic> {
        self.skip_chars(2);
        let mut raw = String::new();
        while !self.looking_at("'''") {
            let Some((_, c)) = self.advance() else {
                return Err(Diagnostic::new(
                    DiagnosticKind::LexError,
                    "Texto sin cerrar",
                    at,
                ));
            };
            raw.push(c);
        }
        self.skip_chars(3);
        Ok(TokenKind::Text(dedent(&raw)))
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

fn text_token(mut pieces: Vec<TemplatePiece>) -> TokenKind {
    match pieces.as_mut_slice() {
        [TemplatePiece::Text(only)] => TokenKind::Text(std::mem::take(only)),
        _ => TokenKind::TemplateText(pieces),
    }
}

/// When the text starts on the line after the quotes, removes that first line break, the
/// line of the closing quotes and the indentation shared by all lines.
fn dedent(raw: &str) -> String {
    let raw = raw.replace("\r\n", "\n");
    let Some(body) = raw.strip_prefix('\n') else {
        return raw;
    };
    let mut lines: Vec<&str> = body.split('\n').collect();
    let indent = |l: &str| l.len() - l.trim_start_matches([' ', '\t']).len();
    let last = lines.len() - 1;
    let closing_alone = lines[last].trim().is_empty();
    let common = lines
        .iter()
        .enumerate()
        .filter(|(i, l)| !l.trim().is_empty() || (closing_alone && *i == last))
        .map(|(_, l)| indent(l))
        .min()
        .unwrap_or(0);
    if closing_alone {
        lines.pop();
    }
    lines
        .iter()
        .map(|l| l.get(common..).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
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

    fn first(src: &str) -> TokenKind {
        Lexer::tokenize(src).expect(src).remove(0).kind
    }

    #[test]
    fn interpolations_may_contain_texts() {
        let text = |s: &str| TemplatePiece::Text(s.into());
        let expr = |s: &str| TemplatePiece::Expr(s.into());
        let cases = [
            (
                r#""a {m["k"]} b""#,
                vec![text("a "), expr(r#"m["k"]"#), text(" b")],
            ),
            (
                r#""{f("}", "{x} \" {g("{y}")}")}""#,
                vec![expr(r#"f("}", "{x} \" {g("{y}")}")"#)],
            ),
            // The older style, with escaped quotes, keeps its meaning.
            (
                r#""{f(\"a\", \"\\n \n \\\" \")}""#,
                vec![expr(r#"f("a", "\n \n \" ")"#)],
            ),
            (
                r#""{map(xs, \n => n)} {map(xs, \\x => x)}""#,
                vec![
                    expr(r"map(xs, \n => n)"),
                    text(" "),
                    expr(r"map(xs, \x => x)"),
                ],
            ),
        ];
        for (src, expected) in cases {
            assert_eq!(first(src), TokenKind::TemplateText(expected), "{src}");
        }
        assert_eq!(first(r#""\{a\}""#), TokenKind::Text("{a}".into()));
        assert!(Lexer::tokenize("\"a { b\"\nsay 1").is_err());
    }

    #[test]
    fn multiline_texts_drop_the_source_indentation() {
        let src = "\"\"\"\n    uno\n      dos \\\"\n\n    \"\"\"";
        assert_eq!(first(src), TokenKind::Text("uno\n  dos \"\n".into()));
        assert_eq!(
            first("\"\"\"a\r\n b\"\"\""),
            TokenKind::Text("a\n b".into())
        );
        assert_eq!(first("\"\""), TokenKind::Text("".into()));
        assert_eq!(
            first("'''\n  body { color: \"red\"; } \\n\n  '''"),
            TokenKind::Text("body { color: \"red\"; } \\n".into())
        );
    }
}
