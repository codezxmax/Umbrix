use crate::index::{describe, place_of};
use crate::calls::{fill, Found};
use crate::flow::meet;
use crate::patterns::left_after;
use crate::{did_you_mean, join_types, named_type, quoted_list, TypeChecker};
use umbrix_ast::natives::NATIVES;
use umbrix_ast::{BinaryOp, Expr, ExprKind, Span, TemplatePart, Type, UnaryOp};

fn is_number(ty: &Type) -> bool {
    matches!(ty, Type::Int | Type::Float | Type::Number)
}

/// Methods that make an operator work on a shape.
fn operator_methods(op: BinaryOp) -> [&'static str; 2] {
    match op {
        BinaryOp::Add => ["mas", "plus"],
        BinaryOp::Sub => ["menos", "minus"],
        BinaryOp::Mul => ["por", "times"],
        BinaryOp::Div => ["entre", "over"],
        BinaryOp::Mod => ["resto", "rem"],
        _ => ["comparar", "compare"],
    }
}

fn symbol(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "%",
        BinaryOp::Lt => "<",
        BinaryOp::Lte => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Gte => ">=",
        BinaryOp::Eq => "==",
        BinaryOp::Neq => "!=",
        BinaryOp::And => "&&",
        BinaryOp::Or => "||",
        BinaryOp::Range => "..",
        BinaryOp::UpTo => "..=",
    }
}

/// What a comparison gives. For an object of another language it may be anything, like the
/// array of `edades > 18`.
fn compared(a: &Type, b: &Type) -> Type {
    match (a, b) {
        (Type::Void, _) | (_, Type::Void) => Type::Bool,
        (Type::Any, _) | (_, Type::Any) => Type::Any,
        _ => Type::Bool,
    }
}

fn generic_as_value(ty: &Type, generics: &[String]) -> Type {
    if generics.is_empty() {
        return ty.clone();
    }
    fill(ty, &Found::new(), generics)
}

impl TypeChecker {
    pub(crate) fn condition(&mut self, e: &Expr, place: &str) {
        let ty = self.expr(e);
        if !self.fits(&ty, &Type::Bool) {
            let hint = match &ty {
                Type::Optional(_) => Some("Para saber si hay un valor escribe: x != nulo".into()),
                _ => None,
            };
            self.error(
                format!(
                    "La condición de '{}' debe ser 'bool', se obtuvo '{}'",
                    place, ty
                ),
                e.span,
                hint,
            );
        }
    }

    pub(crate) fn expr(&mut self, expr: &Expr) -> Type {
        let ty = self.type_of_expr(expr);
        // `{x:.2}` is a call with the format as a text, all of it in the same place as `x`.
        let is_format = match &expr.kind {
            ExprKind::Call { callee: of, .. } => matches!(&of.kind, ExprKind::Ident(f) if f == "__formatear"),
            ExprKind::Ident(name) => name == "__formatear",
            ExprKind::Text(_) => true,
            _ => false,
        };
        if let Some(types) = self.types.as_mut().filter(|_| !is_format) {
            types.insert((expr.span.file, expr.span.start, expr.span.end), ty.clone());
        }
        ty
    }

    fn type_of_expr(&mut self, expr: &Expr) -> Type {
        match &expr.kind {
            ExprKind::Int(_) => Type::Int,
            ExprKind::Float(_) => Type::Float,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Text(_) => Type::Text,
            ExprKind::Null => Type::Void,
            ExprKind::Placeholder => Type::Any,
            ExprKind::Grouping(inner) => self.expr(inner),
            ExprKind::Template(parts) => {
                for p in parts {
                    if let TemplatePart::Expr(e) = p {
                        self.expr(e);
                    }
                }
                Type::Text
            }
            ExprKind::Ident(name) => {
                let ty = self.name(name, expr.span);
                self.known_here(expr, ty)
            }
            ExprKind::List(items) => self.list(items),
            ExprKind::Map(entries) => {
                for (_, value) in entries {
                    match &value.kind {
                        ExprKind::Spread(inner) => {
                            let ty = self.expr(inner);
                            self.check_spread_map(&ty, inner.span);
                        }
                        _ => {
                            self.expr(value);
                        }
                    }
                }
                Type::any_map()
            }
            ExprKind::Spread(inner) | ExprKind::Named { value: inner, .. } => {
                self.expr(inner);
                self.error(
                    "Esto solo puede usarse entre los argumentos de una llamada o dentro de una lista"
                        .into(),
                    expr.span,
                    None,
                );
                Type::Any
            }
            ExprKind::Lambda { params, body } => self.lambda(params, body, &[], expr.span, false),
            ExprKind::ShapeInit { name, fields } => self.shape_init(name, fields, expr.span, None),
            ExprKind::FieldAccess { object, field } => {
                if let ExprKind::Ident(module) = &object.kind {
                    if self.lookup(module).is_some_and(|s| s.is_native_module) {
                        return self.native_member(module, field, expr.span);
                    }
                }
                let object_ty = self.expr(object);
                let mut ty = self.field(&object_ty, field, object.span, expr.span);
                if let Type::Enum(set) = &object_ty {
                    // Outside of a call, nobody tells what `<T>` is.
                    ty = self.seen_from(set, &[], &ty);
                }
                self.known_here(expr, ty)
            }
            ExprKind::OptionalField { object, field } => {
                let ty = match self.expr(object) {
                    Type::Optional(inner) => *inner,
                    Type::Void => return Type::Void,
                    other => other,
                };
                let ty = match self.field(&ty, field, object.span, expr.span) {
                    Type::Any => Type::Any,
                    found @ Type::Optional(_) => found,
                    found => Type::Optional(Box::new(found)),
                };
                self.known_here(expr, ty)
            }
            ExprKind::Rescue {
                expr: inner,
                fallback,
            } => {
                let value = match self.expr(inner) {
                    Type::Optional(inner) => *inner,
                    other => other,
                };
                let other = self.expr(fallback);
                // `any ?? "x"` may still be anything.
                if self.fits(&value, &other) && self.fits(&other, &value) {
                    value
                } else {
                    Type::Any
                }
            }
            ExprKind::Bridge { code, .. } => {
                let ty = self.expr(code);
                if !self.fits(&ty, &Type::Text) {
                    self.error(
                        format!("El código de 'puente' debe ser 'text', se obtuvo '{}'", ty),
                        code.span,
                        None,
                    );
                }
                Type::Text
            }
            ExprKind::Unary { op, operand } => {
                let ty = self.expr(operand);
                match (op, &ty) {
                    (_, Type::Any) => ty,
                    (UnaryOp::Neg, t) if is_number(t) || *t == Type::Tensor => ty,
                    (UnaryOp::Not, Type::Bool) => ty,
                    (UnaryOp::Neg, Type::Shape(_) | Type::Generic { .. }) => {
                        match self.shape_method(&ty, ["negar", "negate"]) {
                            Some(ret) => ret,
                            None => {
                                self.error(
                                    format!("No se puede negar '{}'", ty),
                                    expr.span,
                                    Some("Declara en la estructura: accion negar(self)".into()),
                                );
                                Type::Any
                            }
                        }
                    }
                    (UnaryOp::Neg, _) => {
                        self.error(format!("No se puede negar '{}'", ty), expr.span, None);
                        Type::Any
                    }
                    (UnaryOp::Not, _) => {
                        self.error(
                            format!("'!' requiere 'bool', se obtuvo '{}'", ty),
                            expr.span,
                            None,
                        );
                        Type::Bool
                    }
                }
            }
            ExprKind::Binary { left, op, right } => {
                let a = self.expr(left);
                let b = if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    // `x != nulo && x > 3`: the right side only runs with a value in `x`.
                    let before = self.facts.clone();
                    self.assume_when(left, *op == BinaryOp::And);
                    let b = self.expr(right);
                    self.facts = meet(vec![(before, false), (std::mem::take(&mut self.facts), false)]);
                    b
                } else {
                    self.expr(right)
                };
                self.binary(*op, a, b, expr.span)
            }
            ExprKind::Call { callee, args } => self.call(expr, callee, args),
            ExprKind::Index { object, index } => {
                let object_ty = self.expr(object);
                let index_ty = self.expr(index);
                self.index_type(&object_ty, &index_ty, index.span, expr.span)
            }
            ExprKind::If {
                condition,
                then_value,
                else_value,
            } => {
                self.condition(condition, "si");
                let before = self.facts.clone();
                self.assume_when(condition, true);
                let a = self.expr(then_value);
                let after = std::mem::replace(&mut self.facts, before);
                self.assume_when(condition, false);
                let b = self.expr(else_value);
                self.facts = meet(vec![(after, false), (std::mem::take(&mut self.facts), false)]);
                join_types(a, b)
            }
            ExprKind::Match { subject, arms } => {
                let subject_ty = self.expr(subject);
                self.check_coverage(
                    &subject_ty,
                    arms.iter().map(|a| (&a.pattern, a.guard.is_some())),
                    subject.span,
                    true,
                );
                let mut subject_ty = subject_ty;
                let before = self.facts.clone();
                let mut paths = Vec::new();
                let ty = arms
                    .iter()
                    .map(|arm| {
                        self.facts = before.clone();
                        let ty = self.scoped(|tc| {
                            tc.arm_head(&arm.pattern, arm.guard.as_ref(), subject, &subject_ty);
                            tc.expr(&arm.value)
                        });
                        paths.push((std::mem::take(&mut self.facts), false));
                        let before = std::mem::replace(&mut subject_ty, Type::Any);
                        subject_ty = left_after(&arm.pattern, arm.guard.as_ref(), before);
                        ty
                    })
                    .reduce(join_types)
                    .unwrap_or(Type::Any);
                self.facts = meet(paths);
                ty
            }
            ExprKind::Spawn { body } => {
                self.background(body);
                Type::Any
            }
        }
    }

    fn name(&mut self, name: &str, span: Span) -> Type {
        if let Some(sym) = self.lookup_mut(name) {
            sym.used = true;
            let sym = sym.clone();
            self.note_symbol(span, name, &sym);
            // Outside of a call, a generic action takes and gives anything.
            return match &sym.signature {
                Some(signature) => generic_as_value(&sym.ty, &signature.generics),
                None => sym.ty,
            };
        }
        match self.declared_later(name) {
            // Its type is not known yet: the editor takes it from the declaration.
            Some(at) => self.note(span, name, String::new, at),
            None if self.out_of_reach.contains(name) => self.error(
                format!("'{}' no se ve desde dentro de una estructura", name),
                span,
                Some("Sus acciones solo ven los nombres declarados fuera de cualquier bloque: declárala ahí, o pásale el valor".into()),
            ),
            None if self.shapes.contains_key(name) => self.error(
                format!("'{}' es una estructura, no un valor", name),
                span,
                Some(format!("Para crear una escribe {} {{ campo: valor }}", name)),
            ),
            None => {
                let hint = did_you_mean(name, self.visible_names());
                self.error(format!("Identificador no definido '{}'", name), span, hint);
            }
        }
        Type::Any
    }

    fn list(&mut self, items: &[Expr]) -> Type {
        let mut element: Option<Type> = None;
        for item in items {
            let ty = match &item.kind {
                ExprKind::Spread(inner) => match self.expr(inner) {
                    Type::List(t) => *t,
                    Type::Text => Type::Text,
                    Type::Bytes => Type::Int,
                    Type::Any => Type::Any,
                    other => {
                        self.error(
                            format!("'...' aquí espera una lista, no '{}'", other),
                            inner.span,
                            None,
                        );
                        Type::Any
                    }
                },
                _ => self.expr(item),
            };
            element = Some(match element {
                None => ty,
                Some(known) if self.fits(&ty, &known) => known,
                Some(known) => join_types(known, ty),
            });
        }
        Type::List(Box::new(element.unwrap_or(Type::Any)))
    }

    fn check_spread_map(&mut self, ty: &Type, span: Span) {
        if !matches!(ty, Type::Map(_) | Type::Any) && ty.named().is_none() {
            self.error(format!("'...' aquí espera un mapa, no '{}'", ty), span, None);
        }
    }

    /// The type of a value that goes where `expected` is asked for. Lists and maps written
    /// right there are checked one element at a time, so the mistake is marked where it is.
    /// Whoever calls still has to see whether the result fits.
    pub(crate) fn expect(&mut self, value: &Expr, expected: &Type) -> Type {
        let wanted = match expected {
            Type::Optional(inner) => &**inner,
            other => other,
        };
        match (&value.kind, wanted) {
            (ExprKind::Grouping(inner), _) => self.expect(inner, expected),
            (ExprKind::List(items), Type::List(element)) if **element != Type::Any => {
                let mut good = true;
                for item in items {
                    // One mistake is enough for a list where all of them are the same.
                    if !good {
                        self.expr(match &item.kind {
                            ExprKind::Spread(inner) => inner,
                            _ => item,
                        });
                    } else if let ExprKind::Spread(inner) = &item.kind {
                        let ty = self.expect(inner, wanted);
                        good = self.check_piece(&ty, wanted, inner.span, "Lo que agrega '...'");
                    } else {
                        let ty = self.expect(item, element);
                        good = self.check_piece(&ty, element, item.span, "Cada elemento");
                    }
                }
                wanted.clone()
            }
            (ExprKind::Map(entries), Type::Map(element)) if **element != Type::Any => {
                for (key, entry) in entries {
                    if let ExprKind::Spread(inner) = &entry.kind {
                        let ty = self.expect(inner, wanted);
                        self.check_piece(&ty, wanted, inner.span, "Lo que agrega '...'");
                    } else {
                        let ty = self.expect(entry, element);
                        self.check_piece(&ty, element, entry.span, &format!("El valor de '{}'", key));
                    }
                }
                wanted.clone()
            }
            (ExprKind::ShapeInit { name, fields }, Type::Generic { name: asked, args })
                if name == asked =>
            {
                self.shape_init(name, fields, value.span, Some(args))
            }
            (ExprKind::Lambda { params, body }, Type::Act { params: known, .. })
                if params.len() == known.len() =>
            {
                self.lambda(params, body, known, value.span, false)
            }
            _ => self.expr(value),
        }
    }

    fn check_piece(&mut self, actual: &Type, expected: &Type, span: Span, what: &str) -> bool {
        let good = self.fits(actual, expected);
        if !good {
            let hint = self.mismatch_hint(actual, expected, span);
            self.error(
                format!("{} debe ser '{}', no '{}'", what, expected, actual),
                span,
                hint,
            );
        }
        good
    }

    /// `known`: the types between `<` and `>` where the value goes, if they are written.
    fn shape_init(
        &mut self,
        name: &str,
        fields: &[(String, Expr)],
        span: Span,
        known: Option<&[Type]>,
    ) -> Type {
        let info = self.shapes.get(name).cloned();
        let Some(info) = info else {
            let hint = did_you_mean(name, self.shapes.keys().map(String::as_str));
            self.error(format!("Estructura no definida '{}'", name), span, hint);
            for (_, value) in fields {
                self.expr(value);
            }
            return Type::Any;
        };
        let generics = &info.type_params;
        let known = known.unwrap_or_default().iter().cloned();
        let mut found: Found = generics.iter().cloned().zip(known).collect();
        for (field, value) in fields {
            if let Some(member) = info.get(field) {
                self.note_key(value.span, field, name, &member.ty, member.at);
            }
            let member = info.get(field).filter(|m| m.signature.is_none());
            let ty = match member {
                Some(m) => {
                    let expected = fill(&m.ty, &found, generics);
                    self.expect(value, &expected)
                }
                None => self.expr(value),
            };
            match member {
                Some(member) => {
                    // `nulo` says nothing about what may come later.
                    if ty != Type::Void {
                        self.learn(&member.ty, &ty, generics, &mut found);
                    }
                    let expected = fill(&member.ty, &found, generics);
                    if !self.fits(&ty, &expected) {
                        let hint = self.mismatch_hint(&ty, &expected, value.span);
                        self.error(
                            format!(
                                "Campo '{}.{}' espera '{}', se obtuvo '{}'",
                                name, field, expected, ty
                            ),
                            value.span,
                            hint,
                        );
                    }
                }
                None => {
                    let hint = did_you_mean(field, info.names());
                    self.error(
                        format!("La estructura '{}' no tiene el campo '{}'", name, field),
                        value.span,
                        hint,
                    );
                }
            }
        }
        let missing: Vec<&str> = info
            .members
            .iter()
            .filter(|(n, m)| m.required && !fields.iter().any(|(given, _)| given == n))
            .map(|(n, _)| n.as_str())
            .collect();
        if let Some(first) = missing.first() {
            self.error(
                format!("Faltan campos en '{}': {}", name, quoted_list(&missing)),
                span,
                Some(format!(
                    "Agrégalos, o dales un valor por defecto en la estructura: {}: tipo = valor",
                    first
                )),
            );
        }
        let args = generics.iter().map(|g| found.get(g).cloned().unwrap_or(Type::Any));
        named_type(name.to_string(), args.collect())
    }

    pub(crate) fn native_member(&mut self, module: &str, name: &str, span: Span) -> Type {
        let members = || NATIVES.iter().filter(|n| n.module == module);
        self.offer(span, name, || {
            members()
                .map(|n| (n.name.to_string(), n.signature().to_string()))
                .collect()
        });
        if let Some(native) = members().find(|n| n.name == name) {
            self.note(
                place_of(name, span),
                name,
                || format!("{}.{}: {}", module, name, native.signature()),
                Span::default(),
            );
            return native.ty();
        }
        let hint = did_you_mean(name, members().map(|n| n.name)).unwrap_or_else(|| {
            let names: Vec<&str> = members().map(|n| n.name).collect();
            format!("'{}' tiene: {}", module, names.join(", "))
        });
        self.error(
            format!("'{}.{}' no existe", module, name),
            span,
            Some(hint),
        );
        Type::Any
    }

    pub(crate) fn field(
        &mut self,
        object: &Type,
        field: &str,
        object_span: Span,
        span: Span,
    ) -> Type {
        let place = place_of(field, span);
        match object {
            Type::Any => {
                self.note_loose(field, span);
                Type::Any
            }
            Type::Map(inner) => (**inner).clone(),
            // `x.suma()` is `tensor.suma(x)`.
            Type::Tensor => match self.native_member("tensor", field, span) {
                Type::Act {
                    mut params,
                    required,
                    ret,
                } if !params.is_empty() => {
                    params.remove(0);
                    Type::Act {
                        params,
                        required: required.saturating_sub(1),
                        ret,
                    }
                }
                other => other,
            },
            Type::Enum(set) => {
                let variants = self.enums.get(set).cloned().unwrap_or_default();
                self.offer(span, field, || {
                    variants
                        .iter()
                        .map(|v| (v.name.clone(), format!("opción de {}", set)))
                        .collect()
                });
                let Some(variant) = variants.iter().find(|v| v.name == field) else {
                    let names: Vec<&str> = variants.iter().map(|v| v.name.as_str()).collect();
                    let hint = did_you_mean(field, names.iter().copied())
                        .unwrap_or_else(|| format!("Opciones: {}", names.join(", ")));
                    self.error(
                        format!("'{}' no tiene la opción '{}'", set, field),
                        span,
                        Some(hint),
                    );
                    return Type::Shape(set.clone());
                };
                let text = || {
                    let fields: Vec<String> = variant
                        .fields
                        .iter()
                        .map(|(n, t)| match t {
                            Type::Any => n.clone(),
                            t => format!("{}: {}", n, t),
                        })
                        .collect();
                    match fields.as_slice() {
                        [] => format!("{}.{}", set, field),
                        some => format!("{}.{}({})", set, field, some.join(", ")),
                    }
                };
                self.note(place, field, text, variant.at);
                if variant.fields.is_empty() {
                    return Type::Shape(set.clone());
                }
                let params = self.params_of(set).iter().cloned().map(Type::Shape);
                let own = named_type(set.clone(), params.collect());
                Type::Act {
                    required: variant.signature.has_default.iter().filter(|d| !**d).count(),
                    params: variant.fields.iter().map(|(_, t)| t.clone()).collect(),
                    ret: Box::new(own),
                }
            }
            Type::Shape(name) | Type::Generic { name, .. } => {
                let args = object.named().map_or(&[][..], |(_, args)| args);
                let members = match (self.shapes.get(name), self.contracts.get(name)) {
                    (Some(shape), _) => &shape.members,
                    (_, Some(contract)) => &contract.methods,
                    // The data of an option: which one it is, only the program knows.
                    _ => {
                        self.data_of_options(name, field, span);
                        return Type::Any;
                    }
                };
                let found = members.iter().find(|(n, _)| n == field).map(|(_, m)| m.clone());
                let hint = match found {
                    Some(_) => None,
                    None => did_you_mean(field, members.iter().map(|(n, _)| n.as_str())),
                };
                if self.index.is_some() {
                    let described = members.iter().map(|(n, m)| {
                        (n.clone(), describe(n, &m.ty, m.signature.as_ref(), false))
                    });
                    let described = described.collect();
                    self.offer(span, field, || described);
                }
                if let Some(member) = found {
                    self.note(
                        place,
                        field,
                        || {
                            describe(field, &member.ty, member.signature.as_ref(), false)
                                .replacen("fijo ", &format!("{}.", name), 1)
                        },
                        member.at,
                    );
                    return self.seen_from(name, args, &member.ty);
                }
                self.error(
                    format!("La estructura '{}' no tiene el campo '{}'", name, field),
                    span,
                    hint,
                );
                Type::Any
            }
            Type::Optional(inner) => {
                let usual = format!("Usa '?.{}', o compáralo antes con 'nulo'", field);
                let hint = self.missing_hint(object_span, &usual);
                self.error(
                    format!("No se puede leer '{}': el valor puede ser 'nulo'", field),
                    object_span,
                    Some(hint),
                );
                let inner = (**inner).clone();
                let errors = self.errors.len();
                let ty = self.field(&inner, field, object_span, span);
                self.errors.truncate(errors);
                ty
            }
            Type::Void => {
                self.error(
                    format!("No se puede leer el campo '{}' de 'nulo'", field),
                    span,
                    None,
                );
                Type::Any
            }
            other => {
                self.error(
                    format!(
                        "No se puede acceder al campo '{}' en un valor de tipo '{}'",
                        field, other
                    ),
                    span,
                    None,
                );
                Type::Any
            }
        }
    }

    /// Notes what the editor can say about `figura.radio`.
    fn data_of_options(&mut self, set: &str, field: &str, span: Span) {
        if self.index.is_none() {
            return;
        }
        let variants = self.enums.get(set).cloned().unwrap_or_default();
        let mut offered: Vec<(String, String)> = Vec::new();
        let mut owners = Vec::new();
        for v in &variants {
            for ((name, ty), at) in v.fields.iter().zip(&v.signature.places) {
                if !offered.iter().any(|(n, _)| n == name) {
                    offered.push((name.clone(), format!("{}.{}: {}", v.name, name, ty)));
                }
                if name == field {
                    owners.push((format!("{}.{}.{}: {}", set, v.name, name, ty), *at));
                }
            }
        }
        self.offer(span, field, || offered);
        if let [(text, at)] = owners.as_slice() {
            self.note(place_of(field, span), field, || text.clone(), *at);
        } else {
            self.note_loose(field, span);
        }
    }

    pub(crate) fn index_type(
        &mut self,
        object: &Type,
        index: &Type,
        index_span: Span,
        span: Span,
    ) -> Type {
        let (wanted, message, result) = match object {
            Type::Map(inner) => (
                Type::Text,
                "La clave del mapa debe ser 'text'",
                (**inner).clone(),
            ),
            Type::Shape(_) | Type::Generic { .. } => {
                (Type::Text, "La clave del mapa debe ser 'text'", Type::Any)
            }
            Type::Enum(set) => (
                Type::Text,
                "El nombre de la opción debe ser 'text'",
                Type::Shape(set.clone()),
            ),
            Type::List(inner) => (Type::Int, "El índice debe ser 'int'", (**inner).clone()),
            Type::Text => (Type::Int, "El índice debe ser 'int'", Type::Text),
            Type::Bytes => (Type::Int, "El índice debe ser 'int'", Type::Int),
            // A number, or a tensor with one axis less: only its shape tells.
            Type::Tensor => (Type::Int, "El índice debe ser 'int'", Type::Any),
            Type::Any => return Type::Any,
            Type::Optional(inner) => {
                let usual = "Compáralo antes con 'nulo', o dale un respaldo con '??'";
                let hint = self.missing_hint(span, usual);
                self.error(
                    "No se puede indexar: el valor puede ser 'nulo'".into(),
                    span,
                    Some(hint),
                );
                let inner = (**inner).clone();
                return self.index_type(&inner, index, index_span, span);
            }
            other => {
                self.error(format!("No se puede indexar '{}'", other), span, None);
                return Type::Any;
            }
        };
        if !self.fits(index, &wanted) {
            self.error(
                format!("{}, se obtuvo '{}'", message, index),
                index_span,
                None,
            );
        }
        result
    }

    /// Result of a method that a shape or its contracts declare.
    fn shape_method(&self, ty: &Type, names: [&str; 2]) -> Option<Type> {
        let (shape, args) = ty.named()?;
        let members = match self.shapes.get(shape) {
            Some(info) => &info.members,
            None => &self.contracts.get(shape)?.methods,
        };
        members
            .iter()
            .find(|(n, m)| names.contains(&n.as_str()) && m.signature.is_some())
            .map(|(_, m)| match &m.ty {
                Type::Act { ret, .. } => self.seen_from(shape, args, ret),
                _ => Type::Any,
            })
    }

    fn binary(&mut self, op: BinaryOp, a: Type, b: Type, span: Span) -> Type {
        let hint = [&a, &b]
            .iter()
            .any(|t| matches!(t, Type::Optional(_) | Type::Void))
            .then(|| {
                self.missing_hint(
                    span,
                    "El valor puede ser 'nulo': compáralo antes, o dale un respaldo con '??'",
                )
            });
        match op {
            BinaryOp::Eq | BinaryOp::Neq => compared(&a, &b),
            BinaryOp::And | BinaryOp::Or => {
                if !self.fits(&a, &Type::Bool) || !self.fits(&b, &Type::Bool) {
                    self.error(
                        format!(
                            "Los operadores lógicos requieren 'bool', se obtuvo '{}' y '{}'",
                            a, b
                        ),
                        span,
                        hint,
                    );
                }
                Type::Bool
            }
            BinaryOp::Range | BinaryOp::UpTo => {
                if !self.fits(&a, &Type::Int) || !self.fits(&b, &Type::Int) {
                    self.error(
                        format!(
                            "El rango '..' requiere 'int', se obtuvo '{}' y '{}'",
                            a, b
                        ),
                        span,
                        hint,
                    );
                }
                Type::List(Box::new(Type::Int))
            }
            BinaryOp::Lt | BinaryOp::Lte | BinaryOp::Gt | BinaryOp::Gte => {
                let numeric = |t: &Type| is_number(t) || *t == Type::Any;
                let ok = (numeric(&a) && numeric(&b))
                    || matches!(
                        (&a, &b),
                        (Type::Text | Type::Any, Type::Text | Type::Any) | (Type::Any, _)
                    )
                    || self.shape_method(&a, operator_methods(op)).is_some();
                if !ok {
                    let hint = hint.or_else(|| match &a {
                        Type::Tensor => Some(
                            "Para comparar número por número usa tensor.mayor(a, b) o tensor.menor(a, b)".into(),
                        ),
                        Type::Shape(_) | Type::Generic { .. } => {
                            Some("Declara en la estructura: accion comparar(self, otro) -> int".into())
                        }
                        _ => None,
                    });
                    self.error(
                        format!("No se pueden comparar '{}' y '{}'", a, b),
                        span,
                        hint,
                    );
                }
                compared(&a, &b)
            }
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                match (&a, &b) {
                    (Type::Int, Type::Int) => return Type::Int,
                    (Type::Number, t) | (t, Type::Number) if is_number(t) => return Type::Number,
                    (x, y) if is_number(x) && is_number(y) => return Type::Float,
                    (Type::Text, Type::Text) if op == BinaryOp::Add => return Type::Text,
                    (Type::Bytes, Type::Bytes) if op == BinaryOp::Add => return Type::Bytes,
                    (Type::List(x), Type::List(y)) if op == BinaryOp::Add => {
                        return Type::List(Box::new(if x == y { (**x).clone() } else { Type::Any }))
                    }
                    (Type::Tensor, t) | (t, Type::Tensor) if is_number(t) || *t == Type::Tensor => {
                        return Type::Tensor
                    }
                    _ => {}
                }
                let names = operator_methods(op);
                if let Some(ret) = self.shape_method(&a, names) {
                    return ret;
                }
                if matches!(op, BinaryOp::Add | BinaryOp::Mul) {
                    if let Some(ret) = self.shape_method(&b, names) {
                        return ret;
                    }
                }
                let possible = |t: &Type| {
                    is_number(t)
                        || matches!(t, Type::Any | Type::Tensor)
                        || (matches!(t, Type::Text | Type::Bytes | Type::List(_))
                            && op == BinaryOp::Add)
                };
                if (a == Type::Any || b == Type::Any) && possible(&a) && possible(&b) {
                    return Type::Any;
                }
                let hint = hint.or_else(|| match (&a, &b) {
                    (Type::Tensor, Type::List(_)) | (Type::List(_), Type::Tensor) => {
                        Some("Convierte antes la lista: tensor.crear(lista)".into())
                    }
                    (Type::Text, _) | (_, Type::Text) if op == BinaryOp::Add => Some(
                        "Para unir textos y otros valores usa la interpolación: \"Total: {total}\""
                            .into(),
                    ),
                    (Type::Shape(_) | Type::Generic { .. }, _) => Some(format!(
                        "Declara en la estructura: accion {}(self, otro)",
                        names[0]
                    )),
                    _ => None,
                });
                self.error(
                    format!("No se puede aplicar '{}' entre '{}' y '{}'", symbol(op), a, b),
                    span,
                    hint,
                );
                Type::Any
            }
        }
    }
}

