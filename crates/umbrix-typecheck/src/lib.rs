use std::collections::{HashMap, HashSet};
use umbrix_ast::{
    AssignTarget, BinaryOp, Diagnostic, DiagnosticKind, Expr, ExprKind, MatchPattern, Param, Program,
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
}

pub struct TypeChecker {
    scopes: Vec<HashMap<String, Symbol>>,
    shapes: HashMap<String, HashMap<String, Type>>,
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
                        let p_types: Vec<Type> = m
                            .params
                            .iter()
                            .filter(|p| p.name != "self")
                            .map(|p| p.ty.clone().unwrap_or(Type::Any))
                            .collect();
                        let ret = m.return_type.clone().unwrap_or(Type::Any);
                        field_map.insert(
                            m.name.clone(),
                            Type::Act {
                                params: p_types,
                                ret: Box::new(ret),
                            },
                        );
                    }
                    self.shapes.insert(name.clone(), field_map);
                }
                StmtKind::ActDecl {
                    name,
                    params,
                    return_type,
                    ..
                } => {
                    let param_types: Vec<Type> = params
                        .iter()
                        .map(|p| p.ty.clone().unwrap_or(Type::Any))
                        .collect();
                    let ret = return_type.clone().unwrap_or(Type::Any);
                    self.define(
                        name.clone(),
                        Symbol {
                            ty: Type::Act {
                                params: param_types,
                                ret: Box::new(ret),
                            },
                            mutable: false,
                            variadic: false,
                            used: true,
                            mutated: false,
                            decl_span: stmt.span,
                            is_builtin: false,
                        },
                    );
                }
                _ => {}
            }
        }
    }

    fn register_builtins(&mut self) {
        let builtins: Vec<(&str, Vec<Type>, Type, bool)> = vec![
            ("say", vec![], Type::Void, true),
            ("print", vec![], Type::Void, true),
            ("len", vec![Type::Any], Type::Int, false),
            ("text", vec![Type::Any], Type::Text, false),
            ("int", vec![Type::Any], Type::Int, false),
            ("float", vec![Type::Any], Type::Float, false),
            ("type_of", vec![Type::Any], Type::Text, false),
            (
                "push",
                vec![Type::List(Box::new(Type::Any)), Type::Any],
                Type::Void,
                false,
            ),
            ("pop", vec![Type::List(Box::new(Type::Any))], Type::Any, false),
            ("input", vec![], Type::Text, true),
            (
                "map",
                vec![Type::List(Box::new(Type::Any)), Type::Any],
                Type::List(Box::new(Type::Any)),
                false,
            ),
            (
                "filter",
                vec![Type::List(Box::new(Type::Any)), Type::Any],
                Type::List(Box::new(Type::Any)),
                false,
            ),
            ("sum", vec![Type::List(Box::new(Type::Any))], Type::Any, false),
            ("upper", vec![Type::Text], Type::Text, false),
            ("lower", vec![Type::Text], Type::Text, false),
            ("reverse", vec![Type::Any], Type::Any, false),
            ("trim", vec![Type::Text], Type::Text, false),
            ("split", vec![Type::Text, Type::Text], Type::List(Box::new(Type::Text)), false),
            ("join", vec![Type::List(Box::new(Type::Any)), Type::Text], Type::Text, false),
            ("replace", vec![Type::Text, Type::Text, Type::Text], Type::Text, false),
            ("contains", vec![Type::Any, Type::Any], Type::Bool, false),
            ("starts_with", vec![Type::Text, Type::Text], Type::Bool, false),
            ("ends_with", vec![Type::Text, Type::Text], Type::Bool, false),
        ];

        for (name, params, ret, variadic) in builtins {
            self.define(
                name.to_string(),
                Symbol {
                    ty: Type::Act {
                        params,
                        ret: Box::new(ret),
                    },
                    mutable: false,
                    variadic,
                    used: true,
                    mutated: false,
                    decl_span: Span::default(),
                    is_builtin: true,
                },
            );
        }

        // Standard library namespaces: math, fs, path, json, time, http, web, os, crypto, regex
        for module in ["math", "fs", "path", "json", "time", "http", "web", "os", "crypto", "regex"] {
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
                    let p_types: Vec<Type> = m
                        .params
                        .iter()
                        .filter(|p| p.name != "self")
                        .map(|p| p.ty.clone().unwrap_or(Type::Any))
                        .collect();
                    let ret = m.return_type.clone().unwrap_or(Type::Any);
                    field_map.insert(
                        m.name.clone(),
                        Type::Act {
                            params: p_types,
                            ret: Box::new(ret),
                        },
                    );
                    let prev_ret = self.current_return_type.replace(m.return_type.clone().unwrap_or(Type::Any));
                    self.push_scope();
                    // `self` is always available; writing it as a parameter is optional.
                    let own = Param {
                        name: "self".to_string(),
                        ty: Some(Type::Shape(name.clone())),
                        span: m.span,
                    };
                    for p in std::iter::once(&own).chain(m.params.iter().filter(|p| p.name != "self"))
                    {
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
            }
            StmtKind::Use { .. } => {}
            StmtKind::Spawn { body } => {
                self.push_scope();
                for s in body {
                    self.check_stmt(s);
                }
                self.pop_scope();
            }
            StmtKind::ActDecl {
                name,
                params,
                return_type,
                body,
            } => {
                let param_types: Vec<Type> = params
                    .iter()
                    .map(|p| p.ty.clone().unwrap_or(Type::Any))
                    .collect();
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
                        ty: Type::Act {
                            params: param_types,
                            ret: Box::new(ret.clone()),
                        },
                        mutable: false,
                        variadic: false,
                        used: true,
                        mutated: false,
                        decl_span: stmt.span,
                        is_builtin: false,
                    },
                );

                let prev_ret = self.current_return_type.replace(ret);
                self.push_scope();
                for p in params {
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
                self.check_expr(subject);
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
                iterable,
                body,
            } => {
                let iter_ty = self.check_expr(iterable);
                let elem_ty = match iter_ty {
                    Type::List(inner) => *inner,
                    Type::Text => Type::Text,
                    Type::Any => Type::Any,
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

    fn check_expr(&mut self, expr: &Expr) -> Type {
        match &expr.kind {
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
                        self.errors.push(Diagnostic::new(
                            DiagnosticKind::TypeError,
                            format!("Identificador no definido '{}'", name),
                            expr.span,
                        ));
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
                        },
                    );
                    param_types.push(Type::Any);
                }
                self.lambda_depth += 1;
                let ret = self.check_expr(body);
                self.lambda_depth -= 1;
                self.pop_scope();
                Type::Act {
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
                            self.errors.push(Diagnostic::new(
                                DiagnosticKind::TypeError,
                                format!("El shape '{}' no tiene el campo '{}'", name, fname),
                                fexpr.span,
                            ));
                        }
                    }
                }
                Type::Shape(name.clone())
            }
            ExprKind::FieldAccess { object, field } => {
                let obj_ty = self.check_expr(object);
                match obj_ty {
                    Type::Shape(shape_name) => {
                        if let Some(fields) = self.shapes.get(&shape_name) {
                            if let Some(fty) = fields.get(field) {
                                fty.clone()
                            } else {
                                self.errors.push(Diagnostic::new(
                                    DiagnosticKind::TypeError,
                                    format!(
                                        "El shape '{}' no tiene el campo '{}'",
                                        shape_name, field
                                    ),
                                    expr.span,
                                ));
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
                    Type::Act { params, ret } => {
                        if !variadic {
                            if params.len() != arg_types.len() {
                                self.errors.push(Diagnostic::new(
                                    DiagnosticKind::TypeError,
                                    format!(
                                        "Se esperaban {} argumento(s), pero se recibieron {}",
                                        params.len(),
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
                    Type::Map => {
                        if !idx_ty.is_compatible_with(&Type::Text) {
                            self.errors.push(Diagnostic::new(
                                DiagnosticKind::TypeError,
                                format!("La clave del mapa debe ser 'text', se obtuvo '{}'", idx_ty),
                                index.span,
                            ));
                        }
                        Type::Any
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
