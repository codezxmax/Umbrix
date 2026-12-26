//! Patterns of `segun`: what they name, whether they make sense and whether they cover
//! every possible value.

use crate::flow::may_take_null;
use crate::{did_you_mean, quoted_list, Kind, Symbol, TypeChecker};
use umbrix_ast::{BinaryOp, Expr, ExprKind, MatchPattern, Span, Type};

/// The set and the option that a pattern names, with its data or without it.
fn variant_of(pattern: &MatchPattern) -> Option<(&str, &str)> {
    let path = match pattern {
        MatchPattern::Expr(e) => e,
        MatchPattern::Variant { path, .. } => path,
        _ => return None,
    };
    match &path.kind {
        ExprKind::FieldAccess { object, field } => match &object.kind {
            ExprKind::Ident(set) => Some((set, field)),
            _ => None,
        },
        _ => None,
    }
}

const ANYTHING: &MatchPattern = &MatchPattern::Wildcard;

fn is_free(pattern: &MatchPattern) -> bool {
    matches!(pattern, MatchPattern::Wildcard | MatchPattern::Bind { .. })
}

fn is_literal(pattern: &MatchPattern, kind: &ExprKind) -> bool {
    matches!(pattern, MatchPattern::Expr(e) if e.kind == *kind)
}

/// What each case asks of the values that are looked at.
type Row<'p> = Vec<&'p MatchPattern>;

/// Each alternative of `a | b` on its own.
fn alternatives(pattern: &MatchPattern) -> &[MatchPattern] {
    match pattern {
        MatchPattern::Any(options) => options,
        single => std::slice::from_ref(single),
    }
}

/// Type of the values that reach the cases after this one: `nulo` may have been taken.
pub(crate) fn left_after(pattern: &MatchPattern, guard: Option<&Expr>, subject: Type) -> Type {
    let is_null = |p: &MatchPattern| matches!(p, MatchPattern::Expr(e) if e.kind == ExprKind::Null);
    match subject {
        Type::Optional(inner)
            if guard.is_none() && alternatives(pattern).iter().any(is_null) =>
        {
            *inner
        }
        other => other,
    }
}

/// Patterns for each value inside the one that `pattern` takes, when it has `count`.
fn parts_of(pattern: &MatchPattern, count: usize) -> Option<Row<'_>> {
    let mut parts: Row = match pattern {
        MatchPattern::Variant { args, .. } => args.iter().collect(),
        MatchPattern::List { items, .. } => items.iter().collect(),
        _ => Vec::new(),
    };
    // Whoever wrote too many has already been told.
    if parts.len() > count {
        return None;
    }
    parts.resize(count, ANYTHING);
    Some(parts)
}

impl TypeChecker {
    /// Checks what goes before `=>` and leaves its names, and what it proves, for the arm.
    /// `ty` is the type of the subject in this arm.
    pub(crate) fn arm_head(
        &mut self,
        pattern: &MatchPattern,
        guard: Option<&Expr>,
        subject: &Expr,
        ty: &Type,
    ) {
        if !matches!(ty, Type::Optional(_)) || !may_take_null(pattern) {
            self.assume(subject);
        }
        self.pattern(pattern, ty);
        if let Some(guard) = guard {
            self.condition(guard, "segun");
            self.assume_when(guard, true);
        }
    }

    /// Combinations of values that no row takes, written as patterns. `steps` limits the
    /// work with patterns made to be slow.
    fn uncovered(&self, types: &[Type], rows: &[Row], steps: &mut usize) -> Vec<Vec<String>> {
        let Some((ty, others)) = types.split_first() else {
            return if rows.is_empty() { vec![Vec::new()] } else { Vec::new() };
        };
        if *steps == 0 {
            return Vec::new();
        }
        *steps -= 1;
        let rows: Vec<Row> = rows
            .iter()
            .flat_map(|row| {
                alternatives(row[0]).iter().map(|first| {
                    let mut row = row.clone();
                    row[0] = first;
                    row
                })
            })
            .collect();
        // What is left once the first value is `shown`, for the rows that accept it with
        // these patterns for what it has inside.
        let mut out = Vec::new();
        let mut split = |shown: &dyn Fn(&[String]) -> String,
                         inside: &[Type],
                         accept: &dyn Fn(&'_ MatchPattern) -> bool| {
            let rows: Vec<Row> = rows
                .iter()
                .filter(|r| accept(r[0]))
                .filter_map(|r| {
                    let mut row = parts_of(r[0], inside.len())?;
                    row.extend(&r[1..]);
                    Some(row)
                })
                .collect();
            let types: Vec<Type> = inside.iter().chain(others).cloned().collect();
            for mut found in self.uncovered(&types, &rows, steps) {
                let rest = found.split_off(inside.len());
                out.push(std::iter::once(shown(&found)).chain(rest).collect());
            }
        };

        if let Type::Optional(inner) = ty {
            split(&|_| "nulo".into(), &[], &|p| {
                is_free(p) || is_literal(p, &ExprKind::Null)
            });
            let present: Vec<Row> = rows
                .iter()
                .filter(|r| !is_literal(r[0], &ExprKind::Null))
                .cloned()
                .collect();
            let types: Vec<Type> = std::iter::once(&**inner).chain(others).cloned().collect();
            out.extend(self.uncovered(&types, &present, steps));
            return out;
        }
        if rows.iter().all(|r| is_free(r[0])) {
            split(&|_| "_".into(), &[], &|_| true);
            return out;
        }
        let (named, args) = ty.named().unzip();
        let args = args.unwrap_or_default();
        let set = match named {
            Some(name) => Some(name),
            _ => rows.iter().find_map(|r| variant_of(r[0])).map(|(set, _)| set),
        };
        if let Some(options) = set.and_then(|s| self.enums.get(s)) {
            for v in options {
                let types = v.fields.iter();
                let inside: Vec<Type> = types
                    .map(|(_, t)| self.seen_from(set.unwrap_or_default(), args, t))
                    .collect();
                let shown = |parts: &[String]| match parts {
                    parts if parts.iter().all(|p| p == "_") => v.name.clone(),
                    parts => format!("{}({})", v.name, parts.join(", ")),
                };
                split(&shown, &inside, &|p| {
                    is_free(p) || variant_of(p).is_some_and(|(_, name)| name == v.name)
                });
            }
            return out;
        }
        let truth = [(true, "verdadero"), (false, "falso")];
        if rows.iter().any(|r| truth.iter().any(|(b, _)| is_literal(r[0], &ExprKind::Bool(*b)))) {
            for (value, shown) in truth {
                split(&|_| shown.into(), &[], &|p| {
                    is_free(p) || is_literal(p, &ExprKind::Bool(value))
                });
            }
            return out;
        }
        let longest = rows.iter().filter_map(|r| match r[0] {
            MatchPattern::List { items, .. } => Some(items.len()),
            _ => None,
        });
        if let Some(longest) = longest.max() {
            let element = match ty {
                Type::List(t) => (**t).clone(),
                Type::Bytes => Type::Int,
                _ => Type::Any,
            };
            // Every list longer than any pattern is taken by the same ones.
            for len in 0..=longest + 1 {
                let shown = |parts: &[String]| {
                    let more = if len > longest { ", ..." } else { "" };
                    format!("[{}{}]", parts.join(", "), more)
                };
                split(&shown, &vec![element.clone(); len], &|p| match p {
                    MatchPattern::List { items, rest, .. } => {
                        items.len() == len || (rest.is_some() && items.len() < len)
                    }
                    p => is_free(p),
                });
            }
            return out;
        }
        // Numbers, texts, maps: there is always another one.
        split(&|_| "_".into(), &[], &|p| match p {
            MatchPattern::Map { fields, .. } => {
                ty.named().is_some() && fields.iter().all(|(_, p)| is_free(p))
            }
            p => is_free(p),
        });
        out
    }

    /// Whether every value has a case. Reports the ones that do not when that is a mistake:
    /// always for options, and for anything if the `segun` must give a value.
    pub(crate) fn check_coverage<'p>(
        &mut self,
        subject: &Type,
        arms: impl Iterator<Item = (&'p MatchPattern, bool)>,
        span: Span,
        as_value: bool,
    ) -> bool {
        let rows: Vec<Row> = arms
            .filter(|(_, guarded)| !guarded)
            .map(|(p, _)| vec![p])
            .collect();
        let missing = self.uncovered(std::slice::from_ref(subject), &rows, &mut 5_000);
        let mut missing: Vec<String> = missing.into_iter().flatten().collect();
        missing.dedup();
        if missing.is_empty() {
            self.note_complete(span);
            return true;
        }
        let subject = match subject {
            Type::Optional(inner) => &**inner,
            other => other,
        };
        let set = match subject {
            Type::Shape(name) | Type::Generic { name, .. } => Some(name.as_str()),
            _ if as_value => rows
                .iter()
                .flat_map(|r| alternatives(r[0]))
                .find_map(variant_of)
                .map(|(set, _)| set),
            _ => None,
        };
        let set = set.and_then(|s| self.enums.get_key_value(s));
        if let Some((_, options)) = set {
            if missing.iter().any(|m| m == "_") {
                missing = options.iter().map(|v| v.name.clone()).collect();
            }
        }
        let set = set.map(|(name, _)| name.clone());
        let names: Vec<&str> = missing.iter().take(8).map(String::as_str).collect();
        let advice = Some("Agrégalos, o usa '_' para el resto".to_string());
        if let Some(set) = set {
            self.error(
                format!(
                    "A 'segun' le faltan casos de '{}': {}",
                    set,
                    quoted_list(&names)
                ),
                span,
                advice,
            );
        } else if as_value && !names.contains(&"_") {
            self.error(
                format!("A 'segun' le faltan casos: {}", quoted_list(&names)),
                span,
                advice,
            );
        } else if as_value {
            self.error(
                "Un 'segun' usado como valor necesita un caso '_'".into(),
                span,
                Some("Sin él no habría resultado para los valores no previstos".into()),
            );
        }
        false
    }

    /// Checks a pattern and declares the names it gives.
    pub(crate) fn pattern(&mut self, pattern: &MatchPattern, subject: &Type) {
        match pattern {
            MatchPattern::Wildcard => {}
            MatchPattern::Bind { name, span } => {
                let mut sym = Symbol::variable(subject.clone(), false, *span);
                sym.used = !self.strict;
                self.note_variable(Kind::Constant, name, &sym);
                self.define(name, sym);
            }
            MatchPattern::Expr(Expr {
                kind:
                    ExprKind::Binary {
                        left,
                        op: BinaryOp::Range | BinaryOp::UpTo,
                        right,
                    },
                span,
            }) => {
                for side in [left, right] {
                    let ty = self.expr(side);
                    if !matches!(ty, Type::Int | Type::Float | Type::Number | Type::Any) {
                        self.error(
                            format!("Los límites de un rango deben ser números, no '{}'", ty),
                            side.span,
                            None,
                        );
                    }
                }
                self.check_possible(&Type::Number, subject, *span);
            }
            MatchPattern::Expr(e) => {
                let ty = self.expr(e);
                self.check_possible(&ty, subject, e.span);
            }
            MatchPattern::Variant { path, args, span } => {
                self.expr(path);
                let ExprKind::FieldAccess { object, field } = &path.kind else {
                    return;
                };
                let ExprKind::Ident(set) = &object.kind else {
                    return;
                };
                let info = self
                    .enums
                    .get(set)
                    .and_then(|vs| vs.iter().find(|v| v.name == *field))
                    .cloned();
                let Some(info) = info else {
                    // `expr` has already complained about the name.
                    args.iter().for_each(|p| self.pattern(p, &Type::Any));
                    return;
                };
                if args.len() != info.fields.len() {
                    let names: Vec<&str> = info.fields.iter().map(|(n, _)| n.as_str()).collect();
                    self.error(
                        format!(
                            "La opción '{}.{}' lleva {} dato(s), no {}",
                            set,
                            field,
                            info.fields.len(),
                            args.len()
                        ),
                        *span,
                        (!names.is_empty())
                            .then(|| format!("Sus datos son: {}", names.join(", "))),
                    );
                }
                let mine = Type::Shape(set.clone());
                self.check_possible(&mine, subject, path.span);
                let given = match subject {
                    Type::Optional(inner) => inner.named(),
                    other => other.named(),
                };
                let given = given.filter(|(name, _)| name == set).map_or(&[][..], |(_, args)| args);
                for (i, p) in args.iter().enumerate() {
                    let ty = info.fields.get(i).map(|(_, t)| self.seen_from(set, given, t));
                    let ty = ty.unwrap_or(Type::Any);
                    self.pattern(p, &ty);
                }
            }
            MatchPattern::List { items, rest, span } => {
                let element = match subject {
                    Type::List(t) => (**t).clone(),
                    Type::Bytes => Type::Int,
                    _ => Type::Any,
                };
                for p in items {
                    self.pattern(p, &element);
                }
                if let Some(Some(name)) = rest {
                    let mut sym =
                        Symbol::variable(Type::List(Box::new(element)), false, *span);
                    sym.used = !self.strict;
                    self.note_variable(Kind::Constant, name, &sym);
                    self.define(name, sym);
                }
            }
            MatchPattern::Map { fields, span } => {
                for (key, p) in fields {
                    let ty = match subject {
                        Type::Map(inner) => (**inner).clone(),
                        Type::Shape(shape) | Type::Generic { name: shape, .. } => match self.shapes.get(shape) {
                            Some(info) => match info.get(key) {
                                Some(m) => {
                                    let args = subject.named().map_or(&[][..], |(_, args)| args);
                                    self.seen_from(shape, args, &m.ty)
                                }
                                None => {
                                    let hint = did_you_mean(key, info.names());
                                    let message =
                                        format!("La estructura '{}' no tiene el campo '{}'", shape, key);
                                    self.error(message, *span, hint);
                                    Type::Any
                                }
                            },
                            None => Type::Any,
                        },
                        _ => Type::Any,
                    };
                    self.pattern(p, &ty);
                }
            }
            MatchPattern::Any(options) => {
                for p in options {
                    self.pattern(p, subject);
                }
            }
        }
    }

    /// Reports a case that can never happen, like a text among numbers.
    fn check_possible(&mut self, pattern: &Type, subject: &Type, at: Span) {
        let (subject, pattern) = match (subject, pattern) {
            (Type::Optional(inner), p) => (&**inner, p),
            (s, p) => (s, p),
        };
        let number = |t: &Type| matches!(t, Type::Int | Type::Float | Type::Number);
        let same = self.fits(pattern, subject)
            || self.fits(subject, pattern)
            || (number(pattern) && number(subject))
            || matches!(pattern, Type::Void | Type::Act { .. });
        if !same {
            self.error(
                format!(
                    "Este caso nunca ocurre: el valor es '{}' y el caso es '{}'",
                    subject, pattern
                ),
                at,
                None,
            );
        }
    }
}
