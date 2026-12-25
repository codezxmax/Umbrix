mod foreign;
mod pattern;

use umbrix_ast::visit::walk_expr;
use umbrix_ast::{
    AssignTarget, BinaryOp, ContractMethod, Diagnostic, DiagnosticKind, Expr, ExprKind, FieldDef,
    MatchArm, MethodDef, Param, Program, Span, Stmt, StmtKind, TemplatePart, Type,
    UnaryOp, ValueArm, VariantDef,
};
use umbrix_lexer::{keyword, Lexer, TemplatePiece, Token, TokenKind};

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    errors: Vec<Diagnostic>,
    depth: usize,
    /// How many brackets are open before each token.
    brackets: Vec<u32>,
    /// Reading the value of an arm of `segun`, which ends where the next arm starts: how
    /// many brackets were open there.
    in_arm: Option<u32>,
    /// Skip only the line of a mistake instead of the whole declaration around it.
    recover: bool,
    /// Reading the pattern of an arm, where `|` separates alternatives.
    in_pattern: bool,
}

/// Nesting limit for expressions and blocks, so hostile or generated input
/// reports an error instead of overflowing the native stack.
const MAX_NESTING: usize = 400;

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        let mut open = 0u32;
        let brackets = tokens
            .iter()
            .map(|t| {
                let before = open;
                match t.kind {
                    TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => open += 1,
                    TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                        open = open.saturating_sub(1)
                    }
                    _ => {}
                }
                before
            })
            .collect();
        Self {
            tokens,
            pos: 0,
            errors: Vec::new(),
            depth: 0,
            brackets,
            in_arm: None,
            recover: false,
            in_pattern: false,
        }
    }

    fn enter(&mut self) -> Result<(), Diagnostic> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                format!("Código demasiado anidado (máximo {} niveles)", MAX_NESTING),
                self.peek().span,
            ));
        }
        Ok(())
    }

    pub fn parse(tokens: Vec<Token>) -> Result<Program, Vec<Diagnostic>> {
        let mut parser = Parser::new(tokens);
        let program = parser.parse_program();
        if parser.errors.is_empty() {
            Ok(program)
        } else {
            Err(parser.errors)
        }
    }

    /// Reads whatever can be understood of a program with mistakes, so the editor knows the
    /// rest of the file while someone is typing.
    pub fn parse_anyway(tokens: Vec<Token>) -> Program {
        let mut parser = Parser::new(tokens);
        parser.recover = true;
        parser.parse_program()
    }

    pub fn parse_single_expr(tokens: Vec<Token>) -> Result<Expr, Vec<Diagnostic>> {
        let mut parser = Parser::new(tokens);
        match parser.parse_expr(0) {
            Ok(expr) => {
                if !parser.is_eof() {
                    let tok = parser.peek();
                    parser.errors.push(Diagnostic::new(
                        DiagnosticKind::ParseError,
                        format!("Token inesperado '{}' dentro de la expresión", tok.kind),
                        tok.span,
                    ));
                }
                if parser.errors.is_empty() {
                    Ok(expr)
                } else {
                    Err(parser.errors)
                }
            }
            Err(diag) => Err(vec![diag]),
        }
    }

    fn parse_program(&mut self) -> Program {
        let mut stmts = Vec::new();
        while !self.is_eof() {
            while self.check(&TokenKind::Semicolon) {
                self.advance();
            }
            if self.is_eof() {
                break;
            }
            let start = self.pos;
            let read = if self.at_c_library() {
                self.parse_c_library()
            } else {
                self.parse_stmt().map(|stmt| vec![stmt])
            };
            match read {
                Ok(read) => {
                    stmts.extend(read);
                    self.check_separator();
                }
                Err(diag) => self.skip_mistake(start, diag),
            }
        }
        Program { stmts }
    }

    /// Two statements on one line need a `;` between them, unless the first ends in `}`.
    /// Otherwise `decir "Total:" total` would quietly forget half of what it says.
    fn check_separator(&mut self) {
        let (before, next) = (self.previous(), self.peek());
        let apart = matches!(before.kind, TokenKind::Semicolon | TokenKind::RBrace)
            || matches!(next.kind, TokenKind::Eof | TokenKind::RBrace)
            || next.span.line > before.span.line;
        if !apart {
            let mistake = Diagnostic::new(
                DiagnosticKind::ParseError,
                format!("Sobra '{}', o falta algo antes", next.kind),
                next.span,
            )
            .with_hint(
                "Escribe cada instrucción en su línea o sepáralas con ';'. Para mostrar varios valores: decir \"Total: {total}\"",
            );
            self.skip_mistake(self.pos, mistake);
        }
    }

    /// Notes a mistake in the code that starts at token `start` and moves to the next line
    /// of the same block.
    fn skip_mistake(&mut self, start: usize, mistake: Diagnostic) {
        self.errors.push(mistake);
        self.in_arm = None;
        self.in_pattern = false;
        let reached = self.pos.max(start + 1);
        let mut depth = 0usize;
        let mut i = start;
        while !matches!(self.tokens[i].kind, TokenKind::Eof) {
            let tok = &self.tokens[i];
            // A line that starts with one of these goes on with the one before.
            let goes_on = matches!(
                tok.kind,
                TokenKind::Dot | TokenKind::QuestionDot | TokenKind::Pipe
            );
            let starts_line =
                i > start && !goes_on && tok.span.line > self.tokens[i - 1].span.line;
            // An unclosed bracket takes with it the lines that follow, but none of these
            // words continues an expression.
            let is_new = matches!(
                tok.kind,
                TokenKind::Def
                    | TokenKind::Var
                    | TokenKind::Act
                    | TokenKind::Shape
                    | TokenKind::Use
                    | TokenKind::Loop
                    | TokenKind::Give
                    | TokenKind::Say
            );
            if starts_line && depth == 0 && (i >= reached || is_new) {
                break;
            }
            match tok.kind {
                TokenKind::LBrace => depth += 1,
                // The end of the block, unless it is a loose brace at the top of the file.
                TokenKind::RBrace if depth == 0 && i > start => break,
                TokenKind::RBrace => depth = depth.saturating_sub(1),
                _ => {}
            }
            i += 1;
        }
        self.pos = i;
    }

    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().expect("token stream must have Eof"))
    }

    fn peek_next(&self) -> Option<&Token> {
        self.tokens.get(self.pos + 1)
    }

    fn previous(&self) -> &Token {
        &self.tokens[self.pos.saturating_sub(1)]
    }

    fn is_eof(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Eof)
    }

    fn check(&self, kind: &TokenKind) -> bool {
        &self.peek().kind == kind
    }

    fn advance(&mut self) -> &Token {
        if !self.is_eof() {
            self.pos += 1;
        }
        self.previous()
    }

    fn match_kind(&mut self, kind: &TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, kind: &TokenKind, expected_desc: &str) -> Result<Span, Diagnostic> {
        if self.check(kind) {
            Ok(self.advance().span)
        } else {
            let tok = self.peek();
            Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                format!(
                    "Se esperaba {}, pero se encontró '{}'",
                    expected_desc, tok.kind
                ),
                tok.span,
            ))
        }
    }

    fn expect_ident(&mut self, context: &str) -> Result<(String, Span), Diagnostic> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(name) => {
                self.advance();
                Ok((name, tok.span))
            }
            _ if keyword(&tok.kind.to_string()).is_some() => Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                format!(
                    "Se esperaba un nombre {}, pero '{}' es una palabra del lenguaje",
                    context, tok.kind
                ),
                tok.span,
            )
            .with_hint("Elige otro nombre")),
            _ => Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                format!(
                    "Se esperaba un nombre {}, pero se encontró '{}'",
                    context, tok.kind
                ),
                tok.span,
            )),
        }
    }

    /// A name that will be used as a variable, so it cannot be a word of the language.
    fn expect_variable(&mut self, context: &str) -> Result<(String, Span), Diagnostic> {
        let (name, span) = self.expect_ident(context)?;
        if keyword(&name).is_some() {
            return Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                format!("'{}' es una palabra del lenguaje y no puede ser un nombre", name),
                span,
            ));
        }
        Ok((name, span))
    }

    fn at_word(&self, words: [&str; 2]) -> bool {
        matches!(&self.peek().kind, TokenKind::Ident(w) if words.contains(&w.as_str()))
    }

    /// `...nombre` at the end of a destructuring.
    fn parse_rest_name(&mut self) -> Result<Option<String>, Diagnostic> {
        if !self.match_kind(&TokenKind::DotDotDot) {
            return Ok(None);
        }
        let (name, _) = self.expect_variable("después de '...'")?;
        self.match_kind(&TokenKind::Comma);
        Ok(Some(name))
    }

    fn consume_optional_semicolon(&mut self) {
        self.match_kind(&TokenKind::Semicolon);
    }


    fn parse_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let depth = self.depth;
        let res = self.enter().and_then(|_| self.parse_stmt_inner());
        self.depth = depth;
        res
    }

    fn parse_stmt_inner(&mut self) -> Result<Stmt, Diagnostic> {
        match self.peek().kind {
            TokenKind::Def => self.parse_binding_stmt(false),
            TokenKind::Var => self.parse_binding_stmt(true),
            TokenKind::Act => self.parse_act_decl(),
            TokenKind::Shape => self.parse_shape_decl(),
            TokenKind::Use => self.parse_use_stmt(),
            TokenKind::Spawn => self.parse_spawn_stmt(),
            TokenKind::Give => self.parse_give_stmt(),
            TokenKind::Say => self.parse_say_stmt(),
            TokenKind::When => self.parse_when_stmt(),
            TokenKind::Match => self.parse_match_stmt(),
            TokenKind::Loop => self.parse_loop_stmt(),
            TokenKind::Stop => {
                let span = self.advance().span;
                self.consume_optional_semicolon();
                Ok(Stmt::new(StmtKind::Stop, span))
            }
            TokenKind::Skip => {
                let span = self.advance().span;
                self.consume_optional_semicolon();
                Ok(Stmt::new(StmtKind::Skip, span))
            }
            _ if self.at_c_library() => Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                "Las funciones de C se declaran fuera de cualquier bloque",
                self.peek().span,
            )),
            _ if self.at_decl(["opciones", "enum"]) => self.parse_enum_decl(),
            _ if self.at_decl(["contrato", "contract"]) => self.parse_contract_decl(),
            _ if self.at_word(["intentar", "try"])
                && self.peek_next().is_some_and(|t| {
                    t.kind == TokenKind::LBrace && t.span.line == self.peek().span.line
                }) =>
            {
                self.parse_try_stmt()
            }
            _ => self.parse_expr_or_assign_stmt(),
        }
    }

    /// `opciones` and `contrato` are only special in front of a capitalized name, so
    /// programs can keep using them as variables.
    fn at_decl(&self, words: [&str; 2]) -> bool {
        self.at_word(words)
            && matches!(
                self.peek_next().map(|t| &t.kind),
                Some(TokenKind::Ident(n)) if starts_upper(n)
            )
    }

    fn parse_try_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance().span;
        let (body, _) = self.parse_block()?;
        self.expect(
            &TokenKind::Or,
            "'si_falla' después del bloque de 'intentar'",
        )?;
        let error = if self.check(&TokenKind::LBrace) {
            None
        } else {
            Some(self.expect_variable("para el error")?.0)
        };
        let (handler, end) = self.parse_block()?;
        Ok(Stmt::new(
            StmtKind::Try {
                body,
                error,
                handler,
            },
            start.merge(end),
        ))
    }

    fn parse_contract_decl(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance().span;
        let (name, _) = self.expect_ident("para el nombre del contrato")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut methods = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            let at = self.expect(&TokenKind::Act, "una acción del contrato")?;
            let (name, _) = self.expect_ident("para el nombre de la acción")?;
            let type_params = self.parse_type_params()?;
            let params = self.parse_params()?;
            let return_type = self.parse_return_type()?;
            let has_body = self.check(&TokenKind::FatArrow) || self.check(&TokenKind::LBrace);
            let (body, end) = if has_body {
                let (body, end) = self.parse_act_body()?;
                (Some(body), end)
            } else {
                (None, self.previous().span)
            };
            self.match_kind(&TokenKind::Comma);
            self.consume_optional_semicolon();
            methods.push(ContractMethod {
                name,
                type_params,
                params,
                return_type,
                body,
                span: at.merge(end),
            });
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(Stmt::new(
            StmtKind::ContractDecl { name, methods },
            start.merge(end),
        ))
    }

    fn parse_enum_decl(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance().span;
        let (name, _) = self.expect_ident("para el nombre de las opciones")?;
        let type_params = self.parse_type_params()?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut variants: Vec<VariantDef> = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            let (variant, span) = self.expect_ident("para la opción")?;
            if variants.iter().any(|v| v.name == variant) {
                return Err(Diagnostic::new(
                    DiagnosticKind::ParseError,
                    format!("La opción '{}' está repetida en '{}'", variant, name),
                    span,
                ));
            }
            let fields = if self.check(&TokenKind::LParen) {
                self.parse_params()?
            } else {
                Vec::new()
            };
            variants.push(VariantDef {
                name: variant,
                fields: fields
                    .into_iter()
                    .map(|p| FieldDef {
                        name: p.name,
                        ty: p.ty,
                        default: p.default,
                        span: p.span,
                    })
                    .collect(),
                span,
            });
            self.match_kind(&TokenKind::Comma);
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(Stmt::new(
            StmtKind::EnumDecl {
                name,
                type_params,
                variants,
            },
            start.merge(end),
        ))
    }

    fn parse_binding_stmt(&mut self, mutable: bool) -> Result<Stmt, Diagnostic> {
        let start = self.advance().span;

        // Map destructuring: `def { a, b } = mapa`
        if self.match_kind(&TokenKind::LBrace) {
            let mut names = Vec::new();
            while matches!(self.peek().kind, TokenKind::Ident(_)) {
                let (n, _) = self.expect_variable("para la desestructuración de mapa")?;
                names.push(n);
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
            }
            let rest = self.parse_rest_name()?;
            self.expect(&TokenKind::RBrace, "'}'")?;
            self.expect(&TokenKind::Eq, "'='")?;
            let value = self.parse_expr(0)?;
            let span = start.merge(value.span);
            self.consume_optional_semicolon();
            return Ok(Stmt::new(
                StmtKind::DestructureMap {
                    names,
                    rest,
                    mutable,
                    value,
                },
                span,
            ));
        }

        // List destructuring: `def [a, b] = lista`
        if self.match_kind(&TokenKind::LBracket) {
            let mut names = Vec::new();
            while matches!(self.peek().kind, TokenKind::Ident(_)) {
                let (n, _) = self.expect_variable("para la desestructuración de lista")?;
                names.push(n);
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
            }
            let rest = self.parse_rest_name()?;
            self.expect(&TokenKind::RBracket, "']'")?;
            self.expect(&TokenKind::Eq, "'='")?;
            let value = self.parse_expr(0)?;
            let span = start.merge(value.span);
            self.consume_optional_semicolon();
            return Ok(Stmt::new(
                StmtKind::DestructureList {
                    names,
                    rest,
                    mutable,
                    value,
                },
                span,
            ));
        }

        let (name, _) = self.expect_variable("para la variable")?;

        let ty = if self.match_kind(&TokenKind::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };

        self.expect(&TokenKind::Eq, "'='")?;
        let value = self.parse_expr(0)?;
        let span = start.merge(value.span);
        self.consume_optional_semicolon();

        Ok(Stmt::new(
            StmtKind::Binding {
                name,
                mutable,
                ty,
                value,
            },
            span,
        ))
    }

    fn parse_act_decl(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::Act, "'accion'")?;
        let (name, _) = self.expect_ident("para el nombre de la acción")?;
        let type_params = self.parse_type_params()?;
        let params = self.parse_params()?;
        let return_type = self.parse_return_type()?;
        let (body, end) = self.parse_act_body()?;
        Ok(Stmt::new(
            StmtKind::ActDecl {
                name,
                type_params,
                params,
                return_type,
                body,
            },
            start.merge(end),
        ))
    }

    /// `<T, U>` after the name of an action or a shape.
    fn parse_type_params(&mut self) -> Result<Vec<String>, Diagnostic> {
        let mut names = Vec::new();
        if self.match_kind(&TokenKind::Lt) {
            loop {
                names.push(self.expect_ident("para el tipo genérico")?.0);
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::Gt, "'>'")?;
        }
        Ok(names)
    }

    fn parse_params(&mut self) -> Result<Vec<Param>, Diagnostic> {
        self.expect(&TokenKind::LParen, "'('")?;
        let mut params: Vec<Param> = Vec::new();
        if !self.check(&TokenKind::RParen) {
            loop {
                let (param_name, p_span) = self.expect_variable("para el parámetro")?;
                if params.iter().any(|p| p.name == param_name) {
                    return Err(Diagnostic::new(
                        DiagnosticKind::ParseError,
                        format!("El parámetro '{}' está repetido", param_name),
                        p_span,
                    ));
                }
                let ty = if self.match_kind(&TokenKind::Colon) {
                    Some(self.parse_type()?)
                } else {
                    None
                };
                let default = self.parse_default()?;
                if default.is_none() && params.last().is_some_and(|p: &Param| p.default.is_some()) {
                    return Err(Diagnostic::new(
                        DiagnosticKind::ParseError,
                        format!(
                            "El parámetro '{}' debe tener valor por defecto, porque el anterior lo tiene",
                            param_name
                        ),
                        p_span,
                    ));
                }
                params.push(Param {
                    name: param_name,
                    ty,
                    default,
                    span: p_span,
                });
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
                if self.check(&TokenKind::RParen) {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        Ok(params)
    }

    fn parse_return_type(&mut self) -> Result<Option<Type>, Diagnostic> {
        if self.match_kind(&TokenKind::Arrow) {
            self.parse_type().map(Some)
        } else {
            Ok(None)
        }
    }

    /// `=> expr` or a block.
    fn parse_act_body(&mut self) -> Result<(Vec<Stmt>, Span), Diagnostic> {
        if self.match_kind(&TokenKind::FatArrow) {
            let body = self.parse_arrow_body()?;
            self.consume_optional_semicolon();
            Ok(body)
        } else {
            self.parse_block()
        }
    }

    /// What follows `=>` in an action or a lambda: the value it gives, or one statement
    /// like `decir x`.
    fn parse_arrow_body(&mut self) -> Result<(Vec<Stmt>, Span), Diagnostic> {
        let is_stmt = match self.peek().kind {
            TokenKind::Give | TokenKind::Loop | TokenKind::Stop | TokenKind::Skip => true,
            // `say` alone is the action itself, as in `xs |> map(say)`.
            TokenKind::Say => self.peek_next().is_some_and(|t| {
                t.span.line == self.peek().span.line
                    && !matches!(
                        t.kind,
                        TokenKind::RParen
                            | TokenKind::RBracket
                            | TokenKind::RBrace
                            | TokenKind::Comma
                            | TokenKind::Semicolon
                            | TokenKind::Pipe
                            | TokenKind::Eof
                    )
            }),
            _ => false,
        };
        if is_stmt {
            let stmt = self.parse_stmt()?;
            let span = stmt.span;
            return Ok((vec![stmt], span));
        }
        let expr = self.parse_expr(0)?;
        let span = expr.span;
        Ok((vec![Stmt::new(StmtKind::Give(Some(expr)), span)], span))
    }

    /// `= valor` after a parameter or a field.
    fn parse_default(&mut self) -> Result<Option<Expr>, Diagnostic> {
        if self.match_kind(&TokenKind::Eq) {
            self.parse_expr(0).map(Some)
        } else {
            Ok(None)
        }
    }

    fn parse_shape_decl(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::Shape, "'estructura'")?;
        let (name, _) = self.expect_ident("para el nombre de la estructura")?;
        let type_params = self.parse_type_params()?;
        let mut contracts = Vec::new();
        if self.match_kind(&TokenKind::Colon) {
            loop {
                let (mut contract, _) = self.expect_ident("para el contrato que cumple")?;
                // `figuras.Forma`: a contract of a module imported with `como`.
                if self.match_kind(&TokenKind::Dot) {
                    let (inner, _) = self.expect_ident("para el contrato del módulo")?;
                    contract = format!("{}.{}", contract, inner);
                }
                contracts.push(contract);
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
            }
        }
        self.expect(&TokenKind::LBrace, "'{'")?;

        let mut fields = Vec::new();
        let mut methods = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            let start = self.pos;
            match self.parse_shape_member(&mut fields, &mut methods) {
                Err(diag) if self.recover => self.skip_mistake(start, diag),
                result => result?,
            }
        }
        let end = if self.recover && self.is_eof() {
            self.peek().span
        } else {
            self.expect(&TokenKind::RBrace, "'}'")?
        };
        Ok(Stmt::new(
            StmtKind::ShapeDecl {
                name,
                type_params,
                contracts,
                fields,
                methods,
            },
            start.merge(end),
        ))
    }

    fn parse_shape_member(
        &mut self,
        fields: &mut Vec<FieldDef>,
        methods: &mut Vec<MethodDef>,
    ) -> Result<(), Diagnostic> {
        if self.check(&TokenKind::Act) {
            let act_stmt = self.parse_act_decl()?;
            if let StmtKind::ActDecl {
                name,
                type_params,
                params,
                return_type,
                body,
            } = act_stmt.kind
            {
                methods.push(MethodDef {
                    name,
                    type_params,
                    params,
                    return_type,
                    body,
                    span: act_stmt.span,
                });
            }
            return Ok(());
        }
        let (name, span) = self.expect_ident("para el campo de la estructura")?;
        let ty = if self.match_kind(&TokenKind::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };
        let default = self.parse_default()?;
        fields.push(FieldDef {
            name,
            ty,
            default,
            span,
        });
        self.match_kind(&TokenKind::Comma);
        Ok(())
    }

    fn parse_use_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::Use, "'usar'")?;
        if self.at_foreign_library() {
            return self.parse_foreign_library(start);
        }
        let tok = self.peek().clone();
        let path = match tok.kind {
            TokenKind::Text(p) => {
                self.advance();
                p
            }
            _ => {
                return Err(Diagnostic::new(
                    DiagnosticKind::ParseError,
                    format!(
                        "Se esperaba la ruta del módulo entre comillas tras 'usar', se encontró '{}'",
                        tok.kind
                    ),
                    tok.span,
                )
                .with_hint(
                    "Un módulo: usar \"std/csv\". Una biblioteca de otro lenguaje: usar python \"numpy\" como np",
                ));
            }
        };
        let mut span = start.merge(tok.span);
        let mut alias = None;
        if self.at_word(["como", "as"]) && self.peek().span.line == tok.span.line {
            self.advance();
            let (name, at) = self.expect_variable("para el módulo")?;
            alias = Some(name);
            span = span.merge(at);
        }
        self.consume_optional_semicolon();
        Ok(Stmt::new(StmtKind::Use { path, alias }, span))
    }

    fn parse_spawn_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::Spawn, "'paralelo'")?;
        let (body, end) = self.parse_block()?;
        Ok(Stmt::new(StmtKind::Spawn { body }, start.merge(end)))
    }

    fn parse_give_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::Give, "'dar'")?;
        let next = self.peek();
        let has_expr = !matches!(
            next.kind,
            TokenKind::Semicolon | TokenKind::Comma | TokenKind::RBrace | TokenKind::Eof
        ) && next.span.line == start.line;

        let (expr, span) = if has_expr {
            let e = self.parse_expr(0)?;
            let merged = start.merge(e.span);
            (Some(e), merged)
        } else {
            (None, start)
        };

        self.consume_optional_semicolon();
        Ok(Stmt::new(StmtKind::Give(expr), span))
    }

    fn parse_say_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::Say, "'decir'")?;
        let expr = self.parse_expr(0)?;
        let span = start.merge(expr.span);
        self.consume_optional_semicolon();
        Ok(Stmt::new(StmtKind::Say(expr), span))
    }

    fn parse_when_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::When, "'si'")?;
        let condition = self.parse_expr(0)?;

        let (then_branch, mut end_span) = if self.match_kind(&TokenKind::FatArrow) {
            let single = self.parse_stmt()?;
            let sp = single.span;
            (vec![single], sp)
        } else {
            self.parse_block()?
        };

        let else_branch = if self.match_kind(&TokenKind::Else) {
            if self.check(&TokenKind::When) {
                let nested = self.parse_when_stmt()?;
                end_span = nested.span;
                Some(vec![nested])
            } else if self.match_kind(&TokenKind::FatArrow) {
                let single = self.parse_stmt()?;
                end_span = single.span;
                Some(vec![single])
            } else {
                let (stmts, e_span) = self.parse_block()?;
                end_span = e_span;
                Some(stmts)
            }
        } else {
            None
        };

        Ok(Stmt::new(
            StmtKind::When {
                condition,
                then_branch,
                else_branch,
            },
            start.merge(end_span),
        ))
    }

    fn parse_match_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::Match, "'segun'")?;
        let subject = self.parse_expr(0)?;
        self.expect(&TokenKind::LBrace, "'{'")?;

        let mut arms = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            let arm_start = self.peek().span;
            let (pattern, guard) = self.parse_arm_head()?;
            let (body, arm_end) = if self.check(&TokenKind::LBrace) {
                self.parse_block()?
            } else {
                let s = self.arm_value(Self::parse_stmt)?;
                let sp = s.span;
                (vec![s], sp)
            };
            self.match_kind(&TokenKind::Comma);
            arms.push(MatchArm {
                pattern,
                guard,
                body,
                span: arm_start.merge(arm_end),
            });
        }

        let end = self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(Stmt::new(
            StmtKind::Match { subject, arms },
            start.merge(end),
        ))
    }

    fn parse_loop_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::Loop, "'bucle'")?;

        if self.match_kind(&TokenKind::While) {
            let condition = self.parse_expr(0)?;
            let (body, end) = self.parse_block()?;
            return Ok(Stmt::new(
                StmtKind::LoopWhile { condition, body },
                start.merge(end),
            ));
        }

        // Check `loop <ident> in <expr> { ... }` and `loop <ident>, <ident> in ...`
        if let TokenKind::Ident(_) = &self.peek().kind {
            if matches!(
                self.peek_next().map(|t| &t.kind),
                Some(TokenKind::In | TokenKind::Comma)
            ) {
                let (var, _) = self.expect_variable("para la variable del bucle")?;
                let value_var = if self.match_kind(&TokenKind::Comma) {
                    Some(self.expect_variable("para el valor del bucle")?.0)
                } else {
                    None
                };
                self.expect(&TokenKind::In, "'en'")?;
                let iterable = self.parse_expr(0)?;
                let (body, end) = self.parse_block()?;
                return Ok(Stmt::new(
                    StmtKind::LoopIn {
                        var,
                        value_var,
                        iterable,
                        body,
                    },
                    start.merge(end),
                ));
            }
        }

        // Otherwise `loop <count> { ... }`
        let count = self.parse_expr(0)?;
        let (body, end) = self.parse_block()?;
        Ok(Stmt::new(
            StmtKind::LoopTimes { count, body },
            start.merge(end),
        ))
    }

    fn parse_block(&mut self) -> Result<(Vec<Stmt>, Span), Diagnostic> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut stmts = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            while self.check(&TokenKind::Semicolon) {
                self.advance();
            }
            if self.check(&TokenKind::RBrace) || self.is_eof() {
                break;
            }
            let start = self.pos;
            match self.parse_stmt() {
                Ok(stmt) => {
                    stmts.push(stmt);
                    self.check_separator();
                }
                Err(diag) => self.skip_mistake(start, diag),
            }
        }
        if self.recover && self.is_eof() {
            return Ok((stmts, self.peek().span));
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?;
        Ok((stmts, end))
    }

    fn parse_expr_or_assign_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let expr = self.parse_expr(0)?;
        let compound = match self.peek().kind {
            TokenKind::PlusEq => Some(BinaryOp::Add),
            TokenKind::MinusEq => Some(BinaryOp::Sub),
            TokenKind::StarEq => Some(BinaryOp::Mul),
            TokenKind::SlashEq => Some(BinaryOp::Div),
            TokenKind::PercentEq => Some(BinaryOp::Mod),
            _ => None,
        };
        if compound.is_some() || self.check(&TokenKind::Eq) {
            self.advance();
            let mut value = self.parse_expr(0)?;
            if let Some(op) = compound {
                // `a op= b` is `a = a op b`; evaluating a call twice would repeat its effects.
                let mut has_call = false;
                walk_expr(&expr, &mut |_| {}, &mut |e| {
                    has_call |= matches!(e.kind, ExprKind::Call { .. } | ExprKind::Bridge { .. })
                });
                if has_call {
                    return Err(Diagnostic::new(
                        DiagnosticKind::ParseError,
                        "La asignación abreviada no admite llamadas en el lado izquierdo",
                        expr.span,
                    )
                    .with_hint("Guarda antes el resultado de la llamada en una variable"));
                }
                let span = expr.span.merge(value.span);
                value = Expr::new(
                    ExprKind::Binary {
                        left: Box::new(expr.clone()),
                        op,
                        right: Box::new(value),
                    },
                    span,
                );
            }
            let span = expr.span.merge(value.span);
            let target = match expr.kind {
                ExprKind::Ident(name) => AssignTarget::Ident {
                    name,
                    span: expr.span,
                },
                ExprKind::Index { object, index } => AssignTarget::Index {
                    object: *object,
                    index: *index,
                    span: expr.span,
                },
                ExprKind::FieldAccess { object, field } => AssignTarget::Field {
                    object: *object,
                    field,
                    span: expr.span,
                },
                _ => {
                    return Err(Diagnostic::new(
                        DiagnosticKind::ParseError,
                        "Objetivo de asignación inválido",
                        expr.span,
                    )
                    .with_hint(
                        "Solo se puede asignar a variables, índices (lista[i]) o campos (obj.campo)",
                    ));
                }
            };
            self.consume_optional_semicolon();
            Ok(Stmt::new(StmtKind::Assign { target, value }, span))
        } else {
            let span = expr.span;
            self.consume_optional_semicolon();
            Ok(Stmt::new(StmtKind::ExprStmt(expr), span))
        }
    }

    fn parse_type(&mut self) -> Result<Type, Diagnostic> {
        let depth = self.depth;
        let inner = self.enter().and_then(|_| self.parse_plain_type());
        self.depth = depth;
        let mut ty = inner?;
        // `text??` would be the same type, and `??` is another token.
        if self.match_kind(&TokenKind::Question) && !matches!(ty, Type::Optional(_) | Type::Any) {
            ty = Type::Optional(Box::new(ty));
        }
        Ok(ty)
    }

    /// `<text, int>` after `map`, if it is there.
    fn parse_map_type(&mut self) -> Result<Type, Diagnostic> {
        if !self.match_kind(&TokenKind::Lt) {
            return Ok(Type::any_map());
        }
        let at = self.peek().span;
        let key = self.parse_type()?;
        if key != Type::Text || !self.check(&TokenKind::Comma) {
            return Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                "Las claves de un mapa siempre son 'text'",
                at,
            )
            .with_hint("Escribe el tipo de sus valores así: map<text, int>"));
        }
        self.advance();
        let value = self.parse_type()?;
        self.expect(&TokenKind::Gt, "'>'")?;
        Ok(Type::Map(Box::new(value)))
    }

    fn parse_plain_type(&mut self) -> Result<Type, Diagnostic> {
        if self.match_kind(&TokenKind::LBracket) {
            let inner = self.parse_type()?;
            self.expect(&TokenKind::RBracket, "']'")?;
            return Ok(Type::List(Box::new(inner)));
        }

        // `accion(int, text) -> bool`, or just `accion`.
        if self.match_kind(&TokenKind::Act) {
            if !self.match_kind(&TokenKind::LParen) {
                return Ok(Type::Any);
            }
            let mut params = Vec::new();
            while !self.check(&TokenKind::RParen) && !self.is_eof() {
                params.push(self.parse_type()?);
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RParen, "')'")?;
            let ret = self.parse_return_type()?.unwrap_or(Type::Any);
            return Ok(Type::Act {
                required: params.len(),
                params,
                ret: Box::new(ret),
            });
        }

        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(mut name) => {
                self.advance();
                // `csv.Tabla`: a type of a module imported with `como`.
                if self.match_kind(&TokenKind::Dot) {
                    let (inner, _) = self.expect_ident("para el tipo del módulo")?;
                    name = format!("{}.{}", name, inner);
                }
                match name.as_str() {
                    "int" => Ok(Type::Int),
                    "float" => Ok(Type::Float),
                    "bool" => Ok(Type::Bool),
                    "text" => Ok(Type::Text),
                    "bytes" => Ok(Type::Bytes),
                    "void" => Ok(Type::Void),
                    "map" => self.parse_map_type(),
                    "tensor" => Ok(Type::Tensor),
                    "any" => Ok(Type::Any),
                    shape_name => {
                        if self.match_kind(&TokenKind::Lt) {
                            let mut args = Vec::new();
                            if !self.check(&TokenKind::Gt) {
                                loop {
                                    args.push(self.parse_type()?);
                                    if !self.match_kind(&TokenKind::Comma) {
                                        break;
                                    }
                                }
                            }
                            self.expect(&TokenKind::Gt, "'>'")?;
                            Ok(Type::Generic {
                                name: shape_name.to_string(),
                                args,
                            })
                        } else {
                            Ok(Type::Shape(shape_name.to_string()))
                        }
                    }
                }
            }
            _ => Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                format!("Se esperaba un tipo, pero se encontró '{}'", tok.kind),
                tok.span,
            )),
        }
    }

    fn parse_expr(&mut self, min_prec: u8) -> Result<Expr, Diagnostic> {
        let depth = self.depth;
        let res = self.enter().and_then(|_| self.parse_expr_inner(min_prec));
        self.depth = depth;
        res
    }

    fn parse_expr_inner(&mut self, min_prec: u8) -> Result<Expr, Diagnostic> {
        let mut left = self.parse_prefix()?;

        loop {
            // Postfix operators: call, index, field access. They must follow on the line
            // where the expression ends, which may not be the one where it started.
            let attached = self.peek().span.line == self.previous().span.line;
            if self.check(&TokenKind::LParen) && attached {
                left = self.parse_call(left)?;
                continue;
            }
            if self.check(&TokenKind::LBracket) && attached {
                left = self.parse_index(left)?;
                continue;
            }
            // `html"<p>{nombre}</p>"`: the text goes to the action just named.
            if self.peek().is_tagged {
                left = self.parse_tagged_text(left)?;
                continue;
            }
            // Nothing else starts with a dot, so `.campo` may also go on the next line.
            if self.check(&TokenKind::Dot) {
                self.advance();
                let (field, fspan) = self.expect_ident("para el nombre del campo")?;
                let span = left.span.merge(fspan);
                // `csv.Tabla { ... }`: a shape of a module imported with `como`.
                if let ExprKind::Ident(module) = &left.kind {
                    if starts_upper(&field) && !starts_upper(module) && self.at_shape_fields() {
                        let name = format!("{}.{}", module, field);
                        left = self.parse_shape_init(name, span)?;
                        continue;
                    }
                }
                left = Expr::new(
                    ExprKind::FieldAccess {
                        object: Box::new(left),
                        field,
                    },
                    span,
                );
                continue;
            }

            if self.check(&TokenKind::QuestionDot) {
                self.advance();
                let (field, fspan) = self.expect_ident("para el nombre del campo")?;
                let span = left.span.merge(fspan);
                left = Expr::new(
                    ExprKind::OptionalField {
                        object: Box::new(left),
                        field,
                    },
                    span,
                );
                continue;
            }

            // Rescue / coalescing operator: `expr or fallback` or `expr ?? fallback` (precedence 1)
            if (self.check(&TokenKind::Or) || self.check(&TokenKind::QuestionQuestion))
                && 1 >= min_prec
            {
                self.advance();
                let fallback = self.parse_expr(2)?;
                let span = left.span.merge(fallback.span);
                left = Expr::new(
                    ExprKind::Rescue {
                        expr: Box::new(left),
                        fallback: Box::new(fallback),
                    },
                    span,
                );
                continue;
            }

            if self.in_pattern && self.check(&TokenKind::Bar) && min_prec == 0 {
                self.advance();
                let right = self.parse_expr(pattern::PRECEDENCE)?;
                left = pattern::alternatives(left, right);
                continue;
            }

            // Native pipeline operator: `left |> right` (precedence 2, allowed across lines!)
            if self.check(&TokenKind::Pipe) && 2 >= min_prec {
                self.advance();
                let right = self.parse_expr(3)?;
                let span = left.span.merge(right.span);
                if right.as_tagged_text().is_some() {
                    return Err(Diagnostic::new(
                        DiagnosticKind::ParseError,
                        "Un texto con etiqueta no recibe valores con '|>'",
                        right.span,
                    )
                    .with_hint("Pon el valor dentro del texto, entre llaves: html\"<p>{valor}</p>\""));
                }
                left = desugar_pipe(left, right, span);
                continue;
            }

            // A `-1 => ...` arm is not the previous one minus one.
            if self.in_arm == Some(self.brackets[self.pos])
                && self.check(&TokenKind::Minus)
                && self.starts_negative_line()
            {
                break;
            }
            let Some((op, prec)) = infix_op(&self.peek().kind) else {
                break;
            };
            if prec < min_prec {
                break;
            }

            let inclusive = self.check(&TokenKind::DotDotEq);
            self.advance();
            let mut right = self.parse_expr(prec + 1)?;
            let mut span = left.span.merge(right.span);
            if op == BinaryOp::Range {
                // `0..10 paso 2` walks with the native `rango`.
                if self.at_word(["paso", "step"])
                    && self.peek().span.line == self.previous().span.line
                {
                    let at = self.advance().span;
                    let step = self.parse_expr(prec + 1)?;
                    span = span.merge(step.span);
                    let mut args = vec![left, right, step];
                    if inclusive {
                        args.push(Expr::new(ExprKind::Bool(true), at));
                    }
                    left = native_call("__rango", args, span);
                    continue;
                }
                if inclusive && self.in_pattern {
                    left = Expr::new(
                        ExprKind::Binary {
                            left: Box::new(left),
                            op: BinaryOp::UpTo,
                            right: Box::new(right),
                        },
                        span,
                    );
                    continue;
                }
                if inclusive {
                    let at = right.span;
                    right = Expr::new(
                        ExprKind::Binary {
                            left: Box::new(right),
                            op: BinaryOp::Add,
                            right: Box::new(Expr::new(ExprKind::Int(1), at)),
                        },
                        at,
                    );
                }
            }
            left = Expr::new(
                ExprKind::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                },
                span,
            );
        }

        Ok(left)
    }

    /// Tells `Punto { x: 1 }` from the block that follows in `bucle e en Estado { ... }`.
    fn at_shape_fields(&self) -> bool {
        let kind = |offset: usize| self.tokens.get(self.pos + offset).map(|t| &t.kind);
        self.check(&TokenKind::LBrace)
            && match kind(1) {
                Some(TokenKind::RBrace) => true,
                Some(TokenKind::Ident(_)) => kind(2) == Some(&TokenKind::Colon),
                _ => false,
            }
    }

    fn parse_prefix(&mut self) -> Result<Expr, Diagnostic> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Int(v) => {
                self.advance();
                Ok(Expr::new(ExprKind::Int(v), tok.span))
            }
            TokenKind::Float(v) => {
                self.advance();
                Ok(Expr::new(ExprKind::Float(v), tok.span))
            }
            TokenKind::True => {
                self.advance();
                Ok(Expr::new(ExprKind::Bool(true), tok.span))
            }
            TokenKind::False => {
                self.advance();
                Ok(Expr::new(ExprKind::Bool(false), tok.span))
            }
            TokenKind::Null => {
                self.advance();
                Ok(Expr::new(ExprKind::Null, tok.span))
            }
            TokenKind::Text(s) => {
                self.advance();
                Ok(Expr::new(ExprKind::Text(s), tok.span))
            }
            TokenKind::TemplateText(raw) => {
                self.advance();
                let parts = parse_template_parts(&raw, tok.span)?;
                Ok(Expr::new(ExprKind::Template(parts), tok.span))
            }
            TokenKind::Underscore => {
                self.advance();
                Ok(Expr::new(ExprKind::Placeholder, tok.span))
            }
            TokenKind::Say => {
                // Allows `say` to be used as a pipeline target: `"hola" |> say`
                self.advance();
                Ok(Expr::new(ExprKind::Ident("say".to_string()), tok.span))
            }
            TokenKind::Ident(name) => {
                self.advance();
                // Shape constructor: `Jugador { nombre: "Ana", puntos: 100 }`
                if starts_upper(&name) && self.at_shape_fields() {
                    self.parse_shape_init(name, tok.span)
                } else {
                    Ok(Expr::new(ExprKind::Ident(name), tok.span))
                }
            }
            TokenKind::Backslash => self.parse_lambda(),
            TokenKind::Bridge => self.parse_bridge_expr(),
            TokenKind::When => self.parse_if_value(),
            TokenKind::Match => self.parse_match_value(),
            TokenKind::Spawn => {
                self.advance();
                let (body, end) = self.parse_block()?;
                Ok(Expr::new(ExprKind::Spawn { body }, tok.span.merge(end)))
            }
            TokenKind::Minus => {
                self.advance();
                let operand = self.parse_expr(10)?;
                let span = tok.span.merge(operand.span);
                Ok(Expr::new(
                    ExprKind::Unary {
                        op: UnaryOp::Neg,
                        operand: Box::new(operand),
                    },
                    span,
                ))
            }
            TokenKind::Bang => {
                self.advance();
                let operand = self.parse_expr(10)?;
                let span = tok.span.merge(operand.span);
                Ok(Expr::new(
                    ExprKind::Unary {
                        op: UnaryOp::Not,
                        operand: Box::new(operand),
                    },
                    span,
                ))
            }
            TokenKind::LParen => {
                self.advance();
                let inner = self.parse_expr(0)?;
                let end = self.expect(&TokenKind::RParen, "')'")?;
                Ok(Expr::new(
                    ExprKind::Grouping(Box::new(inner)),
                    tok.span.merge(end),
                ))
            }
            TokenKind::LBracket => {
                self.advance();
                let mut items = Vec::new();
                if !self.check(&TokenKind::RBracket) {
                    loop {
                        items.push(self.parse_item()?);
                        if !self.match_kind(&TokenKind::Comma) {
                            break;
                        }
                        if self.check(&TokenKind::RBracket) {
                            break;
                        }
                    }
                }
                let end = self.expect(&TokenKind::RBracket, "']'")?;
                Ok(Expr::new(ExprKind::List(items), tok.span.merge(end)))
            }
            TokenKind::LBrace => {
                self.advance();
                let mut entries = Vec::new();
                while !self.check(&TokenKind::RBrace) && !self.is_eof() {
                    let key_tok = self.peek().clone();
                    if key_tok.kind == TokenKind::DotDotDot {
                        entries.push((String::new(), self.parse_item()?));
                        if !self.match_kind(&TokenKind::Comma) {
                            break;
                        }
                        continue;
                    }
                    // `{ nombre, edad }` takes the variables with those names.
                    if let TokenKind::Ident(name) = &key_tok.kind {
                        if matches!(
                            self.peek_next().map(|t| &t.kind),
                            Some(TokenKind::Comma | TokenKind::RBrace)
                        ) {
                            self.advance();
                            let value = Expr::new(ExprKind::Ident(name.clone()), key_tok.span);
                            entries.push((name.clone(), value));
                            if !self.match_kind(&TokenKind::Comma) {
                                break;
                            }
                            continue;
                        }
                    }
                    let key = match key_tok.kind {
                        TokenKind::Ident(k) | TokenKind::Text(k) => {
                            self.advance();
                            k
                        }
                        _ => {
                            return Err(Diagnostic::new(
                                DiagnosticKind::ParseError,
                                format!(
                                    "Se esperaba una clave (identificador o texto) en el mapa, se encontró '{}'",
                                    key_tok.kind
                                ),
                                key_tok.span,
                            ));
                        }
                    };
                    self.expect(&TokenKind::Colon, "':'")?;
                    let val = self.parse_expr(0)?;
                    entries.push((key, val));
                    if !self.match_kind(&TokenKind::Comma) {
                        break;
                    }
                }
                let end = self.expect(&TokenKind::RBrace, "'}'")?;
                Ok(Expr::new(ExprKind::Map(entries), tok.span.merge(end)))
            }
            _ => Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                format!("Expresión inesperada '{}'", tok.kind),
                tok.span,
            )),
        }
    }

    /// The fields of `Punto { x: 1 }`, whose name was already read.
    fn parse_shape_init(&mut self, name: String, start: Span) -> Result<Expr, Diagnostic> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut fields: Vec<(String, Expr)> = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            let (field, at) = self.expect_ident("para el campo")?;
            if fields.iter().any(|(f, _)| *f == field) {
                return Err(Diagnostic::new(
                    DiagnosticKind::ParseError,
                    format!("El campo '{}' está repetido", field),
                    at,
                ));
            }
            self.expect(&TokenKind::Colon, "':'")?;
            fields.push((field, self.parse_expr(0)?));
            if !self.match_kind(&TokenKind::Comma) {
                break;
            }
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(Expr::new(
            ExprKind::ShapeInit { name, fields },
            start.merge(end),
        ))
    }

    /// A branch of `si`/`sino` used as a value: `=> expr` or `{ expr }`.
    fn parse_branch_value(&mut self) -> Result<Expr, Diagnostic> {
        if self.match_kind(&TokenKind::FatArrow) {
            return self.parse_expr(0);
        }
        self.expect(&TokenKind::LBrace, "'{' o '=>'")?;
        let value = self.parse_expr(0)?;
        self.expect(
            &TokenKind::RBrace,
            "'}' (cada rama de un 'si' usado como valor lleva una sola expresión)",
        )?;
        Ok(value)
    }

    fn parse_if_value(&mut self) -> Result<Expr, Diagnostic> {
        let start = self.expect(&TokenKind::When, "'si'")?;
        let condition = self.parse_expr(0)?;
        let then_value = self.parse_branch_value()?;
        if !self.match_kind(&TokenKind::Else) {
            return Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                "Un 'si' usado como valor necesita 'sino'",
                start,
            )
            .with_hint(
                "Ejemplo: fijo tipo = si edad >= 18 { \"adulto\" } sino { \"menor\" }",
            ));
        }
        let else_value = if self.check(&TokenKind::When) {
            self.parse_if_value()?
        } else {
            self.parse_branch_value()?
        };
        // Up to the closing brace, which is not part of the value.
        let span = start.merge(self.previous().span);
        Ok(Expr::new(
            ExprKind::If {
                condition: Box::new(condition),
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
            },
            span,
        ))
    }

    fn parse_match_value(&mut self) -> Result<Expr, Diagnostic> {
        let start = self.expect(&TokenKind::Match, "'segun'")?;
        let subject = self.parse_expr(0)?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut arms = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            let (pattern, guard) = self.parse_arm_head()?;
            let value = self.arm_value(|p| p.parse_expr(0))?;
            arms.push(ValueArm {
                pattern,
                guard,
                value,
            });
            self.match_kind(&TokenKind::Comma);
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(Expr::new(
            ExprKind::Match {
                subject: Box::new(subject),
                arms,
            },
            start.merge(end),
        ))
    }

    /// Reads what an arm gives or does, up to the next arm.
    fn arm_value<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, Diagnostic>,
    ) -> Result<T, Diagnostic> {
        let here = self.brackets[self.pos];
        let outer = self.in_arm.replace(here);
        let value = read(self);
        self.in_arm = outer;
        value
    }

    fn parse_lambda(&mut self) -> Result<Expr, Diagnostic> {
        let start = self.expect(&TokenKind::Backslash, "'\\'")?;
        let mut params = Vec::new();

        if matches!(self.peek().kind, TokenKind::LBrace | TokenKind::FatArrow) {
            // `\ { ... }` and `\ => ...` have no parameters.
        } else if self.match_kind(&TokenKind::LParen) {
            if !self.check(&TokenKind::RParen) {
                loop {
                    let (p, _) = self.expect_variable("para el parámetro de la lambda")?;
                    params.push(p);
                    if !self.match_kind(&TokenKind::Comma) {
                        break;
                    }
                }
            }
            self.expect(&TokenKind::RParen, "')'")?;
        } else {
            // `\x => ...` or `\a, b => ...`
            loop {
                let (p, _) = self.expect_variable("para el parámetro de la lambda")?;
                params.push(p);
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
            }
        }

        // `\x { ... }` is a block of statements; `\x => { ... }` gives a map.
        if self.check(&TokenKind::LBrace) {
            let (body, end) = self.parse_block()?;
            return Ok(Expr::new(
                ExprKind::Lambda { params, body },
                start.merge(end),
            ));
        }
        self.expect(&TokenKind::FatArrow, "'=>' o '{'")?;
        let (body, at) = self.parse_arrow_body()?;
        Ok(Expr::new(
            ExprKind::Lambda { params, body },
            start.merge(at),
        ))
    }

    /// `...valores` or a plain expression.
    fn parse_item(&mut self) -> Result<Expr, Diagnostic> {
        let start = self.peek().span;
        if !self.match_kind(&TokenKind::DotDotDot) {
            return self.parse_expr(0);
        }
        // Inside a pattern the rest may have no name.
        if matches!(self.peek().kind, TokenKind::RBracket | TokenKind::RBrace) {
            let nothing = Expr::new(ExprKind::Placeholder, start);
            return Ok(Expr::new(ExprKind::Spread(Box::new(nothing)), start));
        }
        let value = self.parse_expr(2)?;
        let span = start.merge(value.span);
        Ok(Expr::new(ExprKind::Spread(Box::new(value)), span))
    }

    fn parse_argument(&mut self) -> Result<Expr, Diagnostic> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(name)
                if self.peek_next().map(|t| &t.kind) == Some(&TokenKind::Colon) =>
            {
                self.advance();
                self.advance();
                let value = self.parse_expr(0)?;
                let span = tok.span.merge(value.span);
                Ok(Expr::new(
                    ExprKind::Named {
                        name,
                        value: Box::new(value),
                    },
                    span,
                ))
            }
            _ => self.parse_item(),
        }
    }

    /// Whether a `-` starts a line and touches what follows, as in `-1 => ...`.
    fn starts_negative_line(&self) -> bool {
        let minus = self.peek().span;
        minus.line != self.previous().span.line
            && self.peek_next().is_some_and(|t| t.span.start == minus.end)
    }

    fn parse_bridge_expr(&mut self) -> Result<Expr, Diagnostic> {
        let start = self.expect(&TokenKind::Bridge, "'puente'")?;
        let (lang, _) = self.expect_ident("para el lenguaje de bridge (ej. python, js)")?;
        let code = self.parse_expr(10)?;
        let span = start.merge(code.span);
        Ok(Expr::new(
            ExprKind::Bridge {
                lang,
                code: Box::new(code),
            },
            span,
        ))
    }

    fn parse_call(&mut self, callee: Expr) -> Result<Expr, Diagnostic> {
        self.expect(&TokenKind::LParen, "'('")?;
        let mut args: Vec<Expr> = Vec::new();
        if !self.check(&TokenKind::RParen) {
            loop {
                let arg = self.parse_argument()?;
                let after_named = args
                    .last()
                    .is_some_and(|a| matches!(a.kind, ExprKind::Named { .. }));
                if let ExprKind::Named { name, .. } = &arg.kind {
                    let repeated = args.iter().any(
                        |a| matches!(&a.kind, ExprKind::Named { name: other, .. } if other == name),
                    );
                    if repeated {
                        return Err(Diagnostic::new(
                            DiagnosticKind::ParseError,
                            format!("El argumento '{}' está repetido", name),
                            arg.span,
                        ));
                    }
                } else if after_named {
                    return Err(Diagnostic::new(
                        DiagnosticKind::ParseError,
                        "Los argumentos sin nombre van antes que los que llevan nombre",
                        arg.span,
                    ));
                }
                args.push(arg);
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
                if self.check(&TokenKind::RParen) {
                    break;
                }
            }
        }
        let end = self.expect(&TokenKind::RParen, "')'")?;
        let span = callee.span.merge(end);
        Ok(Expr::new(
            ExprKind::Call {
                callee: Box::new(callee),
                args,
            },
            span,
        ))
    }

    /// `etiqueta"a {x} b"` is `etiqueta(["a ", " b"], [x])`: the fixed pieces, always one more
    /// than the values, and the values as they are.
    fn parse_tagged_text(&mut self, tag: Expr) -> Result<Expr, Diagnostic> {
        let tok = self.advance().clone();
        let parts = match &tok.kind {
            TokenKind::Text(s) => vec![TemplatePart::Literal(s.clone())],
            TokenKind::TemplateText(raw) => parse_template_parts(raw, tok.span)?,
            _ => Vec::new(),
        };
        let mut fixed = vec![String::new()];
        let mut values = Vec::new();
        for part in parts {
            match part {
                TemplatePart::Literal(s) => fixed.last_mut().expect("never empty").push_str(&s),
                TemplatePart::Expr(e) => {
                    values.push(e);
                    fixed.push(String::new());
                }
            }
        }
        let fixed = fixed.into_iter().map(|s| Expr::new(ExprKind::Text(s), tok.span));
        let lists = [fixed.collect(), values];
        let span = tag.span.merge(tok.span);
        Ok(Expr::new(
            ExprKind::Call {
                callee: Box::new(tag),
                args: lists
                    .map(|items| Expr::new(ExprKind::List(items), tok.span))
                    .into(),
            },
            span,
        ))
    }

    fn parse_index(&mut self, object: Expr) -> Result<Expr, Diagnostic> {
        self.expect(&TokenKind::LBracket, "'['")?;
        let index = self.parse_expr(0)?;
        let end = self.expect(&TokenKind::RBracket, "']'")?;
        let span = object.span.merge(end);
        Ok(Expr::new(
            ExprKind::Index {
                object: Box::new(object),
                index: Box::new(index),
            },
            span,
        ))
    }
}

/// The value of `x |> f(_, _)`, which is worked out once.
const PIPED: &str = "__valor";

fn desugar_pipe(left: Expr, right: Expr, span: Span) -> Expr {
    match right.kind {
        ExprKind::Call { callee, mut args } => {
            let is_hole = |a: &&mut Expr| a.kind == ExprKind::Placeholder;
            match args.iter_mut().filter(is_hole).count() {
                0 => args.insert(0, left),
                1 => {
                    if let Some(hole) = args.iter_mut().find(is_hole) {
                        *hole = left;
                    }
                }
                _ => {
                    for hole in args.iter_mut().filter(is_hole) {
                        hole.kind = ExprKind::Ident(PIPED.into());
                    }
                    let call = Expr::new(ExprKind::Call { callee, args }, span);
                    let act = ExprKind::Lambda {
                        params: vec![PIPED.into()],
                        body: vec![Stmt::new(StmtKind::Give(Some(call)), span)],
                    };
                    return Expr::new(
                        ExprKind::Call {
                            callee: Box::new(Expr::new(act, span)),
                            args: vec![left],
                        },
                        span,
                    );
                }
            }
            Expr::new(ExprKind::Call { callee, args }, span)
        }
        _ => Expr::new(
            ExprKind::Call {
                callee: Box::new(right),
                args: vec![left],
            },
            span,
        ),
    }
}

/// Types have names like `Punto`, or `_Punto` when they are private to their file.
fn starts_upper(name: &str) -> bool {
    let name = name.trim_start_matches('_');
    name.chars().next().is_some_and(|c| c.is_uppercase())
}

fn native_call(name: &str, args: Vec<Expr>, span: Span) -> Expr {
    Expr::new(
        ExprKind::Call {
            callee: Box::new(Expr::new(ExprKind::Ident(name.into()), span)),
            args,
        },
        span,
    )
}

fn parse_template_parts(
    pieces: &[TemplatePiece],
    span: Span,
) -> Result<Vec<TemplatePart>, Diagnostic> {
    let relocate = |errs: Vec<Diagnostic>| {
        let mut d = errs.into_iter().next().unwrap_or_else(|| {
            Diagnostic::new(
                DiagnosticKind::ParseError,
                "Expresión inválida en '{...}'",
                span,
            )
        });
        if d.span.line == 0 {
            d.span = span;
        }
        d.with_hint("Si '{' es texto literal (CSS, JSON...), escríbelo como '\\{' y '\\}'")
    };
    pieces
        .iter()
        .map(|piece| match piece {
            TemplatePiece::Text(s) => Ok(TemplatePart::Literal(s.clone())),
            TemplatePiece::Expr { code, at, format } => {
                let tokens = Lexer::tokenize_piece(code, *at, span).map_err(relocate)?;
                let value = Parser::parse_single_expr(tokens).map_err(relocate)?;
                let Some(format) = format else {
                    return Ok(TemplatePart::Expr(value));
                };
                if !umbrix_ast::format::is_valid(format) {
                    return Err(Diagnostic::new(
                        DiagnosticKind::ParseError,
                        format!("Formato desconocido '{}'", format),
                        value.span,
                    )
                    .with_hint(umbrix_ast::format::HELP));
                }
                let at = value.span;
                let spec = Expr::new(ExprKind::Text(format.clone()), at);
                Ok(TemplatePart::Expr(native_call(
                    "__formatear",
                    vec![value, spec],
                    at,
                )))
            }
        })
        .collect()
}

fn infix_op(kind: &TokenKind) -> Option<(BinaryOp, u8)> {
    match kind {
        TokenKind::OrOr => Some((BinaryOp::Or, 3)),
        TokenKind::AndAnd => Some((BinaryOp::And, 4)),
        TokenKind::EqEq => Some((BinaryOp::Eq, 5)),
        TokenKind::BangEq => Some((BinaryOp::Neq, 5)),
        TokenKind::Lt => Some((BinaryOp::Lt, 6)),
        TokenKind::LtEq => Some((BinaryOp::Lte, 6)),
        TokenKind::Gt => Some((BinaryOp::Gt, 6)),
        TokenKind::GtEq => Some((BinaryOp::Gte, 6)),
        TokenKind::DotDot | TokenKind::DotDotEq => Some((BinaryOp::Range, 7)),
        TokenKind::Plus => Some((BinaryOp::Add, 8)),
        TokenKind::Minus => Some((BinaryOp::Sub, 8)),
        TokenKind::Star => Some((BinaryOp::Mul, 9)),
        TokenKind::Slash => Some((BinaryOp::Div, 9)),
        TokenKind::Percent => Some((BinaryOp::Mod, 9)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pipeline_with_placeholder_and_lambda() {
        let src = r#"
            [1, 2, 3] |> map(\x => x * 2) |> say
            10 |> restar(100, _) |> say
        "#;
        let tokens = Lexer::tokenize(src).unwrap();
        let program = Parser::parse(tokens).expect("should parse");
        assert_eq!(program.stmts.len(), 2);
    }

    #[test]
    fn postfix_operators_follow_expressions_of_several_lines() {
        let src = "def a = f(\n  1,\n  2\n)[0].x(3)\n[4, 5]\n(6)";
        let program = Parser::parse(Lexer::tokenize(src).unwrap()).unwrap();
        assert_eq!(program.stmts.len(), 3);
        let StmtKind::Binding { value, .. } = &program.stmts[0].kind else {
            panic!("se esperaba una variable");
        };
        assert!(matches!(value.kind, ExprKind::Call { .. }));
    }

    #[test]
    fn parses_shape_match_and_rescue() {
        let src = r#"
            shape Jugador { nombre: text, puntos: int }
            def j = Jugador { nombre: "Ana", puntos: 100 }
            def n = int("abc") or 0
            match j.puntos {
                100 => say "Máximo!"
                _ => say "Otro"
            }
        "#;
        let tokens = Lexer::tokenize(src).unwrap();
        let program = Parser::parse(tokens).expect("should parse");
        assert_eq!(program.stmts.len(), 4);
    }

    #[test]
    fn unfinished_programs_keep_everything_but_the_broken_line() {
        let src = "accion f(a: int) {\n  fijo b = a\n  fijo c = = a\n  decir b\n}\n\
                   estructura P {\n  x: int\n  y: 5\n  accion m(self) => self.\n}\n\
                   }\nfijo z = 3\nsi z > 1 {\n  decir z\n  fijo w = (\n";
        let (tokens, _) = Lexer::tokenize_anyway(src);
        let program = Parser::parse_anyway(tokens);
        let StmtKind::ActDecl { body, .. } = &program.stmts[0].kind else {
            panic!("{:?}", program.stmts[0]);
        };
        assert_eq!(body.len(), 2);
        let StmtKind::ShapeDecl { fields, .. } = &program.stmts[1].kind else {
            panic!("{:?}", program.stmts[1]);
        };
        assert_eq!(fields.len(), 1);
        assert!(matches!(&program.stmts[2].kind, StmtKind::Binding { name, .. } if name == "z"));
        assert!(matches!(&program.stmts[3].kind,
            StmtKind::When { then_branch, .. } if then_branch.len() == 1));
    }

    /// Cuts and damages a program everywhere: reading it must always end.
    #[test]
    fn any_damaged_program_can_be_read() {
        let src = include_str!("../../../tests/programas/lenguaje14.urx");
        for (i, _) in src.char_indices().step_by(23) {
            Parser::parse_anyway(Lexer::tokenize_anyway(&src[..i]).0);
            let tail = src[i..].chars().skip(3).collect::<String>();
            Parser::parse_anyway(Lexer::tokenize_anyway(&format!("{}{}", &src[..i], tail)).0);
        }
    }

    #[test]
    fn code_inside_nested_texts_knows_its_place() {
        let src = "decir 1\ndecir \"ñ {f(\"b {g(\"c {uno}\")} {dos}\")}\"";
        let program = Parser::parse(Lexer::tokenize(src).unwrap()).unwrap();
        let mut found = Vec::new();
        umbrix_ast::visit::walk_stmts(&program.stmts, &mut |_| {}, &mut |e| {
            if let ExprKind::Ident(name) = &e.kind {
                found.push(name.clone());
                assert_eq!(&src[e.span.start..e.span.end], name);
                assert_eq!(e.span.line, 2);
                let line = src.lines().nth(1).unwrap();
                let there: String = line.chars().skip(e.span.col - 1).collect();
                assert!(there.starts_with(name), "{name}");
            }
        });
        assert_eq!(found, ["f", "g", "uno", "dos"]);
    }
}
