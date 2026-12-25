//! `umbrix build --web` and `--node`: turns a program into one self-contained HTML page or
//! JavaScript file.
//!
//! Statements become JavaScript control flow, while values and scopes go through the
//! small runtime in `runtime.js`, which reproduces the interpreter's rules (64-bit
//! integers, immutable bindings, rescues, shapes...).

use umbrix_ast::visit::{in_effect_order, walk_stmts};
use umbrix_ast::{
    AssignTarget, BinaryOp, Expr, ExprKind, FieldDef, MatchPattern, Param, Program, Stmt,
    StmtKind, TemplatePart, UnaryOp,
};
use umbrix_eval::modules::{plain_name, resource, resources};
use umbrix_eval::stdlib::escape_html;

const BROWSER: &str = include_str!("browser.js");
const PAGE: &str = include_str!("page.html");

pub struct Page {
    pub html: String,
    /// Native functions the program mentions that a browser cannot provide.
    pub unavailable: Vec<String>,
}

/// A program for Node.
pub struct Script {
    pub js: String,
    /// Native functions the program mentions that Node does not have here.
    pub unavailable: Vec<String>,
}

pub fn build_script(program: &Program) -> Script {
    let used = mentioned_natives(program);
    // `umbrix.recurso` needs its files next to the program.
    let files = if used.iter().any(|(module, _)| module == "umbrix") {
        let files: Vec<String> = resources()
            .map(|(name, text)| format!("  [{}, {}],\n", js_str(name), js_str(text)))
            .collect();
        format!(", [\n{}]", files.concat())
    } else {
        String::new()
    };
    Script {
        js: script(program, js_file("js/node.js"), &files),
        unavailable: missing_in(Host::Node, used),
    }
}

fn js_file(name: &str) -> &'static str {
    resource(name).expect("embedded by umbrix-eval")
}

/// The runtime for `host` followed by the program.
fn script(program: &Program, host: &str, files: &str) -> String {
    format!(
        "{}\n\n{}\n__run(async function () {{\n{}}}{});\n",
        host.trim_end(),
        js_file("js/runtime.js").trim_end(),
        Generator::default().block(&program.stmts, "$0", 1),
        files
    )
}

pub fn build_page(program: &Program, title: &str) -> Page {
    let script = script(program, BROWSER, "");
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
        unavailable: missing_in(Host::Browser, mentioned_natives(program)),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Host {
    Browser,
    Node,
}

/// Every `modulo.funcion` in the program, and `("puente", lenguaje)`, without repetitions.
fn mentioned_natives(program: &Program) -> Vec<(String, String)> {
    let mut found = Vec::new();
    walk_stmts(&program.stmts, &mut |_| {}, &mut |e| {
        let name = match &e.kind {
            ExprKind::Bridge { lang, .. } => ("puente".to_string(), lang.clone()),
            ExprKind::FieldAccess { object, field } => match &object.kind {
                ExprKind::Ident(module) => (module.clone(), field.clone()),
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

/// The functions that fail when they are called, as shown to the person who builds.
fn missing_in(host: Host, used: Vec<(String, String)>) -> Vec<String> {
    let missing = |module: &str, name: &str| match (module, name) {
        ("canal", "turno") => false,
        ("puente" | "sqlite" | "canal" | "tensor", _)
        | ("os", "notify" | "launch_window")
        | ("web" | "http", "serve")
        | ("http", "stream")
        | ("umbrix", "firma")
        | ("web", "file" | "send" | "close")
        | ("crypto", "hash_password" | "verify_password") => true,
        ("http" | "lienzo", _) => host == Host::Node,
        ("fs" | "umbrix", _)
        | ("os", "env" | "exit" | "cwd" | "run")
        | ("time", "sleep")
        | ("crypto", "sha256_file") => host == Host::Browser,
        _ => false,
    };
    used.into_iter()
        .filter(|(module, name)| missing(module, name))
        .map(|(module, name)| match module.as_str() {
            "puente" => format!("puente {}", name),
            _ => format!("{}.{}", module, name),
        })
        .collect()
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
        in_effect_order(stmts)
            .into_iter()
            .map(|s| self.stmt(s, env, level))
            .collect()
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

    fn branches(
        &mut self,
        condition: &Expr,
        then_branch: &[Stmt],
        else_branch: Option<&[Stmt]>,
        env: &str,
        level: usize,
    ) -> String {
        let mut out = format!(
            "if (__cond({}, \"si\")) {}",
            self.expr(condition, env),
            self.scoped(then_branch, env, level)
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
                let next =
                    self.branches(condition, then_branch, else_branch.as_deref(), env, level);
                out.push_str(&format!(" else {}", next));
            }
            Some(other) => out.push_str(&format!(" else {}", self.scoped(other, env, level))),
        }
        out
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
            js_str(&plain_name(name)),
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
                rest,
                mutable,
                value,
            } => format!(
                "__defFields({env}, {}, {}, {mutable}, {});",
                js_names(names),
                self.expr(value, env),
                rest.as_ref().map_or("null".into(), |r| js_str(r))
            ),
            StmtKind::DestructureList {
                names,
                rest,
                mutable,
                value,
            } => format!(
                "__defItems({env}, {}, {}, {mutable}, {});",
                js_names(names),
                self.expr(value, env),
                rest.as_ref().map_or("null".into(), |r| js_str(r))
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
            StmtKind::EnumDecl { name, variants, .. } => {
                let set = js_str(name);
                let variants: Vec<String> = variants
                    .iter()
                    .map(|v| format!("[{}, [{}]]", js_str(&v.name), self.fields(&v.fields)))
                    .collect();
                format!(
                    "__def({env}, {set}, __options({set}, [{}]), false);",
                    variants.join(", ")
                )
            }
            StmtKind::ShapeDecl {
                name,
                contracts,
                fields,
                methods,
                ..
            } => {
                let methods: Vec<String> = methods
                    .iter()
                    .map(|m| self.method(&m.name, &m.params, &m.body))
                    .collect();
                format!(
                    "__shape({}, [{}], {{{}}}, {});",
                    js_str(name),
                    self.fields(fields),
                    methods.join(", "),
                    js_names(contracts)
                )
            }
            StmtKind::ContractDecl { name, methods } => {
                let methods: Vec<String> = methods
                    .iter()
                    .filter_map(|m| {
                        let body = m.body.as_ref()?;
                        Some(self.method(&m.name, &m.params, body))
                    })
                    .collect();
                format!("__contracts.set({}, {{{}}});", js_str(name), methods.join(", "))
            }
            StmtKind::Try {
                body,
                error,
                handler,
            } => {
                let (caught, inner) = (self.fresh(), self.fresh());
                let name = match error {
                    Some(name) => format!(
                        "{ind}  __def({inner}, {}, __message({caught}), false);\n",
                        js_str(name)
                    ),
                    None => String::new(),
                };
                format!(
                    "try {} catch ({caught}) {{\n{ind}  const {inner} = __scope({env});\n{name}{}{ind}}}",
                    self.scoped(body, env, level),
                    self.block(handler, &inner, level + 1)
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
            } => self.branches(condition, then_branch, else_branch.as_deref(), env, level),
            StmtKind::Match { subject, arms } => {
                let (value, label) = (self.fresh(), self.fresh());
                let mut out = format!(
                    "const {value} = {};\n{ind}{label}: {{\n",
                    self.expr(subject, env)
                );
                for arm in arms {
                    let inner = self.fresh();
                    let test = self.arm(&arm.pattern, arm.guard.as_ref(), &value, &inner);
                    out.push_str(&format!(
                        "{ind}  {{\n{ind}    const {inner} = __scope({env});\n{ind}    if ({test}) {{\n{}{ind}      break {label};\n{ind}    }}\n{ind}  }}\n",
                        self.block(&arm.body, &inner, level + 3)
                    ));
                }
                format!("{out}{ind}}}")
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
                "while (__cond({}, \"bucle mientras\")) {}",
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

    /// `[nombre]` or `[nombre, () => valor]` for each field.
    fn fields(&mut self, fields: &[FieldDef]) -> String {
        let fields: Vec<String> = fields
            .iter()
            .map(|f| match &f.default {
                None => format!("[{}]", js_str(&f.name)),
                Some(d) => format!("[{}, () => ({})]", js_str(&f.name), self.expr(d, "$0")),
            })
            .collect();
        fields.join(", ")
    }

    /// `nombre: (scope) => action`, where the scope holds `self`.
    fn method(&mut self, name: &str, params: &[Param], body: &[Stmt]) -> String {
        let params: Vec<Param> = params.iter().filter(|p| p.name != "self").cloned().collect();
        let scope = self.fresh();
        format!(
            "{}: ({scope}) => {}",
            js_str(name),
            self.function(name, &params, body, &scope)
        )
    }

    /// JavaScript condition for an arm; names given by the pattern go to `scope`.
    fn arm(
        &mut self,
        pattern: &MatchPattern,
        guard: Option<&Expr>,
        value: &str,
        scope: &str,
    ) -> String {
        let test = self.pattern(pattern, value, scope);
        match guard {
            Some(g) => format!("{test} && __cond({}, \"segun\")", self.expr(g, scope)),
            None => test,
        }
    }

    /// `at` is an expression that reads the part of the value being tested.
    fn pattern(&mut self, pattern: &MatchPattern, at: &str, scope: &str) -> String {
        match pattern {
            MatchPattern::Wildcard => "true".into(),
            MatchPattern::Bind { name, .. } => format!("__bind({scope}, {}, {at})", js_str(name)),
            MatchPattern::Expr(e) => match &e.kind {
                ExprKind::Binary {
                    left,
                    op: op @ (BinaryOp::Range | BinaryOp::UpTo),
                    right,
                } => format!(
                    "__within({at}, {}, {}, {})",
                    self.expr(left, scope),
                    self.expr(right, scope),
                    *op == BinaryOp::UpTo
                ),
                _ => format!("__is({at}, {})", self.expr(e, scope)),
            },
            MatchPattern::Variant { path, args, .. } => {
                let mut out = format!(
                    "__isVariant({at}, {}, {})",
                    self.expr(path, scope),
                    args.len()
                );
                for (i, p) in args.iter().enumerate() {
                    out.push_str(" && ");
                    out.push_str(&self.pattern(p, &format!("{at}.values[{i}]"), scope));
                }
                out
            }
            MatchPattern::List { items, rest, .. } => {
                let mut out = format!("__isList({at}, {}, {})", items.len(), rest.is_some());
                for (i, p) in items.iter().enumerate() {
                    out.push_str(" && ");
                    out.push_str(&self.pattern(p, &format!("{at}[{i}]"), scope));
                }
                if let Some(Some(name)) = rest {
                    out.push_str(&format!(
                        " && __bind({scope}, {}, {at}.slice({}))",
                        js_str(name),
                        items.len()
                    ));
                }
                out
            }
            MatchPattern::Map { fields, .. } => {
                let keys: Vec<String> = fields.iter().map(|(k, _)| k.clone()).collect();
                let mut out = format!("__hasKeys({at}, {})", js_names(&keys));
                for (key, p) in fields {
                    out.push_str(" && ");
                    out.push_str(&self.pattern(
                        p,
                        &format!("__fields({at}).get({})", js_str(key)),
                        scope,
                    ));
                }
                out
            }
            MatchPattern::Any(options) => {
                let options: Vec<String> = options
                    .iter()
                    .map(|p| self.pattern(p, at, scope))
                    .collect();
                format!("({})", options.join(" || "))
            }
        }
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
                "(__cond({}, \"si\") ? {} : {})",
                self.expr(condition, env),
                self.expr(then_value, env),
                self.expr(else_value, env)
            ),
            ExprKind::Match { subject, arms } => {
                let subject = self.expr(subject, env);
                let value = self.fresh();
                let mut out = format!("(({value}) => {{ ");
                for arm in arms {
                    let inner = self.fresh();
                    let test = self.arm(&arm.pattern, arm.guard.as_ref(), &value, &inner);
                    let result = self.expr(&arm.value, &inner);
                    out.push_str(&format!(
                        "{{ const {inner} = __scope({env}); if ({test}) return {result}; }} "
                    ));
                }
                format!("{out}return __noCase({value}); }})({subject})")
            }
            ExprKind::Null => "__void".into(),
            ExprKind::Spread(_) | ExprKind::Named { .. } => {
                "__fail(\"Esto solo puede usarse entre los argumentos de una llamada\")".into()
            }
            ExprKind::OptionalField { object, field } => {
                format!("__optional({}, {})", self.expr(object, env), js_str(field))
            }
            ExprKind::Spawn { body } => format!("__spawn({env}, {}, false)", self.task(body, 2)),
            // Integers are BigInt and decimals are Number, which keeps both types apart.
            ExprKind::Int(v) => format!("{}n", v),
            ExprKind::Float(v) => js_float(*v),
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
                "__fail(\"El comodín '_' solo puede usarse dentro de un pipeline '|>' o un 'segun'\")"
                    .into()
            }
            ExprKind::List(items) => format!("[{}]", self.exprs(items, env)),
            ExprKind::Map(entries) => format!("new Map([{}])", self.entries(entries, env)),
            ExprKind::Lambda { params, body } => {
                let inner = self.fresh();
                let code = match body.as_slice() {
                    [Stmt {
                        kind: StmtKind::Give(Some(value)),
                        ..
                    }] => format!("({})", self.expr(value, &inner)),
                    _ => format!("{{\n{}  }}", self.block(body, &inner, 2)),
                };
                format!(
                    "__act(\"<lambda>\", {}, {env}, ({inner}) => {code})",
                    js_names(params)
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
                "__missing({})",
                js_str(&format!("'puente {}'", lang))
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
                    BinaryOp::Eq => format!("__same({l}, {r})"),
                    BinaryOp::Neq => format!("(!__same({l}, {r}))"),
                    BinaryOp::Range | BinaryOp::UpTo => format!("[...__range({l}, {r})]"),
                    BinaryOp::Add => format!("__add({l}, {r})"),
                    BinaryOp::Sub => format!("__arith(\"-\", {l}, {r})"),
                    BinaryOp::Mul => format!("__arith(\"*\", {l}, {r})"),
                    BinaryOp::Div => format!("__arith(\"/\", {l}, {r})"),
                    BinaryOp::Mod => format!("__arith(\"%\", {l}, {r})"),
                    BinaryOp::Lt => format!("__less({l}, {r}, false)"),
                    BinaryOp::Lte => format!("__less({l}, {r}, true)"),
                    BinaryOp::Gt => format!("__more({l}, {r}, false)"),
                    BinaryOp::Gte => format!("__more({l}, {r}, true)"),
                }
            }
            ExprKind::Call { callee, args } => {
                let (named, args): (Vec<_>, Vec<_>) = args
                    .iter()
                    .partition(|a| matches!(a.kind, ExprKind::Named { .. }));
                let callee = self.expr(callee, env);
                let args: Vec<String> = args.iter().map(|a| self.item(a, env)).collect();
                if named.is_empty() {
                    return format!("__call({callee}, [{}])", args.join(", "));
                }
                let named: Vec<String> = named
                    .iter()
                    .filter_map(|a| match &a.kind {
                        ExprKind::Named { name, value } => {
                            Some(format!("[{}, {}]", js_str(name), self.expr(value, env)))
                        }
                        _ => None,
                    })
                    .collect();
                format!(
                    "__callNamed({callee}, [{}], [{}])",
                    args.join(", "),
                    named.join(", ")
                )
            }
            ExprKind::Index { object, index } => {
                format!("__index({}, {})", self.expr(object, env), self.expr(index, env))
            }
            ExprKind::Grouping(e) => self.expr(e, env),
        }
    }

    fn exprs(&mut self, items: &[Expr], env: &str) -> String {
        let items: Vec<String> = items.iter().map(|e| self.item(e, env)).collect();
        items.join(", ")
    }

    fn item(&mut self, e: &Expr, env: &str) -> String {
        match &e.kind {
            ExprKind::Spread(inner) => format!("...__spread({})", self.expr(inner, env)),
            _ => self.expr(e, env),
        }
    }

    fn entries(&mut self, items: &[(String, Expr)], env: &str) -> String {
        let items: Vec<String> = items
            .iter()
            .map(|(k, e)| match &e.kind {
                ExprKind::Spread(inner) => format!("...__spreadMap({})", self.expr(inner, env)),
                _ => format!("[{}, {}]", js_str(k), self.expr(e, env)),
            })
            .collect();
        items.join(", ")
    }
}
