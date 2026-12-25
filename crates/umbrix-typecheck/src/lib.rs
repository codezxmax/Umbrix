use std::collections::{HashMap, HashSet};
use umbrix_ast::natives::{self, NATIVES};
use umbrix_ast::{
    AssignTarget, BinaryOp, Diagnostic, DiagnosticKind, Expr, ExprKind, FieldDef, MatchPattern, Param, Program,
    Span, Stmt, StmtKind, TemplatePart, Type, UnaryOp,
};

#[derive(Debug, Clone)]
struct Symbol {
    ty: Type,
    mutable: bool,
    variadic: bool,
    used: bool,
    mutated: bool,
    decl_span: Span,
    is_builtin: bool,
    /// `math`, `fs`... as provided by the runtime, not a variable with the same name.
    is_native_module: bool,
}

/// Fields that `Shape { ... }` must provide because they have no default value.
type RequiredFields = Vec<String>;

fn act_type(params: &[Param], return_type: &Option<Type>) -> Type {
    let params: Vec<&Param> = params.iter().filter(|p| p.name != "self").collect();
    Type::Act {
        required: params.iter().filter(|p| p.default.is_none()).count(),
        params: params
            .iter()
            .map(|p| p.ty.clone().unwrap_or(Type::Any))
            .collect(),
        ret: Box::new(return_type.clone().unwrap_or(Type::Any)),
    }
}

/// Type of a value that may come from any of two branches.
fn join_types(a: Type, b: Type) -> Type {
    if a == b {
        a
    } else {
        Type::Any
    }
}

fn did_you_mean<'a>(name: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<String> {
    natives::suggest(name, candidates).map(|s| format!("¿Quisiste decir '{}'?", s))
}

fn quoted_list(names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("'{}'", n))
        .collect::<Vec<_>>()
        .join(", ")
}

pub struct TypeChecker {
    scopes: Vec<HashMap<String, Symbol>>,
    shapes: HashMap<String, HashMap<String, Type>>,
    required_fields: HashMap<String, RequiredFields>,
    enums: HashMap<String, Vec<String>>,
    errors: Vec<Diagnostic>,
    loop_depth: usize,
    current_return_type: Option<Type>,
    strict: bool,
    /// Top-level variables of the program. The body of an act may use one that is
    /// defined further down, because it only runs when the act is called.
    global_names: HashSet<String>,
    lambda_depth: usize,
}

impl TypeChecker {
    pub fn new() -> Self {
        let mut tc = Self {
            scopes: vec![HashMap::new()],
            shapes: HashMap::new(),
            required_fields: HashMap::new(),
            enums: HashMap::new(),
            errors: Vec::new(),
            loop_depth: 0,
            current_return_type: None,
            strict: false,
            global_names: HashSet::new(),
            lambda_depth: 0,
        };
        tc.register_builtins();
        tc
    }

    pub fn new_strict() -> Self {
        let mut tc = Self::new();
        tc.strict = true;
        tc
    }

    pub fn check_program(program: &Program) -> Result<(), Vec<Diagnostic>> {
        let mut tc = Self::new();
        tc.check(program)
    }

    pub fn check_program_strict(program: &Program) -> Result<(), Vec<Diagnostic>> {
        let mut tc = Self::new_strict();
        tc.check(program)
    }

    /// Checks a program together with the modules it imports. Modules are always checked
    /// in normal mode; `strict` applies to the program itself. Each module comes with a
    /// flag telling whether its own errors must be reported.
    pub fn check_project(
        main: &Program,
        modules: &[(&Program, bool)],
        strict: bool,
    ) -> Result<(), Vec<Diagnostic>> {
        // Imported code shares one global scope and may use names from any other file, so
        // modules are checked knowing all of them, whatever the order.
        let mut shared = Self::new();
        for program in modules.iter().map(|(p, _)| *p).chain([main]) {
            shared.declare_names(program);
        }
        let mut errors = Vec::new();
        for (module, report) in modules {
            if let Err(errs) = shared.check(module) {
                if *report {
                    errors.extend(errs);
                }
            }
        }

        let mut tc = Self::new();
        for (module, _) in modules {
            tc.import(module);
        }
        tc.strict = strict;
        if let Err(errs) = tc.check(main) {
            errors.extend(errs);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// Makes the names of a module available without reporting problems inside it.
    pub fn import(&mut self, module: &Program) {
        let strict = std::mem::replace(&mut self.strict, false);
        let _ = self.check(module);
        self.strict = strict;
        for sym in self.scopes[0].values_mut() {
            sym.is_builtin = true;
        }
    }

    fn declare_names(&mut self, program: &Program) {
        self.hoist(program);
        for stmt in &program.stmts {
            let (names, mutable) = match &stmt.kind {
                StmtKind::Binding { name, mutable, .. } => (std::slice::from_ref(name), *mutable),
                StmtKind::DestructureMap { names, mutable, .. }
                | StmtKind::DestructureList { names, mutable, .. } => (names.as_slice(), *mutable),
                _ => continue,
            };
            for name in names {
                self.define(
                    name.clone(),
                    Symbol {
                        ty: Type::Any,
                        mutable,
                        variadic: false,
                        used: true,
                        mutated: true,
                        decl_span: stmt.span,
                        is_builtin: true,
                        is_native_module: false,
                    },
                );
            }
        }
    }

    pub fn check(&mut self, program: &Program) -> Result<(), Vec<Diagnostic>> {
        self.errors.clear();

        // Pass 1: register top-level shapes and acts
        self.hoist(program);

        // Pass 2: check all statements
        for stmt in &program.stmts {
            self.check_stmt(stmt);
        }

        if self.strict {
            if let Some(root) = self.scopes.first().cloned() {
                self.audit_scope(&root);
            }
        }

        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(std::mem::take(&mut self.errors))
        }
    }

    fn is_later_global(&self, name: &str) -> bool {
        (self.current_return_type.is_some() || self.lambda_depth > 0)
            && self.global_names.contains(name)
    }

    fn hoist(&mut self, program: &Program) {
        for stmt in &program.stmts {
            match &stmt.kind {
                StmtKind::Binding { name, .. } => {
                    self.global_names.insert(name.clone());
                }
                StmtKind::DestructureMap { names, .. }
                | StmtKind::DestructureList { names, .. } => {
                    self.global_names.extend(names.iter().cloned());
                }
                _ => {}
            }
        }
        for stmt in &program.stmts {
            match &stmt.kind {
                StmtKind::ShapeDecl {
                    name,
                    fields,
                    methods,
                } => {
                    let mut field_map = HashMap::new();
                    for f in fields {
                        field_map.insert(f.name.clone(), f.ty.clone().unwrap_or(Type::Any));
                    }
                    for m in methods {
                        field_map.insert(m.name.clone(), act_type(&m.params, &m.return_type));
                    }
                    self.shapes.insert(name.clone(), field_map);
                    self.declare_required(name, fields);
                }
                StmtKind::EnumDecl { name, variants } => self.declare_enum(name, variants, stmt.span),
                StmtKind::ActDecl {
                    name,
                    params,
                    return_type,
                    ..
                } => {
                    self.define(
                        name.clone(),
                        Symbol {
                            ty: act_type(params, return_type),
                            mutable: false,
                            variadic: false,
                            used: true,
                            mutated: false,
                            decl_span: stmt.span,
                            is_builtin: false,
                            is_native_module: false,
                        },
                    );
                }
                _ => {}
            }
        }
    }

    fn declare_required(&mut self, shape: &str, fields: &[FieldDef]) {
        let required = fields
            .iter()
            .filter(|f| f.default.is_none())
            .map(|f| f.name.clone())
            .collect();
        self.required_fields.insert(shape.to_string(), required);
    }

    fn declare_enum(&mut self, name: &str, variants: &[String], span: Span) {
        self.enums.insert(name.to_string(), variants.to_vec());
        self.define(
            name.to_string(),
            Symbol {
                ty: Type::Enum(name.to_string()),
                mutable: false,
                variadic: false,
                used: true,
                mutated: false,
                decl_span: span,
                is_builtin: false,
                is_native_module: false,
            },
        );
    }

    fn error(&mut self, message: String, span: Span, hint: Option<String>) {
        let mut d = Diagnostic::new(DiagnosticKind::TypeError, message, span);
        d.hint = hint;
        self.errors.push(d);
    }

    /// Every name visible at this point, for suggestions.
    fn visible_names(&self) -> Vec<&str> {
        self.scopes
            .iter()
            .flat_map(|s| s.keys())
            .map(String::as_str)
            .collect()
    }

    /// Must run in the scope of the act, with only the parameters before this one.
    fn check_default(&mut self, p: &Param) {
        if let Some(default) = &p.default {
            let actual = self.check_expr(default);
            let expected = p.ty.clone().unwrap_or(Type::Any);
            if !actual.is_compatible_with(&expected) {
                self.error(
                    format!(
                        "El valor por defecto de '{}' debe ser '{}', no '{}'",
                        p.name, expected, actual
                    ),
                    default.span,
                    None,
                );
            }
        }
    }

    /// Checks that no value is left without a case.
    fn check_coverage(
        &mut self,
        subject: &Type,
        patterns: &[&MatchPattern],
        span: Span,
        as_value: bool,
    ) {
        let mut members: Vec<(&str, &str)> = Vec::new();
        let mut booleans = Vec::new();
        for pattern in patterns {
            match pattern {
                MatchPattern::Wildcard => return,
                MatchPattern::Expr(e) => match &e.kind {
                    ExprKind::Bool(b) => booleans.push(*b),
                    ExprKind::FieldAccess { object, field } => {
                        if let ExprKind::Ident(set) = &object.kind {
                            members.push((set, field));
                        }
                    }
                    _ => {}
                },
            }
        }
        if booleans.contains(&true) && booleans.contains(&false) {
            return;
        }
        let set = match subject {
            Type::Shape(name) => Some(name.as_str()),
            _ => members.first().map(|(set, _)| *set),
        };
        let known = set.and_then(|s| self.enums.get(s).map(|variants| (s, variants)));
        if let Some((set, variants)) = known {
            let missing: Vec<&str> = variants
                .iter()
                .map(String::as_str)
                .filter(|v| !members.contains(&(set, v)))
                .collect();
            if missing.is_empty() {
                return;
            }
            let message = format!(
                "A 'match' le faltan casos de '{}': {}",
                set,
                quoted_list(&missing)
            );
            self.error(
                message,
                span,
                Some("Agrégalos, o usa '_' para el resto".into()),
            );
        } else if as_value {
            self.error(
                "Un 'match' usado como valor necesita un caso '_'".into(),
                span,
                Some("Sin él no habría resultado para los valores no previstos".into()),
            );
        }
    }

    fn native_member(&mut self, module: &str, name: &str, span: Span) -> Type {
        let members = || NATIVES.iter().filter(|n| n.module == module);
        if let Some(native) = members().find(|n| n.name == name) {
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

    fn register_builtins(&mut self) {
        for native in NATIVES.iter().filter(|n| n.module.is_empty()) {
            for name in std::iter::once(&native.name).chain(native.aliases) {
                self.define(
                    name.to_string(),
                    Symbol {
                        ty: native.ty(),
                        mutable: false,
                        variadic: native.is_variadic(),
                        used: true,
                        mutated: false,
                        decl_span: Span::default(),
                        is_builtin: true,
                        is_native_module: false,
                    },
                );
            }
        }
        for module in natives::module_names() {
            self.define(
                module.to_string(),
                Symbol {
                    ty: Type::Map,
                    mutable: false,
                    variadic: false,
                    used: true,
                    mutated: false,
                    decl_span: Span::default(),
                    is_builtin: true,
                    is_native_module: true,
                },
            );
        }
    }

    fn audit_scope(&mut self, scope: &HashMap<String, Symbol>) {
        for (name, sym) in scope {
            if sym.is_builtin || name.starts_with('_') {
                continue;
            }
            if sym.mutable && !sym.mutated {
                self.errors.push(
                    Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!(
                            "[strict] La variable '{}' fue declarada mutable ('var'/'dato') pero nunca se modifica",
                            name
                        ),
                        sym.decl_span,
                    )
                    .with_hint(format!("Cambia a inmutable con 'def {} = ...' o 'fijo {} = ...'", name, name)),
                );
            }
            if !sym.used {
                self.errors.push(
                    Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!("[strict] Variable no utilizada '{}'", name),
                        sym.decl_span,
                    )
                    .with_hint(format!("Elimínala o renómbrala a '_{}' si es intencional", name)),
                );
            }
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        if let Some(scope) = self.scopes.pop() {
            if self.strict {
                self.audit_scope(&scope);
            }
        }
    }

    fn define(&mut self, name: String, sym: Symbol) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, sym);
        }
    }

    fn lookup(&self, name: &str) -> Option<&Symbol> {
        for scope in self.scopes.iter().rev() {
            if let Some(sym) = scope.get(name) {
                return Some(sym);
            }
        }
        None
    }

    fn mark_used(&mut self, name: &str) {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(sym) = scope.get_mut(name) {
                sym.used = true;
                return;
            }
        }
    }

    fn mark_mutated(&mut self, name: &str) {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(sym) = scope.get_mut(name) {
                sym.mutated = true;
                sym.used = true;
                return;
            }
        }
    }

    fn check_stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Binding {
                name,
                mutable,
                ty,
                value,
            } => {
                let inferred = self.check_expr(value);
                let final_ty = if let Some(declared) = ty {
                    if !inferred.is_compatible_with(declared) {
                        self.errors.push(Diagnostic::new(
                            DiagnosticKind::TypeError,
                            format!(
                                "No se puede asignar '{}' a '{}' de tipo '{}'",
                                inferred, name, declared
                            ),
                            value.span,
                        ));
                    }
                    declared.clone()
                } else {
                    inferred
                };

                self.define(
                    name.clone(),
                    Symbol {
                        ty: final_ty,
                        mutable: *mutable,
                        variadic: false,
                        used: false,
                        mutated: false,
                        decl_span: stmt.span,
                        is_builtin: false,
                        is_native_module: false,
                    },
                );
            }
            StmtKind::DestructureMap {
                names,
                mutable,
                value,
            }
            | StmtKind::DestructureList {
                names,
                mutable,
                value,
            } => {
                self.check_expr(value);
                for name in names {
                    self.define(
                        name.clone(),
                        Symbol {
                            ty: Type::Any,
                            mutable: *mutable,
                            variadic: false,
                            used: false,
                            mutated: false,
                            decl_span: stmt.span,
                            is_builtin: false,
                            is_native_module: false,
                        },
                    );
                }
            }
            StmtKind::Assign { target, value } => {
                let val_ty = self.check_expr(value);
                match target {
                    AssignTarget::Ident { name, span } => {
                        if let Some(sym) = self.lookup(name).cloned() {
                            if !sym.mutable {
                                self.errors.push(
                                    Diagnostic::new(
                                        DiagnosticKind::TypeError,
                                        format!("No se puede modificar '{}' porque fue definida con 'def'", name),
                                        *span,
                                    )
                                    .with_hint(format!(
                                        "Declara la variable con 'var {} = ...' para permitir cambios",
                                        name
                                    )),
                                );
                            } else if !val_ty.is_compatible_with(&sym.ty) {
                                self.errors.push(Diagnostic::new(
                                    DiagnosticKind::TypeError,
                                    format!(
                                        "Tipo incompatible al asignar a '{}': se esperaba '{}', se obtuvo '{}'",
                                        name, sym.ty, val_ty
                                    ),
                                    value.span,
                                ));
                            } else {
                                self.mark_mutated(name);
                            }
                        } else if !self.is_later_global(name) {
                            self.errors.push(Diagnostic::new(
                                DiagnosticKind::TypeError,
                                format!("Variable no definida '{}'", name),
                                *span,
                            ));
                        }
                    }
                    AssignTarget::Index {
                        object,
                        index,
                        span,
                    } => {
                        let obj_ty = self.check_expr(object);
                        let idx_ty = self.check_expr(index);
                        match obj_ty {
                            Type::Map => {
                                if !idx_ty.is_compatible_with(&Type::Text) {
                                    self.errors.push(Diagnostic::new(
                                        DiagnosticKind::TypeError,
                                        format!("La clave de mapa debe ser 'text', no '{}'", idx_ty),
                                        index.span,
                                    ));
                                }
                            }
                            Type::List(elem_ty) => {
                                if !idx_ty.is_compatible_with(&Type::Int) {
                                    self.errors.push(Diagnostic::new(
                                        DiagnosticKind::TypeError,
                                        format!("El índice debe ser 'int', no '{}'", idx_ty),
                                        index.span,
                                    ));
                                }
                                if !val_ty.is_compatible_with(&elem_ty) {
                                    self.errors.push(Diagnostic::new(
                                        DiagnosticKind::TypeError,
                                        format!(
                                            "No se puede asignar '{}' a una lista de '{}'",
                                            val_ty, elem_ty
                                        ),
                                        value.span,
                                    ));
                                }
                            }
                            Type::Any => {}
                            other => {
                                self.errors.push(Diagnostic::new(
                                    DiagnosticKind::TypeError,
                                    format!("No se puede indexar '{}'", other),
                                    *span,
                                ));
                            }
                        }
                    }
                    AssignTarget::Field {
                        object,
                        field,
                        span,
                    } => {
                        let obj_ty = self.check_expr(object);
                        if let Type::Shape(shape_name) = obj_ty {
                            if let Some(fields) = self.shapes.get(&shape_name) {
                                if let Some(expected_ty) = fields.get(field) {
                                    if !val_ty.is_compatible_with(expected_ty) {
                                        self.errors.push(Diagnostic::new(
                                            DiagnosticKind::TypeError,
                                            format!(
                                                "El campo '{}.{}' espera '{}', se obtuvo '{}'",
                                                shape_name, field, expected_ty, val_ty
                                            ),
                                            value.span,
                                        ));
                                    }
                                } else {
                                    self.errors.push(Diagnostic::new(
                                        DiagnosticKind::TypeError,
                                        format!(
                                            "El shape '{}' no tiene el campo '{}'",
                                            shape_name, field
                                        ),
                                        *span,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            StmtKind::ShapeDecl {
                name,
                fields,
                methods,
            } => {
                let mut field_map = HashMap::new();
                for f in fields {
                    field_map.insert(f.name.clone(), f.ty.clone().unwrap_or(Type::Any));
                }
                for m in methods {
                    field_map.insert(m.name.clone(), act_type(&m.params, &m.return_type));
                    let prev_ret = self.current_return_type.replace(m.return_type.clone().unwrap_or(Type::Any));
                    self.push_scope();

                    // `self` is always available; writing it as a parameter is optional.
                    let own = Param {
                        name: "self".to_string(),
                        ty: Some(Type::Shape(name.clone())),
                        default: None,
                        span: m.span,
                    };
                    for p in std::iter::once(&own).chain(m.params.iter().filter(|p| p.name != "self"))
                    {
                        self.check_default(p);
                        let is_self = p.name == "self";
                        self.define(
                            p.name.clone(),
                            Symbol {
                                ty: p.ty.clone().unwrap_or(Type::Any),
                                mutable: is_self,
                                variadic: false,
                                used: is_self,
                                mutated: is_self,
                                decl_span: p.span,
                                is_builtin: false,
                                is_native_module: false,
                            },
                        );
                    }
                    for s in &m.body {
                        self.check_stmt(s);
                    }
                    self.pop_scope();
                    self.current_return_type = prev_ret;
                }
                self.shapes.insert(name.clone(), field_map);
                self.declare_required(name, fields);
                for f in fields {
                    if let Some(default) = &f.default {
                        let actual = self.check_expr(default);
                        let expected = f.ty.clone().unwrap_or(Type::Any);
                        if !actual.is_compatible_with(&expected) {
                            self.error(
                                format!(
                                    "El valor por defecto de '{}.{}' debe ser '{}', no '{}'",
                                    name, f.name, expected, actual
                                ),
                                default.span,
                                None,
                            );
                        }
                    }
                }
            }
            StmtKind::EnumDecl { name, variants } => self.declare_enum(name, variants, stmt.span),
            StmtKind::Use { .. } => {}
            StmtKind::Spawn { body } => self.check_spawn(body),
            StmtKind::ActDecl {
                name,
                params,
                return_type,
                body,
            } => {
                let ret = return_type.clone().unwrap_or(Type::Any);
                if self.strict {
                    for p in params {
                        if p.ty.is_none() {
                            self.errors.push(
                                Diagnostic::new(
                                    DiagnosticKind::TypeError,
                                    format!(
                                        "[strict] El parámetro '{}' de '{}' requiere anotación de tipo explícita",
                                        p.name, name
                                    ),
                                    p.span,
                                )
                                .with_hint(format!("Escribe '{}: int' (o el tipo correspondiente)", p.name)),
                            );
                        }
                    }
                }

                self.define(
                    name.clone(),
                    Symbol {
                        ty: act_type(params, return_type),
                        mutable: false,
                        variadic: false,
                        used: true,
                        mutated: false,
                        decl_span: stmt.span,
                        is_builtin: false,
                        is_native_module: false,
                    },
                );

                let prev_ret = self.current_return_type.replace(ret);
                self.push_scope();
                for p in params {
                    self.check_default(p);
                    self.define(
                        p.name.clone(),
                        Symbol {
                            ty: p.ty.clone().unwrap_or(Type::Any),
                            mutable: false,
                            variadic: false,
                            used: false,
                            mutated: false,
                            decl_span: p.span,
                            is_builtin: false,
                            is_native_module: false,
                        },
                    );
                }
                for s in body {
                    self.check_stmt(s);
                }
                self.pop_scope();
                self.current_return_type = prev_ret;
            }
            StmtKind::Give(expr) => {
                let Some(expected) = self.current_return_type.clone() else {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        "'give' solo puede usarse dentro de un 'act'",
                        stmt.span,
                    ));
                    return;
                };
                let actual = match expr {
                    Some(e) => self.check_expr(e),
                    None => Type::Void,
                };
                if !actual.is_compatible_with(&expected) {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!(
                            "Tipo de retorno incompatible: se esperaba '{}', se devolvió '{}'",
                            expected, actual
                        ),
                        stmt.span,
                    ));
                }
            }
            StmtKind::Say(expr) => {
                self.check_expr(expr);
            }
            StmtKind::When {
                condition,
                then_branch,
                else_branch,
            } => {
                let cond_ty = self.check_expr(condition);
                if !cond_ty.is_compatible_with(&Type::Bool) {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!(
                            "La condición de 'when' debe ser 'bool', se obtuvo '{}'",
                            cond_ty
                        ),
                        condition.span,
                    ));
                }
                self.push_scope();
                for s in then_branch {
                    self.check_stmt(s);
                }
                self.pop_scope();

                if let Some(else_stmts) = else_branch {
                    self.push_scope();
                    for s in else_stmts {
                        self.check_stmt(s);
                    }
                    self.pop_scope();
                }
            }
            StmtKind::Match { subject, arms } => {
                let subject_ty = self.check_expr(subject);
                let patterns: Vec<&MatchPattern> = arms.iter().map(|a| &a.pattern).collect();
                // Only sets of options are known in full; other values may be skipped.
                if matches!(&subject_ty, Type::Shape(n) if self.enums.contains_key(n)) {
                    self.check_coverage(&subject_ty, &patterns, subject.span, false);
                }
                for arm in arms {
                    if let MatchPattern::Expr(e) = &arm.pattern {
                        self.check_expr(e);
                    }
                    self.push_scope();
                    for s in &arm.body {
                        self.check_stmt(s);
                    }
                    self.pop_scope();
                }
            }
            StmtKind::LoopTimes { count, body } => {
                let cty = self.check_expr(count);
                if !cty.is_compatible_with(&Type::Int) {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!("'loop N' requiere un entero 'int', se obtuvo '{}'", cty),
                        count.span,
                    ));
                }
                self.loop_depth += 1;
                self.push_scope();
                for s in body {
                    self.check_stmt(s);
                }
                self.pop_scope();
                self.loop_depth -= 1;
            }
            StmtKind::LoopWhile { condition, body } => {
                let cty = self.check_expr(condition);
                if !cty.is_compatible_with(&Type::Bool) {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!(
                            "La condición de 'loop while' debe ser 'bool', se obtuvo '{}'",
                            cty
                        ),
                        condition.span,
                    ));
                }
                self.loop_depth += 1;
                self.push_scope();
                for s in body {
                    self.check_stmt(s);
                }
                self.pop_scope();
                self.loop_depth -= 1;
            }
            StmtKind::LoopIn {
                var,
                value_var,
                iterable,
                body,
            } => {
                let iter_ty = self.check_expr(iterable);
                let mut value_ty = Type::Any;
                let elem_ty = match iter_ty {
                    Type::Any => Type::Any,
                    Type::List(inner) if value_var.is_some() => {
                        value_ty = *inner;
                        Type::Int
                    }
                    Type::Enum(name) => {
                        value_ty = Type::Shape(name);
                        Type::Text
                    }
                    Type::Map => Type::Text,
                    Type::Shape(_) if value_var.is_some() => Type::Text,
                    Type::List(inner) => *inner,
                    Type::Text if value_var.is_none() => Type::Text,
                    other => {
                        self.errors.push(Diagnostic::new(
                            DiagnosticKind::TypeError,
                            format!("No se puede iterar sobre '{}'", other),
                            iterable.span,
                        ));
                        Type::Any
                    }
                };
                self.loop_depth += 1;
                self.push_scope();
                if let Some(name) = value_var {
                    self.define(
                        name.clone(),
                        Symbol {
                            ty: value_ty,
                            mutable: false,
                            variadic: false,
                            used: true,
                            mutated: false,
                            decl_span: stmt.span,
                            is_builtin: false,
                            is_native_module: false,
                        },
                    );
                }
                self.define(
                    var.clone(),
                    Symbol {
                        ty: elem_ty,
                        mutable: false,
                        variadic: false,
                        used: true,
                        mutated: false,
                        decl_span: stmt.span,
                        is_builtin: false,
                        is_native_module: false,
                    },
                );
                for s in body {
                    self.check_stmt(s);
                }
                self.pop_scope();
                self.loop_depth -= 1;
            }
            StmtKind::Stop => {
                if self.loop_depth == 0 {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        "'stop' solo puede usarse dentro de un 'loop'",
                        stmt.span,
                    ));
                }
            }
            StmtKind::Skip => {
                if self.loop_depth == 0 {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        "'skip' solo puede usarse dentro de un 'loop'",
                        stmt.span,
                    ));
                }
            }
            StmtKind::ExprStmt(expr) => {
                self.check_expr(expr);
            }
        }
    }

    fn check_spawn(&mut self, body: &[Stmt]) {
        // 'give' ends the task with a result, and 'stop' cannot leave through it.
        let prev_ret = self.current_return_type.replace(Type::Any);
        let prev_depth = std::mem::replace(&mut self.loop_depth, 0);
        self.push_scope();
        for s in body {
            self.check_stmt(s);
        }
        self.pop_scope();
        self.loop_depth = prev_depth;
        self.current_return_type = prev_ret;
    }

    fn check_expr(&mut self, expr: &Expr) -> Type {
        match &expr.kind {
            ExprKind::If {
                condition,
                then_value,
                else_value,
            } => {
                let cond = self.check_expr(condition);
                if !cond.is_compatible_with(&Type::Bool) {
                    self.error(
                        format!(
                            "La condición de 'when' debe ser 'bool', se obtuvo '{}'",
                            cond
                        ),
                        condition.span,
                        None,
                    );
                }
                let a = self.check_expr(then_value);
                let b = self.check_expr(else_value);
                join_types(a, b)
            }
            ExprKind::Match { subject, arms } => {
                let subject_ty = self.check_expr(subject);
                let patterns: Vec<&MatchPattern> = arms.iter().map(|(p, _)| p).collect();
                self.check_coverage(&subject_ty, &patterns, subject.span, true);
                let mut ty = None;
                for (pattern, value) in arms {
                    if let MatchPattern::Expr(e) = pattern {
                        self.check_expr(e);
                    }
                    let t = self.check_expr(value);
                    ty = Some(match ty {
                        None => t,
                        Some(previous) => join_types(previous, t),
                    });
                }
                ty.unwrap_or(Type::Any)
            }
            ExprKind::Spawn { body } => {
                self.check_spawn(body);
                Type::Any
            }
            ExprKind::Int(_) => Type::Int,
            ExprKind::Float(_) => Type::Float,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Text(_) => Type::Text,
            ExprKind::Placeholder => Type::Any,
            ExprKind::Template(parts) => {
                for p in parts {
                    if let TemplatePart::Expr(e) = p {
                        self.check_expr(e);
                    }
                }
                Type::Text
            }
            ExprKind::Ident(name) => {
                if let Some(sym) = self.lookup(name).cloned() {
                    self.mark_used(name);
                    sym.ty
                } else {
                    if !self.is_later_global(name) {
                        let hint = did_you_mean(name, self.visible_names());
                        self.error(
                            format!("Identificador no definido '{}'", name),
                            expr.span,
                            hint,
                        );
                    }
                    Type::Any
                }
            }
            ExprKind::List(items) => {
                if items.is_empty() {
                    return Type::List(Box::new(Type::Any));
                }
                let mut elem_ty = self.check_expr(&items[0]);
                for item in &items[1..] {
                    let t = self.check_expr(item);
                    if !t.is_compatible_with(&elem_ty) {
                        elem_ty = Type::Any;
                    }
                }
                Type::List(Box::new(elem_ty))
            }
            ExprKind::Map(entries) => {
                for (_, val) in entries {
                    self.check_expr(val);
                }
                Type::Map
            }
            ExprKind::Lambda { params, body } => {
                self.push_scope();
                let mut param_types = Vec::new();
                for p in params {
                    self.define(
                        p.clone(),
                        Symbol {
                            ty: Type::Any,
                            mutable: false,
                            variadic: false,
                            used: true,
                            mutated: false,
                            decl_span: expr.span,
                            is_builtin: false,
                            is_native_module: false,
                        },
                    );
                    param_types.push(Type::Any);
                }
                self.lambda_depth += 1;
                let ret = self.check_expr(body);
                self.lambda_depth -= 1;
                self.pop_scope();
                Type::Act {
                    required: param_types.len(),
                    params: param_types,
                    ret: Box::new(ret),
                }
            }
            ExprKind::ShapeInit { name, fields } => {
                let shape_def = self.shapes.get(name).cloned();
                if shape_def.is_none() {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!("Shape no definido '{}'", name),
                        expr.span,
                    ));
                }
                for (fname, fexpr) in fields {
                    let vty = self.check_expr(fexpr);
                    if let Some(def) = &shape_def {
                        if let Some(expected) = def.get(fname) {
                            if !vty.is_compatible_with(expected) {
                                self.errors.push(Diagnostic::new(
                                    DiagnosticKind::TypeError,
                                    format!(
                                        "Campo '{}.{}' espera '{}', se obtuvo '{}'",
                                        name, fname, expected, vty
                                    ),
                                    fexpr.span,
                                ));
                            }
                        } else {
                            let hint = did_you_mean(fname, def.keys().map(String::as_str));
                            self.error(
                                format!("El shape '{}' no tiene el campo '{}'", name, fname),
                                fexpr.span,
                                hint,
                            );
                        }
                    }
                }
                let missing: Vec<String> = self
                    .required_fields
                    .get(name)
                    .into_iter()
                    .flatten()
                    .filter(|f| !fields.iter().any(|(given, _)| given == *f))
                    .cloned()
                    .collect();
                if !missing.is_empty() {
                    let names: Vec<&str> = missing.iter().map(String::as_str).collect();
                    self.error(
                        format!("Faltan campos en '{}': {}", name, quoted_list(&names)),
                        expr.span,
                        Some(format!(
                            "Agrégalos, o dales un valor por defecto en la estructura: {}: tipo = valor",
                            names[0]
                        )),
                    );
                }
                Type::Shape(name.clone())
            }
            ExprKind::FieldAccess { object, field } => {
                if let ExprKind::Ident(module) = &object.kind {
                    if self.lookup(module).is_some_and(|s| s.is_native_module) {
                        return self.native_member(module, field, expr.span);
                    }
                }
                let obj_ty = self.check_expr(object);
                match obj_ty {
                    Type::Enum(set) => {
                        let variants = self.enums.get(&set).cloned().unwrap_or_default();
                        if !variants.contains(field) {
                            let names = variants.iter().map(String::as_str);
                            let hint = did_you_mean(field, names)
                                .unwrap_or_else(|| format!("Opciones: {}", variants.join(", ")));
                            self.error(
                                format!("'{}' no tiene la opción '{}'", set, field),
                                expr.span,
                                Some(hint),
                            );
                        }
                        Type::Shape(set)
                    }
                    Type::Shape(shape_name) => {
                        if let Some(fields) = self.shapes.get(&shape_name) {
                            if let Some(fty) = fields.get(field) {
                                fty.clone()
                            } else {
                                let hint = did_you_mean(field, fields.keys().map(String::as_str));
                                self.error(
                                    format!(
                                        "El shape '{}' no tiene el campo '{}'",
                                        shape_name, field
                                    ),
                                    expr.span,
                                    hint,
                                );
                                Type::Any
                            }
                        } else {
                            Type::Any
                        }
                    }
                    Type::Map | Type::Any => Type::Any,
                    other => {
                        self.errors.push(Diagnostic::new(
                            DiagnosticKind::TypeError,
                            format!(
                                "No se puede acceder al campo '{}' en un valor de tipo '{}'",
                                field, other
                            ),
                            expr.span,
                        ));
                        Type::Any
                    }
                }
            }
            ExprKind::Rescue {
                expr: inner,
                fallback,
            } => {
                let t1 = self.check_expr(inner);
                let t2 = self.check_expr(fallback);
                if t1.is_compatible_with(&t2) {
                    t1
                } else {
                    Type::Any
                }
            }
            ExprKind::Bridge { code, .. } => {
                let cty = self.check_expr(code);
                if !cty.is_compatible_with(&Type::Text) {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!("El código de 'bridge' debe ser 'text', se obtuvo '{}'", cty),
                        code.span,
                    ));
                }
                Type::Text
            }
            ExprKind::Unary { op, operand } => {
                let ty = self.check_expr(operand);
                match op {
                    UnaryOp::Neg => match ty {
                        Type::Int => Type::Int,
                        Type::Float => Type::Float,
                        Type::Any => Type::Any,
                        other => {
                            self.errors.push(Diagnostic::new(
                                DiagnosticKind::TypeError,
                                format!("No se puede negar '{}'", other),
                                expr.span,
                            ));
                            Type::Any
                        }
                    },
                    UnaryOp::Not => {
                        if !ty.is_compatible_with(&Type::Bool) {
                            self.errors.push(Diagnostic::new(
                                DiagnosticKind::TypeError,
                                format!("'!' requiere 'bool', se obtuvo '{}'", ty),
                                expr.span,
                            ));
                        }
                        Type::Bool
                    }
                }
            }
            ExprKind::Binary { left, op, right } => {
                let lt = self.check_expr(left);
                let rt = self.check_expr(right);
                self.check_binary_op(*op, lt, rt, expr.span)
            }
            ExprKind::Call { callee, args } => {
                let arg_types: Vec<(Type, Span)> =
                    args.iter().map(|a| (self.check_expr(a), a.span)).collect();

                let variadic = if let ExprKind::Ident(name) = &callee.kind {
                    self.lookup(name).is_some_and(|s| s.variadic)
                } else {
                    false
                };

                let callee_ty = self.check_expr(callee);
                match callee_ty {
                    Type::Act {
                        params,
                        required,
                        ret,
                    } => {
                        if !variadic {
                            if !(required..=params.len()).contains(&arg_types.len()) {
                                let expected = if required == params.len() {
                                    required.to_string()
                                } else {
                                    format!("entre {} y {}", required, params.len())
                                };
                                self.errors.push(Diagnostic::new(
                                    DiagnosticKind::TypeError,
                                    format!(
                                        "Se esperaban {} argumento(s), pero se recibieron {}",
                                        expected,
                                        arg_types.len()
                                    ),
                                    expr.span,
                                ));
                            } else {
                                for (expected, (actual, span)) in
                                    params.iter().zip(arg_types.iter())
                                {
                                    if !actual.is_compatible_with(expected) {
                                        self.errors.push(Diagnostic::new(
                                            DiagnosticKind::TypeError,
                                            format!(
                                                "Argumento incompatible: se esperaba '{}', se obtuvo '{}'",
                                                expected, actual
                                            ),
                                            *span,
                                        ));
                                    }
                                }
                            }
                        }
                        *ret
                    }
                    Type::Any => Type::Any,
                    other => {
                        self.errors.push(Diagnostic::new(
                            DiagnosticKind::TypeError,
                            format!("No se puede invocar un valor de tipo '{}'", other),
                            callee.span,
                        ));
                        Type::Any
                    }
                }
            }
            ExprKind::Index { object, index } => {
                let obj_ty = self.check_expr(object);
                let idx_ty = self.check_expr(index);
                match obj_ty {
                    map @ (Type::Map | Type::Enum(_)) => {
                        if !idx_ty.is_compatible_with(&Type::Text) {
                            self.errors.push(Diagnostic::new(
                                DiagnosticKind::TypeError,
                                format!("La clave del mapa debe ser 'text', se obtuvo '{}'", idx_ty),
                                index.span,
                            ));
                        }
                        match map {
                            Type::Enum(set) => Type::Shape(set),
                            _ => Type::Any,
                        }
                    }
                    Type::List(inner) => {
                        if !idx_ty.is_compatible_with(&Type::Int) {
                            self.errors.push(Diagnostic::new(
                                DiagnosticKind::TypeError,
                                format!("El índice debe ser 'int', se obtuvo '{}'", idx_ty),
                                index.span,
                            ));
                        }
                        *inner
                    }
                    Type::Text => {
                        if !idx_ty.is_compatible_with(&Type::Int) {
                            self.errors.push(Diagnostic::new(
                                DiagnosticKind::TypeError,
                                format!("El índice debe ser 'int', se obtuvo '{}'", idx_ty),
                                index.span,
                            ));
                        }
                        Type::Text
                    }
                    Type::Any => Type::Any,
                    other => {
                        self.errors.push(Diagnostic::new(
                            DiagnosticKind::TypeError,
                            format!("No se puede indexar '{}'", other),
                            expr.span,
                        ));
                        Type::Any
                    }
                }
            }
            ExprKind::Grouping(inner) => self.check_expr(inner),
        }
    }

    fn check_binary_op(&mut self, op: BinaryOp, lt: Type, rt: Type, span: Span) -> Type {
        match op {
            BinaryOp::Add => match (&lt, &rt) {
                (Type::Int, Type::Int) => Type::Int,
                (Type::Float, Type::Float)
                | (Type::Int, Type::Float)
                | (Type::Float, Type::Int) => Type::Float,
                (Type::Text, Type::Text) => Type::Text,
                (Type::Any, _) | (_, Type::Any) => Type::Any,
                _ => {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!("No se puede aplicar '+' entre '{}' y '{}'", lt, rt),
                        span,
                    ));
                    Type::Any
                }
            },
            BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => match (&lt, &rt) {
                (Type::Int, Type::Int) => Type::Int,
                (Type::Float, Type::Float)
                | (Type::Int, Type::Float)
                | (Type::Float, Type::Int) => Type::Float,
                (Type::Any, _) | (_, Type::Any) => Type::Any,
                _ => {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!("Operación aritmética inválida entre '{}' y '{}'", lt, rt),
                        span,
                    ));
                    Type::Any
                }
            },
            BinaryOp::Eq | BinaryOp::Neq => Type::Bool,
            BinaryOp::Lt | BinaryOp::Lte | BinaryOp::Gt | BinaryOp::Gte => match (&lt, &rt) {
                (Type::Int | Type::Float | Type::Any, Type::Int | Type::Float | Type::Any)
                | (Type::Text, Type::Text) => Type::Bool,
                _ => {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!("No se pueden comparar '{}' y '{}'", lt, rt),
                        span,
                    ));
                    Type::Bool
                }
            },
            BinaryOp::And | BinaryOp::Or => {
                if !lt.is_compatible_with(&Type::Bool) || !rt.is_compatible_with(&Type::Bool) {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!(
                            "Los operadores lógicos requieren 'bool', se obtuvo '{}' y '{}'",
                            lt, rt
                        ),
                        span,
                    ));
                }
                Type::Bool
            }
            BinaryOp::Range => {
                if !lt.is_compatible_with(&Type::Int) || !rt.is_compatible_with(&Type::Int) {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::TypeError,
                        format!(
                            "El rango '..' requiere 'int', se obtuvo '{}' y '{}'",
                            lt, rt
                        ),
                        span,
                    ));
                }
                Type::List(Box::new(Type::Int))
            }
        }
    }
}

impl Default for TypeChecker {
    fn default() -> Self {
        Self::new()
    }
}
