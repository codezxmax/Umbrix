use umbrix_ast::visit::walk_expr;
use umbrix_ast::{
    AssignTarget, BinaryOp, Diagnostic, DiagnosticKind, Expr, ExprKind, FieldDef, MatchArm,
    MatchPattern, MethodDef, Param, Program, Span, Stmt, StmtKind, TemplatePart, Type, UnaryOp,
};
use umbrix_lexer::{Lexer, TemplatePiece, Token, TokenKind};

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    errors: Vec<Diagnostic>,
    depth: usize,
}

/// Nesting limit for expressions and blocks, so hostile or generated input
/// reports an error instead of overflowing the native stack.
const MAX_NESTING: usize = 400;

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            pos: 0,
            errors: Vec::new(),
            depth: 0,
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
            match self.parse_stmt() {
                Ok(stmt) => stmts.push(stmt),
                Err(diag) => {
                    self.errors.push(diag);
                    self.synchronize();
                }
            }
        }
        Program { stmts }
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
            _ => Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                format!(
                    "Se esperaba un identificador {}, pero se encontró '{}'",
                    context, tok.kind
                ),
                tok.span,
            )),
        }
    }

    fn consume_optional_semicolon(&mut self) {
        self.match_kind(&TokenKind::Semicolon);
    }

    fn synchronize(&mut self) {
        self.advance();
        while !self.is_eof() {
            if matches!(self.previous().kind, TokenKind::Semicolon | TokenKind::RBrace) {
                return;
            }
            match self.peek().kind {
                TokenKind::Def
                | TokenKind::Var
                | TokenKind::Act
                | TokenKind::Shape
                | TokenKind::Use
                | TokenKind::When
                | TokenKind::Match
                | TokenKind::Loop
                | TokenKind::Give
                | TokenKind::Say => return,
                _ => {
                    self.advance();
                }
            }
        }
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
            _ if self.at_enum_decl() => self.parse_enum_decl(),
            _ => self.parse_expr_or_assign_stmt(),
        }
    }

    /// `opciones` is only special in front of a capitalized name, so programs can keep
    /// using it as a variable.
    fn at_enum_decl(&self) -> bool {
        matches!(&self.peek().kind, TokenKind::Ident(w) if w == "opciones" || w == "enum")
            && matches!(
                self.peek_next().map(|t| &t.kind),
                Some(TokenKind::Ident(n)) if starts_upper(n)
            )
    }

    fn parse_enum_decl(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.advance().span;
        let (name, _) = self.expect_ident("para el nombre de las opciones")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut variants: Vec<String> = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            let (variant, span) = self.expect_ident("para la opción")?;
            if variants.contains(&variant) {
                return Err(Diagnostic::new(
                    DiagnosticKind::ParseError,
                    format!("La opción '{}' está repetida en '{}'", variant, name),
                    span,
                ));
            }
            variants.push(variant);
            self.match_kind(&TokenKind::Comma);
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(Stmt::new(
            StmtKind::EnumDecl { name, variants },
            start.merge(end),
        ))
    }

    fn parse_binding_stmt(&mut self, mutable: bool) -> Result<Stmt, Diagnostic> {
        let start = self.advance().span;

        // Map destructuring: `def { a, b } = mapa`
        if self.match_kind(&TokenKind::LBrace) {
            let mut names = Vec::new();
            while !self.check(&TokenKind::RBrace) && !self.is_eof() {
                let (n, _) = self.expect_ident("para la desestructuración de mapa")?;
                names.push(n);
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBrace, "'}'")?;
            self.expect(&TokenKind::Eq, "'='")?;
            let value = self.parse_expr(0)?;
            let span = start.merge(value.span);
            self.consume_optional_semicolon();
            return Ok(Stmt::new(
                StmtKind::DestructureMap {
                    names,
                    mutable,
                    value,
                },
                span,
            ));
        }

        // List destructuring: `def [a, b] = lista`
        if self.match_kind(&TokenKind::LBracket) {
            let mut names = Vec::new();
            while !self.check(&TokenKind::RBracket) && !self.is_eof() {
                let (n, _) = self.expect_ident("para la desestructuración de lista")?;
                names.push(n);
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBracket, "']'")?;
            self.expect(&TokenKind::Eq, "'='")?;
            let value = self.parse_expr(0)?;
            let span = start.merge(value.span);
            self.consume_optional_semicolon();
            return Ok(Stmt::new(
                StmtKind::DestructureList {
                    names,
                    mutable,
                    value,
                },
                span,
            ));
        }

        let (name, _) = self.expect_ident("para el nombre de la variable")?;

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
        let start = self.expect(&TokenKind::Act, "'act'")?;
        let (name, _) = self.expect_ident("para el nombre de la acción")?;
        self.expect(&TokenKind::LParen, "'('")?;

        let mut params = Vec::new();
        if !self.check(&TokenKind::RParen) {
            loop {
                let (param_name, p_span) = self.expect_ident("para el parámetro")?;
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

        let return_type = if self.match_kind(&TokenKind::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };

        if self.match_kind(&TokenKind::FatArrow) {
            let expr = self.parse_expr(0)?;
            let end_span = expr.span;
            self.consume_optional_semicolon();
            let body = vec![Stmt::new(StmtKind::Give(Some(expr)), end_span)];
            Ok(Stmt::new(
                StmtKind::ActDecl {
                    name,
                    params,
                    return_type,
                    body,
                },
                start.merge(end_span),
            ))
        } else {
            let (body, end_span) = self.parse_block()?;
            Ok(Stmt::new(
                StmtKind::ActDecl {
                    name,
                    params,
                    return_type,
                    body,
                },
                start.merge(end_span),
            ))
        }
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
        let start = self.expect(&TokenKind::Shape, "'shape'")?;
        let (name, _) = self.expect_ident("para el nombre del shape")?;
        self.expect(&TokenKind::LBrace, "'{'")?;

        let mut fields = Vec::new();
        let mut methods = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            if self.check(&TokenKind::Act) {
                let act_stmt = self.parse_act_decl()?;
                if let StmtKind::ActDecl {
                    name: mname,
                    params,
                    return_type,
                    body,
                } = act_stmt.kind
                {
                    methods.push(MethodDef {
                        name: mname,
                        params,
                        return_type,
                        body,
                        span: act_stmt.span,
                    });
                }
                continue;
            }
            let (fname, fspan) = self.expect_ident("para el campo del shape")?;
            let ty = if self.match_kind(&TokenKind::Colon) {
                Some(self.parse_type()?)
            } else {
                None
            };
            let default = self.parse_default()?;
            fields.push(FieldDef {
                name: fname,
                ty,
                default,
                span: fspan,
            });
            self.match_kind(&TokenKind::Comma);
        }
        let end = self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(Stmt::new(
            StmtKind::ShapeDecl {
                name,
                fields,
                methods,
            },
            start.merge(end),
        ))
    }

    fn parse_use_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::Use, "'use'")?;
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
                        "Se esperaba la ruta del módulo entre comillas tras 'use', se encontró '{}'",
                        tok.kind
                    ),
                    tok.span,
                ));
            }
        };
        let span = start.merge(tok.span);
        self.consume_optional_semicolon();
        Ok(Stmt::new(StmtKind::Use { path }, span))
    }

    fn parse_spawn_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::Spawn, "'spawn'")?;
        let (body, end) = self.parse_block()?;
        Ok(Stmt::new(StmtKind::Spawn { body }, start.merge(end)))
    }

    fn parse_give_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::Give, "'give'")?;
        let next = self.peek();
        let has_expr = !matches!(
            next.kind,
            TokenKind::Semicolon | TokenKind::RBrace | TokenKind::Eof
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
        let start = self.expect(&TokenKind::Say, "'say'")?;
        let expr = self.parse_expr(0)?;
        let span = start.merge(expr.span);
        self.consume_optional_semicolon();
        Ok(Stmt::new(StmtKind::Say(expr), span))
    }

    fn parse_when_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let start = self.expect(&TokenKind::When, "'when'")?;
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
        let start = self.expect(&TokenKind::Match, "'match'")?;
        let subject = self.parse_expr(0)?;
        self.expect(&TokenKind::LBrace, "'{'")?;

        let mut arms = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            let arm_start = self.peek().span;
            let pattern = if self.match_kind(&TokenKind::Underscore) {
                MatchPattern::Wildcard
            } else {
                MatchPattern::Expr(self.parse_expr(0)?)
            };
            self.expect(&TokenKind::FatArrow, "'=>'")?;
            let (body, arm_end) = if self.check(&TokenKind::LBrace) {
                self.parse_block()?
            } else {
                let s = self.parse_stmt()?;
                let sp = s.span;
                (vec![s], sp)
            };
            self.match_kind(&TokenKind::Comma);
            arms.push(MatchArm {
                pattern,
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
        let start = self.expect(&TokenKind::Loop, "'loop'")?;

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
                let (var, _) = self.expect_ident("para la variable del bucle")?;
                let value_var = if self.match_kind(&TokenKind::Comma) {
                    Some(self.expect_ident("para el valor del bucle")?.0)
                } else {
                    None
                };
                self.expect(&TokenKind::In, "'in'")?;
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
            stmts.push(self.parse_stmt()?);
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
        if self.match_kind(&TokenKind::LBracket) {
            let inner = self.parse_type()?;
            self.expect(&TokenKind::RBracket, "']'")?;
            return Ok(Type::List(Box::new(inner)));
        }

        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(name) => {
                self.advance();
                match name.as_str() {
                    "int" => Ok(Type::Int),
                    "float" => Ok(Type::Float),
                    "bool" => Ok(Type::Bool),
                    "text" => Ok(Type::Text),
                    "void" => Ok(Type::Void),
                    "map" => Ok(Type::Map),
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
            if self.check(&TokenKind::Dot) && attached {
                self.advance();
                let (field, fspan) = self.expect_ident("para el nombre del campo")?;
                let span = left.span.merge(fspan);
                left = Expr::new(
                    ExprKind::FieldAccess {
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

            // Native pipeline operator: `left |> right` (precedence 2, allowed across lines!)
            if self.check(&TokenKind::Pipe) && 2 >= min_prec {
                self.advance();
                let right = self.parse_expr(3)?;
                let span = left.span.merge(right.span);
                left = desugar_pipe(left, right, span);
                continue;
            }

            let Some((op, prec)) = infix_op(&self.peek().kind) else {
                break;
            };
            if prec < min_prec {
                break;
            }

            self.advance();
            let right = self.parse_expr(prec + 1)?;
            let span = left.span.merge(right.span);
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
                    self.advance();
                    let mut fields = Vec::new();
                    while !self.check(&TokenKind::RBrace) && !self.is_eof() {
                        let (fname, _) = self.expect_ident("para el campo")?;
                        self.expect(&TokenKind::Colon, "':'")?;
                        let val = self.parse_expr(0)?;
                        fields.push((fname, val));
                        if !self.match_kind(&TokenKind::Comma) {
                            break;
                        }
                    }
                    let end = self.expect(&TokenKind::RBrace, "'}'")?;
                    Ok(Expr::new(
                        ExprKind::ShapeInit { name, fields },
                        tok.span.merge(end),
                    ))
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
                        items.push(self.parse_expr(0)?);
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
        let start = self.expect(&TokenKind::When, "'when'")?;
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
        let span = start.merge(else_value.span);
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
        let start = self.expect(&TokenKind::Match, "'match'")?;
        let subject = self.parse_expr(0)?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut arms = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.is_eof() {
            let pattern = if self.match_kind(&TokenKind::Underscore) {
                MatchPattern::Wildcard
            } else {
                MatchPattern::Expr(self.parse_expr(0)?)
            };
            self.expect(&TokenKind::FatArrow, "'=>'")?;
            arms.push((pattern, self.parse_expr(0)?));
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

    fn parse_lambda(&mut self) -> Result<Expr, Diagnostic> {
        let start = self.expect(&TokenKind::Backslash, "'\\'")?;
        let mut params = Vec::new();

        if self.match_kind(&TokenKind::LParen) {
            if !self.check(&TokenKind::RParen) {
                loop {
                    let (p, _) = self.expect_ident("para el parámetro de la lambda")?;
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
                let (p, _) = self.expect_ident("para el parámetro de la lambda")?;
                params.push(p);
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
            }
        }

        self.expect(&TokenKind::FatArrow, "'=>'")?;
        let body = self.parse_expr(0)?;
        let span = start.merge(body.span);
        Ok(Expr::new(
            ExprKind::Lambda {
                params,
                body: Box::new(body),
            },
            span,
        ))
    }

    fn parse_bridge_expr(&mut self) -> Result<Expr, Diagnostic> {
        let start = self.expect(&TokenKind::Bridge, "'bridge'")?;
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
        let mut args = Vec::new();
        if !self.check(&TokenKind::RParen) {
            loop {
                args.push(self.parse_expr(0)?);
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

fn desugar_pipe(left: Expr, right: Expr, span: Span) -> Expr {
    match right.kind {
        ExprKind::Call { callee, mut args } => {
            let mut replaced = false;
            for arg in &mut args {
                if matches!(arg.kind, ExprKind::Placeholder) {
                    *arg = left.clone();
                    replaced = true;
                }
            }
            if !replaced {
                args.insert(0, left);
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

fn starts_upper(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_uppercase())
}

fn parse_template_parts(
    pieces: &[TemplatePiece],
    span: Span,
) -> Result<Vec<TemplatePart>, Diagnostic> {
    // The inner lexer counts from 1:1, so report everything at the text itself.
    let relocate = |errs: Vec<Diagnostic>| {
        let mut d = errs.into_iter().next().unwrap_or_else(|| {
            Diagnostic::new(
                DiagnosticKind::ParseError,
                "Expresión inválida en '{...}'",
                span,
            )
        });
        d.span = span;
        d.with_hint("Si '{' es texto literal (CSS, JSON...), escríbelo como '\\{' y '\\}'")
    };
    pieces
        .iter()
        .map(|piece| match piece {
            TemplatePiece::Text(s) => Ok(TemplatePart::Literal(s.clone())),
            TemplatePiece::Expr(code) => {
                let mut tokens = Lexer::tokenize(code).map_err(relocate)?;
                for tok in &mut tokens {
                    tok.span = span;
                }
                Parser::parse_single_expr(tokens)
                    .map(TemplatePart::Expr)
                    .map_err(relocate)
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
        TokenKind::DotDot => Some((BinaryOp::Range, 7)),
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
}
