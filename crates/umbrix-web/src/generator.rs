//! Writes a program as JavaScript. The same generator, line by line, is in
//! `compiler/generador.urx`, and the tests check that both write the same bytes.
//!
//! Each variable of Umbrix is one of JavaScript with a number after its name, so two blocks
//! never mix theirs. The ones that some inner action uses are together in an object of their
//! block (`$7.total$3`), and each action receives the object of the place where it is
//! written, which leads to the outer ones through `p`. That way `paralelo` can work on a copy
//! of them. A program without `paralelo` reaches those objects directly.
//!
//! The rules of the language are in `runtime.js`.

use std::collections::{HashMap, HashSet};
use umbrix_ast::natives::{module_names, NATIVES};
use umbrix_ast::visit::{in_effect_order, walk_expr, walk_stmts};
use umbrix_ast::{
    AssignTarget, BinaryOp, Expr, ExprKind, FieldDef, MatchPattern, Param, Stmt, StmtKind,
    TemplatePart, UnaryOp,
};
use umbrix_eval::modules::plain_name;

/// Writes a text as a JavaScript string literal.
pub fn js_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 || matches!(c, '\u{2028}' | '\u{2029}' | '<') => {
                out.push_str(&format!("\\u{:04x}", c as u32))
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Always with decimals and never with an exponent, like `text` shows them in Umbrix.
fn js_float(v: f64) -> String {
    let text = v.to_string();
    if v.is_infinite() {
        "Infinity".into()
    } else if text.contains('.') {
        text
    } else {
        text + ".0"
    }
}

fn js_names(names: &[String]) -> String {
    let items: Vec<String> = names.iter().map(|n| js_str(n)).collect();
    format!("[{}]", items.join(", "))
}

struct Var {
    js: String,
    /// Some inner action uses it, so it lives in the object of its block.
    shared: bool,
    mutable: bool,
    /// Code of the same action only sees it after its declaration; inner actions, which run
    /// later, see it always.
    declared: bool,
    /// Of an action that never changes: how many arguments it needs, and how many it takes.
    act: Option<(usize, usize)>,
    /// It holds the values of some `opciones`.
    is_options: bool,
}

struct Scope {
    vars: HashMap<String, Var>,
    /// The JavaScript variable with the object of its shared variables, if it has any.
    env: Option<String>,
    /// How many actions there are around it.
    depth: usize,
}

/// A name that a block declares: whether it changes, and what is known if it is an action
/// or some options.
struct Declared<'s> {
    name: &'s str,
    mutable: bool,
    /// It has its value before the block runs any statement.
    is_ready: bool,
    act: Option<(usize, usize)>,
}

pub struct Generator {
    counter: usize,
    natives: HashSet<&'static str>,
    /// The fields of each shape, in order.
    shapes: HashMap<String, Vec<String>>,
    scopes: Vec<Scope>,
    /// For the program and each action around the current code, the names that its inner
    /// actions use.
    shared: Vec<HashSet<String>>,
    /// The variable where each of those actions receives its outer object.
    received: Vec<String>,
    /// The objects of the outer blocks can be used by name.
    is_direct: bool,
}

/// The program, as the body of a JavaScript function.
pub fn generate(stmts: &[Stmt]) -> String {
    let mut has_tasks = false;
    walk_stmts(
        stmts,
        &mut |s| has_tasks |= matches!(s.kind, StmtKind::Spawn { .. }),
        &mut |_| {},
    );
    let mut in_values = false;
    walk_stmts(stmts, &mut |_| {}, &mut |e| {
        in_values |= matches!(e.kind, ExprKind::Spawn { .. })
    });
    let mut natives: HashSet<&'static str> = module_names().into_iter().collect();
    for native in NATIVES.iter().filter(|n| n.module.is_empty()) {
        natives.insert(native.name);
        natives.extend(native.aliases);
    }
    let mut shapes: HashMap<String, Vec<String>> = HashMap::new();
    walk_stmts(
        stmts,
        &mut |s| {
            if let StmtKind::ShapeDecl { name, fields, .. } = &s.kind {
                shapes.insert(name.clone(), fields.iter().map(|f| f.name.clone()).collect());
            }
        },
        &mut |_| {},
    );
    let mut generator = Generator {
        counter: 0,
        natives,
        shapes,
        scopes: Vec::new(),
        shared: vec![shared_names(stmts)],
        received: Vec::new(),
        is_direct: !(has_tasks || in_values),
    };
    generator.block(stmts, 1)
}

/// Whether what is inside a statement runs apart, with its own variables.
fn is_apart(s: &Stmt) -> bool {
    matches!(
        s.kind,
        StmtKind::ActDecl { .. }
            | StmtKind::Spawn { .. }
            | StmtKind::ShapeDecl { .. }
            | StmtKind::ContractDecl { .. }
            | StmtKind::EnumDecl { .. }
    )
}

/// Every name used by the actions written inside `stmts`.
fn shared_names(stmts: &[Stmt]) -> HashSet<String> {
    let mut inner_stmts: Vec<&Stmt> = Vec::new();
    let mut inner_exprs: Vec<&Expr> = Vec::new();
    walk_stmts(
        stmts,
        &mut |s| {
            if is_apart(s) {
                inner_stmts.push(s);
            }
        },
        &mut |e| {
            if matches!(e.kind, ExprKind::Lambda { .. } | ExprKind::Spawn { .. }) {
                inner_exprs.push(e);
            }
        },
    );
    let mut assigned = HashSet::new();
    let mut read = HashSet::new();
    let mut on_stmt = |s: &Stmt| {
        if let StmtKind::Assign {
            target: AssignTarget::Ident { name, .. },
            ..
        } = &s.kind
        {
            assigned.insert(name.clone());
        }
    };
    let mut on_expr = |e: &Expr| {
        if let ExprKind::Ident(name) = &e.kind {
            read.insert(name.clone());
        }
    };
    for s in inner_stmts {
        walk_stmts(std::slice::from_ref(s), &mut on_stmt, &mut on_expr);
    }
    for e in inner_exprs {
        walk_expr(e, &mut on_stmt, &mut on_expr);
    }
    read.extend(assigned);
    read
}

/// The names that the statements of a block declare in it, each one once.
fn declared_names(stmts: &[Stmt]) -> Vec<Declared<'_>> {
    let mut out: Vec<Declared> = Vec::new();
    let mut add = |name, mutable, is_ready, act| {
        match out.iter_mut().find(|d: &&mut Declared| d.name == name) {
            // Twice in one block: its value depends on the moment.
            Some(again) => (again.is_ready, again.act) = (false, None),
            None => out.push(Declared {
                name,
                mutable,
                is_ready,
                act,
            }),
        }
    };
    for s in stmts {
        match &s.kind {
            StmtKind::Binding { name, mutable, .. } => add(name, *mutable, false, None),
            StmtKind::ActDecl { name, params, .. } => {
                let required = params.iter().filter(|p| p.default.is_none()).count();
                add(name, false, true, Some((required, params.len())));
            }
            StmtKind::EnumDecl { name, .. } => add(name, false, true, None),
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
            } => {
                for name in names.iter().chain(rest) {
                    add(name, *mutable, false, None);
                }
            }
            _ => {}
        }
    }
    out
}

/// The JavaScript function that makes the objects of a shape.
fn constructor(fields: &[FieldDef]) -> String {
    let params: Vec<String> = (0..fields.len()).map(|i| format!("$${i}")).collect();
    let mut body = String::new();
    for (field, param) in fields.iter().zip(&params) {
        body.push_str(&format!(" this[{}] = {param};", js_str(&format!("${}", field.name))));
    }
    format!("function ({}) {{{body} }}", params.join(", "))
}

/// Whether an expression always gives a `bool`, or fails.
fn is_bool(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Grouping(e) => is_bool(e),
        ExprKind::Bool(_) => true,
        ExprKind::Unary { op, .. } => *op == UnaryOp::Not,
        ExprKind::Binary { op, .. } => matches!(
            op,
            BinaryOp::Eq
                | BinaryOp::Neq
                | BinaryOp::Lt
                | BinaryOp::Lte
                | BinaryOp::Gt
                | BinaryOp::Gte
                | BinaryOp::And
                | BinaryOp::Or
        ),
        _ => false,
    }
}

impl Generator {
    fn fresh(&mut self) -> String {
        self.counter += 1;
        format!("${}", self.counter)
    }

    /// A new JavaScript variable for a name of Umbrix.
    fn js_name(&mut self, name: &str) -> String {
        let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
        let name: String = plain_name(name).chars().map(plain).collect();
        name + &self.fresh()
    }

    // ---------- Variables ----------

    /// The object of the block at a position, from the code being written.
    fn env_at(&self, at: usize) -> String {
        let scope = &self.scopes[at];
        let env = scope.env.clone().expect("only asked about blocks with an object");
        let here = self.received.len();
        if self.is_direct || scope.depth == here {
            return env;
        }
        let between = self.scopes[at + 1..].iter();
        let steps = between.filter(|s| s.env.is_some() && s.depth < here).count();
        format!("{}{}", self.received[here - 1], ".p".repeat(steps))
    }

    /// The object of the closest block that has one, among the first ones.
    fn env_within(&self, count: usize) -> String {
        let closest = self.scopes[..count].iter().rposition(|s| s.env.is_some());
        closest.map_or("null".into(), |at| self.env_at(at))
    }

    fn env(&self) -> String {
        self.env_within(self.scopes.len())
    }

    /// The JavaScript of a variable in the block at a position.
    fn var(&self, at: usize, name: &str) -> String {
        let var = &self.scopes[at].vars[name];
        match var.shared {
            true => format!("{}.{}", self.env_at(at), var.js),
            false => var.js.clone(),
        }
    }

    /// The block with the variable that a name means. Before it go the ones that would hide
    /// it, but whose declaration may not have run yet.
    fn find(&self, name: &str) -> (Vec<usize>, Option<usize>) {
        let mut late = Vec::new();
        for at in (0..self.scopes.len()).rev() {
            match self.scopes[at].vars.get(name) {
                Some(v) if v.declared => return (late, Some(at)),
                Some(_) if self.scopes[at].depth < self.received.len() => late.push(at),
                _ => {}
            }
        }
        (late, None)
    }

    fn read(&self, name: &str) -> String {
        let (late, sure) = self.find(name);
        let mut code = match sure {
            Some(at) => self.var(at, name),
            None if self.natives.contains(name) => format!("__n.{name}"),
            None => format!("__undefined({})", js_str(name)),
        };
        for at in late.into_iter().rev() {
            let var = self.var(at, name);
            code = format!("({var} === undefined ? {code} : {var})");
        }
        code
    }

    /// The variable or the native that a name always means, to use it more than once.
    fn sure(&self, e: &Expr) -> Option<String> {
        let ExprKind::Ident(name) = &e.kind else {
            return None;
        };
        let (late, sure) = self.find(name);
        let is_known = sure.is_some() || self.natives.contains(name.as_str());
        (late.is_empty() && is_known).then(|| self.read(name))
    }

    /// Gives a variable of the current block its value.
    fn define(&mut self, name: &str, value: &str, mutable: bool) -> String {
        let at = self.scopes.len() - 1;
        if let Some(var) = self.scopes[at].vars.get_mut(name) {
            var.declared = true;
            var.mutable = mutable;
            if !var.shared {
                (var.act, var.is_options) = (None, false);
            }
            return format!("{} = {value};", self.var(at, name));
        }
        let js = self.js_name(name);
        let line = format!("let {js} = {value};");
        self.scopes[at].vars.insert(
            name.to_string(),
            Var {
                js,
                shared: false,
                mutable,
                declared: true,
                act: None,
                is_options: false,
            },
        );
        line
    }

    /// The variable that a line of `define` has just made. The ones that existed before are
    /// already known, or have had other values.
    fn just_made(&mut self, name: &str, line: &str) -> Option<&mut Var> {
        let vars = &mut self.scopes.last_mut().expect("inside a block").vars;
        vars.get_mut(name).filter(|_| line.starts_with("let "))
    }

    /// Gives several their values, which come in a JavaScript list.
    fn define_all(&mut self, names: &[&String], values: &str, mutable: bool) -> String {
        let list = self.fresh();
        let mut out = format!("const {list} = {values};");
        for (i, name) in names.iter().enumerate() {
            let line = self.define(name, &format!("{list}[{i}]"), mutable);
            out.push_str(&format!(" {line}"));
        }
        out
    }

    fn assign(&mut self, name: &str, value: &str) -> String {
        let (late, sure) = self.find(name);
        let Some(at) = late.first().copied().or(sure) else {
            return format!("__undefined({}, {value});", js_str(name));
        };
        if !self.scopes[at].vars[name].mutable {
            return format!("__immutable({}, {value});", js_str(name));
        }
        let var = self.var(at, name);
        match late.is_empty() {
            true => format!("{var} = {value};"),
            false => format!("{var} = __changed({value}, {var}, {});", js_str(name)),
        }
    }

    // ---------- Blocks ----------

    /// Opens a block with the variables it receives: the name, the JavaScript variable that
    /// it gets and its value, if it has to be given one. Returns the lines to start it.
    fn open(
        &mut self,
        stmts: &[Stmt],
        given: Vec<(String, String, Option<String>)>,
        level: usize,
    ) -> String {
        let ind = "  ".repeat(level);
        let shared = self.shared.last().expect("the one of the program").clone();
        let mut vars = HashMap::new();
        let mut fields = Vec::new();
        let mut lines = String::new();
        for (name, js, value) in given {
            let is_shared = shared.contains(&name);
            match (is_shared, value) {
                (true, value) => {
                    fields.push(format!("{js}: {}", value.unwrap_or_else(|| js.clone())))
                }
                (false, Some(value)) => lines.push_str(&format!("{ind}let {js} = {value};\n")),
                (false, None) => {}
            }
            let var = Var {
                js,
                shared: is_shared,
                mutable: false,
                declared: true,
                act: None,
                is_options: false,
            };
            vars.insert(name, var);
        }
        for declared in declared_names(stmts) {
            if !shared.contains(declared.name) || vars.contains_key(declared.name) {
                continue;
            }
            let js = self.js_name(declared.name);
            fields.push(format!("{js}: undefined"));
            let var = Var {
                js,
                shared: true,
                mutable: declared.mutable,
                declared: declared.is_ready,
                act: declared.act,
                is_options: declared.is_ready && declared.act.is_none(),
            };
            vars.insert(declared.name.to_string(), var);
        }
        let mut env = None;
        if !fields.is_empty() {
            let object = self.fresh();
            lines.push_str(&format!(
                "{ind}const {object} = {{ p: {}, {} }};\n",
                self.env(),
                fields.join(", ")
            ));
            env = Some(object);
        }
        self.scopes.push(Scope {
            vars,
            env,
            depth: self.received.len(),
        });
        lines
    }

    fn close(&mut self) {
        self.scopes.pop();
    }

    fn stmts(&mut self, stmts: &[Stmt], level: usize) -> String {
        let stmts = in_effect_order(stmts);
        stmts.into_iter().map(|s| self.stmt(s, level)).collect()
    }

    /// The code of a block with its own variables.
    fn block(&mut self, stmts: &[Stmt], level: usize) -> String {
        self.block_with(stmts, Vec::new(), level)
    }

    fn block_with(
        &mut self,
        stmts: &[Stmt],
        given: Vec<(String, String, Option<String>)>,
        level: usize,
    ) -> String {
        let start = self.open(stmts, given, level);
        let code = self.stmts(stmts, level);
        self.close();
        start + &code
    }

    fn braced(&mut self, stmts: &[Stmt], level: usize) -> String {
        format!("{{\n{}{}}}", self.block(stmts, level + 1), "  ".repeat(level))
    }

    /// The body of a loop that gives values to these names.
    fn turn(&mut self, names: &[(&String, &String)], body: &[Stmt], level: usize) -> String {
        let mut given = Vec::new();
        for (name, value) in names {
            let js = self.js_name(name);
            given.push((name.to_string(), js, Some(value.to_string())));
        }
        format!(
            "{{\n{}{}}}",
            self.block_with(body, given, level + 1),
            "  ".repeat(level)
        )
    }

    // ---------- Actions ----------

    /// Runs `inside` as the code of an inner action.
    fn within<T>(
        &mut self,
        shared: HashSet<String>,
        inside: impl FnOnce(&mut Self, &str) -> T,
    ) -> T {
        let received = self.fresh();
        self.received.push(received.clone());
        self.shared.push(shared);
        let out = inside(self, &received);
        self.shared.pop();
        self.received.pop();
        out
    }

    /// Runs `inside` where only the names outside any block exist: that is what the actions
    /// and the default values of a shape see.
    fn isolated<T>(&mut self, inside: impl FnOnce(&mut Self) -> T) -> T {
        let inner = self.scopes.split_off(1);
        let shared = self.shared.split_off(1);
        let received = std::mem::take(&mut self.received);
        let out = inside(self);
        self.scopes.extend(inner);
        self.shared.extend(shared);
        self.received = received;
        out
    }

    fn function(&mut self, name: &str, params: &[Param], body: &[Stmt], method: bool) -> String {
        let env = self.env();
        let given = params.iter().filter(|p| !(method && p.name == "self"));
        let given: Vec<&Param> = given.collect();
        let mut shared = shared_names(body);
        for d in given.iter().filter_map(|p| p.default.as_ref()) {
            let give = Stmt::new(StmtKind::Give(Some(d.clone())), d.span);
            shared.extend(shared_names(std::slice::from_ref(&give)));
        }
        self.within(shared, |g, received| {
            let mut names = Vec::new();
            if method {
                names.push(("self".to_string(), g.js_name("self"), None));
            }
            for p in &given {
                names.push((p.name.clone(), g.js_name(&p.name), None));
            }
            let js: Vec<String> = names.iter().map(|(_, js, _)| js.clone()).collect();
            let mut code = g.open(body, names, 2);
            // A default may use the parameters before it.
            let at = g.scopes.len() - 1;
            for p in &given {
                g.scopes[at].vars.get_mut(&p.name).expect("just added").declared = false;
            }
            for p in &given {
                if let Some(d) = &p.default {
                    let value = g.expr(d);
                    let var = g.var(at, &p.name);
                    code.push_str(&format!("    if ({var} === undefined) {var} = {value};\n"));
                }
                g.scopes[at].vars.get_mut(&p.name).expect("just added").declared = true;
            }
            code.push_str(&g.stmts(body, 2));
            g.close();
            // Every action gives something, so whoever calls it needs no check.
            let last = in_effect_order(body).last().map(|s| &s.kind);
            if !matches!(last, Some(StmtKind::Give(_))) {
                code.push_str("    return null;\n");
            }
            let required = given.iter().filter(|p| p.default.is_none()).count();
            let names: Vec<String> = given.iter().map(|p| p.name.clone()).collect();
            let js: String = js.iter().map(|js| format!(", {js}")).collect();
            format!(
                "__act({}, {}, {required}, {env}, function ({received}{js}) {{\n{code}  }})",
                js_str(&plain_name(name)),
                js_names(&names),
            )
        })
    }

    fn lambda(&mut self, params: &[String], body: &[Stmt]) -> String {
        let env = self.env();
        let shared = shared_names(body);
        let value = match body {
            [Stmt {
                kind: StmtKind::Give(Some(value)),
                ..
            }] if !params.iter().any(|p| shared.contains(p)) => Some(value),
            _ => None,
        };
        self.within(shared, |g, received| {
            let mut names = Vec::new();
            for p in params {
                names.push((p.clone(), g.js_name(p), None));
            }
            let js: String = names.iter().map(|(_, js, _)| format!(", {js}")).collect();
            let code = match value {
                Some(value) => {
                    g.open(&[], names, 2);
                    let code = format!("({})", g.expr(value));
                    g.close();
                    code
                }
                None => {
                    let mut code = g.block_with(body, names, 2);
                    let last = in_effect_order(body).last().map(|s| &s.kind);
                    if !matches!(last, Some(StmtKind::Give(_))) {
                        code.push_str("    return null;\n");
                    }
                    format!("{{\n{code}  }}")
                }
            };
            format!(
                "__act(\"<lambda>\", {}, {}, {env}, ({received}{js}) => {code})",
                js_names(params),
                params.len()
            )
        })
    }

    /// A background task, which works on a copy of the variables it can see.
    fn task(&mut self, body: &[Stmt], level: usize, is_alone: bool) -> String {
        let env = self.env();
        self.within(shared_names(body), |g, received| {
            format!(
                "__spawn({env}, ({received}) => {{\n{}{}}}, {is_alone})",
                g.block(body, level + 1),
                "  ".repeat(level)
            )
        })
    }

    /// `{ nombre: accion }`, whose actions receive `self` first.
    fn methods<'m>(
        &mut self,
        methods: impl Iterator<Item = (&'m String, &'m [Param], &'m [Stmt])>,
    ) -> String {
        let methods: Vec<String> = methods
            .map(|(name, params, body)| {
                format!("{}: {}", js_str(name), self.function(name, params, body, true))
            })
            .collect();
        format!("{{{}}}", methods.join(", "))
    }

    /// `[nombre]` or `[nombre, (objeto) => valor]` for each field.
    fn fields(&mut self, fields: &[FieldDef]) -> String {
        let fields: Vec<String> = fields
            .iter()
            .map(|f| match &f.default {
                None => format!("[{}]", js_str(&f.name)),
                Some(d) => {
                    let give = Stmt::new(StmtKind::Give(Some(d.clone())), d.span);
                    let shared = shared_names(std::slice::from_ref(&give));
                    self.within(shared, |g, received| {
                        format!("[{}, ({received}) => ({})]", js_str(&f.name), g.expr(d))
                    })
                }
            })
            .collect();
        format!("[{}]", fields.join(", "))
    }

    // ---------- Statements ----------

    fn stmt(&mut self, stmt: &Stmt, level: usize) -> String {
        format!("{}{}\n", "  ".repeat(level), self.stmt_code(stmt, level))
    }

    fn stmt_code(&mut self, stmt: &Stmt, level: usize) -> String {
        match &stmt.kind {
            StmtKind::Binding {
                name,
                mutable,
                value,
                ..
            } => {
                let value = self.expr(value);
                self.define(name, &value, *mutable)
            }
            StmtKind::DestructureMap {
                names,
                rest,
                mutable,
                value,
            } => {
                let keys: Vec<String> = names.iter().map(|n| plain_name(n)).collect();
                let value = self.expr(value);
                let values = format!("__openMap({value}, {}, {})", js_names(&keys), rest.is_some());
                let names: Vec<&String> = names.iter().chain(rest).collect();
                self.define_all(&names, &values, *mutable)
            }
            StmtKind::DestructureList {
                names,
                rest,
                mutable,
                value,
            } => {
                let value = self.expr(value);
                let values = format!("__openList({value}, {}, {})", names.len(), rest.is_some());
                let names: Vec<&String> = names.iter().chain(rest).collect();
                self.define_all(&names, &values, *mutable)
            }
            // The value is evaluated before the target, like the interpreter does.
            StmtKind::Assign { target, value } => {
                let value = self.expr(value);
                match target {
                    AssignTarget::Ident { name, .. } => self.assign(name, &value),
                    AssignTarget::Index { object, index, .. } => {
                        format!("__setIndex({value}, {}, {});", self.expr(object), self.expr(index))
                    }
                    AssignTarget::Field { object, field, .. } => {
                        let (v, at) = (self.fresh(), self.fresh());
                        let object = self.expr(object);
                        let key = js_str(&format!("${field}"));
                        format!(
                            "{{ const {v} = {value}, {at} = {object}; if ({at}?.[{key}] !== undefined) {at}[{key}] = {v}; else __setField({v}, {at}, {}); }}",
                            js_str(field)
                        )
                    }
                }
            }
            StmtKind::ActDecl {
                name, params, body, ..
            } => {
                let act = self.function(name, params, body, false);
                let line = self.define(name, &act, false);
                let required = params.iter().filter(|p| p.default.is_none()).count();
                if let Some(var) = self.just_made(name, &line) {
                    var.act = Some((required, params.len()));
                }
                line
            }
            StmtKind::EnumDecl { name, variants, .. } => {
                let variants: Vec<String> = variants
                    .iter()
                    .map(|v| {
                        let fields = self.isolated(|g| g.fields(&v.fields));
                        format!("[{}, {fields}]", js_str(&v.name))
                    })
                    .collect();
                let env = self.isolated(|g| g.env());
                let options =
                    format!("__options({}, [{}], {env})", js_str(name), variants.join(", "));
                let line = self.define(name, &options, false);
                if let Some(var) = self.just_made(name, &line) {
                    var.is_options = true;
                }
                line
            }
            StmtKind::ShapeDecl {
                name,
                contracts,
                fields,
                methods,
                ..
            } => self.isolated(|g| {
                let make = constructor(fields);
                let fields = g.fields(fields);
                let methods = methods.iter();
                let methods =
                    g.methods(methods.map(|m| (&m.name, &m.params[..], &m.body[..])));
                format!(
                    "__shape({}, {fields}, {methods}, {}, {}, {make});",
                    js_str(name),
                    js_names(contracts),
                    g.env()
                )
            }),
            StmtKind::ContractDecl { name, methods } => self.isolated(|g| {
                let provided = methods
                    .iter()
                    .filter_map(|m| Some((&m.name, &m.params[..], m.body.as_deref()?)));
                format!("__contracts.set({}, {});", js_str(name), g.methods(provided))
            }),
            StmtKind::Try {
                body,
                error,
                handler,
            } => {
                let caught = self.fresh();
                let body = self.braced(body, level);
                let mut given = Vec::new();
                if let Some(name) = error {
                    let js = self.js_name(name);
                    given.push((name.clone(), js, Some(format!("__message({caught})"))));
                }
                format!(
                    "try {body} catch ({caught}) {{\n{}{}}}",
                    self.block_with(handler, given, level + 1),
                    "  ".repeat(level)
                )
            }
            StmtKind::Use { .. } => String::new(),
            StmtKind::Spawn { body } => format!("{};", self.task(body, level, true)),
            StmtKind::Give(Some(e)) => format!("return {};", self.expr(e)),
            StmtKind::Give(None) => "return null;".into(),
            StmtKind::Say(e) => format!("__say({});", self.expr(e)),
            StmtKind::When {
                condition,
                then_branch,
                else_branch,
            } => self.branches(condition, then_branch, else_branch.as_deref(), level),
            StmtKind::Match { subject, arms } => {
                let ind = "  ".repeat(level);
                let (value, label) = (self.fresh(), self.fresh());
                let subject = self.expr(subject);
                let mut out = format!("const {value} = {subject};\n{ind}{label}: {{\n");
                for arm in arms {
                    let start = self.open_pattern(&arm.pattern, level + 2);
                    let test = self.arm(&arm.pattern, arm.guard.as_ref(), &value);
                    out.push_str(&format!(
                        "{ind}  {{\n{start}{ind}    if ({test}) {{\n{}{ind}      break {label};\n{ind}    }}\n{ind}  }}\n",
                        self.block(&arm.body, level + 3)
                    ));
                    self.close();
                }
                format!("{out}{ind}}}")
            }
            StmtKind::LoopTimes { count, body } => {
                let (i, n) = (self.fresh(), self.fresh());
                format!(
                    "for (let {i} = 0n, {n} = __times({}); {i} < {n}; {i}++) {}",
                    self.expr(count),
                    self.braced(body, level)
                )
            }
            StmtKind::LoopWhile { condition, body } => format!(
                "while ({}) {}",
                self.condition(condition, "bucle mientras"),
                self.braced(body, level)
            ),
            StmtKind::LoopIn {
                var,
                value_var: Some(value_var),
                iterable,
                body,
            } => {
                let (key, value) = (self.fresh(), self.fresh());
                format!(
                    "for (const [{key}, {value}] of __pairs({})) {}",
                    self.expr(iterable),
                    self.turn(&[(var, &key), (value_var, &value)], body, level)
                )
            }
            StmtKind::LoopIn {
                var,
                value_var: None,
                iterable,
                body,
            } => {
                let item = self.fresh();
                let head = self.walk(iterable, &item);
                format!("for ({head}) {}", self.turn(&[(var, &item)], body, level))
            }
            StmtKind::Stop => "break;".into(),
            StmtKind::Skip => "continue;".into(),
            StmtKind::ExprStmt(e) => format!("{};", self.expr(e)),
        }
    }

    /// What goes between the parentheses of the `for` of a loop. The numbers of a range
    /// come one by one, without making a list.
    fn walk(&mut self, iterable: &Expr, item: &str) -> String {
        match &iterable.kind {
            ExprKind::Grouping(e) => self.walk(e, item),
            ExprKind::Binary {
                left,
                op: BinaryOp::Range,
                right,
            } => {
                let end = self.fresh();
                let (from, to) = (self.expr(left), self.expr(right));
                format!("let {item} = {from}, {end} = __end({item}, {to}); {item} < {end}; {item}++")
            }
            ExprKind::Call { callee, args } if self.is_range(callee, args) => {
                let (to, step, end) = (self.fresh(), self.fresh(), self.fresh());
                let args: Vec<String> = args.iter().map(|a| self.expr(a)).collect();
                let with_end = args.get(3).map_or("false", String::as_str);
                format!(
                    "let {item} = {}, {to} = {}, {step} = {}, {end} = __last({item}, {to}, {step}, {with_end}); {step} > 0n ? {item} < {end} : {item} > {end}; {item} += {step}",
                    args[0], args[1], args[2]
                )
            }
            _ => format!("const {item} of __iter({})", self.expr(iterable)),
        }
    }

    /// `a..=b` or `a..b paso c`, as the parser writes them.
    fn is_range(&self, callee: &Expr, args: &[Expr]) -> bool {
        matches!(&callee.kind, ExprKind::Ident(name) if name == "__rango") && args.len() >= 3
    }

    fn condition(&mut self, e: &Expr, place: &str) -> String {
        let code = self.expr(e);
        match is_bool(e) {
            true => code,
            false => format!("__cond({code}, {})", js_str(place)),
        }
    }

    fn branches(
        &mut self,
        condition: &Expr,
        then_branch: &[Stmt],
        else_branch: Option<&[Stmt]>,
        level: usize,
    ) -> String {
        let mut out = format!(
            "if ({}) {}",
            self.condition(condition, "si"),
            self.braced(then_branch, level)
        );
        match else_branch {
            None => {}
            // `sino si` stays at the same level: there may be hundreds in a row.
            Some([Stmt {
                kind:
                    StmtKind::When {
                        condition,
                        then_branch,
                        else_branch,
                    },
                ..
            }]) => {
                let next = self.branches(condition, then_branch, else_branch.as_deref(), level);
                out.push_str(&format!(" else {next}"));
            }
            Some(other) => out.push_str(&format!(" else {}", self.braced(other, level))),
        }
        out
    }

    // ---------- Patterns ----------

    /// Opens the block of a case, with the names of its pattern.
    fn open_pattern(&mut self, pattern: &MatchPattern, level: usize) -> String {
        let mut given: Vec<(String, String, Option<String>)> = Vec::new();
        for name in pattern.bindings() {
            if !given.iter().any(|(n, ..)| n == name) {
                let js = self.js_name(name);
                given.push((name.to_string(), js, Some("undefined".into())));
            }
        }
        self.open(&[], given, level)
    }

    /// The JavaScript condition of a case.
    fn arm(&mut self, pattern: &MatchPattern, guard: Option<&Expr>, value: &str) -> String {
        let test = self.pattern(pattern, value);
        match guard {
            Some(g) => format!("{test} && {}", self.condition(g, "segun")),
            None => test,
        }
    }

    fn bind(&self, name: &str, at: &str) -> String {
        format!("({} = {at}, true)", self.var(self.scopes.len() - 1, name))
    }

    /// `at` is an expression that reads the part of the value being tested.
    fn pattern(&mut self, pattern: &MatchPattern, at: &str) -> String {
        match pattern {
            MatchPattern::Wildcard => "true".into(),
            MatchPattern::Bind { name, .. } => self.bind(name, at),
            MatchPattern::Expr(e) => match &e.kind {
                ExprKind::Binary {
                    left,
                    op: op @ (BinaryOp::Range | BinaryOp::UpTo),
                    right,
                } => format!(
                    "__within({at}, {}, {}, {})",
                    self.expr(left),
                    self.expr(right),
                    *op == BinaryOp::UpTo
                ),
                _ => format!("__is({at}, {})", self.expr(e)),
            },
            MatchPattern::Variant { path, args, .. } => {
                let first = format!("__isVariant({at}, {}, {})", self.expr(path), args.len());
                let parts = args.iter().enumerate();
                self.all_of(first, parts.map(|(i, p)| (p, format!("{at}.values[{i}]"))))
            }
            MatchPattern::List { items, rest, .. } => {
                let first = format!("__isList({at}, {}, {})", items.len(), rest.is_some());
                let parts = items.iter().enumerate();
                let mut out = self.all_of(first, parts.map(|(i, p)| (p, format!("{at}[{i}]"))));
                if let Some(Some(name)) = rest {
                    let others = format!("{at}.slice({})", items.len());
                    out.push_str(&format!(" && {}", self.bind(name, &others)));
                }
                out
            }
            MatchPattern::Map { fields, .. } => {
                let keys: Vec<String> = fields.iter().map(|(k, _)| k.clone()).collect();
                let first = format!("__hasKeys({at}, {})", js_names(&keys));
                let parts = fields.iter();
                let read = |k: &String| format!("__entry({at}, {})", js_str(k));
                self.all_of(first, parts.map(|(k, p)| (p, read(k))))
            }
            MatchPattern::Any(options) => {
                let options: Vec<String> =
                    options.iter().map(|p| self.pattern(p, at)).collect();
                format!("({})", options.join(" || "))
            }
        }
    }

    /// The first condition and the one of each part of the value.
    fn all_of<'p>(
        &mut self,
        first: String,
        parts: impl Iterator<Item = (&'p MatchPattern, String)>,
    ) -> String {
        let mut out = first;
        for (pattern, at) in parts {
            out.push_str(" && ");
            out.push_str(&self.pattern(pattern, &at));
        }
        out
    }

    // ---------- Expressions ----------

    fn expr(&mut self, expr: &Expr) -> String {
        match &expr.kind {
            ExprKind::If {
                condition,
                then_value,
                else_value,
            } => format!(
                "({} ? {} : {})",
                self.condition(condition, "si"),
                self.expr(then_value),
                self.expr(else_value)
            ),
            ExprKind::Match { subject, arms } => {
                let subject = self.expr(subject);
                let value = self.fresh();
                let mut out = format!("(({value}) => {{\n");
                for arm in arms {
                    let start = self.open_pattern(&arm.pattern, 3);
                    let test = self.arm(&arm.pattern, arm.guard.as_ref(), &value);
                    let result = self.expr(&arm.value);
                    self.close();
                    out.push_str(&format!(
                        "    {{\n{start}      if ({test}) return {result};\n    }}\n"
                    ));
                }
                format!("{out}    return __noCase({value});\n  }})({subject})")
            }
            ExprKind::Null => "null".into(),
            ExprKind::Spread(_) | ExprKind::Named { .. } => {
                "__fail(\"Esto solo puede usarse entre los argumentos de una llamada\")".into()
            }
            ExprKind::OptionalField { object, field } => {
                format!("__optional({}, {})", self.expr(object), js_str(field))
            }
            ExprKind::Spawn { body } => self.task(body, 2, false),
            // Integers are BigInt and decimals are Number, which keeps both types apart.
            ExprKind::Int(v) => format!("{}n", v),
            ExprKind::Float(v) => js_float(*v),
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Text(s) => js_str(s),
            ExprKind::Template(parts) => {
                let parts: Vec<String> = parts
                    .iter()
                    .map(|p| match p {
                        TemplatePart::Literal(s) => js_str(s),
                        TemplatePart::Expr(e) => format!("__text({})", self.expr(e)),
                    })
                    .collect();
                match parts.len() {
                    0 => "\"\"".into(),
                    _ => format!("({})", parts.join(" + ")),
                }
            }
            ExprKind::Ident(name) => self.read(name),
            ExprKind::Placeholder => {
                "__fail(\"El comodín '_' solo puede usarse dentro de un pipeline '|>' o un 'segun'\")"
                    .into()
            }
            ExprKind::List(items) => format!("[{}]", self.items(items)),
            ExprKind::Map(entries) => format!("new Map([{}])", self.entries(entries)),
            ExprKind::Lambda { params, body } => self.lambda(params, body),
            ExprKind::ShapeInit { name, fields } => self.shape(name, fields),
            ExprKind::FieldAccess { object, field } => self.field(object, field),
            ExprKind::Rescue { expr, fallback } => match &expr.kind {
                // A missing key is usual here: no error is made just to discard it.
                ExprKind::Index { object, index } => format!(
                    "__orAt(() => ({}), () => ({}), () => ({}))",
                    self.expr(object),
                    self.expr(index),
                    self.expr(fallback)
                ),
                _ => format!(
                    "__rescue(() => ({}), () => ({}))",
                    self.expr(expr),
                    self.expr(fallback)
                ),
            },
            ExprKind::Bridge { lang, .. } => format!(
                "__missing({})",
                js_str(&format!("'puente {}'", lang))
            ),
            ExprKind::Unary { op, operand } => {
                let value = self.expr(operand);
                match op {
                    UnaryOp::Neg => format!("__neg({value})"),
                    UnaryOp::Not if is_bool(operand) => format!("(!{value})"),
                    UnaryOp::Not => format!("__not({value})"),
                }
            }
            ExprKind::Binary { left, op, right } => self.binary(left, *op, right),
            ExprKind::Call { callee, args } => self.call(callee, args),
            ExprKind::Index { object, index } => {
                format!("__index({}, {})", self.expr(object), self.expr(index))
            }
            ExprKind::Grouping(e) => self.expr(e),
        }
    }

    fn shape(&mut self, name: &str, fields: &[(String, Expr)]) -> String {
        let given = fields.iter().map(|(k, _)| k);
        // With all its fields in order there is nothing to complete.
        let is_whole = self.shapes.get(name).is_some_and(|all| all.iter().eq(given))
            && !fields.iter().any(|(_, e)| matches!(e.kind, ExprKind::Spread(_)));
        let mut values = Vec::new();
        for (key, e) in fields {
            values.push(match &e.kind {
                ExprKind::Spread(inner) => format!("...__spreadShape({})", self.expr(inner)),
                _ if is_whole => self.expr(e),
                _ => format!("{}: {}", js_str(&format!("${key}")), self.expr(e)),
            });
        }
        let (name, values) = (js_str(name), values.join(", "));
        match is_whole {
            true => format!("new (__shapes.get({name}).make)({values})"),
            false => format!("__newShape({name}, {{ {values} }})"),
        }
    }

    fn field(&mut self, object: &Expr, field: &str) -> String {
        let key = js_str(&format!("${field}"));
        let field = js_str(field);
        let Some(code) = self.sure(object) else {
            let object = self.expr(object);
            let name = self.fresh();
            return format!("(({name}) => {name}?.[{key}] ?? __field({name}, {field}))({object})");
        };
        let ExprKind::Ident(name) = &object.kind else {
            unreachable!("only names are sure");
        };
        // The modules of the runtime and the options are maps.
        let is_map = self.find(name).1.is_none_or(|at| self.scopes[at].vars[name].is_options);
        match is_map {
            true => format!("__field({code}, {field})"),
            false => format!("({code}?.[{key}] ?? __field({code}, {field}))"),
        }
    }

    fn binary(&mut self, left: &Expr, op: BinaryOp, right: &Expr) -> String {
        let (l, r) = (self.expr(left), self.expr(right));
        let side = |code: String, e: &Expr, op: &str| match is_bool(e) {
            true => code,
            false => format!("__bool({code}, \"{op}\")"),
        };
        match op {
            BinaryOp::And => format!("({} && {})", side(l, left, "&&"), side(r, right, "&&")),
            BinaryOp::Or => format!("({} || {})", side(l, left, "||"), side(r, right, "||")),
            BinaryOp::Eq => format!("__same({l}, {r})"),
            BinaryOp::Neq => format!("(!__same({l}, {r}))"),
            BinaryOp::Range | BinaryOp::UpTo => format!("__rangeList({l}, {r})"),
            BinaryOp::Add => format!("__add({l}, {r})"),
            BinaryOp::Sub => format!("__sub({l}, {r})"),
            BinaryOp::Mul => format!("__mul({l}, {r})"),
            BinaryOp::Div => format!("__div({l}, {r})"),
            BinaryOp::Mod => format!("__mod({l}, {r})"),
            BinaryOp::Lt => format!("__less({l}, {r})"),
            BinaryOp::Lte => format!("__lessEq({l}, {r})"),
            BinaryOp::Gt => format!("__more({l}, {r})"),
            BinaryOp::Gte => format!("__moreEq({l}, {r})"),
        }
    }

    fn call(&mut self, callee: &Expr, args: &[Expr]) -> String {
        let is_named = |a: &&Expr| matches!(a.kind, ExprKind::Named { .. });
        if args.iter().any(|a| is_named(&a)) {
            let callee = self.expr(callee);
            let (named, plain): (Vec<&Expr>, Vec<&Expr>) = args.iter().partition(is_named);
            let plain: Vec<String> = plain.iter().map(|a| self.item(a)).collect();
            let named: Vec<String> = named
                .iter()
                .filter_map(|a| match &a.kind {
                    ExprKind::Named { name, value } => {
                        Some(format!("[{}, {}]", js_str(name), self.expr(value)))
                    }
                    _ => None,
                })
                .collect();
            return format!(
                "__callNamed({callee}, [{}], [{}])",
                plain.join(", "),
                named.join(", ")
            );
        }
        let has_spread = args.iter().any(|a| matches!(a.kind, ExprKind::Spread(_)));
        // There is a function of the runtime for each of the usual numbers of arguments.
        let arity = match args.len() {
            n @ 0..=2 if !has_spread => n.to_string(),
            _ => String::new(),
        };
        if let ExprKind::FieldAccess { object, field } = &callee.kind {
            let method = |at: &str| {
                let key = js_str(&format!("${field}"));
                format!("{at}?.def?.m?.[{key}] ?? __member({at}, {})", js_str(field))
            };
            // The object is used twice, so anything but a variable gets a name first.
            if let Some(object) = self.sure(object) {
                let args = self.rest_args(args);
                return format!("__invoke{arity}({}, {object}{args})", method(&object));
            }
            let object = self.expr(object);
            let name = self.fresh();
            let args = self.rest_args(args);
            return format!("(({name}) => __invoke{arity}({}, {name}{args}))({object})", method(&name));
        }
        if let Some(code) = self.sure(callee) {
            let ExprKind::Ident(name) = &callee.kind else {
                unreachable!("only names are sure");
            };
            match self.find(name).1 {
                None => return format!("({code}.fn({}) ?? null)", self.items(args)),
                Some(at) => {
                    let act = self.scopes[at].vars[name].act;
                    let fits = |(least, most)| (least..=most).contains(&args.len());
                    if act.is_some_and(fits) && !has_spread {
                        let env = self.env_within(at + 1);
                        return format!("{code}.fn({env}{})", self.rest_args(args));
                    }
                }
            }
        }
        format!("__do{arity}({}{})", self.expr(callee), self.rest_args(args))
    }

    /// Arguments that follow another one.
    fn rest_args(&mut self, args: &[Expr]) -> String {
        args.iter().map(|a| format!(", {}", self.item(a))).collect()
    }

    fn items(&mut self, items: &[Expr]) -> String {
        let items: Vec<String> = items.iter().map(|e| self.item(e)).collect();
        items.join(", ")
    }

    fn item(&mut self, e: &Expr) -> String {
        match &e.kind {
            ExprKind::Spread(inner) => format!("...__spread({})", self.expr(inner)),
            _ => self.expr(e),
        }
    }

    fn entries(&mut self, items: &[(String, Expr)]) -> String {
        let items: Vec<String> = items
            .iter()
            .map(|(k, e)| match &e.kind {
                ExprKind::Spread(inner) => format!("...__spreadMap({})", self.expr(inner)),
                _ => format!("[{}, {}]", js_str(k), self.expr(e)),
            })
            .collect();
        items.join(", ")
    }
}
