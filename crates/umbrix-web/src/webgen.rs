//! `umbrix build --web`: turns a program into one self-contained HTML page.
//!
//! Statements become JavaScript control flow, while values and scopes go through the
//! small runtime in `runtime.js`, which reproduces the interpreter's rules (64-bit
//! integers, immutable bindings, rescues, shapes...).

use umbrix_ast::visit::walk_stmts;
use umbrix_ast::{
    AssignTarget, BinaryOp, Expr, ExprKind, MatchPattern, Param, Program, Stmt, StmtKind,
    TemplatePart, UnaryOp,
};
use umbrix_eval::stdlib::escape_html;

const RUNTIME: &str = include_str!("runtime.js");
const PAGE: &str = include_str!("page.html");

pub struct Page {
    pub html: String,
    /// Native functions the program mentions that a browser cannot provide.
    pub unavailable: Vec<String>,
}

pub fn build_page(program: &Program, title: &str) -> Page {
    let mut gen = Generator::default();
    let body = gen.block(&program.stmts, "$0", 1);
    let script = format!(
        "{}\n__run(async function () {{\n{}}});\n",
        RUNTIME.trim_end(),
        body
    );
    // Each placeholder is replaced once, so program text containing one stays intact.
    let mut html = String::new();
    let mut rest = PAGE;
    for (mark, value) in [
        ("@@TITLE@@", escape_html(title)),
        // Inside <script> only these sequences could end or alter the element.
        (
            "@@SCRIPT@@",
            script.replace("</", "<\\/").replace("<!--", "<\\!--"),
        ),
    ] {
        let (before, after) = rest.split_once(mark).expect("placeholder in page.html");
        html.push_str(before);
        html.push_str(&value);
        rest = after;
    }
    html.push_str(rest);
    Page {
        html,
        unavailable: unavailable_natives(program),
    }
}

fn unavailable_natives(program: &Program) -> Vec<String> {
    let mut found = Vec::new();
    walk_stmts(&program.stmts, &mut |_| {}, &mut |e| {
        let name = match &e.kind {
            ExprKind::Bridge { lang, .. } => format!("bridge {}", lang),
            ExprKind::FieldAccess { object, field } => match &object.kind {
                ExprKind::Ident(module) => match (module.as_str(), field.as_str()) {
                    ("fs" | "sqlite", _)
                    | ("os", "env" | "exit" | "cwd" | "notify" | "launch_window")
                    | ("web" | "http", "serve")
                    | ("web", "file")
                    | ("time", "sleep")
                    | ("crypto", "sha256_file" | "hash_password" | "verify_password") => {
                        format!("{}.{}", module, field)
                    }
                    _ => return,
                },
                _ => return,
            },
            _ => return,
        };
        if !found.contains(&name) {
            found.push(name);
        }
    });
    found
}

/// Writes a text as a JavaScript string literal.
fn js_str(s: &str) -> String {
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

fn js_names(names: &[String]) -> String {
    let items: Vec<String> = names.iter().map(|n| js_str(n)).collect();
    format!("[{}]", items.join(", "))
}

/// `env` is always the JavaScript variable that holds the current scope.
#[derive(Default)]
struct Generator {
    counter: usize,
}

impl Generator {
    fn fresh(&mut self) -> String {
        self.counter += 1;
        format!("${}", self.counter)
    }

    fn block(&mut self, stmts: &[Stmt], env: &str, level: usize) -> String {
        stmts.iter().map(|s| self.stmt(s, env, level)).collect()
    }

    /// A braced block with its own scope.
    fn scoped(&mut self, stmts: &[Stmt], env: &str, level: usize) -> String {
        let inner = self.fresh();
        let ind = "  ".repeat(level);
        format!(
            "{{\n{ind}  const {inner} = __scope({env});\n{}{ind}}}",
            self.block(stmts, &inner, level + 1)
        )
    }

    fn function(&mut self, name: &str, params: &[Param], body: &[Stmt], env: &str) -> String {
        let inner = self.fresh();
        let names: Vec<String> = params.iter().map(|p| p.name.clone()).collect();
        // Default values are functions of the call's scope, where the earlier ones exist.
        let defaults: Vec<String> = params
            .iter()
            .filter_map(|p| p.default.as_ref())
            .map(|d| {
                let scope = self.fresh();
                format!("({scope}) => ({})", self.expr(d, &scope))
            })
            .collect();
        format!(
            "__act({}, {}, {env}, function ({inner}) {{\n{}  }}, [{}])",
            js_str(name),
            js_names(&names),
            self.block(body, &inner, 2),
            defaults.join(", ")
        )
    }

    fn stmt(&mut self, stmt: &Stmt, env: &str, level: usize) -> String {
        let ind = "  ".repeat(level);
        let line = match &stmt.kind {
            StmtKind::Binding {
                name,
                mutable,
                value,
                ..
            } => format!(
                "__def({env}, {}, {}, {mutable});",
                js_str(name),
                self.expr(value, env)
            ),
            StmtKind::DestructureMap {
                names,
                mutable,
                value,
            } => format!(
                "__defFields({env}, {}, {}, {mutable});",
                js_names(names),
                self.expr(value, env)
            ),
            StmtKind::DestructureList {
                names,
                mutable,
                value,
            } => format!(
                "__defItems({env}, {}, {}, {mutable});",
                js_names(names),
                self.expr(value, env)
            ),
            // The value is evaluated before the target, like the interpreter does.
            StmtKind::Assign { target, value } => {
                let value = self.expr(value, env);
                match target {
                    AssignTarget::Ident { name, .. } => {
                        format!("__assign({env}, {}, {value});", js_str(name))
                    }
                    AssignTarget::Index { object, index, .. } => format!(
                        "__setIndex({value}, {}, {});",
                        self.expr(object, env),
                        self.expr(index, env)
                    ),
                    AssignTarget::Field { object, field, .. } => format!(
                        "__setField({value}, {}, {});",
                        self.expr(object, env),
                        js_str(field)
                    ),
                }
            }
            StmtKind::ActDecl {
                name, params, body, ..
            } => format!(
                "__def({env}, {}, {}, false);",
                js_str(name),
                self.function(name, params, body, env)
            ),
            StmtKind::EnumDecl { name, variants } => format!(
                "__def({env}, {name}, new Map({}.map((v) => [v, new __Variant({name}, v)])), false);",
                js_names(variants),
                name = js_str(name),
            ),
            StmtKind::ShapeDecl {
                name,
                fields,
                methods,
            } => {
                let fields: Vec<String> = fields
                    .iter()
                    .map(|f| match &f.default {
                        None => format!("[{}]", js_str(&f.name)),
                        Some(d) => format!("[{}, () => ({})]", js_str(&f.name), self.expr(d, "$0")),
                    })
                    .collect();
                let methods: Vec<String> = methods
                    .iter()
                    .map(|m| {
                        let params: Vec<Param> = m
                            .params
                            .iter()
                            .filter(|p| p.name != "self")
                            .cloned()
                            .collect();
                        let scope = self.fresh();
                        format!(
                            "{}: ({scope}) => {}",
                            js_str(&m.name),
                            self.function(&m.name, &params, &m.body, &scope)
                        )
                    })
                    .collect();
                format!(
                    "__shape({}, [{}], {{{}}});",
                    js_str(name),
                    fields.join(", "),
                    methods.join(", ")
                )
            }
            StmtKind::Use { .. } => String::new(),
            StmtKind::Spawn { body } => {
                format!("__spawn({env}, {}, true);", self.task(body, level))
            }
            StmtKind::Give(Some(e)) => format!("return {};", self.expr(e, env)),
            StmtKind::Give(None) => "return __void;".into(),
            StmtKind::Say(e) => format!("__say({});", self.expr(e, env)),
            StmtKind::When {
                condition,
                then_branch,
                else_branch,
            } => {
                let mut out = format!(
                    "if (__cond({}, \"when\")) {}",
                    self.expr(condition, env),
                    self.scoped(then_branch, env, level)
                );
                if let Some(b) = else_branch {
                    out.push_str(&format!(" else {}", self.scoped(b, env, level)));
                }
                out
            }
            StmtKind::Match { subject, arms } => {
                let value = self.fresh();
                let mut out = format!("const {value} = {};\n{ind}", self.expr(subject, env));
                for (i, arm) in arms.iter().enumerate() {
                    if i > 0 {
                        out.push_str(" else ");
                    }
                    let body = self.scoped(&arm.body, env, level);
                    match &arm.pattern {
                        MatchPattern::Expr(e) => {
                            let pat = self.expr(e, env);
                            out.push_str(&format!("if (__eq({value}, {pat})) {body}"));
                        }
                        MatchPattern::Wildcard => {
                            out.push_str(&body);
                            break;
                        }
                    }
                }
                out
            }
            StmtKind::LoopTimes { count, body } => {
                let (i, n) = (self.fresh(), self.fresh());
                format!(
                    "for (let {i} = 0n, {n} = __times({}); {i} < {n}; {i}++) {}",
                    self.expr(count, env),
                    self.scoped(body, env, level)
                )
            }
            StmtKind::LoopWhile { condition, body } => format!(
                "while (__cond({}, \"loop while\")) {}",
                self.expr(condition, env),
                self.scoped(body, env, level)
            ),
            StmtKind::LoopIn {
                var,
                value_var: Some(value_var),
                iterable,
                body,
            } => {
                let (key, value, inner) = (self.fresh(), self.fresh(), self.fresh());
                format!(
                    "for (const [{key}, {value}] of __pairs({})) {{\n{ind}  const {inner} = __scope({env});\n{ind}  __def({inner}, {}, {key}, false);\n{ind}  __def({inner}, {}, {value}, false);\n{}{ind}}}",
                    self.expr(iterable, env),
                    js_str(var),
                    js_str(value_var),
                    self.block(body, &inner, level + 1)
                )
            }
            StmtKind::LoopIn {
                var,
                value_var: None,
                iterable,
                body,
            } => {
                let (item, inner) = (self.fresh(), self.fresh());
                let mut source = iterable;
                while let ExprKind::Grouping(e) = &source.kind {
                    source = e;
                }
                let items = match &source.kind {
                    ExprKind::Binary {
                        left,
                        op: BinaryOp::Range,
                        right,
                    } => format!(
                        "__range({}, {})",
                        self.expr(left, env),
                        self.expr(right, env)
                    ),
                    _ => format!("__iter({})", self.expr(source, env)),
                };
                format!(
                    "for (const {item} of {items}) {{\n{ind}  const {inner} = __scope({env});\n{ind}  __def({inner}, {}, {item}, false);\n{}{ind}}}",
                    js_str(var),
                    self.block(body, &inner, level + 1)
                )
            }
            StmtKind::Stop => "break;".into(),
            StmtKind::Skip => "continue;".into(),
            StmtKind::ExprStmt(e) => format!("{};", self.expr(e, env)),
        };
        format!("{ind}{line}\n")
    }

    /// Body of a background task, as a function of its own scope.
    fn task(&mut self, body: &[Stmt], level: usize) -> String {
        let inner = self.fresh();
        format!(
            "({inner}) => {{\n{}{}}}",
            self.block(body, &inner, level + 1),
            "  ".repeat(level)
        )
    }

    fn expr(&mut self, expr: &Expr, env: &str) -> String {
        match &expr.kind {
            ExprKind::If {
                condition,
                then_value,
                else_value,
            } => format!(
                "(__cond({}, \"when\") ? {} : {})",
                self.expr(condition, env),
                self.expr(then_value, env),
                self.expr(else_value, env)
            ),
            ExprKind::Match { subject, arms } => {
                let subject = self.expr(subject, env);
                let value = self.fresh();
                let mut out = format!("(({value}) => ");
                let mut open = true;
                for (pattern, result) in arms {
                    let result = self.expr(result, env);
                    match pattern {
                        MatchPattern::Expr(p) => {
                            let p = self.expr(p, env);
                            out.push_str(&format!("__eq({value}, {p}) ? {result} : "));
                        }
                        MatchPattern::Wildcard => {
                            out.push_str(&result);
                            open = false;
                            break;
                        }
                    }
                }
                if open {
                    out.push_str(&format!("__noCase({value})"));
                }
                format!("{out})({subject})")
            }
            ExprKind::Spawn { body } => format!("__spawn({env}, {}, false)", self.task(body, 2)),
            // Integers are BigInt and decimals are Number, which keeps both types apart.
            ExprKind::Int(v) => format!("{}n", v),
            ExprKind::Float(v) => format!("{:?}", v),
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Text(s) => js_str(s),
            ExprKind::Template(parts) => {
                let items: Vec<String> = parts
                    .iter()
                    .map(|p| match p {
                        TemplatePart::Literal(s) => js_str(s),
                        TemplatePart::Expr(e) => format!("__text({})", self.expr(e, env)),
                    })
                    .collect();
                format!("[{}].join(\"\")", items.join(", "))
            }
            ExprKind::Ident(name) => format!("__get({env}, {})", js_str(name)),
            ExprKind::Placeholder => {
                "__fail(\"El comodín '_' solo puede usarse dentro de un pipeline '|>' o un 'match'\")"
                    .into()
            }
            ExprKind::List(items) => format!("[{}]", self.exprs(items, env)),
            ExprKind::Map(entries) => format!("new Map([{}])", self.entries(entries, env)),
            ExprKind::Lambda { params, body } => {
                let inner = self.fresh();
                format!(
                    "__act(\"<lambda>\", {}, {env}, ({inner}) => ({}))",
                    js_names(params),
                    self.expr(body, &inner)
                )
            }
            ExprKind::ShapeInit { name, fields } => format!(
                "__newShape({}, new Map([{}]))",
                js_str(name),
                self.entries(fields, env)
            ),
            ExprKind::FieldAccess { object, field } => {
                format!("__field({}, {})", self.expr(object, env), js_str(field))
            }
            ExprKind::Rescue { expr, fallback } => format!(
                "__rescue(() => ({}), () => ({}))",
                self.expr(expr, env),
                self.expr(fallback, env)
            ),
            ExprKind::Bridge { lang, .. } => format!(
                "__fail({})",
                js_str(&format!("'bridge {}' no está disponible en el navegador", lang))
            ),
            ExprKind::Unary { op, operand } => {
                let f = match op {
                    UnaryOp::Neg => "__neg",
                    UnaryOp::Not => "__not",
                };
                format!("{f}({})", self.expr(operand, env))
            }
            ExprKind::Binary { left, op, right } => {
                let (l, r) = (self.expr(left, env), self.expr(right, env));
                match op {
                    BinaryOp::And => format!("(__bool({l}, \"&&\") && __bool({r}, \"&&\"))"),
                    BinaryOp::Or => format!("(__bool({l}, \"||\") || __bool({r}, \"||\"))"),
                    BinaryOp::Eq => format!("__eq({l}, {r})"),
                    BinaryOp::Neq => format!("(!__eq({l}, {r}))"),
                    BinaryOp::Range => format!("[...__range({l}, {r})]"),
                    BinaryOp::Add => format!("__add({l}, {r})"),
                    BinaryOp::Sub => format!("__arith(\"-\", {l}, {r})"),
                    BinaryOp::Mul => format!("__arith(\"*\", {l}, {r})"),
                    BinaryOp::Div => format!("__arith(\"/\", {l}, {r})"),
                    BinaryOp::Mod => format!("__arith(\"%\", {l}, {r})"),
                    BinaryOp::Lt => format!("(__cmp({l}, {r}) < 0)"),
                    BinaryOp::Lte => format!("(__cmp({l}, {r}) <= 0)"),
                    BinaryOp::Gt => format!("(__cmp({l}, {r}) > 0)"),
                    BinaryOp::Gte => format!("(__cmp({l}, {r}) >= 0)"),
                }
            }
            ExprKind::Call { callee, args } => format!(
                "__call({}, [{}])",
                self.expr(callee, env),
                self.exprs(args, env)
            ),
            ExprKind::Index { object, index } => {
                format!("__index({}, {})", self.expr(object, env), self.expr(index, env))
            }
            ExprKind::Grouping(e) => self.expr(e, env),
        }
    }

    fn exprs(&mut self, items: &[Expr], env: &str) -> String {
        let items: Vec<String> = items.iter().map(|e| self.expr(e, env)).collect();
        items.join(", ")
    }

    fn entries(&mut self, items: &[(String, Expr)], env: &str) -> String {
        let items: Vec<String> = items
            .iter()
            .map(|(k, e)| format!("[{}, {}]", js_str(k), self.expr(e, env)))
            .collect();
        items.join(", ")
    }
}
