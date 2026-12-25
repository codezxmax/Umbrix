pub mod token;

pub use token::{TemplatePiece, Token, TokenKind};
use umbrix_ast::{Diagnostic, DiagnosticKind, Span};

pub struct Lexer<'a> {
    source: &'a str,
    chars: Vec<(usize, char)>,
    pos: usize,
    line: usize,
    col: usize,
    /// Where the source starts in its file, for the code of an interpolation.
    base: Span,
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str) -> Self {
        Self::starting_at(source, Span::new(0, 0, 1, 1))
    }

    fn starting_at(source: &'a str, base: Span) -> Self {
        Self {
            source,
            chars: source.char_indices().collect(),
            pos: 0,
            line: base.line,
            col: base.col,
            base,
        }
    }

    pub fn tokenize(source: &'a str) -> Result<Vec<Token>, Vec<Diagnostic>> {
        Lexer::new(source).lex_all()
    }

    /// Reads the code of an interpolation of the text at `whole`, which starts at `at`.
    /// When that is not known, everything in it is placed at the text.
    pub fn tokenize_piece(
        source: &'a str,
        at: Option<Span>,
        whole: Span,
    ) -> Result<Vec<Token>, Vec<Diagnostic>> {
        if let Some(at) = at {
            let base = Span {
                file: whole.file,
                ..at
            };
            return Lexer::starting_at(source, base).lex_all();
        }
        let mut tokens = Lexer::tokenize(source).map_err(|mut errs| {
            errs.iter_mut().for_each(|e| e.span = whole);
            errs
        })?;
        for tok in &mut tokens {
            tok.span = whole;
            if let TokenKind::TemplateText(pieces) = &mut tok.kind {
                for piece in pieces {
                    if let TemplatePiece::Expr { at, .. } = piece {
                        *at = None;
                    }
                }
            }
        }
        Ok(tokens)
    }

    /// Like `tokenize`, but also returns the tokens around the errors. For the editor, where
    /// the code is unfinished most of the time.
    pub fn tokenize_anyway(source: &'a str) -> (Vec<Token>, Vec<Diagnostic>) {
        Lexer::new(source).lex_with_errors()
    }

    pub fn lex_all(&mut self) -> Result<Vec<Token>, Vec<Diagnostic>> {
        let (tokens, errors) = self.lex_with_errors();
        if errors.is_empty() {
            Ok(tokens)
        } else {
            Err(errors)
        }
    }

    fn lex_with_errors(&mut self) -> (Vec<Token>, Vec<Diagnostic>) {
        let mut tokens = Vec::new();
        let mut errors = Vec::new();

        loop {
            self.skip_whitespace_and_comments(&mut errors);
            if self.is_eof() {
                let end = self.offset();
                tokens.push(Token::new(TokenKind::Eof, self.span(end, self.line, self.col)));
                break;
            }

            match self.next_token() {
                // `patron.match` or `punto.en`: after a dot any word is a name.
                Ok(tok)
                    if tokens.last().is_some_and(|t: &Token| {
                        matches!(t.kind, TokenKind::Dot | TokenKind::QuestionDot)
                    }) && self.written(&tok).starts_with(is_ident_start) =>
                {
                    let word = self.written(&tok).to_string();
                    tokens.push(Token::new(TokenKind::Ident(word), tok.span))
                }
                Ok(mut tok) => {
                    let is_text = matches!(tok.kind, TokenKind::Text(_) | TokenKind::TemplateText(_));
                    tok.is_tagged = is_text
                        && tokens.last().is_some_and(|t: &Token| {
                            matches!(t.kind, TokenKind::Ident(_)) && t.span.end == tok.span.start
                        });
                    tokens.push(tok)
                }
                Err(diag) => errors.push(diag),
            }
        }
        (tokens, errors)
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

    /// Position in the file of the next character.
    fn offset(&self) -> usize {
        let here = self.chars.get(self.pos).map(|&(idx, _)| idx);
        self.base.start + here.unwrap_or(self.source.len())
    }

    /// From a position already read up to the next character.
    fn span(&self, start: usize, line: usize, col: usize) -> Span {
        Span {
            file: self.base.file,
            ..Span::new(start, self.offset(), line, col)
        }
    }

    fn written(&self, tok: &Token) -> &'a str {
        &self.source[tok.span.start - self.base.start..tok.span.end - self.base.start]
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
                let start_offset = self.offset();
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
                        self.span(start_offset, start_line, start_col),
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
        let start_offset = self.offset();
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
                        self.span(start_offset, start_line, start_col),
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
                    TokenKind::Bar
                }
            }
            '?' => {
                if self.peek() == Some('?') {
                    self.advance();
                    TokenKind::QuestionQuestion
                } else if self.peek() == Some('.') {
                    self.advance();
                    TokenKind::QuestionDot
                } else {
                    TokenKind::Question
                }
            }
            '.' => {
                if self.looking_at("..") {
                    self.skip_chars(2);
                    TokenKind::DotDotDot
                } else if self.looking_at(".=") {
                    self.skip_chars(2);
                    TokenKind::DotDotEq
                } else if self.peek() == Some('.') {
                    self.advance();
                    TokenKind::DotDot
                } else {
                    TokenKind::Dot
                }
            }
            '"' if self.looking_at("\"\"") => {
                let at = Span {
                    end: start_offset + 3,
                    ..self.span(start_offset, start_line, start_col)
                };
                self.lex_multiline(at)?
            }
            '"' => {
                let at = self.span(start_offset, start_line, start_col);
                text_token(self.read_pieces(false, at)?)
            }
            '\'' if self.looking_at("''") => {
                let at = Span {
                    end: start_offset + 3,
                    ..self.span(start_offset, start_line, start_col)
                };
                self.lex_raw_multiline(at)?
            }
            '\'' => {
                return Err(Diagnostic::new(
                    DiagnosticKind::LexError,
                    "Umbrix no usa comillas simples para los textos",
                    self.span(start_offset, start_line, start_col),
                )
                .with_hint("Escribe \"texto\", o '''texto''' para varias líneas tal cual (CSS, JSON...)"));
            }
            c if c.is_ascii_digit() => self.lex_number(c, start_offset, start_line, start_col)?,
            c if is_ident_start(c) => self.lex_ident(c),
            other => {
                return Err(Diagnostic::new(
                    DiagnosticKind::LexError,
                    format!("Carácter no reconocido '{}'", other),
                    self.span(start_offset, start_line, start_col),
                ));
            }
        };

        Ok(Token::new(
            kind,
            self.span(start_offset, start_line, start_col),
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
                    let start = self.offset();
                    let from = self.span(start, self.line, self.col);
                    let colon = self
                        .read_interpolation(&mut code, multiline)
                        .ok_or_else(|| {
                            fail("Interpolación '{...}' sin cerrar en cadena de texto").with_hint(
                                "Si '{' es texto literal (CSS, JSON...), escríbelo como '\\{' y '\\}'",
                            )
                        })?;
                    // The closing brace was consumed as well.
                    let exact = self.offset() - 1 - start == code.len();
                    let format = colon.map(|at| code.split_off(at)[1..].trim().to_string());
                    pieces.push(TemplatePiece::Expr {
                        code,
                        at: exact.then_some(from),
                        format,
                    });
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
    /// Returns the position of the colon that starts a format, if there is one.
    fn read_interpolation(&mut self, out: &mut String, multiline: bool) -> Option<Option<usize>> {
        let mut depth = 1;
        let mut brackets = 0usize;
        let mut colon = None;
        loop {
            let (_, c) = self.advance()?;
            match c {
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(colon);
                    }
                    out.push(c);
                }
                '{' => {
                    depth += 1;
                    out.push(c);
                }
                ':' if depth == 1 && brackets == 0 => {
                    colon.get_or_insert(out.len());
                    out.push(c);
                }
                '(' | '[' => {
                    brackets += 1;
                    out.push(c);
                }
                ')' | ']' => {
                    brackets = brackets.saturating_sub(1);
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
        let mut original = self.read_pieces(true, at)?.into_iter().filter_map(|p| match p {
            TemplatePiece::Expr { code, at, .. } => Some((code, at)),
            TemplatePiece::Text(_) => None,
        });
        let raw: String = self.chars[start..self.pos - 3]
            .iter()
            .map(|&(_, c)| c)
            .collect();
        // Indentation belongs to the source, so it is removed before reading the pieces.
        let clean = dedent(&raw) + "\"\"\"";
        let mut pieces = Lexer::new(&clean).read_pieces(true, at)?;
        for piece in &mut pieces {
            if let TemplatePiece::Expr { code, at, .. } = piece {
                // Code of several lines lost its indentation and does not match the file.
                *at = original
                    .next()
                    .and_then(|(written, place)| place.filter(|_| written == *code));
            }
        }
        Ok(text_token(pieces))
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
        let place = |lexer: &Self| {
            lexer.span(start_offset, start_line, start_col)
        };
        let mut raw = String::from(first);

        // `0xFF` and `0b1010`
        let radix = match self.peek() {
            Some('x' | 'X') if first == '0' => 16,
            Some('b' | 'B') if first == '0' => 2,
            _ => 10,
        };
        if radix != 10 && self.peek_at(1).is_some_and(|c| c.is_digit(radix)) {
            self.advance();
            raw.clear();
            while let Some(c) = self.peek().filter(|c| c.is_ascii_alphanumeric() || *c == '_') {
                self.advance();
                if c != '_' {
                    raw.push(c);
                }
            }
            return i64::from_str_radix(&raw, radix)
                .map(TokenKind::Int)
                .map_err(|_| {
                    let base = if radix == 16 { "hexadecimal" } else { "binario" };
                    Diagnostic::new(
                        DiagnosticKind::LexError,
                        format!("Número {} inválido '{}'", base, raw),
                        place(self),
                    )
                });
        }

        let mut is_float = false;
        while let Some(c) = self.peek() {
            let digit_at = |at: usize| self.peek_at(at).is_some_and(|n| n.is_ascii_digit());
            if c.is_ascii_digit() {
                raw.push(c);
            } else if c == '.' && !is_float && digit_at(1) {
                is_float = true;
                raw.push('.');
            } else if matches!(c, 'e' | 'E')
                && (digit_at(1) || (matches!(self.peek_at(1), Some('+' | '-')) && digit_at(2)))
            {
                // `1.5e-3`: the exponent ends the number.
                is_float = true;
                raw.push('e');
                self.advance();
                while let Some(d) = self.peek().filter(|d| d.is_ascii_digit() || "+-".contains(*d))
                {
                    if !d.is_ascii_digit() && !raw.ends_with('e') {
                        break;
                    }
                    raw.push(d);
                    self.advance();
                }
                break;
            } else if c != '_' {
                break;
            }
            self.advance();
        }
        if self.peek().is_some_and(is_ident_start) {
            while let Some(c) = self.peek().filter(|c| is_ident_continue(*c)) {
                raw.push(c);
                self.advance();
            }
            return Err(Diagnostic::new(
                DiagnosticKind::LexError,
                format!("Número inválido '{}'", raw),
                place(self),
            )
            .with_hint("Un nombre no puede empezar con un número"));
        }

        if is_float {
            Ok(TokenKind::Float(raw.parse().unwrap_or(f64::INFINITY)))
        } else {
            raw.parse::<i64>().map(TokenKind::Int).map_err(|_| {
                Diagnostic::new(
                    DiagnosticKind::LexError,
                    format!("El número {} no cabe en un 'int'", raw),
                    place(self),
                )
                .with_hint(format!("Escríbelo con decimales, '{}.0', o usa std/decimal", raw))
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

        // The name of a field: `{ en: 1 }`.
        let names_a_field = || {
            let mut rest = self.chars[self.pos..].iter().map(|&(_, c)| c);
            rest.find(|c| *c != ' ') == Some(':')
        };
        match keyword(&ident) {
            Some(TokenKind::Underscore) => TokenKind::Underscore,
            Some(kind) if !names_a_field() => kind,
            _ => TokenKind::Ident(ident),
        }
    }
}

/// The word of the language spelled `word`, in Spanish or in its short form.
pub fn keyword(word: &str) -> Option<TokenKind> {
    Some(match word {
        "_" => TokenKind::Underscore,
        "def" | "fijo" => TokenKind::Def,
        "var" | "dato" => TokenKind::Var,
        "act" | "accion" | "acción" => TokenKind::Act,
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
        "null" | "nulo" => TokenKind::Null,
        "or" | "si_falla" => TokenKind::Or,
        "shape" | "estructura" => TokenKind::Shape,
        "match" | "segun" | "según" => TokenKind::Match,
        "bridge" | "puente" => TokenKind::Bridge,
        "use" | "usar" => TokenKind::Use,
        "spawn" | "paralelo" => TokenKind::Spawn,
        _ => return None,
    })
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

/// Whether a text can be the name of a variable.
pub fn is_name(s: &str) -> bool {
    s.starts_with(is_ident_start) && s.chars().all(is_ident_continue) && keyword(s).is_none()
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
        // Positions are checked apart.
        let expr = |s: &str| TemplatePiece::Expr {
            code: s.into(),
            at: None,
            format: None,
        };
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
            let TokenKind::TemplateText(mut pieces) = first(src) else {
                panic!("{src}");
            };
            for piece in &mut pieces {
                if let TemplatePiece::Expr { at, .. } = piece {
                    *at = None;
                }
            }
            assert_eq!(pieces, expected, "{src}");
        }
        let TokenKind::TemplateText(pieces) = first("\"añ {x}{\\\"y\\\"}\"") else {
            panic!();
        };
        assert_eq!(
            pieces[1],
            TemplatePiece::Expr {
                code: "x".into(),
                at: Some(Span::new(6, 6, 1, 6)),
                format: None
            }
        );
        assert_eq!(pieces[2], expr("\"y\""));
        // The colon of a format is not the one of a map or of a text inside.
        let src = r#""{ {a: 1}.a + f("x:y", ["{b:c}"]) : .2}""#;
        let TokenKind::TemplateText(pieces) = first(src) else {
            panic!();
        };
        let TemplatePiece::Expr { code, format, .. } = &pieces[0] else {
            panic!();
        };
        assert_eq!(code, r#" {a: 1}.a + f("x:y", ["{b:c}"]) "#);
        assert_eq!(format.as_deref(), Some(".2"));
        assert_eq!(first(r#""\{a\}""#), TokenKind::Text("{a}".into()));
        assert!(Lexer::tokenize("\"a { b\"\nsay 1").is_err());
    }

    #[test]
    fn numbers_come_in_several_forms() {
        assert_eq!(first("1_000"), TokenKind::Int(1000));
        assert_eq!(first("0xFF"), TokenKind::Int(255));
        assert_eq!(first("0b1_01"), TokenKind::Int(5));
        assert_eq!(first("1e3"), TokenKind::Float(1000.0));
        assert_eq!(first("2.5e-3"), TokenKind::Float(0.0025));
        assert_eq!(first("7..9"), TokenKind::Int(7));
        for bad in ["12abc", "0xG1", "0b12", "99999999999999999999"] {
            assert!(Lexer::tokenize(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn words_of_the_language_can_name_fields() {
        let kinds = |src: &str| -> Vec<TokenKind> {
            let tokens = Lexer::tokenize(src).unwrap();
            tokens.into_iter().map(|t| t.kind).collect()
        };
        let name = |s: &str| TokenKind::Ident(s.into());
        assert_eq!(kinds("a.en")[2], name("en"));
        assert_eq!(kinds("a?.usar")[1..3], [TokenKind::QuestionDot, name("usar")]);
        assert_eq!(kinds("{ dato : 1")[1], name("dato"));
        assert_eq!(kinds("en según")[..2], [TokenKind::In, TokenKind::Match]);
        assert_eq!(
            kinds("...1..=2..3?x")[..6],
            [
                TokenKind::DotDotDot,
                TokenKind::Int(1),
                TokenKind::DotDotEq,
                TokenKind::Int(2),
                TokenKind::DotDot,
                TokenKind::Int(3)
            ]
        );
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
        assert_eq!(first("\"\"\"\n\"\"\""), TokenKind::Text("".into()));
        assert_eq!(
            first("'''\n  body { color: \"red\"; } \\n\n  '''"),
            TokenKind::Text("body { color: \"red\"; } \\n".into())
        );
    }

    #[test]
    fn interpolations_of_multiline_texts_know_where_they_are() {
        for src in [
            "x = \"\"\"\n    ñ {uno}\n\n      {dos} {tres}\n    \"\"\"",
            "x = \"\"\"\r\n    ñ {uno}\r\n\r\n      {dos} {tres}\r\n    \"\"\"",
            "x = \"\"\"é {uno}\n {dos}{tres}\"\"\"",
        ] {
            let tokens = Lexer::tokenize(src).unwrap();
            let TokenKind::TemplateText(pieces) = &tokens[2].kind else {
                panic!("{src}");
            };
            let mut seen = 0;
            for piece in pieces {
                let TemplatePiece::Expr { code, at, .. } = piece else {
                    continue;
                };
                let at = at.expect(src);
                assert!(src[at.start..].starts_with(code.as_str()), "{src} {code}");
                let line = src.split('\n').nth(at.line - 1).unwrap();
                let rest: String = line.chars().skip(at.col - 1).collect();
                assert!(rest.starts_with(code.as_str()), "{src} {code} {at:?}");
                seen += 1;
            }
            assert_eq!(seen, 3);
        }
    }

    #[test]
    fn unfinished_code_still_gives_tokens() {
        let (tokens, errors) = Lexer::tokenize_anyway("decir \"abierto\nfijo x = 1 & 2");
        assert_eq!(errors.len(), 2);
        let kinds: Vec<_> = tokens.into_iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            [
                TokenKind::Say,
                TokenKind::Def,
                TokenKind::Ident("x".into()),
                TokenKind::Eq,
                TokenKind::Int(1),
                TokenKind::Int(2),
                TokenKind::Eof
            ]
        );
    }
}
