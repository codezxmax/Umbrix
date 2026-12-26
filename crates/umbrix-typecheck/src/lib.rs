//! Finds mistakes before a program runs: names that do not exist, values of the wrong type,
//! missing fields or cases. Everything without a known type is `any`, which fits anywhere.

mod calls;
mod exprs;
mod flow;
mod index;
pub mod infer;
mod patterns;
mod stmts;

use std::collections::{HashMap, HashSet};
use umbrix_ast::natives::{self, NATIVES};
use umbrix_ast::{
    Diagnostic, DiagnosticKind, Expr, ExprKind, FieldDef, Param, Program, Span, Stmt, StmtKind, Type, VariantDef,
};

use flow::{Assigned, Facts};
pub use index::{Declaration, Index, Kind, Members, Reference};

/// What calling an action needs, apart from its types.
#[derive(Debug, Clone, Default)]
struct Signature {
    names: Vec<String>,
    /// Where each parameter is declared.
    places: Vec<Span>,
    has_default: Vec<bool>,
    /// `<T, U>`: found out from the arguments of each call.
    generics: Vec<String>,
    /// Accepts any number of arguments.
    variadic: bool,
}

#[derive(Debug, Clone)]
struct Symbol {
    ty: Type,
    signature: Option<Signature>,
    mutable: bool,
    used: bool,
    mutated: bool,
    at: Span,
    /// Not declared by the program itself.
    foreign: bool,
    /// `math`, `fs`... as provided by the runtime, not a variable with the same name.
    is_native_module: bool,
}

impl Symbol {
    fn variable(ty: Type, mutable: bool, at: Span) -> Self {
        Self {
            ty,
            signature: None,
            mutable,
            used: false,
            mutated: false,
            at,
            foreign: false,
            is_native_module: false,
        }
    }

    /// A name whose lack of use is not worth a warning.
    fn quiet(ty: Type, at: Span) -> Self {
        Self {
            used: true,
            ..Self::variable(ty, false, at)
        }
    }

    fn native(ty: Type) -> Self {
        Self {
            foreign: true,
            ..Self::quiet(ty, Span::default())
        }
    }
}

/// A field or a method.
#[derive(Debug, Clone)]
struct Member {
    ty: Type,
    signature: Option<Signature>,
    /// `Forma { ... }` must give it.
    required: bool,
    at: Span,
}

#[derive(Debug, Clone, Default)]
struct ShapeInfo {
    /// `<T>`. The types of the members name them.
    type_params: Vec<String>,
    /// In the order they were written.
    members: Vec<(String, Member)>,
    contracts: Vec<String>,
    at: Span,
}

impl ShapeInfo {
    fn get(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|(n, _)| n == name).map(|(_, m)| m)
    }

    fn names(&self) -> Vec<&str> {
        self.members.iter().map(|(n, _)| n.as_str()).collect()
    }
}

#[derive(Debug, Clone, Default)]
struct ContractInfo {
    methods: Vec<(String, Member)>,
    /// Methods with a body, which shapes may leave out.
    provided: HashSet<String>,
    at: Span,
}

#[derive(Debug, Clone)]
struct VariantInfo {
    name: String,
    fields: Vec<(String, Type)>,
    signature: Signature,
    at: Span,
}

#[derive(Clone)]
pub struct TypeChecker {
    scopes: Vec<HashMap<String, Symbol>>,
    shapes: HashMap<String, ShapeInfo>,
    contracts: HashMap<String, ContractInfo>,
    enums: HashMap<String, Vec<VariantInfo>>,
    /// `<T>` of the options that have them.
    enum_params: HashMap<String, Vec<String>>,
    /// Type parameters of the action or shape being checked.
    generics: Vec<String>,
    errors: Vec<Diagnostic>,
    loop_depth: usize,
    /// What the running action must give; nothing outside of one.
    returns: Option<Type>,
    /// Types given so far by the running action.
    given: Vec<Type>,
    strict: bool,
    /// Top-level variables of the program. The body of an act may use one that is
    /// defined further down, because it only runs when the act is called.
    global_names: HashMap<String, Span>,
    /// The same for the blocks around the current code, with the depth of each one.
    later_names: Vec<(usize, HashMap<String, Span>)>,
    /// How many acts and lambdas there are around the current code.
    act_depth: usize,
    /// What has a value at this point, and what had one until some call.
    facts: Facts,
    forgotten: Facts,
    /// Where something of the second group was used.
    doubtful: Vec<Span>,
    assigned: Assigned,
    /// Variables assigned by each loop around this code.
    loop_changes: Vec<HashSet<String>>,
    /// The `segun` that have a case for every value.
    complete: HashSet<(u32, usize, usize)>,
    /// Local names around a shape, which its code cannot use.
    out_of_reach: HashSet<String>,
    index: Option<Index>,
    /// The type of each expression, for who translates the program to another language.
    types: Option<ExprTypes>,
}

/// By the file, and the first and the last letter of the expression.
pub type ExprTypes = HashMap<(u32, usize, usize), Type>;

fn did_you_mean<'a>(name: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<String> {
    // Neither the names that only the compiler writes nor the ones of other files.
    let visible = candidates
        .into_iter()
        .filter(|c| !c.starts_with("__") && !c.contains('\u{e000}'));
    natives::suggest(name, visible).map(|s| format!("¿Quisiste decir '{}'?", s))
}

fn quoted_list(names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("'{}'", n))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `Caja<int>`, or just `Caja` when nothing is known of its types.
fn named_type(name: String, args: Vec<Type>) -> Type {
    if args.iter().all(|a| *a == Type::Any) {
        Type::Shape(name)
    } else {
        Type::Generic { name, args }
    }
}

/// Type of a value that may come from any of two branches.
fn join_types(a: Type, b: Type) -> Type {
    match (a, b) {
        (a, b) if a == b => a,
        (Type::Void, Type::Any) | (Type::Any, Type::Void) => Type::Any,
        (Type::Void, t @ Type::Optional(_)) | (t @ Type::Optional(_), Type::Void) => t,
        (Type::Void, t) | (t, Type::Void) => Type::Optional(Box::new(t)),
        (Type::Optional(a), b) | (b, Type::Optional(a)) => match join_types(*a, b) {
            Type::Any => Type::Any,
            t @ Type::Optional(_) => t,
            t => Type::Optional(Box::new(t)),
        },
        (Type::List(a), Type::List(b)) => Type::List(Box::new(join_types(*a, *b))),
        (Type::Map(a), Type::Map(b)) => Type::Map(Box::new(join_types(*a, *b))),
        (Type::Generic { name, args }, Type::Generic { name: other, args: others })
            if name == other =>
        {
            let args = args.into_iter().zip(others).map(|(a, b)| join_types(a, b));
            named_type(name, args.collect())
        }
        (Type::Generic { name, .. }, Type::Shape(other))
        | (Type::Shape(other), Type::Generic { name, .. })
            if name == other =>
        {
            Type::Shape(name)
        }
        (Type::Int, Type::Float) | (Type::Float, Type::Int) => Type::Float,
        _ => Type::Any,
    }
}

impl TypeChecker {
    pub fn new() -> Self {
        let mut tc = Self {
            scopes: vec![HashMap::new()],
            shapes: HashMap::new(),
            contracts: HashMap::new(),
            enums: HashMap::new(),
            enum_params: HashMap::new(),
            generics: Vec::new(),
            errors: Vec::new(),
            loop_depth: 0,
            returns: None,
            given: Vec::new(),
            strict: false,
            global_names: HashMap::new(),
            later_names: Vec::new(),
            act_depth: 0,
            facts: Facts::new(),
            forgotten: Facts::new(),
            doubtful: Vec::new(),
            assigned: Assigned::default(),
            loop_changes: Vec::new(),
            complete: HashSet::new(),
            out_of_reach: HashSet::new(),
            index: None,
            types: None,
        };
        tc.register_natives();
        tc
    }

    pub fn new_strict() -> Self {
        let mut tc = Self::new();
        tc.strict = true;
        tc
    }

    pub fn check_program(program: &Program) -> Result<(), Vec<Diagnostic>> {
        Self::new().check(program)
    }

    pub fn check_program_strict(program: &Program) -> Result<(), Vec<Diagnostic>> {
        Self::new_strict().check(program)
    }

    /// Checks a program together with the modules it imports. Modules are always checked
    /// in normal mode; `strict` applies to the program itself. Each module comes with a
    /// flag telling whether its own errors must be reported.
    pub fn check_project(
        main: &Program,
        modules: &[(&Program, bool)],
        strict: bool,
    ) -> Result<(), Vec<Diagnostic>> {
        Self::project(main, modules, strict, false).0
    }

    /// Like `check_project`, and also returns what the editor needs to know about `main` and
    /// the modules whose errors are reported.
    pub fn inspect_project(
        main: &Program,
        modules: &[(&Program, bool)],
        strict: bool,
    ) -> (Result<(), Vec<Diagnostic>>, Index) {
        Self::project(main, modules, strict, true)
    }

    /// Collecting what the editor needs takes longer than the checks, so only it asks for it.
    fn project(
        main: &Program,
        modules: &[(&Program, bool)],
        strict: bool,
        for_editor: bool,
    ) -> (Result<(), Vec<Diagnostic>>, Index) {
        // Imported code shares one global scope and may use names from any other file, so
        // modules are checked knowing all of them, whatever the order.
        let mut shared = Self::new();
        for program in modules.iter().map(|(p, _)| *p).chain([main]) {
            shared.declare_names(program);
        }
        let mut errors = Vec::new();
        let mut index = Index::default();
        // The ones after the last whose errors matter would be checked for nothing.
        let needed = modules.iter().rposition(|(_, report)| *report).map_or(0, |i| i + 1);
        for (module, report) in &modules[..needed] {
            shared.index = (for_editor && *report).then(Index::default);
            let result = shared.check(module);
            shared.forget_aliases(module);
            if let Some(found) = shared.index.take() {
                index.add(found);
            }
            if let Err(errs) = result {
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
        tc.index = for_editor.then(Index::default);
        if let Err(errs) = tc.check(main) {
            errors.extend(errs);
        }
        if for_editor {
            tc.note_globals();
        }
        let mut found = tc.index.take().unwrap_or_default();
        found.add(index);
        let index = found;
        let result = if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        };
        (result, index)
    }

    /// Makes the names of a module available without reporting problems inside it.
    pub fn import(&mut self, module: &Program) {
        let strict = std::mem::replace(&mut self.strict, false);
        let index = self.index.take();
        let _ = self.check(module);
        self.strict = strict;
        self.index = index;
        self.forget_aliases(module);
        for sym in self.scopes[0].values_mut() {
            sym.foreign = true;
        }
    }

    /// The names after `como` belong to the file that writes them.
    fn forget_aliases(&mut self, module: &Program) {
        for stmt in &module.stmts {
            if let StmtKind::Use { alias: Some(alias), .. } = &stmt.kind {
                self.scopes[0].remove(alias);
            }
        }
    }

    fn declare_names(&mut self, program: &Program) {
        self.hoist(program);
        for stmt in &program.stmts {
            for (name, mutable) in declared_variables(stmt) {
                let mut sym = Symbol::native(Type::Any);
                sym.mutable = mutable;
                sym.at = stmt.span;
                self.define(name, sym);
            }
        }
    }

    pub fn check(&mut self, program: &Program) -> Result<(), Vec<Diagnostic>> {
        self.errors.clear();
        self.hoist(program);
        for stmt in &program.stmts {
            self.stmt(stmt);
        }
        if self.strict {
            if let Some(root) = self.scopes.first().cloned() {
                self.audit_scope(&root);
            }
        }
        let mut errors = std::mem::take(&mut self.errors);
        errors.sort_by_key(|e| (e.span.file, e.span.start));
        errors.dedup();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// What an expression is, with the names declared so far: the parameters of an action,
    /// or its type.
    pub fn describe_expr(&mut self, expr: &Expr) -> Result<String, Vec<Diagnostic>> {
        self.errors.clear();
        let ty = self.expr(expr);
        if !self.errors.is_empty() {
            return Err(std::mem::take(&mut self.errors));
        }
        Ok(match &expr.kind {
            ExprKind::Ident(name) => match self.lookup(name) {
                Some(sym) => self.describe_symbol(name, sym),
                None => ty.to_string(),
            },
            _ => ty.to_string(),
        })
    }

    /// Whether a name was declared by a program and not by the runtime.
    pub fn is_own(&self, name: &str) -> bool {
        self.lookup(name).is_some_and(|s| s.at.line > 0)
    }

    // ---------- Declarations ----------

    /// Registers what the program declares before looking inside it, so the order in
    /// which actions and shapes are written does not matter.
    fn hoist(&mut self, program: &Program) {
        self.assigned.add(&program.stmts);
        for stmt in &program.stmts {
            self.global_names
                .extend(declared_variables(stmt).map(|(n, _)| (n.to_string(), stmt.span)));
            // Names first: fields and parameters may use any of these types.
            match &stmt.kind {
                StmtKind::ShapeDecl { name, .. } => {
                    self.shapes.entry(name.clone()).or_default();
                }
                StmtKind::ContractDecl { name, .. } => {
                    self.contracts.entry(name.clone()).or_default();
                }
                StmtKind::EnumDecl { name, .. } => {
                    self.enums.entry(name.clone()).or_default();
                }
                _ => {}
            }
        }
        // Contracts before the shapes that take methods from them.
        for contracts in [true, false] {
            for stmt in &program.stmts {
                if matches!(stmt.kind, StmtKind::ContractDecl { .. }) == contracts {
                    self.declare(stmt);
                }
            }
        }
    }

    fn declare(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::ShapeDecl {
                name,
                type_params,
                contracts,
                fields,
                methods,
            } => {
                let mut info = ShapeInfo {
                    type_params: type_params.clone(),
                    members: self.members_of(fields, type_params),
                    contracts: contracts.clone(),
                    at: stmt.span,
                };
                for m in methods {
                    let (ty, signature) =
                        self.act_type(&m.params, &m.return_type, &m.type_params, type_params);
                    info.members.push((
                        m.name.clone(),
                        Member {
                            ty,
                            signature: Some(signature),
                            required: false,
                            at: m.span,
                        },
                    ));
                }
                for c in contracts {
                    for (name, member) in self
                        .contracts
                        .get(c)
                        .map(|c| c.methods.clone())
                        .unwrap_or_default()
                    {
                        if info.get(&name).is_none() {
                            info.members.push((name, member));
                        }
                    }
                }
                self.shapes.insert(name.clone(), info);
            }
            StmtKind::ContractDecl { name, methods } => {
                let mut info = ContractInfo {
                    at: stmt.span,
                    ..ContractInfo::default()
                };
                for m in methods {
                    let (ty, signature) =
                        self.act_type(&m.params, &m.return_type, &m.type_params, &[]);
                    if m.body.is_some() {
                        info.provided.insert(m.name.clone());
                    }
                    info.methods.push((
                        m.name.clone(),
                        Member {
                            ty,
                            signature: Some(signature),
                            required: false,
                            at: m.span,
                        },
                    ));
                }
                self.contracts.insert(name.clone(), info);
            }
            StmtKind::EnumDecl {
                name,
                type_params,
                variants,
            } => {
                let variants = variants.iter().map(|v| self.variant(v, type_params)).collect();
                self.enums.insert(name.clone(), variants);
                self.enum_params.insert(name.clone(), type_params.clone());
                self.define(
                    name,
                    Symbol::quiet(Type::Enum(name.clone()), stmt.span),
                );
            }
            StmtKind::ActDecl {
                name,
                type_params,
                params,
                return_type,
                ..
            } => {
                let (ty, signature) = self.act_type(params, return_type, type_params, &[]);
                let mut sym = Symbol::quiet(ty, stmt.span);
                sym.signature = Some(signature);
                self.define(name, sym);
            }
            _ => {}
        }
    }

    fn members_of(&self, fields: &[FieldDef], open: &[String]) -> Vec<(String, Member)> {
        fields
            .iter()
            .map(|f| {
                let member = Member {
                    ty: f.ty.as_ref().map_or(Type::Any, |ty| self.known_type(ty, open)),
                    signature: None,
                    required: f.default.is_none(),
                    at: f.span,
                };
                (f.name.clone(), member)
            })
            .collect()
    }

    fn variant(&self, v: &VariantDef, open: &[String]) -> VariantInfo {
        let fields = self.members_of(&v.fields, open);
        VariantInfo {
            name: v.name.clone(),
            signature: Signature {
                names: fields.iter().map(|(n, _)| n.clone()).collect(),
                places: fields.iter().map(|(_, m)| m.at).collect(),
                has_default: fields.iter().map(|(_, m)| !m.required).collect(),
                generics: open.to_vec(),
                ..Signature::default()
            },
            fields: fields.into_iter().map(|(n, m)| (n, m.ty)).collect(),
            at: v.span,
        }
    }

    /// Type of an action as its callers see it; `generics` are left for them to fill in, and
    /// the ones of the shape it belongs to, for whoever takes it from there.
    fn act_type(
        &self,
        params: &[Param],
        return_type: &Option<Type>,
        generics: &[String],
        of_shape: &[String],
    ) -> (Type, Signature) {
        let names: Vec<String> = generics.iter().chain(of_shape).cloned().collect();
        let params: Vec<&Param> = params.iter().filter(|p| p.name != "self").collect();
        let signature = Signature {
            names: params.iter().map(|p| p.name.clone()).collect(),
            places: params.iter().map(|p| p.span).collect(),
            has_default: params.iter().map(|p| p.default.is_some()).collect(),
            generics: generics.to_vec(),
            variadic: false,
        };
        let open = |ty: &Option<Type>| match ty {
            Some(ty) => self.known_type(ty, &names),
            None => Type::Any,
        };
        let ty = Type::Act {
            required: params.iter().filter(|p| p.default.is_none()).count(),
            params: params.iter().map(|p| open(&p.ty)).collect(),
            ret: Box::new(open(return_type)),
        };
        (ty, signature)
    }

    /// Translates a written type: type parameters of the code being checked are `any`,
    /// while the ones in `open` keep their name.
    fn known_type(&self, ty: &Type, open: &[String]) -> Type {
        match ty {
            Type::Shape(name) if open.contains(name) => ty.clone(),
            Type::Shape(name) if self.generics.contains(name) => Type::Any,
            Type::List(inner) => Type::List(Box::new(self.known_type(inner, open))),
            Type::Optional(inner) => match self.known_type(inner, open) {
                Type::Any => Type::Any,
                inner => Type::Optional(Box::new(inner)),
            },
            Type::Map(inner) => Type::Map(Box::new(self.known_type(inner, open))),
            Type::Generic { name, args } => {
                let args = args.iter().map(|a| self.known_type(a, open)).collect();
                named_type(name.clone(), args)
            }
            Type::Act {
                params,
                required,
                ret,
            } => Type::Act {
                params: params.iter().map(|p| self.known_type(p, open)).collect(),
                required: *required,
                ret: Box::new(self.known_type(ret, open)),
            },
            other => other.clone(),
        }
    }

    fn annotation(&mut self, ty: &Option<Type>) -> Type {
        match ty {
            Some(ty) => self.known_type(ty, &[]),
            None => Type::Any,
        }
    }

    /// The `<T, U>` that a shape or some options declare.
    fn params_of(&self, name: &str) -> &[String] {
        match self.shapes.get(name) {
            Some(info) => &info.type_params,
            None => self.enum_params.get(name).map_or(&[], Vec::as_slice),
        }
    }

    /// A type written inside `Caja<T>`, as seen from outside of a `Caja<int>`.
    fn seen_from(&self, owner: &str, args: &[Type], ty: &Type) -> Type {
        let params = self.params_of(owner);
        if params.is_empty() {
            return ty.clone();
        }
        let found = params.iter().cloned().zip(args.iter().cloned()).collect();
        calls::fill(ty, &found, params)
    }

    /// Reports the names of a written type that do not exist.
    fn check_type_names(&mut self, ty: &Option<Type>, span: Span) {
        let mut pending: Vec<&Type> = ty.iter().collect();
        while let Some(ty) = pending.pop() {
            match ty {
                Type::List(t) | Type::Map(t) | Type::Optional(t) => pending.push(t),
                Type::Act { params, ret, .. } => {
                    pending.extend(params);
                    pending.push(ret);
                }
                Type::Shape(_) | Type::Generic { .. } => {
                    let Some((name, args)) = ty.named() else {
                        continue;
                    };
                    pending.extend(args);
                    let known = self.shapes.contains_key(name)
                        || self.contracts.contains_key(name)
                        || self.enums.contains_key(name)
                        || self.generics.iter().any(|g| g == name);
                    if known {
                        let asked = self.params_of(name).len();
                        if !args.is_empty() && args.len() != asked {
                            self.error(
                                match asked {
                                    0 => format!("'{}' no lleva tipos entre '<' y '>'", name),
                                    n => format!("'{}' lleva {} tipo(s) entre '<' y '>', no {}", name, n, args.len()),
                                },
                                span,
                                None,
                            );
                        }
                        continue;
                    }
                    let hint = usual_type(name).or_else(|| {
                        let names = self
                            .shapes
                            .keys()
                            .chain(self.contracts.keys())
                            .chain(self.enums.keys())
                            .map(String::as_str)
                            .chain(["int", "float", "text", "bytes", "bool", "map", "tensor", "any"]);
                        did_you_mean(name, names)
                    });
                    self.error(format!("El tipo '{}' no existe", name), span, hint);
                }
                _ => {}
            }
        }
    }

    fn register_natives(&mut self) {
        for native in NATIVES.iter().filter(|n| n.module.is_empty()) {
            for name in std::iter::once(&native.name).chain(native.aliases) {
                let mut sym = Symbol::native(native.ty());
                sym.signature = Some(Signature {
                    variadic: native.is_variadic(),
                    ..Signature::default()
                });
                self.define(name, sym);
            }
        }
        for module in natives::module_names() {
            let mut sym = Symbol::native(Type::any_map());
            sym.is_native_module = true;
            self.define(module, sym);
        }
    }

    // ---------- Scopes ----------

    fn scoped<T>(&mut self, inside: impl FnOnce(&mut Self) -> T) -> T {
        self.scopes.push(HashMap::new());
        let out = inside(self);
        let scope = self.scopes.pop().unwrap_or_default();
        let depth = self.scopes.len();
        self.facts.retain(|p| p.is_within(depth));
        if self.strict {
            self.audit_scope(&scope);
        }
        out
    }

    fn define(&mut self, name: &str, sym: Symbol) {
        if let Some(scope) = self.scopes.last_mut() {
            if scope.insert(name.to_string(), sym).is_some() {
                self.forget_variable(self.scopes.len() - 1, name);
            }
        }
    }

    fn lookup(&self, name: &str) -> Option<&Symbol> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn lookup_mut(&mut self, name: &str) -> Option<&mut Symbol> {
        self.scopes.iter_mut().rev().find_map(|s| s.get_mut(name))
    }

    /// Every name visible at this point, for suggestions.
    fn visible_names(&self) -> Vec<&str> {
        self.scopes
            .iter()
            .flat_map(|s| s.keys())
            .map(String::as_str)
            .collect()
    }

    /// Where a name is declared, when it is below this code but will exist when it runs.
    fn declared_later(&self, name: &str) -> Option<Span> {
        let around = self.later_names.iter().rev();
        let mut inside = around.filter(|(depth, _)| self.act_depth > *depth);
        inside
            .find_map(|(_, names)| names.get(name))
            .or_else(|| self.global_names.get(name).filter(|_| self.act_depth > 0))
            .copied()
    }

    fn audit_scope(&mut self, scope: &HashMap<String, Symbol>) {
        for (name, sym) in scope {
            if sym.foreign || name.starts_with('_') {
                continue;
            }
            if !sym.used {
                self.error(
                    format!("[strict] Variable no utilizada '{}'", name),
                    sym.at,
                    Some(format!(
                        "Elimínala o renómbrala a '_{}' si es intencional",
                        name
                    )),
                );
            } else if sym.mutable && !sym.mutated {
                self.error(
                    format!(
                        "[strict] La variable '{}' fue declarada mutable ('dato') pero nunca se modifica",
                        name
                    ),
                    sym.at,
                    Some(format!(
                        "Cambia a inmutable con 'fijo {} = ...'",
                        name
                    )),
                );
            }
        }
    }

    // ---------- Errors and types ----------

    fn error(&mut self, message: String, span: Span, hint: Option<String>) {
        let mut d = Diagnostic::new(DiagnosticKind::TypeError, message, span);
        d.hint = hint;
        self.errors.push(d);
    }

    /// Whether a value of type `actual` can be used where `expected` is asked for.
    fn fits(&self, actual: &Type, expected: &Type) -> bool {
        match (actual, expected) {
            (Type::Any, _) | (_, Type::Any) => true,
            (Type::Optional(a), Type::Optional(b)) => self.fits(a, b),
            (Type::Void, Type::Optional(_)) => true,
            (a, Type::Optional(b)) => self.fits(a, b),
            (Type::List(a), Type::List(b)) => self.fits(a, b),
            (Type::Map(a), Type::Map(b)) => self.fits(a, b),
            (Type::Generic { name, args }, Type::Generic { name: other, args: others }) => {
                name == other && args.iter().zip(others).all(|(a, b)| self.fits(a, b))
            }
            (Type::Shape(name), Type::Generic { name: other, .. }) => name == other,
            (Type::Generic { name, .. }, Type::Shape(_)) => {
                self.fits(&Type::Shape(name.clone()), expected)
            }
            // `any` may hide a number of either kind.
            (Type::Number, Type::Int | Type::Float) => true,
            (Type::Shape(a), Type::Shape(b)) => {
                a == b
                    || self
                        .shapes
                        .get(a)
                        .is_some_and(|s| s.contracts.contains(b))
            }
            (
                Type::Act {
                    params: pa,
                    required,
                    ret: ra,
                },
                Type::Act {
                    params: pb,
                    ret: rb,
                    ..
                },
            ) => {
                (*required..=pa.len()).contains(&pb.len())
                    && pa.iter().zip(pb).all(|(a, b)| self.fits(b, a))
                    && self.fits(ra, rb)
            }
            (a, b) => a.is_compatible_with(b),
        }
    }

    /// What to do with a value of another type, when there is something simple to do.
    fn mismatch_hint(&self, actual: &Type, expected: &Type, span: Span) -> Option<String> {
        let element = |ty: &Type| match ty {
            Type::List(t) | Type::Map(t) => (**t).clone(),
            t => t.clone(),
        };
        match (actual, expected) {
            (Type::Optional(inner), _) if self.fits(inner, expected) => Some(self.missing_hint(
                span,
                "El valor puede ser 'nulo': compáralo antes, o dale un respaldo con '??'",
            )),
            _ => match (element(actual), element(expected)) {
                (Type::Int, Type::Float) => Some(
                    "Escribe los números con decimales, como 1.0, o conviértelos con float(x)".into(),
                ),
                (Type::Float, Type::Int) => Some(
                    "Quita los decimales con int(x) o math.round(x), o usa el tipo 'float'".into(),
                ),
                _ => None,
            },
        }
    }
}

/// Variables that a statement declares, and whether they can change.
fn declared_variables(stmt: &Stmt) -> impl Iterator<Item = (&str, bool)> {
    let (names, rest, mutable) = match &stmt.kind {
        StmtKind::Binding { name, mutable, .. } => (std::slice::from_ref(name), None, *mutable),
        StmtKind::DestructureMap {
            names,
            rest,
            mutable,
            ..
        }
        | StmtKind::DestructureList {
            names,
            rest,
            mutable,
            ..
        } => (names.as_slice(), rest.as_ref(), *mutable),
        _ => (&[][..], None, false),
    };
    names
        .iter()
        .chain(rest)
        .map(move |n| (n.as_str(), mutable))
}

/// The type that people coming from other languages have in mind.
fn usual_type(name: &str) -> Option<String> {
    let ours = match name.to_lowercase().as_str() {
        "string" | "str" | "char" | "cadena" => "text",
        "integer" | "i32" | "i64" | "u32" | "u64" | "long" => "int",
        "double" | "number" | "f64" | "f32" | "numero" | "número" => "float",
        "boolean" => "bool",
        "list" | "lista" | "array" | "vec" => "[text]",
        "dict" | "object" | "objeto" | "hashmap" => "map",
        "null" | "none" | "unit" => "void",
        _ => return None,
    };
    Some(format!("En Umbrix ese tipo se escribe '{}'", ours))
}

impl Default for TypeChecker {
    fn default() -> Self {
        Self::new()
    }
}
