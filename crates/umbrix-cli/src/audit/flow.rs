//! Follows the data of a program from where it comes in to where it could do harm, through
//! variables, actions and modules, without running it.
//!
//! Each action is read once by itself. What it does with its parameters is noted in a
//! `Summary`, and every call to it uses that. As actions call each other, the reading is
//! repeated until nothing new appears.

use super::html;
use super::rules::Danger;
use super::value::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use umbrix_ast::natives::{module_names, NATIVES};
use umbrix_ast::{
    AssignTarget, BinaryOp, Expr, ExprKind, MatchPattern, Param, Program, Span, Stmt, StmtKind, TemplatePart, Type,
};
use umbrix_eval::modules::plain_name;

const MAX_ROUNDS: usize = 10;
const MAX_HITS: usize = 60;

/// Data of others that reached a dangerous place.
#[derive(Debug, Clone)]
pub struct Hit {
    pub danger: Danger,
    pub at: Span,
    pub origin: Origin,
}

struct Act<'a> {
    name: String,
    params: &'a [Param],
    body: &'a [Stmt],
    returns: Option<&'a Type>,
    at: Span,
}

#[derive(Default, Clone)]
struct Summary {
    /// What it gives, in terms of its parameters.
    gives: Value,
    /// Where its parameters end.
    hits: Vec<Hit>,
}

type Scope = HashMap<String, Value>;

pub struct Flow<'a> {
    acts: Vec<Act<'a>>,
    by_name: HashMap<String, Vec<usize>>,
    /// Actions of shapes, by name.
    methods: HashMap<String, Vec<usize>>,
    summaries: Vec<Summary>,
    /// Parameters that receive what a visitor sends.
    visited: HashSet<(usize, usize)>,
    globals: Scope,
    scopes: Vec<Scope>,
    /// What the action being read gives.
    given: Value,
    hits: Vec<Hit>,
    /// Whether a file is one of those that are being audited.
    is_own: &'a dyn Fn(u32) -> bool,
    /// Whether it is of the library, which may be the one audited.
    is_std: &'a dyn Fn(u32) -> bool,
    is_changed: bool,
}

/// Follows a whole program. The hits are in the files of the person.
pub fn follow<'a>(
    program: &'a Program,
    is_own: &'a dyn Fn(u32) -> bool,
    is_std: &'a dyn Fn(u32) -> bool,
) -> Vec<Hit> {
    let mut flow = Flow {
        acts: Vec::new(),
        by_name: HashMap::new(),
        methods: HashMap::new(),
        summaries: Vec::new(),
        visited: HashSet::new(),
        globals: Scope::new(),
        scopes: Vec::new(),
        given: Value::default(),
        hits: Vec::new(),
        is_own,
        is_std,
        is_changed: false,
    };
    flow.find_acts(&program.stmts);
    flow.summaries = vec![Summary::default(); flow.acts.len()];
    for _ in 0..MAX_ROUNDS {
        flow.is_changed = false;
        flow.hits.clear();
        flow.round(&program.stmts);
        if !flow.is_changed {
            break;
        }
    }
    flow.hits
}

/// Names of the parameter that has a request, by custom.
fn is_request_name(name: &str) -> bool {
    matches!(name.trim_start_matches('_'), "req" | "request" | "peticion" | "petición" | "solicitud")
}

/// `GET /notas/:id`, `/notas` or `*`.
fn is_route(key: &str) -> bool {
    let path = key.split_once(' ').map_or(key, |(method, path)| {
        let known = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "WS"];
        if known.contains(&method) { path } else { "" }
    });
    path.starts_with('/') || key == "*"
}

fn is_plain(ty: Option<&Type>) -> bool {
    match ty {
        Some(Type::Int | Type::Float | Type::Bool | Type::Void) => true,
        Some(Type::Optional(inner)) => is_plain(Some(inner)),
        _ => false,
    }
}

fn root_name(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Ident(name) => Some(name),
        ExprKind::FieldAccess { object, .. } | ExprKind::Index { object, .. } | ExprKind::Grouping(object) => {
            root_name(object)
        }
        _ => None,
    }
}

fn literal(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Text(t) => Some(t),
        ExprKind::Grouping(e) => literal(e),
        _ => None,
    }
}

fn looks_like_sql(text: &str) -> bool {
    let first = text.trim_start().split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("");
    let known = ["SELECT", "INSERT", "UPDATE", "DELETE", "CREATE", "DROP", "ALTER", "REPLACE", "WITH", "PRAGMA", "ATTACH"];
    known.iter().any(|k| k.eq_ignore_ascii_case(first))
}

/// The arguments by position, taking the names into account.
fn in_order<'e>(args: &'e [Expr], params: &[Param]) -> Vec<Option<&'e Expr>> {
    let mut out: Vec<Option<&Expr>> = Vec::new();
    for arg in args {
        match &arg.kind {
            ExprKind::Named { name, value } => {
                if let Some(i) = params.iter().position(|p| p.name == *name) {
                    out.resize(out.len().max(i + 1), None);
                    out[i] = Some(value);
                }
            }
            ExprKind::Spread(inner) => out.push(Some(inner)),
            _ => out.push(Some(arg)),
        }
    }
    out
}

impl<'a> Flow<'a> {
    fn find_acts(&mut self, stmts: &'a [Stmt]) {
        let mut found: Vec<(Act<'a>, bool)> = Vec::new();
        umbrix_ast::visit::walk_stmts(
            stmts,
            &mut |s| match &s.kind {
                StmtKind::ActDecl { name, params, return_type, body, .. } => found.push((
                    Act { name: name.clone(), params, body, returns: return_type.as_ref(), at: s.span },
                    false,
                )),
                StmtKind::ShapeDecl { methods, .. } => found.extend(methods.iter().map(|m| {
                    let returns = m.return_type.as_ref();
                    (Act { name: m.name.clone(), params: &m.params, body: &m.body, returns, at: m.span }, true)
                })),
                _ => {}
            },
            &mut |_| {},
        );
        for (act, is_method) in found {
            let table = if is_method { &mut self.methods } else { &mut self.by_name };
            table.entry(act.name.clone()).or_default().push(self.acts.len());
            self.acts.push(act);
        }
    }

    fn round(&mut self, stmts: &'a [Stmt]) {
        self.scopes = Vec::new();
        self.given = Value::default();
        self.block(stmts);
        for at in 0..self.acts.len() {
            // The ones inside others are read there, where they see the variables around them.
            if self.is_top(at) {
                self.read_act(at);
            }
        }
    }

    fn is_top(&self, at: usize) -> bool {
        let me = self.acts[at].at;
        !self.acts.iter().any(|a| a.at.file == me.file && a.at.start < me.start && me.end <= a.at.end)
            || self.methods.values().any(|m| m.contains(&at))
    }

    fn read_act(&mut self, at: usize) {
        let (params, body, returns) = (self.acts[at].params, self.acts[at].body, self.acts[at].returns);
        let mut scope = Scope::new();
        for (i, p) in params.iter().enumerate() {
            let is_request = is_request_name(&p.name) || self.visited.contains(&(at, i));
            let mut value = if is_plain(p.ty.as_ref()) {
                Value::default()
            } else if is_request && p.name != "self" {
                Value::of(Origin::new(Root::Source(Source::Visitor), p.span, format!("'{}', lo que envía quien visita", p.name)))
            } else {
                Value::of(Origin::param(at, i))
            };
            value.kind = kind_of(p.ty.as_ref());
            scope.insert(p.name.clone(), value);
        }
        let outer = std::mem::take(&mut self.given);
        self.scopes.push(scope);
        self.block(body);
        self.scopes.pop();
        let mut gives = std::mem::replace(&mut self.given, outer);
        if is_plain(returns) {
            gives = Value::default();
        }
        if gives.kind == Kind::Other {
            gives.kind = kind_of(returns);
        }
        let known = &self.summaries[at].gives;
        let joined = known.clone().joined(&gives);
        if joined.all().len() != known.all().len() || joined.fields.len() != known.fields.len() || joined.kind != known.kind {
            self.is_changed = true;
        }
        self.summaries[at].gives = joined;
    }

    // ---------- Variables ----------

    fn get(&self, name: &str) -> Value {
        let local = self.scopes.iter().rev().find_map(|s| s.get(name));
        local.or_else(|| self.globals.get(name)).cloned().unwrap_or_default()
    }

    fn is_variable(&self, name: &str) -> bool {
        self.scopes.iter().any(|s| s.contains_key(name)) || self.globals.contains_key(name)
    }

    fn declare(&mut self, name: &str, value: Value) {
        match self.scopes.last_mut() {
            Some(scope) => {
                scope.insert(name.into(), value);
            }
            None => self.join_global(name, &value),
        }
    }

    fn join_global(&mut self, name: &str, value: &Value) {
        let known = self.globals.entry(name.into()).or_default();
        let before = known.all().len();
        known.join(value);
        self.is_changed |= known.all().len() != before;
    }

    /// `replaces` is false for what only changes a part of the variable.
    fn assign(&mut self, name: &str, value: &Value, replaces: bool) {
        match self.scopes.iter_mut().rev().find_map(|s| s.get_mut(name)) {
            Some(known) if replaces => *known = value.clone(),
            Some(known) => known.join(value),
            None => self.join_global(name, value),
        }
    }

    fn scoped(&mut self, names: Vec<(String, Value)>, work: impl FnOnce(&mut Self)) {
        // At the top a block has its own variables too, but they may be used by its actions.
        self.scopes.push(names.into_iter().collect());
        work(self);
        self.scopes.pop();
    }

    fn join_scopes(&mut self, other: Vec<Scope>) {
        for (mine, theirs) in self.scopes.iter_mut().zip(other) {
            for (name, value) in theirs {
                mine.entry(name).or_default().join(&value);
            }
        }
    }

    // ---------- Statements ----------

    fn block(&mut self, stmts: &'a [Stmt]) {
        for s in umbrix_ast::visit::in_effect_order(stmts) {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &'a Stmt) {
        match &s.kind {
            StmtKind::Binding { name, value, ty, .. } => {
                let mut v = self.expr(value);
                if is_plain(ty.as_ref()) {
                    v = Value::default();
                }
                let v = v.step(s.span, &format!("se guarda en '{}'", plain_name(name)));
                self.declare(name, v);
            }
            StmtKind::DestructureMap { names, rest, value, .. } => {
                let v = self.expr(value);
                for name in names {
                    self.declare(name, v.field(name));
                }
                if let Some(rest) = rest {
                    self.declare(rest, v);
                }
            }
            StmtKind::DestructureList { names, rest, value, .. } => {
                let v = self.expr(value).flat();
                for name in names.iter().chain(rest) {
                    self.declare(name, v.clone());
                }
            }
            StmtKind::Assign { target, value } => {
                let v = self.expr(value).step(s.span, "se guarda");
                match target {
                    AssignTarget::Ident { name, .. } => {
                        // `x += y` arrives as `x = x + y`, so it already has the old one.
                        self.assign(name, &v, true);
                    }
                    AssignTarget::Field { object, field, .. } => {
                        self.expr(object);
                        self.change_part(object, field, v);
                    }
                    AssignTarget::Index { object, index, .. } => {
                        self.expr(object);
                        self.expr(index);
                        self.change_part(object, literal(index).unwrap_or(""), v);
                    }
                }
            }
            StmtKind::ActDecl { .. } => {
                // Inside another action: here it sees the variables around it.
                if !self.scopes.is_empty() {
                    if let Some(at) = self.acts.iter().position(|a| a.at == s.span) {
                        self.read_act(at);
                    }
                }
            }
            StmtKind::Give(value) => {
                if let Some(e) = value {
                    let v = self.expr(e);
                    self.given.join(&v);
                }
            }
            StmtKind::Say(e) | StmtKind::ExprStmt(e) => {
                self.expr(e);
            }
            StmtKind::When { condition, then_branch, else_branch } => {
                self.expr(condition);
                let before = self.scopes.clone();
                self.scoped(Vec::new(), |f| f.block(then_branch));
                let after = std::mem::replace(&mut self.scopes, before);
                if let Some(other) = else_branch {
                    self.scoped(Vec::new(), |f| f.block(other));
                }
                self.join_scopes(after);
                self.trust_checked(condition);
            }
            StmtKind::Match { subject, arms } => {
                let v = self.expr(subject);
                let before = self.scopes.clone();
                let mut ends = Vec::new();
                for arm in arms {
                    self.scopes = before.clone();
                    let names = self.names_of(&arm.pattern, &v);
                    self.scoped(names, |f| {
                        if let Some(guard) = &arm.guard {
                            f.expr(guard);
                        }
                        f.block(&arm.body)
                    });
                    ends.push(std::mem::take(&mut self.scopes));
                }
                self.scopes = before;
                ends.into_iter().for_each(|end| self.join_scopes(end));
            }
            StmtKind::LoopTimes { count: e, body } | StmtKind::LoopWhile { condition: e, body } => {
                // Twice: what the first turn changes is seen by the second.
                for _ in 0..2 {
                    self.expr(e);
                    self.scoped(Vec::new(), |f| f.block(body));
                }
            }
            StmtKind::LoopIn { var, value_var, iterable, body } => {
                for _ in 0..2 {
                    let v = self.expr(iterable).flat();
                    let names = std::iter::once(var).chain(value_var);
                    let names = names.map(|n| (n.clone(), v.clone())).collect();
                    self.scoped(names, |f| f.block(body));
                }
            }
            StmtKind::Try { body, error, handler } => {
                self.scoped(Vec::new(), |f| f.block(body));
                let names = error.iter().map(|n| (n.clone(), Value::default())).collect();
                self.scoped(names, |f| f.block(handler));
            }
            StmtKind::Spawn { body } => self.scoped(Vec::new(), |f| f.block(body)),
            StmtKind::ShapeDecl { .. }
            | StmtKind::ContractDecl { .. }
            | StmtKind::EnumDecl { .. }
            | StmtKind::Use { .. }
            | StmtKind::Stop
            | StmtKind::Skip => {}
        }
    }

    /// `object.field = value`, which changes the variable that `object` starts with.
    fn change_part(&mut self, object: &Expr, field: &str, value: Value) {
        let Some(name) = root_name(object).map(String::from) else {
            return;
        };
        let part = match matches!(object.kind, ExprKind::Ident(_)) && !field.is_empty() {
            true => Value { fields: BTreeMap::from([(field.to_string(), value)]), ..Value::default() },
            false => value.flat(),
        };
        self.assign(&name, &part, false);
    }

    /// After `si !contains(PERMITIDOS, x) { dar ... }` the program knows what is in `x`.
    fn trust_checked(&mut self, condition: &'a Expr) {
        let mut calls: Vec<(&'a str, &'a [Expr])> = Vec::new();
        umbrix_ast::visit::walk_expr(condition, &mut |_| {}, &mut |e| {
            if let ExprKind::Call { callee, args } = &e.kind {
                match &callee.kind {
                    ExprKind::Ident(name) => calls.push((name, args)),
                    ExprKind::FieldAccess { object, field } if matches!(&object.kind, ExprKind::Ident(m) if m == "regex") => {
                        calls.push((field, args))
                    }
                    _ => {}
                }
            }
        });
        for (name, args) in calls {
            let name = plain_name(name);
            let checker = name.trim_start_matches('_');
            let (at, places) = match (checker, args) {
                ("contains", [list, _]) if self.expr(list).is_clean() => (1, EVERYWHERE),
                // The person already thought of `..`.
                ("contains", [_, what]) if literal(what).is_some_and(|w| w.contains("..") || w == "/") => (0, PATH),
                ("is_match", [pattern, _]) if self.expr(pattern).is_clean() => (1, EVERYWHERE),
                (checker, _) if ["es_", "valid", "is_"].iter().any(|p| checker.starts_with(p)) => (0, EVERYWHERE & !HTML),
                _ => continue,
            };
            let Some(ExprKind::Ident(checked)) = args.get(at).map(|a| &a.kind) else {
                continue;
            };
            let value = self.get(checked).safe_for(places);
            if self.is_variable(checked) {
                self.assign(checked, &value, true);
            }
        }
    }

    fn names_of(&self, pattern: &MatchPattern, value: &Value) -> Vec<(String, Value)> {
        let flat = value.flat();
        pattern.bindings().into_iter().map(|n| (n.to_string(), flat.clone())).collect()
    }

    // ---------- Expressions ----------

    fn expr(&mut self, e: &'a Expr) -> Value {
        match &e.kind {
            ExprKind::Text(t) => Value::literal(t),
            ExprKind::Int(n) => Value::literal(&n.to_string()),
            ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Null | ExprKind::Placeholder => Value::default(),
            ExprKind::Ident(name) => {
                if self.is_variable(name) {
                    self.get(name)
                } else {
                    Value::default()
                }
            }
            ExprKind::Template(parts) => self.template(parts),
            ExprKind::List(items) => {
                let mut out = Value::default();
                for item in items {
                    let v = self.expr(item);
                    out.join(&v.flat());
                }
                out
            }
            ExprKind::Map(entries) => self.map(entries),
            ExprKind::ShapeInit { name, fields } => {
                let out = self.map(fields);
                if plain_name(name) == "Html" && (self.is_own)(e.span.file) {
                    self.sink(Danger::Html, &out.field("contenido"), e.span, "Html { ... }");
                }
                out
            }
            ExprKind::Spread(inner) | ExprKind::Grouping(inner) | ExprKind::Named { value: inner, .. } => self.expr(inner),
            ExprKind::Lambda { params, body } => {
                let given = params.iter().map(|p| {
                    let value = if is_request_name(p) {
                        Value::of(Origin::new(Root::Source(Source::Visitor), e.span, format!("'{}', lo que envía quien visita", p)))
                    } else {
                        Value::default()
                    };
                    (p.clone(), value)
                });
                let given = given.collect();
                self.lambda(given, body)
            }
            ExprKind::FieldAccess { object, field } | ExprKind::OptionalField { object, field } => {
                if let ExprKind::Ident(module) = &object.kind {
                    if !self.is_variable(module) && module_names().contains(&module.as_str()) {
                        return Value::default();
                    }
                }
                let v = self.expr(object);
                self.part(&v, field, e.span)
            }
            ExprKind::Index { object, index } => {
                let v = self.expr(object);
                let i = self.expr(index);
                match (literal(index), i.text) {
                    (Some(name), _) => self.part(&v, name, e.span),
                    _ => v.flat(),
                }
            }
            ExprKind::Rescue { expr, fallback } => {
                let a = self.expr(expr);
                let b = self.expr(fallback);
                a.joined(&b)
            }
            ExprKind::Bridge { lang, code } => {
                let v = self.expr(code);
                self.sink(Danger::Code, &v, e.span, &format!("puente {}", lang));
                Value::default()
            }
            ExprKind::Unary { operand, .. } => {
                self.expr(operand);
                Value::default()
            }
            ExprKind::Binary { left, op, right } => {
                let a = self.expr(left);
                let b = self.expr(right);
                match op {
                    BinaryOp::Add => self.concatenate(&a, &b),
                    _ => Value::default(),
                }
            }
            ExprKind::Call { callee, args } => self.call(e, callee, args),
            ExprKind::If { condition, then_value, else_value } => {
                self.expr(condition);
                let a = self.expr(then_value);
                let b = self.expr(else_value);
                a.joined(&b)
            }
            ExprKind::Match { subject, arms } => {
                let v = self.expr(subject);
                let mut out = Value::default();
                for arm in arms {
                    let names = self.names_of(&arm.pattern, &v);
                    let mut value = Value::default();
                    self.scoped(names, |f| {
                        if let Some(guard) = &arm.guard {
                            f.expr(guard);
                        }
                        value = f.expr(&arm.value);
                    });
                    out.join(&value);
                }
                out
            }
            ExprKind::Spawn { body } => self.lambda(Vec::new(), body),
        }
    }

    fn lambda(&mut self, given: Vec<(String, Value)>, body: &'a [Stmt]) -> Value {
        let outer = std::mem::take(&mut self.given);
        self.scoped(given, |f| f.block(body));
        std::mem::replace(&mut self.given, outer)
    }

    fn map(&mut self, entries: &'a [(String, Expr)]) -> Value {
        let mut out = Value::default();
        for (key, value) in entries {
            if let ExprKind::Spread(inner) = &value.kind {
                let v = self.expr(inner);
                out.absorb(v);
                continue;
            }
            let v = if is_route(key) {
                self.attend(value, key.starts_with("WS "))
            } else {
                self.expr(value)
            };
            out.fields.insert(key.clone(), v);
        }
        out
    }

    /// What answers a route: its first parameter comes from a visitor. In a WebSocket, also
    /// the message.
    fn attend(&mut self, action: &'a Expr, is_socket: bool) -> Value {
        match &action.kind {
            ExprKind::Lambda { params, body } => {
                let from = |p: &String| Origin::new(Root::Source(Source::Visitor), action.span, format!("'{}', lo que envía quien visita", p));
                let given = params.iter().map(|p| (p.clone(), Value::of(from(p)))).collect();
                self.lambda(given, body)
            }
            ExprKind::Ident(name) => {
                for at in self.by_name.get(name).cloned().unwrap_or_default() {
                    let count = if is_socket { 2 } else { 1 };
                    for i in 0..count.min(self.acts[at].params.len()) {
                        self.is_changed |= self.visited.insert((at, i));
                    }
                }
                self.expr(action)
            }
            ExprKind::Map(events) => {
                let mut out = Value::default();
                for (_, action) in events {
                    out.join(&self.attend(action, true));
                }
                out
            }
            _ => self.expr(action),
        }
    }

    /// A field, telling apart what a visitor chooses in a request.
    fn part(&self, value: &Value, field: &str, at: Span) -> Value {
        let is_request = |o: &Origin| {
            o.root == Root::Source(Source::Visitor)
                && o.steps.last().is_some_and(|s| s.what.ends_with("lo que envía quien visita"))
        };
        if !value.origins.iter().any(is_request) {
            let is_file = |o: &Origin| o.steps.iter().any(|s| s.what == "se lee 'files'");
            // Where a received file waits, which the server chose.
            if field == "path" && !value.origins.is_empty() && value.origins.iter().all(is_file) {
                return value.field(field).safe_for(PATH);
            }
            return value.field(field);
        }
        if matches!(field, "ip" | "method" | "id") {
            return Value::default();
        }
        let out = value.field(field);
        out.map(&|o| if is_request(o) { o.step(at, format!("se lee '{}'", field)) } else { o.clone() })
    }

    fn template(&mut self, parts: &'a [TemplatePart]) -> Value {
        let mut out = Value::literal("");
        for part in parts {
            let next = match part {
                TemplatePart::Literal(t) => Value::literal(t),
                TemplatePart::Expr(e) => self.expr(e),
            };
            out = self.concatenate(&out, &next);
        }
        out
    }

    /// Joins two texts, looking at where the second one falls if the first one is HTML.
    fn concatenate(&self, a: &Value, b: &Value) -> Value {
        let hole = HOLE.to_string();
        let before = a.text.clone().unwrap_or_else(|| hole.clone());
        let mut second = b.flat();
        let is_only_data = b.text.as_ref().is_none_or(|t| *t == hole);
        if is_only_data && !second.origins.is_empty() && before.contains('<') {
            if let Some(why) = html::problem_after(&before) {
                let good = if before.to_ascii_lowercase().rfind("<script") > before.to_ascii_lowercase().rfind("</script") { SCRIPT } else { LINK };
                second = second.map(&|o| {
                    let mut o = o.clone();
                    if o.safe & good == 0 {
                        o.safe &= !HTML;
                        o.note = Some(why);
                    }
                    o
                });
            }
        }
        let mut out = a.flat().joined(&second);
        // An address that already says where it starts only leaves the rest to the data.
        if before.starts_with('/') && !before.starts_with("//") && before.len() > 1 && !before.starts_with("/\u{1}") {
            out = out.safe_for(GO | LINK);
        }
        if let Some((_, rest)) = before.split_once("://") {
            if rest.find(['/', '?']).is_some_and(|end| end > 0 && !rest[..end].contains(HOLE)) {
                out = out.safe_for(GO | LINK | FETCH);
            }
        }
        let after = b.text.clone().unwrap_or(hole);
        // Long pages are not needed whole: only how they end.
        let text = before + &after;
        let start = text.char_indices().rev().nth(20_000).map_or(0, |(i, _)| i);
        out.text = Some(text[start..].to_string());
        out
    }

    // ---------- Calls ----------

    fn call(&mut self, e: &'a Expr, callee: &'a Expr, args: &'a [Expr]) -> Value {
        if let Some(tagged) = e.as_tagged_text() {
            if let ExprKind::Ident(name) = &callee.kind {
                if let Some(v) = self.tagged(&plain_name(name), tagged.parts, tagged.values, e.span) {
                    return v;
                }
            }
        }
        match &callee.kind {
            ExprKind::Ident(name) => self.call_named(e, name, args),
            ExprKind::FieldAccess { object, field } => {
                if let ExprKind::Ident(module) = &object.kind {
                    if !self.is_variable(module) && module_names().contains(&module.as_str()) {
                        return self.native(&format!("{}.{}", module, field), args, e.span);
                    }
                }
                self.method(e, object, field, args)
            }
            ExprKind::Lambda { params, body } => {
                let given: Vec<Value> = args.iter().map(|a| self.expr(a)).collect();
                let names = params.iter().cloned().zip(given).collect();
                self.lambda(names, body)
            }
            _ => {
                let mut out = self.expr(callee);
                for a in args {
                    let v = self.expr(a);
                    out.join(&v.flat());
                }
                out.flat()
            }
        }
    }

    /// The three tags of the library, which know what to do with each value.
    fn tagged(&mut self, tag: &str, parts: &'a [Expr], values: &'a [Expr], at: Span) -> Option<Value> {
        let place = match tag {
            "html" => HTML | LINK,
            "sql" => SQL,
            "comando" => SHELL | OPTION,
            _ => return None,
        };
        let mut out = Value::default();
        for v in values {
            let v = self.expr(v);
            out.join(&v.flat());
        }
        let mut text = String::new();
        for (i, part) in parts.iter().enumerate() {
            text.push_str(if i > 0 { "\u{1}" } else { "" });
            text.push_str(literal(part).unwrap_or_default());
        }
        if tag == "sql" && saves(&text) {
            self.sink_password(&out, at, "sql\"...\"");
        }
        let mut out = out.safe_for(place);
        out.kind = match tag {
            "sql" => Kind::Query,
            "comando" => Kind::Command,
            _ => Kind::Other,
        };
        out.text = Some(text);
        Some(out)
    }

    fn call_named(&mut self, e: &'a Expr, name: &str, args: &'a [Expr]) -> Value {
        let candidates = self.by_name.get(name).cloned().unwrap_or_default();
        let shown = plain_name(name);
        let is_shadowed = self.scopes.iter().any(|s| s.contains_key(name));
        let Some(&at) = candidates.last().filter(|_| !is_shadowed) else {
            let is_native = NATIVES.iter().any(|n| n.module.is_empty() && (n.name == shown || n.aliases.contains(&shown.as_str())));
            if is_native && !self.is_variable(name) {
                return self.native(&shown, args, e.span);
            }
            // An action kept in a variable.
            let mut out = self.get(name).flat();
            for a in args {
                let v = self.expr(a);
                out.join(&v.flat());
            }
            return out;
        };
        let params = self.acts[at].params;
        let is_library = (self.is_std)(self.acts[at].at.file);
        if is_library && shown.starts_with("router_") {
            if let Some(action) = args.get(2) {
                self.attend(action, shown == "router_ws");
            }
        }
        let given = in_order(args, params);
        let values: Vec<Value> = given.iter().map(|a| a.map_or(Value::default(), |a| self.expr(a))).collect();
        if is_library {
            if let Some(known) = self.library(&shown, &values, e.span) {
                return known;
            }
        }
        self.apply(at, &values, e.span, &format!("pasa a {}()", shown))
    }

    /// Actions of the library whose care cannot be seen by reading them.
    fn library(&mut self, name: &str, args: &[Value], at: Span) -> Option<Value> {
        let arg = |i: usize| args.get(i).cloned().unwrap_or_default();
        let all = || args.iter().fold(Value::default(), |out, a| out.joined(&a.flat())).flat();
        Some(match name {
            "ruta_segura" => all().safe_for(PATH),
            "destino_local" => all().safe_for(GO | LINK),
            "carpeta_publica" => Value::default(),
            "html_confiable" => {
                self.sink(Danger::Html, &arg(0), at, "html_confiable()");
                Value::default()
            }
            "html_estilo" | "html_script" => {
                self.sink(Danger::Html, &arg(0), at, &format!("{}()", name));
                Value::default()
            }
            "html_unir" | "html_datos" | "html_atributos" | "csrf_html" | "csrf_campo" | "csrf_token" => {
                all().safe_for(HTML | LINK | SCRIPT)
            }
            "plantilla_html" => {
                self.sink(Danger::Html, &arg(0), at, "la plantilla de plantilla_html()");
                arg(1).flat().safe_for(HTML)
            }
            "plantilla_render" | "plantilla_datos" => all(),
            "sql_nombre" => Value { kind: Kind::Query, ..all().safe_for(SQL) },
            "py_valor" => all().safe_for(CODE),
            "redirigir" => {
                self.sink(Danger::Redirect, &arg(0), at, "redirigir()");
                Value::default()
            }
            "con_cabecera" => {
                self.sink(Danger::Header, &arg(1), at, "con_cabecera()");
                let named = |name: &str| arg(1).text.is_some_and(|t| t.eq_ignore_ascii_case(name));
                if named("location") {
                    self.sink(Danger::Redirect, &arg(2), at, "la cabecera Location");
                }
                if named("content-type") && arg(2).text.is_some_and(|t| t.contains("html")) {
                    self.sink(Danger::Html, &arg(0), at, "una respuesta HTML");
                }
                arg(0)
            }
            "con_cookie" | "sin_cookie" | "con_codigo" | "con_csp" => arg(0),
            "shell_run" => {
                self.sink(Danger::Shell, &arg(0), at, "shell_run()");
                Value::default()
            }
            "auth_hash" | "auth_verificar" | "auth_registrar" | "auth_login" | "auth_cambiar_clave" => Value::default(),
            "db_abrir" => saved(at, "una base de datos"),
            "db_insertar" => {
                self.sink_password(&arg(1), at, "db_insertar()");
                Value::default()
            }
            "sql_exec_params" => {
                self.sink(Danger::Sql, &arg(1), at, "sql_exec_params()");
                if arg(1).text.is_some_and(|t| saves(&t)) {
                    self.sink_password(&arg(2), at, "sql_exec_params()");
                }
                Value::default()
            }
            "sql_exec" => {
                self.sink(Danger::Sql, &arg(1), at, "sql_exec()");
                Value::default()
            }
            "sql_query" | "sql_query_params" => {
                self.sink(Danger::Sql, &arg(1), at, &format!("{}()", name));
                saved(at, "una base de datos")
            }
            "base_datos" => {
                self.sink(Danger::Path, &arg(0), at, "base_datos()");
                Value::default()
            }
            _ => return None,
        })
    }

    /// Uses what is known of an action with the values that it receives now.
    fn apply(&mut self, at: usize, args: &[Value], place: Span, step: &str) -> Value {
        let summary = self.summaries[at].clone();
        for hit in &summary.hits {
            let Root::Param { index, path, .. } = &hit.origin.root else {
                continue;
            };
            let value = self.part_at(args.get(*index), path);
            // In the library nobody can fix it: what matters is where it was called.
            let where_ = if (self.is_own)(hit.at.file) { hit.at } else { place };
            for o in value.all() {
                let mut o = o.step(place, step);
                for s in hit.origin.steps.iter().filter(|s| (self.is_own)(s.at.file)) {
                    o = o.step(s.at, s.what.clone());
                }
                o.safe |= hit.origin.safe;
                o.is_password |= hit.origin.is_password;
                o.note = o.note.or(hit.origin.note);
                self.reach(hit.danger, o, where_);
            }
        }
        self.replace_params(&summary.gives, at, args, place, step)
    }

    fn part_at(&self, value: Option<&Value>, path: &[String]) -> Value {
        let Some(value) = value else {
            return Value::default();
        };
        path.iter().fold(value.clone(), |v, name| self.part(&v, name, Span::default()))
    }

    fn replace_params(&self, value: &Value, act: usize, args: &[Value], at: Span, step: &str) -> Value {
        let mut out = Value { kind: value.kind, text: value.text.clone(), ..Value::default() };
        for o in &value.origins {
            match &o.root {
                Root::Param { act: owner, index, path } if *owner == act => {
                    let given = self.part_at(args.get(*index), path);
                    let given = given.step(at, step).map(&|g| Origin {
                        safe: if o.note.is_some() { g.safe & !HTML | o.safe } else { g.safe | o.safe },
                        is_password: g.is_password || o.is_password,
                        note: g.note.or(o.note),
                        ..g.clone()
                    });
                    out.join(&Value { text: None, ..given });
                }
                _ => out.join(&Value::of(o.clone())),
            }
        }
        for (name, field) in &value.fields {
            out.fields.insert(name.clone(), self.replace_params(field, act, args, at, step));
        }
        out
    }

    fn method(&mut self, e: &'a Expr, object: &'a Expr, name: &str, args: &'a [Expr]) -> Value {
        let this = self.expr(object);
        let values: Vec<Value> = args.iter().map(|a| self.expr(a)).collect();
        let first = values.first().cloned().unwrap_or_default();
        let all = values.iter().fold(Value::default(), |out, v| out.joined(&v.flat()));
        let is_query = first.kind == Kind::Query || first.text.as_deref().is_some_and(looks_like_sql);
        match (name, this.kind) {
            ("ejecutar", Kind::Command) => return Value::default(),
            ("consultar" | "ejecutar", Kind::Query) => {
                self.sink(Danger::Sql, &this, e.span, &format!(".{}()", name));
                return if name == "consultar" { saved(e.span, "una base de datos") } else { Value::default() };
            }
            ("consultar" | "ejecutar", _) if is_query => {
                self.sink(Danger::Sql, &first, e.span, &format!(".{}()", name));
                if first.text.as_deref().is_some_and(saves) {
                    let given = values.get(1).cloned().unwrap_or_default();
                    self.sink_password(&given, e.span, &format!(".{}()", name));
                }
                return if name == "consultar" { saved(e.span, "una base de datos") } else { Value::default() };
            }
            ("tabla", _) if first.text.is_some() => return Value { kind: Kind::Table, ..Value::default() },
            (_, Kind::Table) => {
                if matches!(name, "crear" | "crear_varios" | "guardar" | "actualizar" | "cambiar") {
                    self.sink_password(&all, e.span, &format!(".{}()", name));
                }
                return Value { kind: Kind::Table, ..saved(e.span, "una base de datos") };
            }
            _ => {}
        }
        // The only action with that name, if there is just one.
        if let Some(&[at]) = self.methods.get(name).map(Vec::as_slice) {
            let has_self = self.acts[at].params.first().is_some_and(|p| p.name == "self");
            let mut given = if has_self { vec![this.clone()] } else { Vec::new() };
            let ordered = in_order(args, &self.acts[at].params[usize::from(has_self)..]);
            given.extend(ordered.iter().map(|a| a.map_or(Value::default(), |a| self.expr(a))));
            let out = self.apply(at, &given, e.span, &format!("pasa a .{}()", name));
            return out.joined(&Value { kind: this.kind, ..Value::default() });
        }
        this.flat().joined(&all)
    }

    // ---------- Natives ----------

    fn native(&mut self, name: &str, args: &'a [Expr], at: Span) -> Value {
        let values: Vec<Value> = args.iter().map(|a| self.expr(a)).collect();
        let arg = |i: usize| values.get(i).cloned().unwrap_or_default();
        let all = || values.iter().fold(Value::default(), |out, v| out.joined(&v.flat()));
        let shown = format!("{}()", name);
        match name {
            "sqlite.query" | "sqlite.exec" => {
                self.sink(Danger::Path, &arg(0), at, &shown);
                self.sink(Danger::Sql, &arg(1), at, &shown);
                if arg(1).text.as_deref().is_some_and(saves) {
                    self.sink_password(&arg(2), at, &shown);
                }
                if name == "sqlite.query" { saved(at, "una base de datos") } else { Value::default() }
            }
            "web.html" => {
                self.sink(Danger::Html, &arg(0), at, &shown);
                Value::default()
            }
            // Browsers show these as they are.
            "web.text" | "web.json" | "web.status" | "web.sse" => all(),
            "web.file" | "fs.read_bytes" | "fs.list" | "fs.walk" | "fs.stat" | "fs.exists" | "crypto.sha256_file"
            | "fs.mkdir" | "fs.remove" | "fs.remove_dir" => {
                self.sink(Danger::Path, &arg(0), at, &shown);
                Value::default()
            }
            "fs.read" | "bytes.leer" => {
                self.sink(Danger::Path, &arg(0), at, &shown);
                // A page or a query kept in a file is of the program; the data read from it,
                // with `json.parse` and the like, may be of anyone.
                saved(at, "un archivo").safe_for(EVERYWHERE)
            }
            // Its texts may be of whoever made the file.
            "tensor.cargar" => {
                self.sink(Danger::Path, &arg(0), at, &shown);
                saved(at, "un archivo")
            }
            "fs.write" | "fs.append" | "fs.replace" | "fs.write_bytes" | "tensor.guardar" | "bytes.escribir" => {
                self.sink(Danger::Path, &arg(0), at, &shown);
                self.sink_password(&arg(1), at, &shown);
                Value::default()
            }
            "fs.copy" | "fs.rename" => {
                self.sink(Danger::Path, &arg(0), at, &shown);
                self.sink(Danger::Path, &arg(1), at, &shown);
                Value::default()
            }
            // Code, or the name of a library, which also runs.
            "externo.codigo" | "externo.modulo" => {
                self.sink(Danger::Code, &arg(1), at, &shown);
                Value::default()
            }
            "os.run" => {
                self.run(args, &values, at);
                Value::default()
            }
            "os.args" => Value::of(Origin::new(Root::Source(Source::Local), at, "os.args(), lo que se escribe al ejecutar")),
            "input" => Value::of(Origin::new(Root::Source(Source::Local), at, "input(), lo que se escribe en la consola")),
            "http.get" | "http.post" | "http.put" | "http.patch" | "http.delete" | "http.request" => {
                let url = arg(usize::from(name == "http.request"));
                self.sink(Danger::Fetch, &url, at, &shown);
                Value::of(Origin::new(Root::Source(Source::Internet), at, format!("{}, la respuesta de otro sitio", shown)))
            }
            "web.serve" | "http.serve" => {
                if let Some(action) = args.get(1) {
                    self.attend(action, false);
                }
                Value::default()
            }
            "regex.is_match" | "regex.find_all" | "regex.search" | "regex.matches" | "regex.split" => {
                self.sink(Danger::Pattern, &arg(0), at, &shown);
                if name == "regex.is_match" { Value::default() } else { arg(1).flat() }
            }
            "regex.replace" => {
                self.sink(Danger::Pattern, &arg(0), at, &shown);
                arg(1).flat().joined(&arg(2).flat())
            }
            "web.escape" => all().safe_for(HTML),
            // Its text has nothing left of what it was, except how easy it is to guess.
            "crypto.sha256" | "crypto.b64_encode" | "bytes.hex" | "bytes.base64" | "bytes.base32" | "bytes.sha256" => all().safe_for(EVERYWHERE & !KEPT),
            "path.name" | "path.ext" => all().safe_for(PATH),
            "json.parse" | "csv.parse" => {
                let what = all();
                what.map(&|o| match o.root {
                    Root::Source(Source::Saved) => Origin { safe: 0, ..o.clone() },
                    _ => o.clone(),
                })
            }
            "replace" => {
                let mut out = arg(0).flat().joined(&arg(2).flat());
                match (arg(1).text.as_deref(), arg(2).text.as_deref()) {
                    (Some("'"), Some("''")) | (Some("\""), Some("\"\"")) => out = out.safe_for(SQL),
                    (Some("<"), Some(to)) if !to.contains('<') => out = out.safe_for(SCRIPT),
                    (Some("/" | "\\" | ".."), Some(to)) if !to.contains(['/', '.']) => out = out.safe_for(PATH),
                    _ => {}
                }
                out
            }
            "map" | "filter" | "sort_by" | "ordenar_por" => {
                let list = arg(0).flat();
                let out = match args.get(1).map(|a| &a.kind) {
                    Some(ExprKind::Lambda { params, body }) => {
                        let given = params.iter().map(|p| (p.clone(), list.clone())).collect();
                        self.lambda(given, body)
                    }
                    Some(ExprKind::Ident(name)) => match self.by_name.get(name).and_then(|c| c.last()).copied() {
                        Some(act) => {
                            let step = format!("pasa a {}()", plain_name(name));
                            self.apply(act, std::slice::from_ref(&list), at, &step)
                        }
                        None => list.clone(),
                    },
                    Some(ExprKind::FieldAccess { object, field }) if matches!(&object.kind, ExprKind::Ident(m) if m == "web") && field == "escape" => {
                        list.safe_for(HTML)
                    }
                    _ => list.clone(),
                };
                if name == "map" { Value { text: None, ..out } } else { list }
            }
            "reduce" | "reducir" => {
                let mut out = arg(0).flat().joined(&arg(1).flat());
                if let Some(ExprKind::Lambda { params, body }) = args.get(2).map(|a| &a.kind) {
                    let given = params.iter().map(|p| (p.clone(), out.clone())).collect();
                    out = self.lambda(given, body);
                }
                Value { text: None, ..out }
            }
            "push" => {
                if let (Some(list), Some(v)) = (args.first().and_then(root_name), values.get(1)) {
                    let (list, v) = (list.to_string(), v.flat());
                    self.assign(&list, &v, false);
                }
                Value::default()
            }
            "attempt" | "intentar" => {
                let v = arg(0);
                Value { fields: BTreeMap::from([("valor".into(), v), ("error".into(), Value::default())]), ..Value::default() }
            }
            "text" | "format" | "formatear" | "__formatear" => arg(0),
            "web.form" | "json.stringify" | "upper" | "lower" | "trim" | "split" | "join" | "slice" | "cortar" | "reverse"
            | "keys" | "claves" | "values" | "valores" | "remove" | "quitar" | "pop" | "sort" | "ordenar" | "path.join"
            | "path.parent" | "wait" | "esperar" | "crypto.b64_decode" | "canal.turno" | "sqlite.transaction" => all(),
            // The rest give numbers, yes or no, or nothing of what they receive.
            _ => Value::default(),
        }
    }

    fn run(&mut self, args: &'a [Expr], values: &[Value], at: Span) {
        let Some(program) = values.first() else {
            return;
        };
        self.sink(Danger::Program, program, at, "os.run()");
        let Some(ExprKind::List(items)) = args.get(1).map(|a| &a.kind) else {
            return;
        };
        let shell = program.text.as_deref().map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p).trim_end_matches(".exe"));
        let code_after = match shell {
            Some("sh" | "bash" | "zsh" | "dash") => "-c",
            Some("cmd") => "/c",
            Some("powershell" | "pwsh") => "-command",
            Some("python" | "python3" | "py") => "-c",
            Some("node" | "perl" | "ruby") => "-e",
            Some("php") => "-r",
            _ => "",
        };
        let mut is_code = false;
        let mut has_end = false;
        for item in items {
            let v = self.expr(item);
            if is_code {
                let danger = if matches!(code_after, "/c" | "-command") || matches!(shell, Some("sh" | "bash" | "zsh" | "dash")) {
                    Danger::Shell
                } else {
                    Danger::Code
                };
                self.sink(danger, &v, item.span, "os.run()");
                is_code = false;
                // What follows are its arguments.
                has_end = true;
                continue;
            }
            match v.text.as_deref() {
                Some("--") => has_end = true,
                Some(t) if !code_after.is_empty() && t.eq_ignore_ascii_case(code_after) => is_code = true,
                // Stuck to something written: it cannot start with '-'.
                Some(t) if !t.starts_with(HOLE) => {}
                _ if !has_end => self.sink(Danger::Option, &v, item.span, "os.run()"),
                _ => {}
            }
        }
    }

    // ---------- Dangerous places ----------

    fn sink(&mut self, danger: Danger, value: &Value, at: Span, what: &str) {
        for o in value.all() {
            self.reach(danger, o.step(at, format!("llega a {}", what)), at);
        }
    }

    fn sink_password(&mut self, value: &Value, at: Span, what: &str) {
        for o in value.all().into_iter().filter(|o| o.is_password || matches!(o.root, Root::Param { .. })) {
            self.reach(Danger::Password, o.step(at, format!("se guarda con {}", what)), at);
        }
    }

    fn reach(&mut self, danger: Danger, origin: Origin, at: Span) {
        if origin.safe & danger.needs() != 0 {
            return;
        }
        match origin.root {
            Root::Param { act, .. } => {
                let known = &mut self.summaries[act].hits;
                let is_known = known.iter().any(|h| {
                    h.danger == danger && h.at == at && h.origin.root == origin.root && h.origin.safe == origin.safe
                });
                if !is_known && known.len() < MAX_HITS {
                    known.push(Hit { danger, at, origin });
                    self.is_changed = true;
                }
            }
            Root::Source(_) => {
                if danger == Danger::Password && !origin.is_password {
                    return;
                }
                if (self.is_own)(at.file) {
                    self.hits.push(Hit { danger, at, origin });
                }
            }
        }
    }
}

fn saved(at: Span, what: &str) -> Value {
    Value::of(Origin::new(Root::Source(Source::Saved), at, format!("un dato guardado en {}", what)))
}

/// Whether a query keeps its data.
fn saves(sql: &str) -> bool {
    let first = sql.trim_start().get(..6).unwrap_or("");
    ["insert", "update", "replac"].iter().any(|k| k.eq_ignore_ascii_case(first))
}

fn kind_of(ty: Option<&Type>) -> Kind {
    match ty {
        Some(Type::Shape(name)) => match plain_name(name).as_str() {
            "Consulta" => Kind::Query,
            "Comando" => Kind::Command,
            "Tabla" => Kind::Table,
            _ => Kind::Other,
        },
        _ => Kind::Other,
    }
}
