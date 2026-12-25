//! Patterns of `segun`. They are read as expressions and then converted, so both share
//! one grammar: `Figura.Circulo(r)`, `[primero, ...resto]`, `{ tipo: "a", nombre }`.

use crate::{starts_upper, Parser};
use umbrix_ast::visit::walk_expr;
use umbrix_ast::{
    BinaryOp, Diagnostic, DiagnosticKind, Expr, ExprKind, MatchPattern, Span, UnaryOp,
};
use umbrix_lexer::TokenKind;

/// Tighter than `??` and `|>`, which have no meaning in a pattern.
pub(crate) const PRECEDENCE: u8 = 3;

/// Stands for the `|` of `Figura.Circulo(1 | 2)` until the expression becomes a pattern.
const BAR: &str = "|";

pub(crate) fn alternatives(left: Expr, right: Expr) -> Expr {
    let span = left.span.merge(right.span);
    let bar = Expr::new(ExprKind::Ident(BAR.into()), span);
    Expr::new(
        ExprKind::Call {
            callee: Box::new(bar),
            args: vec![left, right],
        },
        span,
    )
}

fn is_bar(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Ident(name) if name == BAR)
}

/// The options of `a | b | c`, checking that all of them name the same values.
fn any_of(options: Vec<MatchPattern>, span: Span) -> Result<MatchPattern, Diagnostic> {
    if options.iter().any(|p| !same_names(&options[0], p)) {
        return Err(Diagnostic::new(
            DiagnosticKind::ParseError,
            "Las alternativas separadas por '|' deben nombrar los mismos valores",
            span,
        ));
    }
    let mut all = Vec::new();
    for p in options {
        match p {
            MatchPattern::Any(inner) => all.extend(inner),
            single => all.push(single),
        }
    }
    Ok(if all.len() == 1 {
        all.remove(0)
    } else {
        MatchPattern::Any(all)
    })
}

impl Parser {
    /// `patron [| patron]* [si condicion] =>`
    pub(crate) fn parse_arm_head(
        &mut self,
    ) -> Result<(MatchPattern, Option<Expr>), Diagnostic> {
        let start = self.peek().span;
        let mut options = Vec::new();
        loop {
            let outer = std::mem::replace(&mut self.in_pattern, true);
            let expr = self.parse_expr(PRECEDENCE);
            self.in_pattern = outer;
            options.push(to_pattern(expr?, true)?);
            if !self.match_kind(&TokenKind::Bar) {
                break;
            }
        }
        let pattern = any_of(options, start.merge(self.previous().span))?;
        let guard = if self.match_kind(&TokenKind::When) {
            Some(self.parse_expr(0)?)
        } else {
            None
        };
        self.expect(&TokenKind::FatArrow, "'=>'")?;
        Ok((pattern, guard))
    }
}

fn same_names(a: &MatchPattern, b: &MatchPattern) -> bool {
    let sorted = |p: &MatchPattern| {
        let mut names: Vec<String> = p.bindings().into_iter().map(String::from).collect();
        names.sort();
        names
    };
    sorted(a) == sorted(b)
}

fn to_pattern(expr: Expr, top: bool) -> Result<MatchPattern, Diagnostic> {
    let span = expr.span;
    let fail = |msg: &str| Diagnostic::new(DiagnosticKind::ParseError, msg, span);
    let pattern = match expr.kind {
        ExprKind::Placeholder => MatchPattern::Wildcard,
        // At the top a name is a value to compare with; `_ si x > 3` covers the rest.
        ExprKind::Ident(name) if !top && !starts_upper(&name) => {
            MatchPattern::Bind { name, span }
        }
        ExprKind::Call { callee, args } if is_bar(&callee) => {
            let options = args
                .into_iter()
                .map(|a| to_pattern(a, top))
                .collect::<Result<_, _>>()?;
            return any_of(options, span);
        }
        ExprKind::Call { callee, args } if is_variant(&callee) => MatchPattern::Variant {
            path: *callee,
            args: args
                .into_iter()
                .map(|a| match a.kind {
                    ExprKind::Named { .. } | ExprKind::Spread(_) => Err(Diagnostic::new(
                        DiagnosticKind::ParseError,
                        "Los datos de una opción se nombran por su posición: Figura.Circulo(r)",
                        a.span,
                    )),
                    _ => to_pattern(a, false),
                })
                .collect::<Result<_, _>>()?,
            span,
        },
        ExprKind::List(mut items) => {
            let rest = match items.last().map(|e| &e.kind) {
                Some(ExprKind::Spread(inner)) => {
                    let rest = match &inner.kind {
                        ExprKind::Placeholder => None,
                        ExprKind::Ident(name) => Some(name.clone()),
                        _ => return Err(fail("Después de '...' va un nombre")),
                    };
                    items.pop();
                    Some(rest)
                }
                _ => None,
            };
            MatchPattern::List {
                items: items
                    .into_iter()
                    .map(|e| to_pattern(e, false))
                    .collect::<Result<_, _>>()?,
                rest,
                span,
            }
        }
        ExprKind::Map(fields) => MatchPattern::Map {
            fields: fields
                .into_iter()
                // `{ nombre, ... }`: the other keys never matter.
                .filter(|(_, e)| {
                    !matches!(&e.kind, ExprKind::Spread(i) if i.kind == ExprKind::Placeholder)
                })
                .map(|(k, e)| Ok((k, to_pattern(e, false)?)))
                .collect::<Result<_, Diagnostic>>()?,
            span,
        },
        ExprKind::Spread(_) => return Err(fail("'...' solo puede ir al final de la lista")),
        ExprKind::Grouping(inner) => return to_pattern(*inner, top),
        kind @ (ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Text(_)
        | ExprKind::Null
        | ExprKind::Template(_)
        | ExprKind::Ident(_)
        | ExprKind::FieldAccess { .. }
        | ExprKind::Index { .. }
        | ExprKind::Call { .. }
        | ExprKind::ShapeInit { .. }
        | ExprKind::Unary {
            op: UnaryOp::Neg, ..
        }
        | ExprKind::Binary {
            op:
                BinaryOp::Range
                | BinaryOp::UpTo
                | BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::Div
                | BinaryOp::Mod,
            ..
        }) => {
            let value = Expr::new(kind, span);
            let mut has_bar = false;
            let mut inner_range = false;
            walk_expr(&value, &mut |_| {}, &mut |e| {
                has_bar |= is_bar(e);
                let up_to = matches!(e.kind, ExprKind::Binary { op: BinaryOp::UpTo, .. });
                inner_range |= up_to && !std::ptr::eq(e, &value);
            });
            if has_bar {
                return Err(fail("Las alternativas '|' separan casos, no partes de un cálculo"));
            }
            if inner_range {
                return Err(fail("Un rango '..=' es un caso completo, no parte de un cálculo"));
            }
            MatchPattern::Expr(value)
        }
        _ => {
            return Err(fail("Esto no se puede usar como caso de 'segun'")
                .with_hint("Para una condición escribe: _ si condicion => ..."))
        }
    };
    Ok(pattern)
}

/// `Figura.Circulo` or `modulo.Figura.Circulo`
fn is_variant(callee: &Expr) -> bool {
    let is_set = |e: &Expr| match &e.kind {
        ExprKind::Ident(set) => starts_upper(set),
        ExprKind::FieldAccess { object, field } => {
            starts_upper(field) && matches!(object.kind, ExprKind::Ident(_))
        }
        _ => false,
    };
    matches!(
        &callee.kind,
        ExprKind::FieldAccess { object, field } if starts_upper(field) && is_set(object)
    )
}
