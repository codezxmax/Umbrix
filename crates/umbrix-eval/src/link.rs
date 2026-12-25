//! Gives each file its own names. Every engine runs a program and its modules as a single
//! unit, so when two files declare the same name one of them is renamed here, and each use
//! is pointed at the right one. Without this, a program that declares `unicos` would break
//! the library action that calls its own `unicos`.

use std::collections::{BTreeMap, HashMap, HashSet};
use umbrix_ast::natives::{self, suggest, NATIVES};
use umbrix_ast::visit::walk_stmts;
use umbrix_ast::{
    AssignTarget, Diagnostic, DiagnosticKind, Expr, ExprKind, FieldDef, MatchPattern, Param,
    Program, Span, Stmt, StmtKind, TemplatePart, Type,
};

/// Separates a name from the number of its file. A character of the private area, which no
/// keyboard writes: it must not appear in names nor in texts, because messages lose it.
const MARK: char = '\u{e000}';

/// Removes the numbers added here, for messages and for what the program shows.
pub fn plain_name(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == MARK && chars.peek().is_some_and(char::is_ascii_digit) {
            while chars.next_if(char::is_ascii_digit).is_some() {}
        } else {
            out.push(c);
        }
    }
    out
}

/// A file of the program, with the imports it writes.
pub struct File<'p> {
    pub id: u32,
    pub program: &'p mut Program,
    /// (path as written, name after `como`, file it leads to)
    pub imports: Vec<(String, Option<String>, u32)>,
}

/// Top-level names of a file, each with the name it has in the whole program.
pub type Exports = BTreeMap<String, String>;

/// What a name means in a file.
#[derive(Debug, Clone)]
pub enum Meaning {
    /// A top-level name, by its final spelling.
    Global(String),
    /// Two imported modules declare it, in these files.
    Ambiguous(String, String),
    /// `usar "x" como nombre`
    Module(u32),
}

/// The names that can be used in each file, by its number.
#[derive(Default)]
pub struct Names {
    pub visible: HashMap<u32, HashMap<String, Meaning>>,
    pub exports: HashMap<u32, Exports>,
}

/// Renames in place. Returns the mistakes found in the use of imported names.
pub fn link(files: Vec<File>) -> (Names, Vec<Diagnostic>) {
    let own: HashMap<u32, Vec<String>> = files
        .iter()
        .map(|f| (f.id, declared(&f.program.stmts)))
        .collect();
    // The library of `usar python "numpy" como np` is only for the file that writes it, like
    // the alias of a module.
    let foreign: HashMap<u32, HashSet<String>> = files
        .iter()
        .map(|f| (f.id, foreign_libraries(&f.program.stmts)))
        .collect();
    let mut times: HashMap<&str, usize> = HashMap::new();
    for name in own.values().flatten() {
        *times.entry(name).or_default() += 1;
    }
    let native: HashSet<&str> = NATIVES
        .iter()
        .filter(|n| n.module.is_empty())
        .flat_map(|n| std::iter::once(n.name).chain(n.aliases.iter().copied()))
        .chain(natives::module_names())
        .collect();
    let renamed: HashSet<u32> = files
        .iter()
        .flat_map(|f| &f.imports)
        .filter(|(_, alias, _)| alias.is_some())
        .map(|(_, _, id)| *id)
        .collect();
    let mut exports: HashMap<u32, Exports> = own
        .iter()
        .map(|(id, names)| {
            let names = names.iter().map(|n| {
                // The entry file keeps its names whenever possible: they are the ones that
                // people see while debugging.
                let clash = times[n.as_str()] > 1 || native.contains(n.as_str());
                let hidden = is_private(n) || foreign[id].contains(n);
                let change = clash || (*id != 0 && (hidden || renamed.contains(id)));
                let last = if change {
                    format!("{}{}{}", n, MARK, id)
                } else {
                    n.clone()
                };
                (n.clone(), last)
            });
            (*id, names.collect())
        })
        .collect();
    let mut hidden: HashMap<u32, Exports> = HashMap::new();
    for (id, names) in &mut exports {
        let (kept, others) = std::mem::take(names)
            .into_iter()
            .partition(|(n, _)| foreign[id].contains(n));
        hidden.insert(*id, kept);
        *names = others;
    }
    let labels: HashMap<u32, String> = files
        .iter()
        .flat_map(|f| &f.imports)
        .map(|(path, _, id)| (*id, path.clone()))
        .collect();
    let open: HashMap<u32, Vec<u32>> = files
        .iter()
        .map(|f| {
            let plain = f.imports.iter().filter(|(_, alias, _)| alias.is_none());
            (f.id, plain.map(|(_, _, id)| *id).collect())
        })
        .collect();

    let mut errors = Vec::new();
    let mut visible = HashMap::new();
    let mut local_types = 0;
    for file in files {
        let mut names: HashMap<String, Meaning> = HashMap::new();
        // What the imported modules import is visible too.
        let mut reached = vec![file.id];
        let mut next = 0;
        while next < reached.len() {
            for id in &open[&reached[next]] {
                if !reached.contains(id) {
                    reached.push(*id);
                }
            }
            next += 1;
        }
        for id in reached.iter().skip(1) {
            for (name, last) in exports[id].iter().filter(|(n, _)| !is_private(n)) {
                let meaning = match names.get(name) {
                    Some(Meaning::Global(other)) if other != last => Meaning::Ambiguous(
                        labels.get(&owner(other)).cloned().unwrap_or_default(),
                        labels.get(id).cloned().unwrap_or_default(),
                    ),
                    Some(Meaning::Ambiguous(a, b)) => Meaning::Ambiguous(a.clone(), b.clone()),
                    _ => Meaning::Global(last.clone()),
                };
                names.insert(name.clone(), meaning);
            }
        }
        for (_, alias, id) in &file.imports {
            if let Some(alias) = alias {
                names.insert(alias.clone(), Meaning::Module(*id));
            }
        }
        for (name, last) in exports[&file.id].iter().chain(&hidden[&file.id]) {
            if let Some(Meaning::Module(_)) = names.get(name) {
                let taken = file.program.stmts.iter().find(|s| {
                    declared(std::slice::from_ref(*s)).contains(name)
                });
                let message = format!("'{}' ya es el nombre de un módulo importado", name);
                errors.push(
                    Diagnostic::new(
                        DiagnosticKind::TypeError,
                        message,
                        taken.map_or(Span::default(), |s| s.span),
                    )
                    .with_hint(format!(
                        "Cambia uno de los dos: usar \"...\" como otro, o fijo mi_{} = ...",
                        name
                    )),
                );
            }
            names.insert(name.clone(), Meaning::Global(last.clone()));
        }
        let changes = names
            .iter()
            .any(|(n, m)| !matches!(m, Meaning::Global(last) if last == n));
        if changes || has_local_types(&file.program.stmts) {
            let mut linker = Linker {
                names: &names,
                exports: &exports,
                scopes: Vec::new(),
                errors: &mut errors,
                generics: Vec::new(),
                local_types: &mut local_types,
            };
            linker.stmts(&mut file.program.stmts, true);
        }
        visible.insert(file.id, names);
    }
    (Names { visible, exports }, errors)
}

/// Points the names of an expression at the right ones, as if it were written in `file`
/// inside a block with the variables `locals`.
pub fn link_expr(names: &Names, file: u32, locals: &[String], expr: &mut Expr) -> Vec<Diagnostic> {
    let mut errors = Vec::new();
    if let Some(visible) = names.visible.get(&file) {
        let scope = Scope {
            seen: locals.iter().cloned().collect(),
            ..Scope::default()
        };
        let mut linker = Linker {
            names: visible,
            exports: &names.exports,
            scopes: vec![scope],
            errors: &mut errors,
            generics: Vec::new(),
            local_types: &mut 0,
        };
        linker.expr(expr);
    }
    errors
}

/// Number of the first type declared inside a block, far from the ones of files.
const LOCAL_TYPES: u32 = 1_000_000;

/// Whether some block declares a type of its own.
fn has_local_types(stmts: &[Stmt]) -> bool {
    let types = |stmts: &[Stmt]| {
        let mut n = 0;
        walk_stmts(stmts, &mut |s| n += usize::from(type_name(s).is_some()), &mut |_| {});
        n
    };
    types(stmts) > stmts.iter().filter(|s| type_name(s).is_some()).count()
}

fn type_name(stmt: &Stmt) -> Option<&String> {
    match &stmt.kind {
        StmtKind::EnumDecl { name, .. }
        | StmtKind::ShapeDecl { name, .. }
        | StmtKind::ContractDecl { name, .. } => Some(name),
        _ => None,
    }
}

/// The file number written in a renamed name.
fn owner(name: &str) -> u32 {
    name.rsplit_once(MARK)
        .and_then(|(_, id)| id.parse().ok())
        .unwrap_or_default()
}

pub fn is_private(name: &str) -> bool {
    name.starts_with('_')
}

/// The names given to libraries of other languages. See `foreign` in umbrix-parser.
fn foreign_libraries(stmts: &[Stmt]) -> HashSet<String> {
    stmts
        .iter()
        .filter_map(|s| match &s.kind {
            StmtKind::Binding { name, value, .. } => match &value.kind {
                ExprKind::Call { callee, .. } => {
                    matches!(&callee.kind, ExprKind::Ident(f) if f == "__externo").then(|| name.clone())
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Names that these statements declare.
pub fn declared(stmts: &[Stmt]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in stmts {
        match &s.kind {
            StmtKind::Binding { name, .. }
            | StmtKind::ActDecl { name, .. }
            | StmtKind::EnumDecl { name, .. }
            | StmtKind::ShapeDecl { name, .. }
            | StmtKind::ContractDecl { name, .. } => out.push(name.clone()),
            StmtKind::DestructureMap { names, rest, .. }
            | StmtKind::DestructureList { names, rest, .. } => {
                out.extend(names.iter().chain(rest).cloned())
            }
            _ => {}
        }
    }
    out.sort();
    out.dedup();
    out
}

#[derive(Default)]
struct Scope {
    /// Local names already declared.
    seen: HashSet<String>,
    /// The ones declared further down, which only inner actions can use from here.
    later: HashSet<String>,
    /// Types declared in the block, with a name that no other block has.
    types: HashMap<String, String>,
    /// Belongs to an action around the current one.
    outer: bool,
}

struct Linker<'l> {
    names: &'l HashMap<String, Meaning>,
    exports: &'l HashMap<u32, Exports>,
    scopes: Vec<Scope>,
    errors: &'l mut Vec<Diagnostic>,
    generics: Vec<String>,
    /// How many types were found inside blocks.
    local_types: &'l mut u32,
}

impl Linker<'_> {
    fn is_local(&self, name: &str) -> bool {
        self.scopes
            .iter()
            .any(|s| s.seen.contains(name) || (s.outer && s.later.contains(name)))
    }

    /// The final name of a type declared in a block around this code.
    fn local_type(&self, name: &str) -> Option<&String> {
        let mut around = self.scopes.iter().rev();
        around
            .find(|s| s.seen.contains(name) || (s.outer && s.later.contains(name)))
            .and_then(|s| s.types.get(name))
    }

    fn local(&mut self, name: &str) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.seen.insert(name.to_string());
        }
    }

    fn scoped(&mut self, inside: impl FnOnce(&mut Self)) {
        self.scopes.push(Scope::default());
        inside(self);
        self.scopes.pop();
    }

    /// Code of an inner action, which runs when the blocks around it have advanced.
    fn action(&mut self, body: &mut [Stmt], first: impl FnOnce(&mut Self)) {
        let before: Vec<bool> = self.scopes.iter().map(|s| s.outer).collect();
        self.scopes.iter_mut().for_each(|s| s.outer = true);
        self.scoped(|l| {
            first(l);
            l.block(body);
        });
        for (scope, outer) in self.scopes.iter_mut().zip(before) {
            scope.outer = outer;
        }
    }

    fn error(&mut self, message: String, hint: String, span: Span) {
        self.errors
            .push(Diagnostic::new(DiagnosticKind::TypeError, message, span).with_hint(hint));
    }

    /// Changes a global name for its final spelling.
    fn resolve(&mut self, name: &mut String, span: Span) {
        if self.is_local(name) {
            if let Some(last) = self.local_type(name) {
                *name = last.clone();
            }
            return;
        }
        match self.names.get(name.as_str()).cloned() {
            None => {}
            Some(Meaning::Global(last)) => *name = last,
            Some(Meaning::Ambiguous(a, b)) => self.error(
                format!("'{}' está en \"{}\" y también en \"{}\"", name, a, b),
                format!("Importa uno con otro nombre: usar \"{}\" como otro", b),
                span,
            ),
            Some(Meaning::Module(_)) => self.error(
                format!("'{}' es un módulo, no un valor", name),
                format!("Usa lo que contiene: {}.nombre", name),
                span,
            ),
        }
    }

    /// `csv.leer` when `csv` comes from `usar "..." como csv`.
    fn member(&mut self, object: &Expr, field: &str, span: Span) -> Option<String> {
        let ExprKind::Ident(module) = &object.kind else {
            return None;
        };
        if self.is_local(module) {
            return None;
        }
        let Some(Meaning::Module(id)) = self.names.get(module) else {
            return None;
        };
        let exports = &self.exports[id];
        if let Some(last) = exports.get(field).filter(|_| !is_private(field)) {
            return Some(last.clone());
        }
        let public: Vec<&str> = exports
            .keys()
            .map(String::as_str)
            .filter(|n| !is_private(n))
            .collect();
        let hint = match suggest(field, public.iter().copied()) {
            Some(near) => format!("¿Quisiste decir '{}'?", near),
            None => format!("Contiene: {}", public.join(", ")),
        };
        self.error(
            format!("El módulo '{}' no tiene '{}'", module, field),
            hint,
            span,
        );
        None
    }

    /// A type by its name, or by `modulo.Nombre`.
    fn type_name(&mut self, name: &mut String, span: Span) {
        if let Some((module, field)) = name.split_once('.') {
            let object = Expr::new(ExprKind::Ident(module.to_string()), span);
            let field = field.to_string();
            if let Some(last) = self.member(&object, &field, span) {
                *name = last;
            }
        } else if !self.generics.contains(name) {
            self.resolve(name, span);
        }
    }

    fn ty(&mut self, ty: &mut Type, span: Span) {
        match ty {
            Type::Shape(name) => self.type_name(name, span),
            Type::Generic { name, args } => {
                self.type_name(name, span);
                args.iter_mut().for_each(|t| self.ty(t, span));
            }
            Type::List(t) | Type::Map(t) | Type::Optional(t) => self.ty(t, span),
            Type::Act { params, ret, .. } => {
                params.iter_mut().for_each(|t| self.ty(t, span));
                self.ty(ret, span);
            }
            _ => {}
        }
    }

    fn maybe_ty(&mut self, ty: &mut Option<Type>, span: Span) {
        if let Some(ty) = ty {
            self.ty(ty, span);
        }
    }

    fn params(&mut self, params: &mut [Param]) {
        for p in params {
            self.maybe_ty(&mut p.ty, p.span);
            if let Some(d) = &mut p.default {
                self.expr(d);
            }
            self.local(&p.name);
        }
    }

    fn fields(&mut self, fields: &mut [FieldDef]) {
        for f in fields {
            self.maybe_ty(&mut f.ty, f.span);
            if let Some(d) = &mut f.default {
                self.expr(d);
            }
        }
    }

    fn block(&mut self, stmts: &mut [Stmt]) {
        let later = declared(stmts).into_iter().collect();
        self.scoped(|l| {
            l.scopes.last_mut().expect("just added").later = later;
            l.stmts(stmts, false);
        });
    }

    /// The name of a declaration: at the top of the file it is a global.
    fn declare(&mut self, name: &mut String, top: bool, span: Span) {
        if top {
            self.resolve(name, span);
        } else {
            self.local(name);
        }
    }

    /// The name of a type. The engines know types by name, so the ones of a block get one
    /// that nobody else has.
    fn declare_type(&mut self, name: &mut String, top: bool, span: Span) {
        self.declare(name, top, span);
        if let (false, Some(last)) = (top, self.local_type(name)) {
            *name = last.clone();
        }
    }

    fn stmts(&mut self, stmts: &mut [Stmt], top: bool) {
        // Actions and types of a block can be used from its first line.
        if !top {
            for s in stmts.iter() {
                if let StmtKind::ActDecl { name, .. } = &s.kind {
                    self.local(name);
                } else if let Some(name) = type_name(s) {
                    self.local(name);
                    let last = format!("{}{}{}", name, MARK, LOCAL_TYPES + *self.local_types);
                    *self.local_types += 1;
                    if let Some(scope) = self.scopes.last_mut() {
                        scope.types.insert(name.clone(), last);
                    }
                }
            }
        }
        for s in stmts {
            self.stmt(s, top);
        }
    }

    fn method(
        &mut self,
        type_params: &[String],
        params: &mut [Param],
        return_type: &mut Option<Type>,
        body: &mut [Stmt],
        span: Span,
    ) {
        self.generics.extend(type_params.iter().cloned());
        self.maybe_ty(return_type, span);
        self.action(body, |l| {
            l.local("self");
            l.params(params);
        });
        self.generics.truncate(self.generics.len() - type_params.len());
    }

    /// Whether an expression is just the name after `como`.
    fn is_module(&self, e: &Expr) -> bool {
        matches!(&e.kind, ExprKind::Ident(n)
            if !self.is_local(n) && matches!(self.names.get(n), Some(Meaning::Module(_))))
    }

    fn stmt(&mut self, stmt: &mut Stmt, top: bool) {
        let span = stmt.span;
        match &mut stmt.kind {
            StmtKind::Binding {
                name, ty, value, ..
            } => {
                self.maybe_ty(ty, span);
                self.expr(value);
                self.declare(name, top, span);
            }
            // The keys to read from a map are the plain names.
            StmtKind::DestructureMap {
                names, rest, value, ..
            }
            | StmtKind::DestructureList {
                names, rest, value, ..
            } => {
                self.expr(value);
                for name in names.iter_mut().chain(rest) {
                    self.declare(name, top, span);
                }
            }
            StmtKind::Assign { target, value } => {
                self.expr(value);
                match target {
                    AssignTarget::Ident { name, span } => self.resolve(name, *span),
                    AssignTarget::Index { object, index, .. } => {
                        self.expr(object);
                        self.expr(index);
                    }
                    AssignTarget::Field {
                        object,
                        field,
                        span,
                    } => {
                        if self.is_module(object) {
                            self.error(
                                format!("No se puede cambiar '{}' desde otro archivo", field),
                                "Crea en ese módulo una acción que lo cambie, y llámala".into(),
                                *span,
                            );
                        } else {
                            self.expr(object);
                        }
                    }
                }
            }
            StmtKind::ActDecl {
                name,
                type_params,
                params,
                return_type,
                body,
            } => {
                self.declare(name, top, span);
                self.generics.extend(type_params.iter().cloned());
                self.maybe_ty(return_type, span);
                self.action(body, |l| l.params(params));
                self.generics.truncate(self.generics.len() - type_params.len());
            }
            StmtKind::ShapeDecl {
                name,
                type_params,
                contracts,
                fields,
                methods,
            } => {
                self.declare_type(name, top, span);
                self.generics.extend(type_params.iter().cloned());
                for c in contracts {
                    self.type_name(c, span);
                }
                self.fields(fields);
                for m in methods {
                    self.method(&m.type_params, &mut m.params, &mut m.return_type, &mut m.body, m.span);
                }
                self.generics.truncate(self.generics.len() - type_params.len());
            }
            StmtKind::ContractDecl { name, methods } => {
                self.declare_type(name, top, span);
                for m in methods {
                    let body = m.body.as_deref_mut().unwrap_or_default();
                    self.method(&m.type_params, &mut m.params, &mut m.return_type, body, m.span);
                }
            }
            StmtKind::EnumDecl {
                name,
                type_params,
                variants,
            } => {
                self.declare_type(name, top, span);
                self.generics.extend(type_params.iter().cloned());
                for v in variants {
                    self.fields(&mut v.fields);
                }
                self.generics.truncate(self.generics.len() - type_params.len());
            }
            StmtKind::Use { .. } | StmtKind::Give(None) | StmtKind::Stop | StmtKind::Skip => {}
            StmtKind::Spawn { body } => self.action(body, |_| {}),
            StmtKind::Give(Some(e)) | StmtKind::Say(e) | StmtKind::ExprStmt(e) => self.expr(e),
            StmtKind::When {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition);
                self.block(then_branch);
                if let Some(b) = else_branch {
                    self.block(b);
                }
            }
            StmtKind::Match { subject, arms } => {
                self.expr(subject);
                for arm in arms {
                    self.scoped(|l| {
                        l.pattern(&mut arm.pattern);
                        if let Some(g) = &mut arm.guard {
                            l.expr(g);
                        }
                        l.block(&mut arm.body);
                    });
                }
            }
            StmtKind::LoopTimes { count: e, body } | StmtKind::LoopWhile { condition: e, body } => {
                self.expr(e);
                self.block(body);
            }
            StmtKind::LoopIn {
                var,
                value_var,
                iterable,
                body,
            } => {
                self.expr(iterable);
                self.scoped(|l| {
                    l.local(var);
                    if let Some(v) = value_var {
                        l.local(v);
                    }
                    l.block(body);
                });
            }
            StmtKind::Try {
                body,
                error,
                handler,
            } => {
                self.block(body);
                self.scoped(|l| {
                    if let Some(name) = error {
                        l.local(name);
                    }
                    l.block(handler);
                });
            }
        }
    }

    fn pattern(&mut self, pattern: &mut MatchPattern) {
        match pattern {
            MatchPattern::Wildcard => {}
            MatchPattern::Bind { name, .. } => self.local(name),
            MatchPattern::Expr(e) => self.expr(e),
            MatchPattern::Variant { path, args, .. } => {
                self.expr(path);
                args.iter_mut().for_each(|p| self.pattern(p));
            }
            MatchPattern::List { items, rest, .. } => {
                items.iter_mut().for_each(|p| self.pattern(p));
                if let Some(Some(name)) = rest {
                    self.local(name);
                }
            }
            MatchPattern::Map { fields, .. } => {
                fields.iter_mut().for_each(|(_, p)| self.pattern(p))
            }
            MatchPattern::Any(options) => options.iter_mut().for_each(|p| self.pattern(p)),
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        let span = e.span;
        match &mut e.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Text(_)
            | ExprKind::Null
            | ExprKind::Placeholder => {}
            ExprKind::Ident(name) => self.resolve(name, span),
            ExprKind::Template(parts) => {
                for p in parts {
                    if let TemplatePart::Expr(e) = p {
                        self.expr(e);
                    }
                }
            }
            ExprKind::List(items) => items.iter_mut().for_each(|e| self.expr(e)),
            ExprKind::Map(fields) => fields.iter_mut().for_each(|(_, e)| self.expr(e)),
            ExprKind::ShapeInit { name, fields } => {
                self.type_name(name, span);
                fields.iter_mut().for_each(|(_, e)| self.expr(e));
            }
            ExprKind::Lambda { params, body } => {
                self.action(body, |l| params.iter().for_each(|p| l.local(p)))
            }
            ExprKind::Spawn { body } => self.action(body, |_| {}),
            ExprKind::FieldAccess { object, field } => {
                match self.member(object, field, span) {
                    Some(last) => e.kind = ExprKind::Ident(last),
                    // `member` has already complained if it is a module.
                    None if self.is_module(object) => {}
                    None => self.expr(object),
                }
            }
            ExprKind::OptionalField { object: e, .. }
            | ExprKind::Spread(e)
            | ExprKind::Named { value: e, .. }
            | ExprKind::Bridge { code: e, .. }
            | ExprKind::Unary { operand: e, .. }
            | ExprKind::Grouping(e) => self.expr(e),
            ExprKind::Rescue {
                expr: a,
                fallback: b,
            }
            | ExprKind::Binary {
                left: a, right: b, ..
            }
            | ExprKind::Index {
                object: a,
                index: b,
            } => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee);
                args.iter_mut().for_each(|e| self.expr(e));
            }
            ExprKind::If {
                condition,
                then_value,
                else_value,
            } => {
                for e in [condition, then_value, else_value] {
                    self.expr(e);
                }
            }
            ExprKind::Match { subject, arms } => {
                self.expr(subject);
                for arm in arms {
                    self.scoped(|l| {
                        l.pattern(&mut arm.pattern);
                        if let Some(g) = &mut arm.guard {
                            l.expr(g);
                        }
                        l.expr(&mut arm.value);
                    });
                }
            }
        }
    }
}
