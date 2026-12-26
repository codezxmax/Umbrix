use crate::index::{describe, place_of};
use crate::flow::{meet, stops_loop};
use crate::patterns::left_after;
use crate::{declared_variables, did_you_mean, join_types, Kind, Symbol, TypeChecker};
use std::collections::HashSet;
use umbrix_ast::visit::in_effect_order;
use umbrix_ast::{AssignTarget, Expr, ExprKind, FieldDef, Param, Span, Stmt, StmtKind, Type};

/// An action, a method or the default behaviour of a contract.
struct Act<'a> {
    name: &'a str,
    params: &'a [Param],
    returns: &'a Option<Type>,
    body: &'a [Stmt],
    /// The shape or contract it belongs to.
    owner: Option<&'a str>,
    generics: &'a [String],
    span: Span,
}

impl TypeChecker {
    pub(crate) fn statements(&mut self, stmts: &[Stmt]) {
        // Declarations take effect before the rest of the block.
        for stmt in in_effect_order(stmts) {
            self.declare(stmt);
        }
        let names = stmts.iter().flat_map(|s| {
            declared_variables(s).map(move |(name, _)| (name.to_string(), s.span))
        });
        let names = names.collect();
        self.later_names.push((self.act_depth, names));
        let mut left = false;
        for (i, stmt) in stmts.iter().enumerate() {
            if left && self.strict {
                self.error(
                    "[strict] Este código nunca se ejecuta".into(),
                    stmt.span,
                    Some("La línea anterior siempre sale de aquí".into()),
                );
                left = false;
            }
            self.stmt(stmt);
            left |= i + 1 < stmts.len() && self.leaves(std::slice::from_ref(stmt), true);
        }
        self.later_names.pop();
    }

    fn block(&mut self, stmts: &[Stmt]) {
        self.scoped(|tc| tc.statements(stmts));
    }

    /// The body of a loop may run after itself, so what it changes is not known inside
    /// nor after it.
    fn loop_body(&mut self, stmts: &[Stmt], first: impl FnOnce(&mut Self)) {
        let changes = self.changes_of(stmts, None);
        self.forget(&changes);
        let head = self.facts.clone();
        self.loop_changes.push(changes.names);
        self.loop_depth += 1;
        self.scoped(|tc| {
            first(tc);
            tc.statements(stmts);
        });
        self.loop_depth -= 1;
        self.loop_changes.pop();
        self.facts = head;
    }

    /// `give` ends the task with a result, and `stop` cannot leave through it.
    pub(crate) fn background(&mut self, body: &[Stmt]) {
        let returns = self.returns.replace(Type::Any);
        let given = std::mem::take(&mut self.given);
        let loops = std::mem::take(&mut self.loop_depth);
        // It works on a copy of the variables as they are now.
        let facts = self.facts.clone();
        self.act_depth += 1;
        self.block(body);
        self.act_depth -= 1;
        self.facts = facts;
        self.loop_depth = loops;
        self.given = given;
        self.returns = returns;
    }

    fn variable(&mut self, name: &str, ty: Type, mutable: bool, at: Span) {
        let sym = Symbol::variable(ty, mutable, at);
        let kind = if mutable { Kind::Variable } else { Kind::Constant };
        self.note_variable(kind, name, &sym);
        self.define(name, sym);
    }

    pub(crate) fn stmt(&mut self, stmt: &Stmt) {
        let span = stmt.span;
        match &stmt.kind {
            StmtKind::Binding {
                name,
                mutable,
                ty,
                value,
            } => {
                self.check_type_names(ty, span);
                let actual = match ty {
                    Some(_) => {
                        let declared = self.annotation(ty);
                        self.expect(value, &declared)
                    }
                    None => self.expr(value),
                };
                let has_value = !matches!(actual, Type::Void | Type::Optional(_));
                let ty = match ty {
                    Some(_) => {
                        let declared = self.annotation(ty);
                        if !self.fits(&actual, &declared) {
                            let hint = self.mismatch_hint(&actual, &declared, value.span);
                            self.error(
                                format!(
                                    "No se puede asignar '{}' a '{}' de tipo '{}'",
                                    actual, name, declared
                                ),
                                value.span,
                                hint,
                            );
                        }
                        declared
                    }
                    // `dato x = nulo` will receive something else later.
                    None if *mutable && actual == Type::Void => Type::Any,
                    None => actual,
                };
                self.variable(name, ty, *mutable, span);
                if has_value {
                    self.assume(&Expr::new(ExprKind::Ident(name.clone()), span));
                }
                // `fijo saludo = saludar` can be called with the names of its parameters.
                if let (ExprKind::Ident(other), false) = (&value.kind, *mutable) {
                    let signature = self.lookup(other).and_then(|s| s.signature.clone());
                    if let Some(sym) = self.lookup_mut(name).filter(|s| s.signature.is_none()) {
                        sym.signature = signature.map(|s| crate::Signature {
                            generics: Vec::new(),
                            ..s
                        });
                    }
                }
            }
            StmtKind::DestructureMap {
                names,
                rest,
                mutable,
                value,
            } => {
                let source = self.expr(value);
                if !matches!(source, Type::Map(_) | Type::Any) && source.named().is_none() {
                    self.error(
                        format!(
                            "No se puede desestructurar como mapa un valor de tipo '{}'",
                            source
                        ),
                        value.span,
                        None,
                    );
                }
                for name in names {
                    // What follows the mark tells the file apart; it is not in the key.
                    let key = name.split('\u{e000}').next().unwrap_or(name);
                    let ty = match &source {
                        Type::Map(inner) => (**inner).clone(),
                        Type::Shape(s) | Type::Generic { name: s, .. } => match self.shapes.get(s) {
                            Some(info) => match info.get(key) {
                                Some(m) => {
                                    let args = source.named().map_or(&[][..], |(_, args)| args);
                                    self.seen_from(s, args, &m.ty)
                                }
                                None => {
                                    let hint = did_you_mean(key, info.names());
                                    self.error(
                                        format!("La estructura '{}' no tiene el campo '{}'", s, key),
                                        span,
                                        hint,
                                    );
                                    Type::Any
                                }
                            },
                            None => Type::Any,
                        },
                        _ => Type::Any,
                    };
                    self.variable(name, ty, *mutable, span);
                }
                if let Some(rest) = rest {
                    let ty = match source {
                        Type::Map(_) => source,
                        _ => Type::any_map(),
                    };
                    self.variable(rest, ty, *mutable, span);
                }
            }
            StmtKind::DestructureList {
                names,
                rest,
                mutable,
                value,
            } => {
                let source = self.expr(value);
                let element = match &source {
                    Type::List(t) => (**t).clone(),
                    Type::Bytes => Type::Int,
                    Type::Any => Type::Any,
                    other => {
                        self.error(
                            format!(
                                "No se puede desestructurar como lista un valor de tipo '{}'",
                                other
                            ),
                            value.span,
                            None,
                        );
                        Type::Any
                    }
                };

                for name in names {
                    self.variable(name, element.clone(), *mutable, span);
                }
                if let Some(rest) = rest {
                    self.variable(rest, Type::List(Box::new(element)), *mutable, span);
                }
            }
            StmtKind::Assign { target, value } => {
                // What the variable admits helps to look at what is given to it.
                let declared = match target {
                    AssignTarget::Ident { name, .. } => self.lookup(name).map(|s| s.ty.clone()),
                    _ => None,
                };
                let actual = match declared {
                    Some(declared) => self.expect(value, &declared),
                    None => self.expr(value),
                };
                self.assign(target, &actual, value.span);
                self.note_assignment(target, &actual);
            }
            StmtKind::ActDecl {
                name,
                type_params,
                params,
                return_type,
                body,
            } => {
                self.declare(stmt);
                let inferred = self.act(Act {
                    name,
                    params,
                    returns: return_type,
                    body,
                    owner: None,
                    generics: type_params,
                    span,
                });
                if let (None, Some(sym)) = (return_type, self.lookup_mut(name)) {
                    if let Type::Act { ret, .. } = &mut sym.ty {
                        **ret = inferred;
                    }
                }
                if let (true, Some(sym)) = (self.index.is_some(), self.lookup(name).cloned()) {
                    self.note_variable(Kind::Action, name, &sym);
                }
            }
            StmtKind::ShapeDecl {
                name,
                type_params,
                contracts,
                fields,
                methods,
            } => {
                self.declare(stmt);
                self.note_members(name, false);
                let outer = std::mem::replace(&mut self.generics, type_params.clone());
                let mut seen: HashSet<&str> = fields.iter().map(|f| f.name.as_str()).collect();
                for m in methods {
                    self.check_repeated(&mut seen, &m.name, name, m.span);
                }
                for c in contracts {
                    self.check_contract(name, c, span);
                }
                self.apart(|tc| {
                    tc.check_fields(name, fields);
                    for m in methods {
                        tc.act(Act {
                            name: &m.name,
                            params: &m.params,
                            returns: &m.return_type,
                            body: &m.body,
                            owner: Some(name),
                            generics: &m.type_params,
                            span: m.span,
                        });
                    }
                });
                self.generics = outer;
            }
            StmtKind::ContractDecl { name, methods } => {
                self.declare(stmt);
                self.note_members(name, true);
                let mut seen = HashSet::new();
                for m in methods {
                    self.check_repeated(&mut seen, &m.name, name, m.span);
                }
                self.apart(|tc| {
                    for m in methods {
                        let outer = tc.generics.clone();
                        tc.generics.extend(m.type_params.iter().cloned());
                        match &m.body {
                            Some(body) => {
                                tc.act(Act {
                                    name: &m.name,
                                    params: &m.params,
                                    returns: &m.return_type,
                                    body,
                                    owner: Some(name),
                                    generics: &m.type_params,
                                    span: m.span,
                                });
                            }
                            None => {
                                for p in &m.params {
                                    tc.check_type_names(&p.ty, p.span);
                                }
                                tc.check_type_names(&m.return_type, m.span);
                            }
                        }
                        tc.generics = outer;
                    }
                });
            }
            StmtKind::EnumDecl {
                name,
                type_params,
                variants,
            } => {
                self.declare(stmt);
                let outer = std::mem::replace(&mut self.generics, type_params.clone());
                for v in variants {
                    self.note_declaration(Kind::Option, &v.name, v.span, || {
                        format!("{}.{}", name, v.name)
                    });
                    for f in &v.fields {
                        self.note_field(&format!("{}.{}", name, v.name), f);
                    }
                    self.apart(|tc| tc.check_fields(&format!("{}.{}", name, v.name), &v.fields));
                }
                self.generics = outer;
            }
            StmtKind::Use { alias: None, .. } => {}
            StmtKind::Use {
                alias: Some(alias), ..
            } => self.define(alias, Symbol::quiet(Type::any_map(), span)),
            StmtKind::Spawn { body } => self.background(body),
            StmtKind::Give(value) => {
                let actual = match (value, self.returns.clone()) {
                    (Some(e), Some(expected)) => self.expect(e, &expected),
                    (Some(e), None) => self.expr(e),
                    (None, _) => Type::Void,
                };
                let at = value.as_ref().map_or(span, |e| e.span);
                match self.returns.clone() {
                    Some(expected) if !self.fits(&actual, &expected) => {
                        let hint = self.mismatch_hint(&actual, &expected, at);
                        self.error(
                            format!(
                                "Tipo de retorno incorrecto: se esperaba '{}', se obtuvo '{}'",
                                expected, actual
                            ),
                            at,
                            hint,
                        );
                    }
                    _ => {}
                }
                self.given.push(actual);
            }
            StmtKind::Say(e) | StmtKind::ExprStmt(e) => {
                self.expr(e);
            }
            StmtKind::When {
                condition,
                then_branch,
                else_branch,
            } => {
                self.condition(condition, "si");
                let before = self.facts.clone();
                self.assume_when(condition, true);
                self.block(then_branch);
                let after = std::mem::replace(&mut self.facts, before);
                // `si x == nulo { dar }`: whatever follows has a value in `x`.
                self.assume_when(condition, false);
                let otherwise = else_branch.as_deref().unwrap_or_default();
                self.block(otherwise);
                self.facts = meet(vec![
                    (after, self.leaves(then_branch, true)),
                    (std::mem::take(&mut self.facts), self.leaves(otherwise, true)),
                ]);
            }
            StmtKind::Match { subject, arms } => {
                let mut subject_ty = self.expr(subject);
                let complete = self.check_coverage(
                    &subject_ty,
                    arms.iter().map(|a| (&a.pattern, a.guard.is_some())),
                    subject.span,
                    false,
                );
                let before = self.facts.clone();
                let mut paths = Vec::new();
                for arm in arms {
                    self.facts = before.clone();
                    self.scoped(|tc| {
                        tc.arm_head(&arm.pattern, arm.guard.as_ref(), subject, &subject_ty);
                        tc.block(&arm.body);
                    });
                    let leaves = self.leaves(&arm.body, true);
                    paths.push((std::mem::take(&mut self.facts), leaves));
                    subject_ty = left_after(&arm.pattern, arm.guard.as_ref(), subject_ty);
                }
                if !complete {
                    // No case may match, and then `nulo` had none of its own.
                    self.facts = before;
                    if !matches!(subject_ty, Type::Optional(_)) {
                        self.assume(subject);
                    }
                    paths.push((std::mem::take(&mut self.facts), false));
                }
                self.facts = meet(paths);
            }
            StmtKind::LoopTimes { count, body } => {
                let ty = self.expr(count);
                if !self.fits(&ty, &Type::Int) {
                    self.error(
                        format!("'bucle N' requiere un entero 'int', se obtuvo '{}'", ty),
                        count.span,
                        None,
                    );
                }
                self.loop_body(body, |_| {});
            }
            StmtKind::LoopWhile { condition, body } => {
                // The condition is asked again after each turn.
                let changes = self.changes_of(body, Some(condition));
                self.forget(&changes);
                self.condition(condition, "bucle mientras");
                self.loop_body(body, |tc| tc.assume_when(condition, true));
                if !stops_loop(body) {
                    self.assume_when(condition, false);
                }
            }
            StmtKind::LoopIn {
                var,
                value_var,
                iterable,
                body,
            } => {
                let source = self.expr(iterable);
                let (first, second) = self.loop_types(&source, value_var.is_some(), iterable.span);
                self.loop_body(body, |tc| {
                    let value = value_var.as_ref().map(|n| (n, second));
                    for (name, ty) in value.into_iter().chain([(var, first)]) {
                        let sym = Symbol::quiet(ty, span);
                        tc.note_variable(Kind::Constant, name, &sym);
                        tc.define(name, sym);
                    }
                });
            }
            StmtKind::Try {
                body,
                error,
                handler,
            } => {
                let mut before = self.facts.clone();
                self.block(body);
                // The body may have stopped at any point.
                std::mem::swap(&mut self.facts, &mut before);
                let after = before;
                let changes = self.changes_of(body, None);
                self.forget(&changes);
                self.scoped(|tc| {
                    if let Some(name) = error {
                        // The body, which may use the same name, comes before it.
                        let mut at = span;
                        at.start = body.last().map_or(span.start, |s| s.span.end);
                        let sym = Symbol::quiet(Type::Text, at);
                        tc.note_variable(Kind::Constant, name, &sym);
                        tc.define(name, sym);
                    }
                    tc.statements(handler);
                });
                self.facts = meet(vec![
                    (after, self.leaves(body, true)),
                    (std::mem::take(&mut self.facts), self.leaves(handler, true)),
                ]);
            }
            StmtKind::Stop | StmtKind::Skip => {
                if self.loop_depth == 0 {
                    let word = if stmt.kind == StmtKind::Stop {
                        "parar"
                    } else {
                        "seguir"
                    };
                    self.error(
                        format!("'{}' solo puede usarse dentro de un 'bucle'", word),
                        span,
                        None,
                    );
                }
            }
        }
    }

    /// Types of the variables of `loop a in x` or `loop a, b in x`.
    fn loop_types(&mut self, source: &Type, pairs: bool, span: Span) -> (Type, Type) {
        match source {
            Type::Any => (Type::Any, Type::Any),
            Type::Tensor if pairs => (Type::Int, Type::Any),
            Type::Tensor => (Type::Any, Type::Any),
            Type::List(t) if pairs => (Type::Int, (**t).clone()),
            Type::List(t) => ((**t).clone(), Type::Any),
            Type::Text if pairs => (Type::Int, Type::Text),
            Type::Text => (Type::Text, Type::Any),
            Type::Bytes if pairs => (Type::Int, Type::Int),
            Type::Bytes => (Type::Int, Type::Any),
            Type::Map(inner) if pairs => (Type::Text, (**inner).clone()),
            Type::Map(_) => (Type::Text, Type::Any),
            Type::Enum(name) => (Type::Text, Type::Shape(name.clone())),
            Type::Shape(_) | Type::Generic { .. } if pairs => (Type::Text, Type::Any),
            // A shape with `siguiente` gives its elements one by one.
            Type::Shape(name) | Type::Generic { name, .. } => {
                let args = source.named().map_or(&[][..], |(_, args)| args);
                let boxed = self.shapes.get(name).and_then(|s| {
                    s.get("proximo")
                        .or_else(|| s.get("try_next"))
                        .map(|m| self.seen_from(name, args, &m.ty))
                });
                if let Some(given) = boxed {
                    return match given {
                        Type::Act { ret, .. } => match *ret {
                            Type::List(t) => (*t, Type::Any),
                            _ => (Type::Any, Type::Any),
                        },
                        _ => (Type::Any, Type::Any),
                    };
                }
                let next = self.shapes.get(name).and_then(|s| {
                    s.get("siguiente")
                        .or_else(|| s.get("next"))
                        .map(|m| self.seen_from(name, args, &m.ty))
                });
                match next {
                    Some(Type::Act { ret, .. }) => match *ret {
                        Type::Optional(t) => (*t, Type::Any),
                        other => (other, Type::Any),
                    },
                    _ => {
                        self.error(
                            format!("No se puede iterar sobre '{}'", name),
                            span,
                            Some(
                                "Declara en la estructura: accion siguiente(self), que da 'nulo' al terminar"
                                    .into(),
                            ),
                        );
                        (Type::Any, Type::Any)
                    }
                }
            }
            other => {
                let hint = match other {
                    Type::Optional(_) => {
                        Some("El valor puede ser 'nulo': dale un respaldo con '?? []'".into())
                    }
                    Type::Int => Some("Para contar escribe: bucle i en 0..n".into()),
                    _ => None,
                };
                self.error(format!("No se puede iterar sobre '{}'", other), span, hint);
                (Type::Any, Type::Any)
            }
        }
    }

    fn assign(&mut self, target: &AssignTarget, actual: &Type, value_span: Span) {
        match target {
            AssignTarget::Ident { name, span } => {
                let Some(sym) = self.lookup(name).cloned() else {
                    match self.declared_later(name) {
                        Some(at) => self.note(*span, name, String::new, at),
                        None => {
                            let hint = did_you_mean(name, self.visible_names());
                            self.error(format!("Variable no definida '{}'", name), *span, hint);
                        }
                    }
                    return;
                };
                self.note_symbol(*span, name, &sym);
                if name == "self" {
                    self.error(
                        "'self' no se puede reemplazar por otro valor".into(),
                        *span,
                        Some("Cambia sus campos: self.campo = valor".into()),
                    );
                    return;
                }
                if !sym.mutable {
                    self.error(
                        format!(
                            "No se puede modificar '{}' porque fue definida con 'fijo'",
                            name
                        ),
                        *span,
                        Some(format!(
                            "Declara la variable con 'dato {} = ...' para permitir cambios",
                            name
                        )),
                    );
                    return;
                }
                let declared = sym.ty.clone();
                if !self.fits(actual, &declared) {
                    let hint = match (&declared, actual) {
                        (Type::Int, Type::Float) => Some(format!(
                            "Si '{0}' va a tener decimales, empieza con uno: dato {0} = 0.0",
                            name
                        )),
                        _ => self.mismatch_hint(actual, &declared, value_span),
                    };
                    self.error(
                        format!(
                            "Tipo incompatible al asignar a '{}': se esperaba '{}', se obtuvo '{}'",
                            name, declared, actual
                        ),
                        value_span,
                        hint,
                    );
                    return;
                }
                if let Some(sym) = self.lookup_mut(name) {
                    sym.mutated = true;
                    sym.used = true;
                }
            }
            AssignTarget::Index {
                object,
                index,
                span,
            } => {
                let object_ty = self.expr(object);
                let index_ty = self.expr(index);
                if object_ty == Type::Text {
                    self.error(
                        "Los textos no se pueden modificar letra por letra".into(),
                        *span,
                        Some("Usa replace() o cortar() para crear otro texto".into()),
                    );
                    return;
                }
                if object_ty == Type::Tensor {
                    self.error(
                        "Los números de un tensor no se pueden cambiar uno por uno".into(),
                        *span,
                        Some("Haz otro tensor con una operación, o usa una lista y conviértela al final con tensor.crear(lista)".into()),
                    );
                    return;
                }
                let element = self.index_type(&object_ty, &index_ty, index.span, *span);
                if !self.fits(actual, &element) {
                    let kind = match object_ty {
                        Type::Map(_) => "un mapa",
                        _ => "una lista",
                    };
                    self.error(
                        format!(
                            "No se puede asignar '{}' a {} de '{}'",
                            actual, kind, element
                        ),
                        value_span,
                        None,
                    );
                }
            }
            AssignTarget::Field {
                object,
                field,
                span,
            } => {
                let object_ty = self.expr(object);
                if object_ty == Type::Any {
                    self.note_loose(field, *span);
                }
                if let Type::Map(element) = &object_ty {
                    if !self.fits(actual, element) {
                        self.error(
                            format!("No se puede asignar '{}' a un mapa de '{}'", actual, element),
                            value_span,
                            None,
                        );
                    }
                    return;
                }
                let args = object_ty.named().map_or(&[][..], |(_, args)| args).to_vec();
                let (Type::Shape(shape) | Type::Generic { name: shape, .. }) = object_ty else {
                    if object_ty != Type::Any {
                        self.error(
                            format!(
                                "No se puede asignar el campo '{}' en '{}'",
                                field, object_ty
                            ),
                            *span,
                            None,
                        );
                    }
                    return;
                };
                if self.enums.contains_key(&shape) {
                    self.error(
                        "Los datos de una opción no se pueden modificar".into(),
                        *span,
                        Some("Crea otra opción con los datos nuevos".into()),
                    );
                    return;
                }
                let Some(info) = self.shapes.get(&shape) else {
                    return;
                };
                let member = info.get(field);
                match member.map(|m| (self.seen_from(&shape, &args, &m.ty), m.at)) {
                    Some((expected, at)) => {
                        self.note(
                            place_of(field, *span),
                            field,
                            || format!("{}.{}: {}", shape, field, expected),
                            at,
                        );
                        if !self.fits(actual, &expected) {
                            let hint = self.mismatch_hint(actual, &expected, value_span);
                            self.error(
                                format!(
                                    "El campo '{}.{}' espera '{}', se obtuvo '{}'",
                                    shape, field, expected, actual
                                ),
                                value_span,
                                hint,
                            );
                        }
                    }
                    None => {
                        let hint = did_you_mean(field, info.names());
                        self.error(
                            format!("La estructura '{}' no tiene el campo '{}'", shape, field),
                            *span,
                            hint,
                        );
                    }
                }
            }
        }
    }

    fn note_field(&mut self, owner: &str, f: &FieldDef) {
        let ty = self.annotation(&f.ty);
        self.note_declaration(Kind::Field, &f.name, f.span, || {
            format!("{}.{}: {}", owner, f.name, ty)
        });
    }

    /// Notes the fields and methods that a shape or a contract declares itself.
    fn note_members(&mut self, owner: &str, contract: bool) {
        if self.index.is_none() {
            return;
        }
        let (members, at) = if contract {
            let info = &self.contracts[owner];
            (info.methods.clone(), info.at)
        } else {
            let info = &self.shapes[owner];
            (info.members.clone(), info.at)
        };
        for (name, m) in members {
            // The ones a contract provides are declared there.
            if m.at.file != at.file || !(at.start..at.end).contains(&m.at.start) {
                continue;
            }
            let kind = match m.signature {
                Some(_) => Kind::Method,
                None => Kind::Field,
            };
            self.note_declaration(kind, &name, m.at, || {
                let text = describe(&name, &m.ty, m.signature.as_ref(), false);
                text.replacen("fijo ", &format!("{}.", owner), 1)
            });
        }
    }

    /// Checks the code of a shape, which does not see the variables of the block where it
    /// is declared: it belongs to the type, not to one run of the block.
    fn apart(&mut self, inside: impl FnOnce(&mut Self)) {
        let locals = self.scopes.split_off(1);
        let later = std::mem::take(&mut self.later_names);
        let facts = std::mem::take(&mut self.facts);
        let names = locals.iter().flat_map(|s| s.keys().cloned());
        let names = names.chain(later.iter().flat_map(|(_, names)| names.keys().cloned()));
        let hidden = std::mem::replace(&mut self.out_of_reach, names.collect());
        inside(self);
        self.out_of_reach = hidden;
        self.facts = facts;
        self.later_names = later;
        self.scopes.extend(locals);
    }

    fn check_repeated<'n>(
        &mut self,
        seen: &mut HashSet<&'n str>,
        name: &'n str,
        owner: &str,
        span: Span,
    ) {
        if !seen.insert(name) {
            self.error(
                format!("'{}' está repetido en '{}'", name, owner),
                span,
                Some("Cada campo y cada acción lleva su propio nombre".into()),
            );
        }
    }

    fn check_fields(&mut self, owner: &str, fields: &[FieldDef]) {
        let mut seen = HashSet::new();
        for f in fields {
            if !seen.insert(&f.name) {
                self.error(
                    format!("El campo '{}' está repetido en '{}'", f.name, owner),
                    f.span,
                    None,
                );
            }
            self.check_type_names(&f.ty, f.span);
            if let Some(default) = &f.default {
                let expected = self.annotation(&f.ty);
                let actual = self.expect(default, &expected);
                if !self.fits(&actual, &expected) {
                    self.error(
                        format!(
                            "El valor por defecto de '{}.{}' debe ser '{}', no '{}'",
                            owner, f.name, expected, actual
                        ),
                        default.span,
                        None,
                    );
                }
            }
        }
    }

    /// Checks that a shape keeps what it promises with `estructura X: Contrato`.
    fn check_contract(&mut self, shape: &str, contract: &str, span: Span) {
        let Some(info) = self.contracts.get(contract).cloned() else {
            let hint = did_you_mean(contract, self.contracts.keys().map(String::as_str));
            self.error(format!("El contrato '{}' no existe", contract), span, hint);
            return;
        };
        let own = self.shapes.get(shape).cloned().unwrap_or_default();
        for (name, asked) in &info.methods {
            let mine = own.get(name).cloned().map(|mut m| {
                m.ty = self.seen_from(shape, &[], &m.ty);
                m
            });
            let mine = mine.as_ref();
            let same_place = mine.is_some_and(|m| m.at == asked.at);
            if let (Some(index), Some(m), false) = (&mut self.index, mine, same_place) {
                index.fulfills.push((m.at, asked.at));
            }
            match mine {
                Some(_) if same_place && info.provided.contains(name) => {}
                Some(m) if !same_place => {
                    let params = |t: &Type| match t {
                        Type::Act { params, .. } => params.len(),
                        _ => 0,
                    };
                    if !self.fits(&m.ty, &asked.ty) || params(&m.ty) < params(&asked.ty) {
                        self.error(
                            format!(
                                "'{}.{}' no cumple el contrato '{}': se esperaba '{}', es '{}'",
                                shape, name, contract, asked.ty, m.ty
                            ),
                            m.at,
                            None,
                        );
                    }
                }
                _ => self.error(
                    format!(
                        "A '{}' le falta '{}' para cumplir el contrato '{}'",
                        shape, name, contract
                    ),
                    span,
                    Some(format!(
                        "Agrega: {}",
                        describe(name, &asked.ty, asked.signature.as_ref(), false)
                            .replacen('(', "(self, ", 1)
                            .replace("(self, )", "(self)")
                    )),
                ),
            }
        }
    }

    /// Checks an action and returns the type it gives.
    fn act(&mut self, act: Act) -> Type {
        let outer_generics = self.generics.clone();
        self.generics.extend(act.generics.iter().cloned());
        for p in act.params {
            self.check_type_names(&p.ty, p.span);
            if self.strict && p.ty.is_none() && p.name != "self" {
                self.error(
                    format!(
                        "[strict] El parámetro '{}' de '{}' requiere anotación de tipo explícita",
                        p.name, act.name
                    ),
                    p.span,
                    Some(format!(
                        "Escribe '{}: int' (o el tipo correspondiente)",
                        p.name
                    )),
                );
            }
        }
        self.check_type_names(act.returns, act.span);
        let expected = self.annotation(act.returns);

        let returns = self.returns.replace(expected.clone());
        let given = std::mem::take(&mut self.given);
        let loops = std::mem::take(&mut self.loop_depth);
        let facts = self.facts.clone();
        self.enter_action(act.span);
        self.act_depth += 1;
        self.scoped(|tc| {
            // `self` is always available; writing it as a parameter is optional.
            if let Some(owner) = act.owner {
                let mut this = Symbol::quiet(Type::Shape(owner.to_string()), Span::default());
                this.mutable = true;
                this.mutated = true;
                tc.define("self", this);
            }
            for p in act.params.iter().filter(|p| p.name != "self") {
                let ty = tc.annotation(&p.ty);
                if let Some(default) = &p.default {
                    let actual = tc.expect(default, &ty);
                    if !tc.fits(&actual, &ty) {
                        tc.error(
                            format!(
                                "El valor por defecto de '{}' debe ser '{}', no '{}'",
                                p.name, ty, actual
                            ),
                            default.span,
                            None,
                        );
                    }
                }
                let mut sym = Symbol::variable(ty, false, p.span);
                // What a contract asks for may not matter to every shape.
                sym.used = act.owner.is_some();
                tc.note_variable(Kind::Parameter, &p.name, &sym);
                tc.define(&p.name, sym);
            }
            tc.statements(act.body);
        });
        self.act_depth -= 1;
        self.facts = facts;
        self.loop_depth = loops;
        self.returns = returns;
        let gives = std::mem::replace(&mut self.given, given);

        let always = self.leaves(act.body, false);
        let needs_value = !matches!(expected, Type::Any | Type::Void | Type::Optional(_));
        if needs_value && !always {
            self.error(
                format!(
                    "'{}' debe dar '{}', pero puede terminar sin dar nada",
                    act.name, expected
                ),
                act.span,
                Some(format!(
                    "Agrega 'dar' al final, o declara '-> {}?' si puede no haber resultado",
                    expected
                )),
            );
        }
        self.generics = outer_generics;
        if !matches!(expected, Type::Any) || act.returns.is_some() {
            return expected;
        }
        let inferred = gives.into_iter().reduce(join_types);
        match inferred {
            Some(ty) if always => ty,
            // It may also end without giving anything.
            Some(_) => Type::Any,
            None if always => Type::Any,
            None => Type::Void,
        }
    }
}
