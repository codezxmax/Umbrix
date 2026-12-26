//! Calls: number, names and types of the arguments, and the type of the result.

use crate::{named_type, did_you_mean, quoted_list, Kind, Signature, Symbol, TypeChecker};
use std::collections::HashMap;
use umbrix_ast::{Expr, ExprKind, Span, Stmt, StmtKind, Type};

/// Types found so far for `<T, U>`.
pub(crate) type Found = HashMap<String, Type>;

/// Writes the known types in place of the type parameters.
pub(crate) fn fill(ty: &Type, found: &Found, generics: &[String]) -> Type {
    match ty {
        Type::Shape(name) if generics.contains(name) => {
            found.get(name).cloned().unwrap_or(Type::Any)
        }
        Type::List(t) => Type::List(Box::new(fill(t, found, generics))),
        Type::Map(t) => Type::Map(Box::new(fill(t, found, generics))),
        Type::Generic { name, args } => {
            let args = args.iter().map(|a| fill(a, found, generics)).collect();
            named_type(name.clone(), args)
        }
        Type::Optional(t) => match fill(t, found, generics) {
            Type::Any => Type::Any,
            t @ Type::Optional(_) => t,
            t => Type::Optional(Box::new(t)),
        },
        Type::Act {
            params,
            required,
            ret,
        } => Type::Act {
            params: params.iter().map(|p| fill(p, found, generics)).collect(),
            required: *required,
            ret: Box::new(fill(ret, found, generics)),
        },
        other => other.clone(),
    }
}

fn element(ty: &Type) -> Type {
    match ty {
        Type::List(t) => (**t).clone(),
        _ => Type::Any,
    }
}

const TAG_HELP: &str = "Una etiqueta es una acción que recibe dos listas, las partes fijas \
    del texto y los valores: accion mia(partes: [text], valores: [any]) { ... }";

/// `web.html` takes a text, or something safe made from one.
fn is_web_html(callee: &Expr) -> bool {
    match &callee.kind {
        ExprKind::FieldAccess { object, field } => {
            field == "html" && matches!(&object.kind, ExprKind::Ident(m) if m == "web")
        }
        _ => false,
    }
}

/// The body of `\x => expr`.
fn only_value(body: &[Stmt]) -> Option<&Expr> {
    match body {
        [Stmt {
            kind: StmtKind::Give(Some(e)),
            ..
        }] => Some(e),
        _ => None,
    }
}

impl TypeChecker {
    /// Learns the type parameters of `expected` from a value of type `actual`.
    pub(crate) fn learn(&self, expected: &Type, actual: &Type, generics: &[String], found: &mut Found) {
        match (expected, actual) {
            (Type::Shape(name), actual) if generics.contains(name) => {
                let now = match found.get(name) {
                    _ if *actual == Type::Any => return,
                    None => actual.clone(),
                    Some(known) => match self.wider(known, actual) {
                        Some(both) => both,
                        None => return,
                    },
                };
                found.insert(name.clone(), now);
            }
            (Type::List(e), Type::List(a)) | (Type::Map(e), Type::Map(a)) => {
                self.learn(e, a, generics, found)
            }
            (Type::Generic { name, args }, Type::Generic { name: other, args: others })
                if name == other =>
            {
                for (e, a) in args.iter().zip(others) {
                    self.learn(e, a, generics, found);
                }
            }
            (Type::Optional(e), Type::Optional(a)) => self.learn(e, a, generics, found),
            (Type::Optional(_), Type::Void) => {}
            (Type::Optional(e), a) => self.learn(e, a, generics, found),
            (
                Type::Act {
                    params: pe,
                    ret: re,
                    ..
                },
                Type::Act {
                    params: pa,
                    ret: ra,
                    ..
                },
            ) => {
                for (e, a) in pe.iter().zip(pa) {
                    self.learn(e, a, generics, found);
                }
                self.learn(re, ra, generics, found);
            }
            _ => {}
        }
    }

    /// A type for both values, when the one known so far is not enough and there is one.
    fn wider(&self, known: &Type, actual: &Type) -> Option<Type> {
        let optional = |t: &Type| match t {
            t @ Type::Optional(_) => t.clone(),
            t => Type::Optional(Box::new(t.clone())),
        };
        match (known, actual) {
            (Type::Void, Type::Void) => None,
            (Type::Void, t) | (t, Type::Void) => Some(optional(t)),
            _ if self.fits(actual, known) => None,
            _ if self.fits(known, actual) => Some(actual.clone()),
            (Type::Optional(a), b) | (b, Type::Optional(a)) => {
                let b = match b {
                    Type::Optional(b) => b,
                    b => b,
                };
                Some(optional(&self.wider(a, b)?))
            }
            (Type::Shape(a), Type::Shape(b)) => {
                let (a, b) = (self.shapes.get(a)?, self.shapes.get(b)?);
                let shared = a.contracts.iter().find(|c| b.contracts.contains(c))?;
                Some(Type::Shape(shared.clone()))
            }
            (Type::List(a), Type::List(b)) => Some(Type::List(Box::new(self.wider(a, b)?))),
            (Type::Map(a), Type::Map(b)) => Some(Type::Map(Box::new(self.wider(a, b)?))),
            _ => None,
        }
    }

    /// Signature of what is being called, when it is known by name.
    fn signature_of(&self, callee: &Expr, callee_ty: Option<&Type>) -> Option<(String, Signature)> {
        match &callee.kind {
            ExprKind::Ident(name) => {
                let sym = self.lookup(name)?;
                Some((format!("'{}'", name), sym.signature.clone()?))
            }
            ExprKind::FieldAccess { field, .. } => match callee_ty? {
                Type::Generic { name, .. } => {
                    self.signature_of(callee, Some(&Type::Shape(name.clone())))
                }
                Type::Enum(set) => {
                    let variant = self.enums.get(set)?.iter().find(|v| v.name == *field)?;
                    Some((format!("'{}.{}'", set, field), variant.signature.clone()))
                }
                Type::Shape(shape) => {
                    let member = match self.shapes.get(shape) {
                        Some(info) => info.get(field),
                        None => self
                            .contracts
                            .get(shape)?
                            .methods
                            .iter()
                            .find(|(n, _)| n == field)
                            .map(|(_, m)| m),
                    };
                    Some((format!("'{}'", field), member?.signature.clone()?))
                }
                _ => None,
            },
            _ => None,
        }
    }

    pub(crate) fn call(&mut self, call: &Expr, callee: &Expr, args: &[Expr]) -> Type {
        let ty = self.call_result(call, callee, args);
        if self.is_native_call(callee) {
            // The actions it receives run now. What the literal ones do is already known.
            let runs_others = args.iter().any(|a| match &a.kind {
                ExprKind::Lambda { .. } => false,
                ExprKind::Ident(name) => self
                    .lookup(name)
                    .is_some_and(|s| matches!(s.ty, Type::Act { .. }) && s.at.line > 0),
                _ => false,
            });
            if runs_others {
                self.forget_after_call();
            }
        } else {
            self.forget_after_call();
        }
        ty
    }

    fn call_result(&mut self, call: &Expr, callee: &Expr, args: &[Expr]) -> Type {
        let span = call.span;
        let tagged = call.as_tagged_text();
        // The object is looked at once: chains of calls may be long.
        let (callee_ty, object_ty) = match &callee.kind {
            ExprKind::FieldAccess { object, field } => {
                let module = match &object.kind {
                    ExprKind::Ident(m) if self.lookup(m).is_some_and(|s| s.is_native_module) => {
                        Some(m)
                    }
                    _ => None,
                };
                match module {
                    Some(m) => (self.native_member(m, field, callee.span), None),
                    None => {
                        let object_ty = self.expr(object);
                        let ty = self.field(&object_ty, field, object.span, callee.span);
                        (self.known_here(callee, ty), Some(object_ty))
                    }
                }
            }
            // With its type parameters, which the arguments will tell.
            ExprKind::Ident(name) if self.lookup(name).is_some_and(|s| s.signature.is_some()) => {
                self.expr(callee);
                (self.lookup(name).map_or(Type::Any, |s| s.ty.clone()), None)
            }
            // Runs right here: `x |> f(_, _)`.
            ExprKind::Lambda { params, body } => {
                (self.lambda(params, body, &[], callee.span, true), None)
            }
            _ => (self.expr(callee), None),
        };
        let known = self.signature_of(callee, object_ty.as_ref());
        let names_known = known.is_some();
        let native = match &callee.kind {
            ExprKind::Ident(name) if self.lookup(name).is_some_and(|s| s.foreign && s.at.line == 0) => {
                Some(name.as_str())
            }
            _ => None,
        };
        let (label, signature) = known.unwrap_or_else(|| ("La acción".into(), Signature::default()));

        let (params, required, ret) = match callee_ty {
            Type::Act {
                params,
                required,
                ret,
            } => (params, required, *ret),
            Type::Any => {
                self.loose_args(args);
                return Type::Any;
            }
            Type::Optional(_) | Type::Void => {
                self.loose_args(args);
                self.error(
                    "No se puede invocar un valor que puede ser 'nulo'".into(),
                    callee.span,
                    None,
                );
                return Type::Any;
            }
            other => {
                self.loose_args(args);
                let hint = tagged.is_some().then(|| TAG_HELP.to_string());
                self.error(
                    format!("No se puede invocar un valor de tipo '{}'", other),
                    callee.span,
                    hint,
                );
                return Type::Any;
            }
        };
        if signature.variadic {
            self.loose_args(args);
            return ret;
        }
        if let Some(text) = tagged {
            return self.tagged_text(&label, &params, required, &ret, &signature, text.values, callee);
        }

        let at_once = self.is_native_call(callee);
        let spread = args.iter().any(|a| matches!(a.kind, ExprKind::Spread(_)));
        let mut found = Found::new();
        let mut present = vec![false; params.len()];
        let mut types: Vec<Type> = Vec::new();
        let mut position = 0;
        for arg in args {
            let (value, slot) = match &arg.kind {
                ExprKind::Spread(inner) => {
                    self.expr(inner);
                    continue;
                }
                // An action kept in a variable: its names are only known when it runs.
                ExprKind::Named { value, .. } if !names_known => {
                    self.expr(value);
                    continue;
                }
                ExprKind::Named { name, value } => {
                    let slot = signature.names.iter().position(|n| n == name);
                    if let (Some(i), Some(Type::Shape(owner))) = (slot, &object_ty) {
                        self.check_shared_name(owner, callee, i, name, arg.span);
                    }
                    if slot.is_none() {
                        let hint = if signature.names.is_empty() {
                            Some("Escribe los argumentos en orden, sin nombre".into())
                        } else {
                            did_you_mean(name, signature.names.iter().map(String::as_str))
                                .or_else(|| {
                                    Some(format!(
                                        "Sus parámetros son: {}",
                                        signature.names.join(", ")
                                    ))
                                })
                        };
                        self.error(
                            format!("{} no tiene un parámetro '{}'", label, name),
                            arg.span,
                            hint,
                        );
                    } else if slot.is_some_and(|i| present[i]) {
                        self.error(
                            format!("El argumento '{}' se da dos veces", name),
                            arg.span,
                            None,
                        );
                    }
                    if let Some(i) = slot {
                        let at = signature.places.get(i).copied().unwrap_or_default();
                        let mut place = arg.span;
                        place.end = place.start + name.len();
                        let ty = &params[i];
                        self.note(place, name, || format!("{}: {}", name, ty), at);
                    }
                    (&**value, slot)
                }
                _ => {
                    position += 1;
                    (arg, (!spread).then_some(position - 1))
                }
            };
            let expected = slot.and_then(|i| params.get(i));
            let expected = expected.map(|t| fill(t, &found, &signature.generics));
            let expected = match native {
                Some(name) => native_callback(name, types.as_slice()).or(expected),
                None => expected,
            };
            let actual = self.argument(value, expected.as_ref(), at_once);
            if let Some(i) = slot.filter(|i| *i < params.len()) {
                present[i] = true;
                self.learn(&params[i], &actual, &signature.generics, &mut found);
                let expected = fill(&params[i], &found, &signature.generics);
                let is_page = is_web_html(callee) && self.has_own_text(&actual);
                if !is_page && !self.fits(&actual, &expected) {
                    let hint = self.mismatch_hint(&actual, &expected, value.span);
                    self.error(
                        format!(
                            "Argumento incompatible: se esperaba '{}', se obtuvo '{}'",
                            expected, actual
                        ),
                        value.span,
                        hint,
                    );
                }
            }
            types.push(actual);
        }

        let missing: Vec<usize> = (0..params.len())
            .filter(|&i| {
                !present[i]
                    && !signature
                        .has_default
                        .get(i)
                        .copied()
                        .unwrap_or(i >= required)
            })
            .collect();
        let named = args.iter().any(|a| matches!(a.kind, ExprKind::Named { .. }));
        if named && !names_known {
            // Nothing else to check.
        } else if named && !spread && !missing.is_empty() {
            let names: Vec<&str> = missing
                .iter()
                .filter_map(|&i| signature.names.get(i))
                .map(String::as_str)
                .collect();
            self.error(
                format!("{} necesita: {}", label, quoted_list(&names)),
                span,
                None,
            );
        } else if !spread && !named && !(required..=params.len()).contains(&args.len()) {
            let expected = if required == params.len() {
                required.to_string()
            } else {
                format!("entre {} y {}", required, params.len())
            };
            self.error(
                format!(
                    "Se esperaban {} argumento(s), pero se recibieron {}",
                    expected,
                    args.len()
                ),
                span,
                (!signature.names.is_empty())
                    .then(|| format!("Sus parámetros son: {}", signature.names.join(", "))),
            );
        }
        native
            .and_then(|name| native_result(name, &types))
            .unwrap_or_else(|| fill(&ret, &found, &signature.generics))
    }

    /// `etiqueta"a {x}"`: the action receives the fixed pieces and the values. A wrong value
    /// is shown in its place inside the text.
    #[allow(clippy::too_many_arguments)]
    fn tagged_text(
        &mut self,
        label: &str,
        params: &[Type],
        required: usize,
        ret: &Type,
        signature: &Signature,
        values: &[Expr],
        tag: &Expr,
    ) -> Type {
        let pieces = Type::List(Box::new(Type::Text));
        let element = match params.get(1) {
            Some(Type::List(t)) => Some((**t).clone()),
            Some(Type::Any) => Some(Type::Any),
            _ => None,
        };
        let takes_pieces = params.first().is_some_and(|p| self.fits(&pieces, p));
        let (Some(element), true, true) = (element, takes_pieces, required <= 2) else {
            self.loose_args(values);
            self.error(
                format!("{} no sirve como etiqueta de un texto", label),
                tag.span,
                Some(TAG_HELP.into()),
            );
            return ret.clone();
        };
        let mut found = Found::new();
        for value in values {
            let actual = self.expr(value);
            self.learn(&element, &actual, &signature.generics, &mut found);
            let expected = fill(&element, &found, &signature.generics);
            if !self.fits(&actual, &expected) {
                let hint = self.mismatch_hint(&actual, &expected, value.span);
                self.error(
                    format!(
                        "{} espera valores de tipo '{}', y este es '{}'",
                        label, expected, actual
                    ),
                    value.span,
                    hint,
                );
            }
        }
        fill(ret, &found, &signature.generics)
    }

    /// A shape that says how it is as a text, such as the `Html` of std/html.
    fn has_own_text(&self, ty: &Type) -> bool {
        let Type::Shape(name) = ty else { return false };
        self.shapes
            .get(name)
            .is_some_and(|s| s.get("a_texto").or_else(|| s.get("to_text")).is_some())
    }

    fn loose_args(&mut self, args: &[Expr]) {
        for a in args {
            match &a.kind {
                ExprKind::Named { value: e, .. } | ExprKind::Spread(e) => self.expr(e),
                _ => self.expr(a),
            };
        }
    }

    /// The shapes that meet a contract may give other names to its parameters, and those
    /// are the ones that count when the program runs.
    fn check_shared_name(&mut self, contract: &str, callee: &Expr, i: usize, name: &str, span: Span) {
        let ExprKind::FieldAccess { field, .. } = &callee.kind else {
            return;
        };
        if !self.contracts.contains_key(contract) {
            return;
        }
        let other = self.shapes.iter().find_map(|(shape, info)| {
            let mine = info.get(field).filter(|_| info.contracts.iter().any(|c| c == contract))?;
            let theirs = mine.signature.as_ref()?.names.get(i)?;
            (theirs != name).then(|| (shape.clone(), theirs.clone()))
        });
        if let Some((shape, theirs)) = other {
            self.error(
                format!("'{}.{}' llama '{}' a este argumento", shape, field, theirs),
                span,
                Some("Escríbelo en orden, sin nombre, o usa el mismo nombre que el contrato".into()),
            );
        }
    }

    /// An argument, which may be a lambda whose parameters are known from the outside.
    /// The ones given to natives run at once.
    pub(crate) fn argument(&mut self, value: &Expr, expected: Option<&Type>, at_once: bool) -> Type {
        let ExprKind::Lambda { params, body } = &value.kind else {
            return match expected {
                Some(expected) => self.expect(value, expected),
                None => self.expr(value),
            };
        };
        let known = match expected {
            Some(Type::Act { params: known, .. }) if params.len() == known.len() => known,
            _ => &Vec::new(),
        };
        self.lambda(params, body, known, value.span, at_once)
    }

    pub(crate) fn lambda(
        &mut self,
        params: &[String],
        body: &[Stmt],
        known: &[Type],
        span: Span,
        at_once: bool,
    ) -> Type {
        let outside = self.facts.clone();
        let changes = self.changes_of(body, None);
        if at_once {
            // Maybe several times, so its own changes count from the start.
            self.forget(&changes);
        } else {
            self.enter_action(span);
        }
        let types: Vec<Type> = (0..params.len())
            .map(|i| known.get(i).cloned().unwrap_or(Type::Any))
            .collect();
        self.act_depth += 1;
        let loops = std::mem::take(&mut self.loop_depth);
        let ret = self.scoped(|tc| {
            for (name, ty) in params.iter().zip(&types) {
                let sym = Symbol::quiet(ty.clone(), span);
                tc.note_variable(Kind::Parameter, name, &sym);
                tc.define(name, sym);
            }
            if let Some(value) = only_value(body) {
                return tc.expr(value);
            }
            let outer = tc.returns.replace(Type::Any);
            let given = std::mem::take(&mut tc.given);
            tc.statements(body);
            tc.returns = outer;
            let given = std::mem::replace(&mut tc.given, given);
            if tc.leaves(body, false) {
                given.into_iter().reduce(crate::join_types).unwrap_or(Type::Any)
            } else {
                Type::Any
            }
        });
        self.loop_depth = loops;
        self.act_depth -= 1;
        self.facts = outside;
        if at_once {
            self.forget(&changes);
        }
        Type::Act {
            required: types.len(),
            params: types,
            ret: Box::new(ret),
        }
    }
}

/// What the action given to a native receives, once the list is known.
fn native_callback(name: &str, before: &[Type]) -> Option<Type> {
    let params = match (name, before) {
        ("map" | "filter" | "sort_by" | "ordenar_por", [list]) => vec![element(list)],
        ("reduce" | "reducir", [list, _]) => vec![Type::Any, element(list)],
        _ => return None,
    };
    Some(Type::Act {
        required: params.len(),
        params,
        ret: Box::new(Type::Any),
    })
}

/// Natives whose result depends on what they receive.
fn native_result(name: &str, args: &[Type]) -> Option<Type> {
    Some(match (name, args) {
        ("map", [_, Type::Act { ret, .. }]) => Type::List(ret.clone()),
        (
            "reverse" | "slice" | "cortar",
            [Type::Bytes, ..],
        ) => Type::Bytes,
        ("pop" | "remove" | "quitar", [Type::Bytes, ..]) => Type::Int,
        (
            "filter" | "sort" | "ordenar" | "sort_by" | "ordenar_por" | "reverse" | "slice"
            | "cortar",
            [same @ (Type::List(_) | Type::Text), ..],
        ) => same.clone(),
        ("pop" | "remove" | "quitar", [Type::List(t), ..]) => (**t).clone(),
        ("sum", [Type::List(t)]) if matches!(**t, Type::Int | Type::Float) => (**t).clone(),
        ("values" | "valores", [Type::Map(t)]) => Type::List(t.clone()),
        ("remove" | "quitar", [Type::Map(t), ..]) => (**t).clone(),
        _ => return None,
    })
}
