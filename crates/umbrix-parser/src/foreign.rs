//! What a program takes from other languages: `usar python "numpy" como np` and the
//! functions of a C library, `externo "libm" { accion cos(x: float) -> float }`.
//!
//! Both are written as calls to natives, so no other part of Umbrix has to know them.

use crate::{native_call, Parser};
use umbrix_ast::{Diagnostic, DiagnosticKind, Expr, ExprKind, Param, Span, Stmt, StmtKind, Type};
use umbrix_lexer::{is_name, TokenKind};

/// Words after `usar` that say where a library comes from.
const LANGUAGES: [&str; 5] = ["python", "py", "js", "javascript", "node"];

/// Types of C that a function can take or give, and how Umbrix sees them.
const C_TYPES: &[(&str, Type)] = &[
    ("int", Type::Int),
    ("int8", Type::Int),
    ("int16", Type::Int),
    ("int32", Type::Int),
    ("int64", Type::Int),
    ("uint8", Type::Int),
    ("uint16", Type::Int),
    ("uint32", Type::Int),
    ("uint64", Type::Int),
    ("float", Type::Float),
    ("float32", Type::Float),
    ("bool", Type::Bool),
    ("text", Type::Text),
    ("puntero", Type::Any),
];

/// What people copy from the documentation in C.
const C_WORDS: &[(&str, &str)] = &[
    ("char", "int8"),
    ("double", "float"),
    ("long", "int64"),
    ("short", "int16"),
    ("size_t", "uint64"),
    ("ssize_t", "int64"),
    ("unsigned", "uint32"),
    ("void", "puntero"),
];

impl Parser {
    /// At `python "numpy"`, after `usar`.
    pub(crate) fn at_foreign_library(&self) -> bool {
        matches!(&self.peek().kind, TokenKind::Ident(w) if LANGUAGES.contains(&w.as_str()))
            && matches!(self.peek_next().map(|t| &t.kind), Some(TokenKind::Text(_)))
    }

    /// `usar python "numpy" como np` is `fijo np = __externo("python", "numpy")`.
    pub(crate) fn parse_foreign_library(&mut self, start: Span) -> Result<Stmt, Diagnostic> {
        let (lang, _) = self.expect_ident("para el lenguaje")?;
        let (library, at) = self.expect_text("el nombre de la biblioteca")?;
        let has_name = self.at_word(["como", "as"]) && self.peek().span.line == at.line;
        let (name, end) = if has_name {
            self.advance();
            self.expect_variable("para la biblioteca")?
        } else if is_name(&library) {
            (library.clone(), at)
        } else {
            return Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                format!("Falta un nombre para la biblioteca \"{}\"", library),
                at,
            )
            .with_hint(format!("Escribe: usar {} \"{}\" como otro_nombre", lang, library)));
        };
        self.match_kind(&TokenKind::Semicolon);
        let span = start.merge(end);
        let args = vec![text(&lang, span), text(&library, at)];
        Ok(Stmt::new(
            StmtKind::Binding {
                name,
                mutable: false,
                ty: None,
                value: native_call("__externo", args, span),
            },
            span,
        ))
    }

    /// At `externo "libm"`. The word is not special anywhere else.
    pub(crate) fn at_c_library(&self) -> bool {
        self.at_word(["externo", "extern"])
            && self.peek_next().is_some_and(|t| {
                matches!(t.kind, TokenKind::Text(_)) && t.span.line == self.peek().span.line
            })
    }

    /// Declares one action for each function of the library.
    pub(crate) fn parse_c_library(&mut self) -> Result<Vec<Stmt>, Diagnostic> {
        self.advance();
        let (library, _) = self.expect_text("el nombre de la biblioteca")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut out = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            out.push(self.parse_c_function(&library)?);
            while self.match_kind(&TokenKind::Semicolon) || self.match_kind(&TokenKind::Comma) {}
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(out)
    }

    /// `accion coseno(x: float) -> float = "cos"`: the text is its name in the library, when
    /// it is not the same.
    fn parse_c_function(&mut self, library: &str) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::Act, "'accion' con una función de la biblioteca")?;
        let (name, _) = self.expect_ident("para el nombre de la acción")?;
        self.expect(&TokenKind::LParen, "'('")?;
        let mut params: Vec<Param> = Vec::new();
        let mut types = Vec::new();
        while !self.check(&TokenKind::RParen) && !self.is_eof() {
            let (name, span) = self.expect_variable("para el parámetro")?;
            if params.iter().any(|p| p.name == name) {
                return Err(Diagnostic::new(
                    DiagnosticKind::ParseError,
                    format!("El parámetro '{}' está repetido", name),
                    span,
                ));
            }
            self.expect(&TokenKind::Colon, "':' y el tipo de C del parámetro")?;
            let (c_type, ty) = self.parse_c_type()?;
            types.push(c_type);
            params.push(Param {
                name,
                ty: Some(ty),
                default: None,
                span,
            });
            if !self.match_kind(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        let (gives, return_type) = if self.match_kind(&TokenKind::Arrow) {
            let at = self.peek().span;
            let (c_type, ty) = self.parse_c_type()?;
            if c_type.starts_with('[') {
                return Err(Diagnostic::new(
                    DiagnosticKind::ParseError,
                    "Una función de C no puede dar una lista",
                    at,
                )
                .with_hint("Declárala con '-> puntero', o pásale la lista que debe llenar"));
            }
            (c_type, ty)
        } else {
            ("void".to_string(), Type::Void)
        };
        let symbol = if self.match_kind(&TokenKind::Eq) {
            self.expect_text("el nombre de la función en la biblioteca")?.0
        } else {
            name.clone()
        };
        let span = start.merge(self.previous().span);
        let given = params
            .iter()
            .map(|p| Expr::new(ExprKind::Ident(p.name.clone()), span))
            .collect();
        let call = native_call(
            "__externo_c",
            vec![
                text(library, span),
                text(&symbol, span),
                text(&format!("{}->{}", types.join(","), gives), span),
                Expr::new(ExprKind::List(given), span),
            ],
            span,
        );
        Ok(Stmt::new(
            StmtKind::ActDecl {
                name,
                type_params: Vec::new(),
                params,
                return_type: Some(return_type),
                body: vec![Stmt::new(StmtKind::Give(Some(call)), span)],
            },
            span,
        ))
    }

    /// The type of C, and the one it has in Umbrix.
    fn parse_c_type(&mut self) -> Result<(String, Type), Diagnostic> {
        let is_list = self.match_kind(&TokenKind::LBracket);
        let (name, span) = self.expect_ident("para el tipo de C")?;
        let known = C_TYPES.iter().find(|(n, _)| *n == name);
        let Some((_, ty)) = known.filter(|(_, ty)| !is_list || matches!(ty, Type::Int | Type::Float)) else {
            let names: Vec<&str> = C_TYPES.iter().map(|(n, _)| *n).collect();
            let hint = match C_WORDS.iter().find(|(word, _)| *word == name) {
                Some((word, own)) => format!("El '{}' de C se escribe '{}' en Umbrix", word, own),
                None => format!("Hay: {}, y listas de números como [float]", names.join(", ")),
            };
            return Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                format!("'{}' no es un tipo de C que Umbrix conozca", if is_list { format!("[{}]", name) } else { name }),
                span,
            )
            .with_hint(hint));
        };
        if is_list {
            self.expect(&TokenKind::RBracket, "']'")?;
            return Ok((format!("[{}]", name), Type::List(Box::new(ty.clone()))));
        }
        // NULL is `nulo`.
        if name == "text" && self.match_kind(&TokenKind::Question) {
            return Ok(("text?".into(), Type::Optional(Box::new(ty.clone()))));
        }
        Ok((name, ty.clone()))
    }

    fn expect_text(&mut self, what: &str) -> Result<(String, Span), Diagnostic> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Text(s) => {
                self.advance();
                Ok((s, tok.span))
            }
            _ => Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                format!("Se esperaba {} entre comillas, se encontró '{}'", what, tok.kind),
                tok.span,
            )),
        }
    }
}

fn text(s: &str, span: Span) -> Expr {
    Expr::new(ExprKind::Text(s.to_string()), span)
}
