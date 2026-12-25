pub mod native_crypto;
pub mod native_regex;
pub mod modules;
pub mod server;
mod snapshot;
pub mod stdlib;
pub mod value;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use umbrix_ast::{
    AssignTarget, BinaryOp, Diagnostic, DiagnosticKind, Expr, ExprKind, MatchPattern, MethodDef,
    Param, Program, Span, Stmt, StmtKind, TemplatePart, UnaryOp,
};
use modules::Sources;
use server::Response;
use snapshot::Snapshot;
pub use value::{AssignError, Env, ShapeInstance, UserAction, Value};

enum Iterable {
    Range(std::ops::Range<i64>),
    Value(Value),
}

enum ControlFlow {
    None,
    Give(Value),
    Stop,
    Skip,
}

/// Stack reserved for running Umbrix code; the system only commits what is used.
const LARGE_STACK: usize = 256 * 1024 * 1024;
const SPAWN_STACK: usize = 64 * 1024 * 1024;
/// Part of the stack kept free for native code called by the interpreter.
const STACK_RESERVE: usize = 2 * 1024 * 1024;
/// Budget on threads of unknown size: Windows gives the main one only 1 MB.
const DEFAULT_STACK_BUDGET: usize = 512 * 1024;

thread_local! {
    static STACK_BUDGET: Cell<usize> = const { Cell::new(DEFAULT_STACK_BUDGET) };
}

/// Runs `f` on a thread with room for deep recursion and returns its result.
pub fn with_large_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    thread::scope(|s| {
        let worker = thread::Builder::new()
            .name("umbrix".into())
            .stack_size(LARGE_STACK)
            .spawn_scoped(s, || {
                STACK_BUDGET.set(LARGE_STACK - STACK_RESERVE);
                f()
            })
            .expect("no se pudo crear el hilo principal de Umbrix");
        match worker.join() {
            Ok(v) => v,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

type ExitHook = Box<dyn Fn() + Send + Sync>;
static EXIT_HOOK: OnceLock<ExitHook> = OnceLock::new();

/// Registers cleanup to run when a program ends through `os.exit`.
pub fn set_exit_hook(hook: impl Fn() + Send + Sync + 'static) {
    let _ = EXIT_HOOK.set(Box::new(hook));
}

pub struct Interpreter {
    global_env: Rc<RefCell<Env>>,
    captured_output: Option<Vec<String>>,
    base_dir: PathBuf,
    loaded_modules: HashSet<PathBuf>,
    spawned_threads: Vec<JoinHandle<Vec<String>>>,
    shape_methods: HashMap<String, HashMap<String, MethodDef>>,
    sources: Sources,
    stack_base: usize,
    stack_budget: usize,
}

impl Interpreter {
    pub fn new() -> Self {
        let global_env = Env::new();
        register_builtins(&global_env);
        stdlib::register_stdlib(&global_env);
        Self {
            global_env,
            captured_output: None,
            base_dir: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            loaded_modules: HashSet::new(),
            spawned_threads: Vec::new(),
            shape_methods: HashMap::new(),
            sources: Sources::new("<programa>", ""),
            stack_base: 0,
            stack_budget: STACK_BUDGET.get(),
        }
    }

    /// Name and text of the entry file, used to show where an error happened.
    pub fn set_main_source(&mut self, name: &str, text: &str) {
        self.sources.set_main(name, text);
        // A module that imports the entry file back must not run it again.
        if let Ok(path) = Path::new(name).canonicalize() {
            self.loaded_modules.insert(path);
        }
    }

    /// Formats an error against the file it belongs to, be it the program or a module.
    pub fn format_error(&self, err: &Diagnostic) -> String {
        self.sources.format(err)
    }

    pub fn set_base_dir(&mut self, dir: impl AsRef<Path>) {
        self.base_dir = dir.as_ref().to_path_buf();
    }

    pub fn with_captured_output() -> Self {
        let mut interp = Self::new();
        interp.captured_output = Some(Vec::new());
        interp
    }

    pub fn take_output(&mut self) -> Vec<String> {
        self.captured_output
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    pub fn eval_program(&mut self, program: &Program) -> Result<Value, Diagnostic> {
        let env = Rc::clone(&self.global_env);
        self.eval_in(&program.stmts, &env)
    }

    fn eval_in(&mut self, stmts: &[Stmt], env: &Rc<RefCell<Env>>) -> Result<Value, Diagnostic> {
        self.stack_base = stack_position();
        let mut last = Value::Void;
        for stmt in stmts {
            match self.exec_stmt(stmt, env)? {
                (ControlFlow::None, val) => last = val,
                (ControlFlow::Give(v), _) => return Ok(v),
                (ControlFlow::Stop, _) => {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "'stop' fuera de un 'loop'",
                        stmt.span,
                    ));
                }
                (ControlFlow::Skip, _) => {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "'skip' fuera de un 'loop'",
                        stmt.span,
                    ));
                }
            }
        }
        // Join any spawned background tasks before finishing
        let handles = std::mem::take(&mut self.spawned_threads);
        for handle in handles {
            if let Ok(lines) = handle.join() {
                if let Some(buf) = &mut self.captured_output {
                    buf.extend(lines);
                }
            }
        }
        Ok(last)
    }

    /// Turns runaway recursion into an error before it exhausts the native stack.
    fn check_stack(&self, span: Span) -> Result<(), Diagnostic> {
        if self.stack_base.abs_diff(stack_position()) > self.stack_budget {
            return Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                "Recursión demasiado profunda",
                span,
            )
            .with_hint("Revisa que la acción recursiva tenga un caso que la detenga"));
        }
        Ok(())
    }

    fn exec_block(
        &mut self,
        stmts: &[Stmt],
        env: &Rc<RefCell<Env>>,
    ) -> Result<(ControlFlow, Value), Diagnostic> {
        let mut last = Value::Void;
        for stmt in stmts {
            let (cf, val) = self.exec_stmt(stmt, env)?;
            last = val;
            if !matches!(cf, ControlFlow::None) {
                return Ok((cf, last));
            }
        }
        Ok((ControlFlow::None, last))
    }

    fn exec_stmt(
        &mut self,
        stmt: &Stmt,
        env: &Rc<RefCell<Env>>,
    ) -> Result<(ControlFlow, Value), Diagnostic> {
        match &stmt.kind {
            StmtKind::Binding {
                name,
                mutable,
                value,
                ..
            } => {
                let val = self.eval_expr(value, env)?;
                env.borrow_mut().define(name.clone(), val, *mutable);
                Ok((ControlFlow::None, Value::Void))
            }
            StmtKind::DestructureMap {
                names,
                mutable,
                value,
            } => {
                let val = self.eval_expr(value, env)?;
                match val {
                    Value::Map(map) => {
                        let m = map.borrow();
                        for name in names {
                            let item = m.get(name).cloned().unwrap_or(Value::Void);
                            env.borrow_mut().define(name.clone(), item, *mutable);
                        }
                        Ok((ControlFlow::None, Value::Void))
                    }
                    Value::Shape(inst) => {
                        let fields = inst.fields.borrow();
                        for name in names {
                            let item = fields.get(name).cloned().unwrap_or(Value::Void);
                            env.borrow_mut().define(name.clone(), item, *mutable);
                        }
                        Ok((ControlFlow::None, Value::Void))
                    }
                    other => Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!(
                            "No se puede desestructurar como mapa un valor de tipo '{}'",
                            other.type_name()
                        ),
                        stmt.span,
                    )),
                }
            }
            StmtKind::DestructureList {
                names,
                mutable,
                value,
            } => {
                let val = self.eval_expr(value, env)?;
                match val {
                    Value::List(list) => {
                        let items = list.borrow();
                        for (i, name) in names.iter().enumerate() {
                            let item = items.get(i).cloned().unwrap_or(Value::Void);
                            env.borrow_mut().define(name.clone(), item, *mutable);
                        }
                        Ok((ControlFlow::None, Value::Void))
                    }
                    other => Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!(
                            "No se puede desestructurar como lista un valor de tipo '{}'",
                            other.type_name()
                        ),
                        stmt.span,
                    )),
                }
            }
            StmtKind::Assign { target, value } => {
                let val = self.eval_expr(value, env)?;
                match target {
                    AssignTarget::Ident { name, span } => {
                        match env.borrow_mut().assign(name, val) {
                            Ok(()) => Ok((ControlFlow::None, Value::Void)),
                            Err(AssignError::Immutable) => Err(Diagnostic::new(
                                DiagnosticKind::RuntimeError,
                                format!("No se puede modificar '{}' (definida con 'def')", name),
                                *span,
                            )),
                            Err(AssignError::Undefined) => Err(Diagnostic::new(
                                DiagnosticKind::RuntimeError,
                                format!("Variable no definida '{}'", name),
                                *span,
                            )),
                        }
                    }
                    AssignTarget::Index {
                        object,
                        index,
                        span,
                    } => {
                        let obj = self.eval_expr(object, env)?;
                        let idx = self.eval_expr(index, env)?;
                        match obj {
                            Value::Map(map) => {
                                let Value::Text(key) = idx else {
                                    return Err(Diagnostic::new(
                                        DiagnosticKind::RuntimeError,
                                        format!("La clave del mapa debe ser 'text', no '{}'", idx.type_name()),
                                        index.span,
                                    ));
                                };
                                map.borrow_mut().insert(key, val);
                                Ok((ControlFlow::None, Value::Void))
                            }
                            Value::List(list) => {
                                let Value::Int(i) = idx else {
                                    return Err(Diagnostic::new(
                                        DiagnosticKind::RuntimeError,
                                        format!("El índice debe ser 'int', no '{}'", idx.type_name()),
                                        index.span,
                                    ));
                                };
                                let mut items = list.borrow_mut();
                                if i < 0 || (i as usize) >= items.len() {
                                    return Err(Diagnostic::new(
                                        DiagnosticKind::RuntimeError,
                                        format!(
                                            "Índice {} fuera de rango (longitud {})",
                                            i,
                                            items.len()
                                        ),
                                        *span,
                                    ));
                                }
                                items[i as usize] = val;
                                Ok((ControlFlow::None, Value::Void))
                            }
                            other => Err(Diagnostic::new(
                                DiagnosticKind::RuntimeError,
                                format!("No se puede asignar por índice a '{}'", other.type_name()),
                                *span,
                            )),
                        }
                    }
                    AssignTarget::Field {
                        object,
                        field,
                        span,
                    } => {
                        let obj = self.eval_expr(object, env)?;
                        match obj {
                            Value::Shape(inst) => {
                                inst.fields.borrow_mut().insert(field.clone(), val);
                                Ok((ControlFlow::None, Value::Void))
                            }
                            Value::Map(map) => {
                                map.borrow_mut().insert(field.clone(), val);
                                Ok((ControlFlow::None, Value::Void))
                            }
                            other => Err(Diagnostic::new(
                                DiagnosticKind::RuntimeError,
                                format!(
                                    "No se puede asignar el campo '{}' en '{}'",
                                    field,
                                    other.type_name()
                                ),
                                *span,
                            )),
                        }
                    }
                }
            }
            StmtKind::ShapeDecl { name, methods, .. } => {
                if !methods.is_empty() {
                    let mut mmap = HashMap::new();
                    for m in methods {
                        mmap.insert(m.name.clone(), m.clone());
                    }
                    self.shape_methods.insert(name.clone(), mmap);
                }
                Ok((ControlFlow::None, Value::Void))
            }
            StmtKind::Use { path } => {
                self.load_module(path, stmt.span, env)?;
                Ok((ControlFlow::None, Value::Void))
            }
            StmtKind::Spawn { body } => {
                let stmts = body.clone();
                let snapshot = Snapshot::capture(env, &self.global_env);
                let base_dir = self.base_dir.clone();
                let loaded_modules = self.loaded_modules.clone();
                let shape_methods = self.shape_methods.clone();
                let sources = self.sources.clone();
                let capture = self.captured_output.is_some();
                let handle = thread::Builder::new()
                    .stack_size(SPAWN_STACK)
                    .spawn(move || {
                        STACK_BUDGET.set(SPAWN_STACK - STACK_RESERVE);
                        let mut worker = if capture {
                            Interpreter::with_captured_output()
                        } else {
                            Interpreter::new()
                        };
                        let (env, globals) = snapshot.restore();
                        worker.global_env = globals;
                        worker.base_dir = base_dir;
                        worker.loaded_modules = loaded_modules;
                        worker.shape_methods = shape_methods;
                        worker.sources = sources;
                        if let Err(err) = worker.eval_in(&stmts, &Env::extend(env)) {
                            eprintln!("[spawn] {}", worker.format_error(&err));
                        }
                        worker.take_output()
                    })
                    .map_err(|e| {
                        Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            format!("No se pudo iniciar el hilo de 'spawn': {}", e),
                            stmt.span,
                        )
                    })?;
                self.spawned_threads.push(handle);
                Ok((ControlFlow::None, Value::Void))
            }
            StmtKind::ActDecl {
                name, params, body, ..
            } => {
                let action = Rc::new(UserAction {
                    name: name.clone(),
                    params: params.clone(),
                    body: Arc::new(body.clone()),
                    closure: Rc::clone(env),
                });
                env.borrow_mut()
                    .define(name.clone(), Value::Action(action), false);
                Ok((ControlFlow::None, Value::Void))
            }
            StmtKind::Give(expr) => {
                let val = match expr {
                    Some(e) => self.eval_expr(e, env)?,
                    None => Value::Void,
                };
                Ok((ControlFlow::Give(val), Value::Void))
            }
            StmtKind::Say(expr) => {
                let val = self.eval_expr(expr, env)?;
                self.emit_line(&val.to_string());
                Ok((ControlFlow::None, Value::Void))
            }
            StmtKind::When {
                condition,
                then_branch,
                else_branch,
            } => {
                let cond = self.eval_expr(condition, env)?;
                let Value::Bool(b) = cond else {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!(
                            "La condición de 'when' debe ser 'bool', se obtuvo '{}'",
                            cond.type_name()
                        ),
                        condition.span,
                    ));
                };
                if b {
                    let child = Env::extend(Rc::clone(env));
                    self.exec_block(then_branch, &child)
                } else if let Some(else_stmts) = else_branch {
                    let child = Env::extend(Rc::clone(env));
                    self.exec_block(else_stmts, &child)
                } else {
                    Ok((ControlFlow::None, Value::Void))
                }
            }
            StmtKind::Match { subject, arms } => {
                let target = self.eval_expr(subject, env)?;
                for arm in arms {
                    let matched = match &arm.pattern {
                        MatchPattern::Wildcard => true,
                        MatchPattern::Expr(pat_expr) => {
                            let pat_val = self.eval_expr(pat_expr, env)?;
                            target.equals(&pat_val)
                        }
                    };
                    if matched {
                        let child = Env::extend(Rc::clone(env));
                        return self.exec_block(&arm.body, &child);
                    }
                }
                Ok((ControlFlow::None, Value::Void))
            }
            StmtKind::LoopTimes { count, body } => {
                let cval = self.eval_expr(count, env)?;
                let Value::Int(times) = cval else {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!("'loop N' requiere un 'int', no '{}'", cval.type_name()),
                        count.span,
                    ));
                };
                for _ in 0..times.max(0) {
                    let child = Env::extend(Rc::clone(env));
                    let (cf, _) = self.exec_block(body, &child)?;
                    match cf {
                        ControlFlow::None | ControlFlow::Skip => continue,
                        ControlFlow::Stop => break,
                        ControlFlow::Give(v) => return Ok((ControlFlow::Give(v), Value::Void)),
                    }
                }
                Ok((ControlFlow::None, Value::Void))
            }
            StmtKind::LoopWhile { condition, body } => {
                loop {
                    let cond = self.eval_expr(condition, env)?;
                    let Value::Bool(b) = cond else {
                        return Err(Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            format!(
                                "La condición de 'loop while' debe ser 'bool', no '{}'",
                                cond.type_name()
                            ),
                            condition.span,
                        ));
                    };
                    if !b {
                        break;
                    }
                    let child = Env::extend(Rc::clone(env));
                    let (cf, _) = self.exec_block(body, &child)?;
                    match cf {
                        ControlFlow::None | ControlFlow::Skip => continue,
                        ControlFlow::Stop => break,
                        ControlFlow::Give(v) => return Ok((ControlFlow::Give(v), Value::Void)),
                    }
                }
                Ok((ControlFlow::None, Value::Void))
            }
            StmtKind::LoopIn {
                var,
                iterable,
                body,
            } => {
                let items: Box<dyn Iterator<Item = Value>> = match self
                    .eval_iterable(iterable, env)?
                {
                    Iterable::Range(range) => Box::new(range.map(Value::Int)),
                    Iterable::Value(Value::List(list)) => {
                        let items = list.borrow().clone();
                        Box::new(items.into_iter())
                    }
                    Iterable::Value(Value::Text(s)) => Box::new(
                        s.chars()
                            .map(|c| Value::Text(c.to_string()))
                            .collect::<Vec<_>>()
                            .into_iter(),
                    ),
                    Iterable::Value(other) => {
                        return Err(Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            format!("No se puede iterar sobre '{}'", other.type_name()),
                            iterable.span,
                        ));
                    }
                };
                for item in items {
                    let child = Env::extend(Rc::clone(env));
                    child.borrow_mut().define(var.clone(), item, false);
                    let (cf, _) = self.exec_block(body, &child)?;
                    match cf {
                        ControlFlow::None | ControlFlow::Skip => continue,
                        ControlFlow::Stop => break,
                        ControlFlow::Give(v) => return Ok((ControlFlow::Give(v), Value::Void)),
                    }
                }
                Ok((ControlFlow::None, Value::Void))
            }
            StmtKind::Stop => Ok((ControlFlow::Stop, Value::Void)),
            StmtKind::Skip => Ok((ControlFlow::Skip, Value::Void)),
            StmtKind::ExprStmt(expr) => {
                let val = self.eval_expr(expr, env)?;
                Ok((ControlFlow::None, val))
            }
        }
    }

    /// Evaluates what a `loop x in ...` walks over. A range is not turned into a list,
    /// so long loops do not need memory for every number.
    fn eval_iterable(
        &mut self,
        expr: &Expr,
        env: &Rc<RefCell<Env>>,
    ) -> Result<Iterable, Diagnostic> {
        match &expr.kind {
            ExprKind::Grouping(inner) => self.eval_iterable(inner, env),
            ExprKind::Binary {
                left,
                op: BinaryOp::Range,
                right,
            } => {
                let start = self.eval_expr(left, env)?;
                let end = self.eval_expr(right, env)?;
                match (start, end) {
                    (Value::Int(a), Value::Int(b)) => Ok(Iterable::Range(a..b)),
                    (a, b) => eval_binary(BinaryOp::Range, a, b, expr.span).map(Iterable::Value),
                }
            }
            _ => self.eval_expr(expr, env).map(Iterable::Value),
        }
    }

    fn eval_expr(&mut self, expr: &Expr, env: &Rc<RefCell<Env>>) -> Result<Value, Diagnostic> {
        self.check_stack(expr.span)?;
        match &expr.kind {
            ExprKind::Int(v) => Ok(Value::Int(*v)),
            ExprKind::Float(v) => Ok(Value::Float(*v)),
            ExprKind::Bool(v) => Ok(Value::Bool(*v)),
            ExprKind::Text(s) => Ok(Value::Text(s.clone())),
            ExprKind::Template(parts) => {
                let mut out = String::new();
                for part in parts {
                    match part {
                        TemplatePart::Literal(s) => out.push_str(s),
                        TemplatePart::Expr(e) => {
                            let val = self.eval_expr(e, env)?;
                            out.push_str(&val.to_string());
                        }
                    }
                }
                Ok(Value::Text(out))
            }
            ExprKind::Placeholder => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                "El comodín '_' solo puede usarse dentro de un pipeline '|>' o un 'match'",
                expr.span,
            )),
            ExprKind::Ident(name) => env.borrow().get(name).ok_or_else(|| {
                Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    format!("Variable no definida '{}'", name),
                    expr.span,
                )
            }),
            ExprKind::List(items) => {
                let mut evaluated = Vec::with_capacity(items.len());
                for item in items {
                    evaluated.push(self.eval_expr(item, env)?);
                }
                Ok(Value::List(Rc::new(RefCell::new(evaluated))))
            }
            ExprKind::Map(entries) => {
                let mut map = HashMap::new();
                for (k, vexpr) in entries {
                    let v = self.eval_expr(vexpr, env)?;
                    map.insert(k.clone(), v);
                }
                Ok(Value::Map(Rc::new(RefCell::new(map))))
            }
            ExprKind::Lambda { params, body } => {
                let param_defs: Vec<Param> = params
                    .iter()
                    .map(|p| Param {
                        name: p.clone(),
                        ty: None,
                        span: expr.span,
                    })
                    .collect();
                let action = Rc::new(UserAction {
                    name: "<lambda>".to_string(),
                    params: param_defs,
                    body: Arc::new(vec![Stmt::new(
                        StmtKind::Give(Some((**body).clone())),
                        body.span,
                    )]),
                    closure: Rc::clone(env),
                });
                Ok(Value::Action(action))
            }
            ExprKind::ShapeInit { name, fields } => {
                let mut map = HashMap::new();
                for (fname, fexpr) in fields {
                    let val = self.eval_expr(fexpr, env)?;
                    map.insert(fname.clone(), val);
                }
                Ok(Value::Shape(ShapeInstance {
                    name: name.clone(),
                    fields: Rc::new(RefCell::new(map)),
                }))
            }
            ExprKind::FieldAccess { object, field } => {
                let obj = self.eval_expr(object, env)?;
                match obj {
                    Value::Shape(inst) => {
                        if let Some(val) = inst.fields.borrow().get(field).cloned() {
                            return Ok(val);
                        }
                        if let Some(method) = self
                            .shape_methods
                            .get(&inst.name)
                            .and_then(|m| m.get(field))
                            .cloned()
                        {
                            // Bind `self` into method closure
                            let method_env = Env::extend(Rc::clone(&self.global_env));
                            method_env
                                .borrow_mut()
                                .define("self".to_string(), Value::Shape(inst), true);
                            let params: Vec<Param> = method
                                .params
                                .into_iter()
                                .filter(|p| p.name != "self")
                                .collect();
                            let action = Rc::new(UserAction {
                                name: method.name,
                                params,
                                body: Arc::new(method.body),
                                closure: method_env,
                            });
                            return Ok(Value::Action(action));
                        }
                        Err(Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            format!(
                                "El shape '{}' no tiene el campo ni método '{}'",
                                inst.name, field
                            ),
                            expr.span,
                        ))
                    }
                    Value::Map(map) => map.borrow().get(field).cloned().ok_or_else(|| {
                        Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            format!("El mapa no contiene la clave '{}'", field),
                            expr.span,
                        )
                    }),
                    other => Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!(
                            "No se puede leer el campo '{}' en '{}'",
                            field,
                            other.type_name()
                        ),
                        expr.span,
                    )),
                }
            }
            ExprKind::Rescue {
                expr: primary,
                fallback,
            } => match self.eval_expr(primary, env) {
                Ok(val) => Ok(val),
                Err(_) => self.eval_expr(fallback, env),
            },
            ExprKind::Bridge { lang, code } => {
                let code_val = self.eval_expr(code, env)?;
                let Value::Text(script) = code_val else {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "El código para 'bridge' debe ser 'text'",
                        code.span,
                    ));
                };
                exec_bridge(lang, &script, expr.span)
            }
            ExprKind::Grouping(inner) => self.eval_expr(inner, env),
            ExprKind::Unary { op, operand } => {
                let val = self.eval_expr(operand, env)?;
                match (op, val) {
                    (UnaryOp::Neg, Value::Int(v)) => Ok(Value::Int(v.wrapping_neg())),
                    (UnaryOp::Neg, Value::Float(v)) => Ok(Value::Float(-v)),
                    (UnaryOp::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
                    (_, other) => Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!("Operador unario inválido para '{}'", other.type_name()),
                        expr.span,
                    )),
                }
            }
            ExprKind::Binary { left, op, right } => {
                if *op == BinaryOp::And {
                    let l = self.eval_expr(left, env)?;
                    let Value::Bool(lb) = l else {
                        return Err(Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            "El operador '&&' requiere booleanos",
                            left.span,
                        ));
                    };
                    if !lb {
                        return Ok(Value::Bool(false));
                    }
                    let r = self.eval_expr(right, env)?;
                    let Value::Bool(rb) = r else {
                        return Err(Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            "El operador '&&' requiere booleanos",
                            right.span,
                        ));
                    };
                    return Ok(Value::Bool(rb));
                }
                if *op == BinaryOp::Or {
                    let l = self.eval_expr(left, env)?;
                    let Value::Bool(lb) = l else {
                        return Err(Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            "El operador '||' requiere booleanos",
                            left.span,
                        ));
                    };
                    if lb {
                        return Ok(Value::Bool(true));
                    }
                    let r = self.eval_expr(right, env)?;
                    let Value::Bool(rb) = r else {
                        return Err(Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            "El operador '||' requiere booleanos",
                            right.span,
                        ));
                    };
                    return Ok(Value::Bool(rb));
                }

                let lv = self.eval_expr(left, env)?;
                let rv = self.eval_expr(right, env)?;
                eval_binary(*op, lv, rv, expr.span)
            }
            ExprKind::Call { callee, args } => {
                let func_val = self.eval_expr(callee, env)?;
                let mut arg_vals = Vec::with_capacity(args.len());
                for a in args {
                    arg_vals.push(self.eval_expr(a, env)?);
                }
                self.invoke_value(func_val, arg_vals, expr.span)
            }
            ExprKind::Index { object, index } => {
                let obj = self.eval_expr(object, env)?;
                let idx = self.eval_expr(index, env)?;
                match obj {
                    Value::Map(map) => {
                        let Value::Text(key) = idx else {
                            return Err(Diagnostic::new(
                                DiagnosticKind::RuntimeError,
                                format!("La clave del mapa debe ser 'text', no '{}'", idx.type_name()),
                                index.span,
                            ));
                        };
                        map.borrow().get(&key).cloned().ok_or_else(|| {
                            Diagnostic::new(
                                DiagnosticKind::RuntimeError,
                                format!("Clave '{}' no encontrada en el mapa", key),
                                expr.span,
                            )
                        })
                    }
                    Value::List(list) => {
                        let Value::Int(i) = idx else {
                            return Err(Diagnostic::new(
                                DiagnosticKind::RuntimeError,
                                format!("El índice debe ser 'int', no '{}'", idx.type_name()),
                                index.span,
                            ));
                        };
                        let items = list.borrow();
                        if i < 0 || (i as usize) >= items.len() {
                            return Err(Diagnostic::new(
                                DiagnosticKind::RuntimeError,
                                format!(
                                    "Índice {} fuera de rango (longitud {})",
                                    i,
                                    items.len()
                                ),
                                expr.span,
                            ));
                        }
                        Ok(items[i as usize].clone())
                    }
                    Value::Text(s) => {
                        let Value::Int(i) = idx else {
                            return Err(Diagnostic::new(
                                DiagnosticKind::RuntimeError,
                                format!("El índice debe ser 'int', no '{}'", idx.type_name()),
                                index.span,
                            ));
                        };
                        let chars: Vec<char> = s.chars().collect();
                        if i < 0 || (i as usize) >= chars.len() {
                            return Err(Diagnostic::new(
                                DiagnosticKind::RuntimeError,
                                format!(
                                    "Índice {} fuera de rango (longitud {})",
                                    i,
                                    chars.len()
                                ),
                                expr.span,
                            ));
                        }
                        Ok(Value::Text(chars[i as usize].to_string()))
                    }
                    other => Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!("No se puede indexar '{}'", other.type_name()),
                        expr.span,
                    )),
                }
            }
        }
    }

    fn invoke_value(
        &mut self,
        func_val: Value,
        arg_vals: Vec<Value>,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match func_val {
            Value::Action(action) => {
                if action.params.len() != arg_vals.len() {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!(
                            "La acción '{}' esperaba {} argumento(s), pero recibió {}",
                            action.name,
                            action.params.len(),
                            arg_vals.len()
                        ),
                        span,
                    ));
                }
                let call_env = Env::extend(Rc::clone(&action.closure));
                for (param, val) in action.params.iter().zip(arg_vals) {
                    call_env.borrow_mut().define(param.name.clone(), val, false);
                }
                let (cf, _) = self.exec_block(&action.body, &call_env)?;
                match cf {
                    ControlFlow::Give(v) => Ok(v),
                    ControlFlow::None => Ok(Value::Void),
                    ControlFlow::Stop | ControlFlow::Skip => Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "'stop'/'skip' fuera de un 'loop'",
                        span,
                    )),
                }
            }
            Value::Builtin(name) => self.call_builtin(&name, arg_vals, span),
            other => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("No se puede invocar un valor de tipo '{}'", other.type_name()),
                span,
            )),
        }
    }

    fn exit(&mut self, args: &[Value], span: Span) -> Result<Value, Diagnostic> {
        let code = match args.first() {
            None => 0,
            Some(_) => stdlib::num_arg(args, 0, "os.exit", span)? as i32,
        };
        // An embedded interpreter must never take its host process down.
        if self.captured_output.is_some() {
            return Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("El programa terminó con código {}", code),
                span,
            ));
        }
        let _ = io::stdout().flush();
        if let Some(hook) = EXIT_HOOK.get() {
            hook();
        }
        std::process::exit(code)
    }

    fn emit_line(&mut self, text: &str) {
        if let Some(buf) = &mut self.captured_output {
            buf.push(text.to_string());
        } else {
            // Unlike println!, a closed pipe (`umbrix run x.urx | head`) is not a crash.
            let _ = writeln!(io::stdout(), "{}", text);
        }
    }

    fn load_module(
        &mut self,
        rel_path: &str,
        span: Span,
        env: &Rc<RefCell<Env>>,
    ) -> Result<(), Diagnostic> {
        let target = modules::resolve_module(rel_path, &self.base_dir).ok_or_else(|| {
            Diagnostic::new(
                DiagnosticKind::RuntimeError,
                modules::not_found_message(rel_path),
                span,
            )
        })?;
        let canonical = target.canonicalize().unwrap_or(target);
        if !self.loaded_modules.insert(canonical.clone()) {
            return Ok(());
        }

        let source = fs::read_to_string(&canonical).map_err(|e| {
            Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("No se pudo cargar el módulo '{}': {}", rel_path, e),
                span,
            )
        })?;
        let file = self.sources.add(canonical.display().to_string(), &source);
        let program = modules::parse_file(&source, file).map_err(|errs| {
            errs.into_iter().next().unwrap_or_else(|| {
                Diagnostic::new(
                    DiagnosticKind::ParseError,
                    format!("Error en el módulo '{}'", rel_path),
                    span,
                )
            })
        })?;

        let prev_dir = self.base_dir.clone();
        if let Some(parent) = canonical.parent() {
            self.base_dir = parent.to_path_buf();
        }
        let res = self.exec_block(&program.stmts, env);
        self.base_dir = prev_dir;
        res?;
        Ok(())
    }

    fn serve_http(&mut self, args: Vec<Value>, span: Span) -> Result<Value, Diagnostic> {
        let Some(Value::Int(port)) = args.first() else {
            return Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                "web.serve(puerto, handler_o_rutas) espera un puerto entero como primer argumento",
                span,
            ));
        };
        let Some(handler_or_routes) = args.get(1).cloned() else {
            return Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                "web.serve(puerto, handler_o_rutas) espera un handler o mapa de rutas",
                span,
            ));
        };

        let addr = format!("127.0.0.1:{}", port);
        let listener = TcpListener::bind(&addr).map_err(|e| {
            Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("No se pudo abrir el servidor en {}: {}", addr, e),
                span,
            )
        })?;
        self.emit_line(&format!("Servidor Umbrix escuchando en http://{}", addr));

        let cors = server::Cors {
            origins: match args.get(2) {
                None => Vec::new(),
                Some(Value::Map(options)) => match options.borrow().get("cors") {
                    None => Vec::new(),
                    Some(Value::List(l)) => l.borrow().iter().map(|v| v.to_string()).collect(),
                    Some(v) => vec![v.to_string()],
                },
                Some(_) => {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "Las opciones de web.serve() deben ser un mapa, por ejemplo { cors: \"*\" }",
                        span,
                    ));
                }
            },
        };

        server::serve(listener, cors, |req| {
            self.handle_request(&handler_or_routes, req, span)
        });
        Ok(Value::Void)
    }

    fn handle_request(&mut self, target: &Value, req: server::Request, span: Span) -> Response {
        let (path, query) = parse_path_and_query(&req.target);
        let mut headers: HashMap<String, Value> = HashMap::new();
        for (name, value) in &req.headers {
            match headers.get_mut(name) {
                Some(Value::Text(prev)) => {
                    let sep = if name == "cookie" { "; " } else { ", " };
                    prev.push_str(sep);
                    prev.push_str(value);
                }
                _ => {
                    headers.insert(name.clone(), Value::Text(value.clone()));
                }
            }
        }
        let cookies: HashMap<String, Value> = headers
            .get("cookie")
            .map(|v| v.to_string())
            .unwrap_or_default()
            .split(';')
            .filter_map(|pair| pair.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), Value::Text(v.trim().to_string())))
            .collect();

        let map = |m: HashMap<String, Value>| Value::Map(Rc::new(RefCell::new(m)));
        let req_val = map(HashMap::from([
            ("method".to_string(), Value::Text(req.method.clone())),
            ("path".to_string(), Value::Text(path.clone())),
            ("query".to_string(), map(query)),
            ("headers".to_string(), map(headers)),
            ("cookies".to_string(), map(cookies)),
            (
                "body".to_string(),
                Value::Text(String::from_utf8_lossy(&req.body).to_string()),
            ),
        ]));

        let result = match target {
            Value::Map(routes) => {
                let route_key = format!("{} {}", req.method, path);
                let handler = {
                    let routes = routes.borrow();
                    let as_get = (req.method == "HEAD").then(|| format!("GET {}", path));
                    routes
                        .get(&route_key)
                        .or_else(|| routes.get(&as_get?))
                        .or_else(|| routes.get(&path))
                        .or_else(|| routes.get("*"))
                        .cloned()
                };
                match handler {
                    Some(h) => self.invoke_value(h, vec![req_val], span),
                    None => {
                        return Response::text(
                            404,
                            format!("404 Ruta no encontrada: {}", route_key),
                        )
                    }
                }
            }
            other => self.invoke_value(other.clone(), vec![req_val], span),
        };

        match result {
            Ok(Value::Map(m)) if m.borrow().contains_key("__web_response") => {
                build_response(&m.borrow())
            }
            Ok(v) => Response::text(200, v.to_string()),
            Err(e) => {
                eprint!("{}", self.format_error(&e));
                Response::text(500, format!("Error interno de Umbrix: {}", e.message))
            }
        }
    }

    fn call_builtin(
        &mut self,
        name: &str,
        args: Vec<Value>,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        if name == "http.serve" || name == "web.serve" {
            return self.serve_http(args, span);
        }
        if name == "os.exit" {
            return self.exit(&args, span);
        }
        if let Some(res) = stdlib::call_stdlib(name, &args, span) {
            return res;
        }
        match name {
            "say" => {
                let text = args
                    .iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(" ");
                self.emit_line(&text);
                Ok(Value::Void)
            }
            "print" => {
                let text = args
                    .iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(" ");
                if let Some(buf) = &mut self.captured_output {
                    buf.push(text);
                } else {
                    print!("{}", text);
                    let _ = io::stdout().flush();
                }
                Ok(Value::Void)
            }
            "len" => {
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "len() espera 1 argumento",
                        span,
                    ));
                }
                match &args[0] {
                    Value::Text(s) => Ok(Value::Int(s.chars().count() as i64)),
                    Value::List(l) => Ok(Value::Int(l.borrow().len() as i64)),
                    Value::Map(m) => Ok(Value::Int(m.borrow().len() as i64)),
                    other => Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!("len() no soporta '{}'", other.type_name()),
                        span,
                    )),
                }
            }
            "text" => {
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "text() espera 1 argumento",
                        span,
                    ));
                }
                Ok(Value::Text(args[0].to_string()))
            }
            "int" => {
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "int() espera 1 argumento",
                        span,
                    ));
                }
                match &args[0] {
                    Value::Int(v) => Ok(Value::Int(*v)),
                    Value::Float(v) => Ok(Value::Int(*v as i64)),
                    Value::Bool(b) => Ok(Value::Int(if *b { 1 } else { 0 })),
                    Value::Text(s) => s.trim().parse::<i64>().map(Value::Int).map_err(|_| {
                        Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            format!("No se puede convertir '{}' a int", s),
                            span,
                        )
                    }),
                    other => Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!("No se puede convertir '{}' a int", other.type_name()),
                        span,
                    )),
                }
            }
            "float" => {
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "float() espera 1 argumento",
                        span,
                    ));
                }
                match &args[0] {
                    Value::Float(v) => Ok(Value::Float(*v)),
                    Value::Int(v) => Ok(Value::Float(*v as f64)),
                    Value::Text(s) => s.trim().parse::<f64>().map(Value::Float).map_err(|_| {
                        Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            format!("No se puede convertir '{}' a float", s),
                            span,
                        )
                    }),
                    other => Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!("No se puede convertir '{}' a float", other.type_name()),
                        span,
                    )),
                }
            }
            "type_of" => {
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "type_of() espera 1 argumento",
                        span,
                    ));
                }
                Ok(Value::Text(args[0].type_name()))
            }
            "push" => {
                if args.len() != 2 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "push() espera 2 argumentos",
                        span,
                    ));
                }
                if let Value::List(list) = &args[0] {
                    list.borrow_mut().push(args[1].clone());
                    Ok(Value::Void)
                } else {
                    Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "El primer argumento de push() debe ser una lista",
                        span,
                    ))
                }
            }
            "pop" => {
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "pop() espera 1 argumento",
                        span,
                    ));
                }
                if let Value::List(list) = &args[0] {
                    list.borrow_mut().pop().ok_or_else(|| {
                        Diagnostic::new(
                            DiagnosticKind::RuntimeError,
                            "No se puede hacer pop() en una lista vacía",
                            span,
                        )
                    })
                } else {
                    Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "El argumento de pop() debe ser una lista",
                        span,
                    ))
                }
            }
            "map" => {
                if args.len() != 2 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "map() espera 2 argumentos: map(lista, accion)",
                        span,
                    ));
                }
                let Value::List(list) = &args[0] else {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "El primer argumento de map() debe ser una lista",
                        span,
                    ));
                };
                let items = list.borrow().clone();
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    let res = self.invoke_value(args[1].clone(), vec![item], span)?;
                    out.push(res);
                }
                Ok(Value::List(Rc::new(RefCell::new(out))))
            }
            "filter" => {
                if args.len() != 2 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "filter() espera 2 argumentos: filter(lista, predicado)",
                        span,
                    ));
                }
                let Value::List(list) = &args[0] else {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "El primer argumento de filter() debe ser una lista",
                        span,
                    ));
                };
                let items = list.borrow().clone();
                let mut out = Vec::new();
                for item in items {
                    let keep = self.invoke_value(args[1].clone(), vec![item.clone()], span)?;
                    if matches!(keep, Value::Bool(true)) {
                        out.push(item);
                    }
                }
                Ok(Value::List(Rc::new(RefCell::new(out))))
            }
            "sum" => {
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "sum() espera 1 argumento",
                        span,
                    ));
                }
                let Value::List(list) = &args[0] else {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "sum() requiere una lista",
                        span,
                    ));
                };
                let items = list.borrow();
                let mut has_float = false;
                let mut int_sum = 0i64;
                let mut float_sum = 0.0f64;
                for item in items.iter() {
                    match item {
                        Value::Int(v) => {
                            int_sum = int_sum.wrapping_add(*v);
                            float_sum += *v as f64;
                        }
                        Value::Float(v) => {
                            has_float = true;
                            float_sum += *v;
                        }
                        other => {
                            return Err(Diagnostic::new(
                                DiagnosticKind::RuntimeError,
                                format!("sum() no puede sumar '{}'", other.type_name()),
                                span,
                            ));
                        }
                    }
                }
                if has_float {
                    Ok(Value::Float(float_sum))
                } else {
                    Ok(Value::Int(int_sum))
                }
            }
            "upper" => {
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "upper() espera 1 argumento",
                        span,
                    ));
                }
                if let Value::Text(s) = &args[0] {
                    Ok(Value::Text(s.to_uppercase()))
                } else {
                    Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "upper() requiere 'text'",
                        span,
                    ))
                }
            }
            "lower" => {
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "lower() espera 1 argumento",
                        span,
                    ));
                }
                if let Value::Text(s) = &args[0] {
                    Ok(Value::Text(s.to_lowercase()))
                } else {
                    Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "lower() requiere 'text'",
                        span,
                    ))
                }
            }
            "reverse" => {
                if args.len() != 1 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "reverse() espera 1 argumento",
                        span,
                    ));
                }
                match &args[0] {
                    Value::List(l) => {
                        let mut v = l.borrow().clone();
                        v.reverse();
                        Ok(Value::List(Rc::new(RefCell::new(v))))
                    }
                    Value::Text(s) => Ok(Value::Text(s.chars().rev().collect())),
                    other => Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!("reverse() no soporta '{}'", other.type_name()),
                        span,
                    )),
                }
            }
            "trim" => {
                if let Some(Value::Text(s)) = args.first() {
                    Ok(Value::Text(s.trim().to_string()))
                } else {
                    Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "trim() requiere 'text'",
                        span,
                    ))
                }
            }
            "split" => match (args.first(), args.get(1)) {
                (Some(Value::Text(s)), Some(Value::Text(sep))) => {
                    let items: Vec<Value> =
                        s.split(sep.as_str()).map(|p| Value::Text(p.to_string())).collect();
                    Ok(Value::List(Rc::new(RefCell::new(items))))
                }
                _ => Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "split(texto, separador) requiere 2 argumentos 'text'",
                    span,
                )),
            },
            "join" => match (args.first(), args.get(1)) {
                (Some(Value::List(l)), Some(Value::Text(sep))) => {
                    let joined = l
                        .borrow()
                        .iter()
                        .map(|v| v.to_string())
                        .collect::<Vec<_>>()
                        .join(sep);
                    Ok(Value::Text(joined))
                }
                _ => Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "join(lista, separador) requiere una lista y un separador 'text'",
                    span,
                )),
            },
            "replace" => match (args.first(), args.get(1), args.get(2)) {
                (Some(Value::Text(s)), Some(Value::Text(from)), Some(Value::Text(to))) => {
                    Ok(Value::Text(s.replace(from.as_str(), to.as_str())))
                }
                _ => Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "replace(texto, buscar, reemplazo) requiere 3 argumentos 'text'",
                    span,
                )),
            },
            "contains" => match (args.first(), args.get(1)) {
                (Some(Value::Text(s)), Some(Value::Text(sub))) => {
                    Ok(Value::Bool(s.contains(sub.as_str())))
                }
                (Some(Value::List(l)), Some(target)) => {
                    Ok(Value::Bool(l.borrow().iter().any(|v| v.equals(target))))
                }
                (Some(Value::Map(m)), Some(Value::Text(k))) => {
                    Ok(Value::Bool(m.borrow().contains_key(k)))
                }
                _ => Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "contains() requiere (text, text), (list, valor) o (map, clave)",
                    span,
                )),
            },
            "starts_with" => match (args.first(), args.get(1)) {
                (Some(Value::Text(s)), Some(Value::Text(p))) => {
                    Ok(Value::Bool(s.starts_with(p.as_str())))
                }
                _ => Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "starts_with(texto, prefijo) requiere 2 argumentos 'text'",
                    span,
                )),
            },
            "ends_with" => match (args.first(), args.get(1)) {
                (Some(Value::Text(s)), Some(Value::Text(p))) => {
                    Ok(Value::Bool(s.ends_with(p.as_str())))
                }
                _ => Err(Diagnostic::new(
                    DiagnosticKind::RuntimeError,
                    "ends_with(texto, sufijo) requiere 2 argumentos 'text'",
                    span,
                )),
            },
            "input" => {
                if let Some(prompt) = args.first() {
                    print!("{}", prompt);
                    let _ = io::stdout().flush();
                }
                let mut line = String::new();
                io::stdin().read_line(&mut line).map_err(|e| {
                    Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!("Error leyendo entrada: {}", e),
                        span,
                    )
                })?;
                Ok(Value::Text(
                    line.trim_end_matches(&['\r', '\n'][..]).to_string(),
                ))
            }
            other => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("Función integrada desconocida '{}'", other),
                span,
            )),
        }
    }
}

impl Default for Interpreter {
    fn default() -> Self {
        Self::new()
    }
}

fn register_builtins(env: &Rc<RefCell<Env>>) {
    let names = [
        "say", "print", "len", "text", "int", "float", "type_of", "push", "pop", "input", "map",
        "filter", "sum", "upper", "lower", "reverse", "trim", "split", "join", "replace",
        "contains", "starts_with", "ends_with",
    ];
    let mut e = env.borrow_mut();
    for name in names {
        e.define(name.to_string(), Value::Builtin(name.to_string()), false);
    }
}

#[inline(always)]
fn stack_position() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

/// Turns the map returned by `web.html`, `web.json`, etc. into an HTTP response.
fn build_response(m: &HashMap<String, Value>) -> Response {
    let mut status = match m.get("status") {
        Some(Value::Int(c)) => *c,
        _ => 200,
    };
    let mut content_type = m
        .get("content_type")
        .map(|v| v.to_string())
        .unwrap_or_else(|| "text/plain; charset=utf-8".to_string());
    let body = match m.get("file") {
        Some(path) => fs::read(path.to_string()).unwrap_or_else(|_| {
            status = 404;
            content_type = "text/plain; charset=utf-8".to_string();
            b"404 Archivo no disponible".to_vec()
        }),
        None => m
            .get("body")
            .map(|v| v.to_string())
            .unwrap_or_default()
            .into_bytes(),
    };
    let mut headers = Vec::new();
    if let Some(Value::Map(extra)) = m.get("headers") {
        for (k, v) in extra.borrow().iter() {
            match v {
                Value::List(items) => headers.extend(
                    items
                        .borrow()
                        .iter()
                        .map(|item| (k.clone(), item.to_string())),
                ),
                single => headers.push((k.clone(), single.to_string())),
            }
        }
    }
    if !headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
    {
        headers.push(("Content-Type".to_string(), content_type));
    }
    Response {
        status,
        headers,
        body,
    }
}

fn parse_path_and_query(raw: &str) -> (String, HashMap<String, Value>) {
    let mut query = HashMap::new();
    let (path, qs) = match raw.split_once('?') {
        Some((p, q)) => (p.to_string(), q),
        None => return (raw.to_string(), query),
    };
    for pair in qs.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        query.insert(url_decode(k), Value::Text(url_decode(v)));
    }
    (path, query)
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Runs `script` with the first runtime that is installed, and only with that one.
fn run_first_available(runtimes: &[&str], script: &str) -> io::Result<std::process::Output> {
    let mut last = io::Error::from(io::ErrorKind::NotFound);
    for exe in runtimes {
        let mut cmd = Command::new(exe);
        cmd.arg("-").env("PYTHONIOENCODING", "utf-8");
        match stdlib::run_with_input(&mut cmd, script) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => last = e,
            other => return other,
        }
    }
    Err(last)
}

fn exec_bridge(lang: &str, script: &str, span: Span) -> Result<Value, Diagnostic> {
    let output = match lang.to_lowercase().as_str() {
        // Scripts travel through standard input: unlike arguments they have no size
        // limit and other users cannot read them in the process list.
        "python" | "py" => run_first_available(&["python", "python3", "py"], script),
        "js" | "javascript" | "node" => run_first_available(&["node"], script),
        other => {
            return Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("Lenguaje de bridge no soportado aún en ejecución directa: '{}'", other),
                span,
            )
            .with_hint("Usa 'bridge python \"...\"' o 'bridge js \"...\"' (para C/C++/Go/C# usa la librería C-ABI 'umbrix-ffi')"));
        }
    };

    match output {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout)
                .trim_end_matches(&['\r', '\n'][..])
                .to_string();
            Ok(Value::Text(stdout))
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("Error en bridge {}: {}", lang, stderr),
                span,
            ))
        }
        Err(e) => Err(Diagnostic::new(
            DiagnosticKind::RuntimeError,
            format!("No se pudo ejecutar el runtime de '{}': {}", lang, e),
            span,
        )),
    }
}

/// Longest range that may become a list (about 2 GB of memory).
const MAX_RANGE_LIST: i64 = 50_000_000;

fn eval_binary(op: BinaryOp, lv: Value, rv: Value, span: Span) -> Result<Value, Diagnostic> {
    match op {
        BinaryOp::Add => match (lv, rv) {
            (Value::Int(a), Value::Int(b)) => Ok(Value::Int(a.wrapping_add(b))),
            (Value::Float(a), Value::Float(b)) => Ok(Value::Float(a + b)),
            (Value::Int(a), Value::Float(b)) => Ok(Value::Float(a as f64 + b)),
            (Value::Float(a), Value::Int(b)) => Ok(Value::Float(a + b as f64)),
            (Value::Text(a), Value::Text(b)) => Ok(Value::Text(format!("{}{}", a, b))),
            (a, b) => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("No se puede sumar '{}' y '{}'", a.type_name(), b.type_name()),
                span,
            )),
        },
        BinaryOp::Sub => match (lv, rv) {
            (Value::Int(a), Value::Int(b)) => Ok(Value::Int(a.wrapping_sub(b))),
            (Value::Float(a), Value::Float(b)) => Ok(Value::Float(a - b)),
            (Value::Int(a), Value::Float(b)) => Ok(Value::Float(a as f64 - b)),
            (Value::Float(a), Value::Int(b)) => Ok(Value::Float(a - b as f64)),
            (a, b) => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("No se puede restar '{}' y '{}'", a.type_name(), b.type_name()),
                span,
            )),
        },
        BinaryOp::Mul => match (lv, rv) {
            (Value::Int(a), Value::Int(b)) => Ok(Value::Int(a.wrapping_mul(b))),
            (Value::Float(a), Value::Float(b)) => Ok(Value::Float(a * b)),
            (Value::Int(a), Value::Float(b)) => Ok(Value::Float(a as f64 * b)),
            (Value::Float(a), Value::Int(b)) => Ok(Value::Float(a * b as f64)),
            (a, b) => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!(
                    "No se puede multiplicar '{}' y '{}'",
                    a.type_name(),
                    b.type_name()
                ),
                span,
            )),
        },
        BinaryOp::Div => match (lv, rv) {
            (Value::Int(_), Value::Int(0)) => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                "División por cero",
                span,
            )),
            (Value::Int(a), Value::Int(b)) => Ok(Value::Int(a.wrapping_div(b))),
            (Value::Float(a), Value::Float(b)) => {
                if b == 0.0 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "División por cero",
                        span,
                    ));
                }
                Ok(Value::Float(a / b))
            }
            (Value::Int(a), Value::Float(b)) => {
                if b == 0.0 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "División por cero",
                        span,
                    ));
                }
                Ok(Value::Float(a as f64 / b))
            }
            (Value::Float(a), Value::Int(b)) => {
                if b == 0 {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        "División por cero",
                        span,
                    ));
                }
                Ok(Value::Float(a / b as f64))
            }
            (a, b) => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("No se puede dividir '{}' y '{}'", a.type_name(), b.type_name()),
                span,
            )),
        },
        BinaryOp::Mod => match (lv, rv) {
            (Value::Int(_), Value::Int(0)) => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                "Módulo por cero",
                span,
            )),
            (Value::Int(a), Value::Int(b)) => Ok(Value::Int(a.wrapping_rem(b))),
            (Value::Float(a), Value::Float(b)) => Ok(Value::Float(a % b)),
            (a, b) => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!("Operador '%' inválido entre '{}' y '{}'", a.type_name(), b.type_name()),
                span,
            )),
        },
        BinaryOp::Eq => Ok(Value::Bool(lv.equals(&rv))),
        BinaryOp::Neq => Ok(Value::Bool(!lv.equals(&rv))),
        BinaryOp::Lt | BinaryOp::Lte | BinaryOp::Gt | BinaryOp::Gte => {
            let cmp = match (&lv, &rv) {
                (Value::Int(a), Value::Int(b)) => a.cmp(b),
                (Value::Float(a), Value::Float(b)) => {
                    a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
                }
                (Value::Int(a), Value::Float(b)) => (*a as f64)
                    .partial_cmp(b)
                    .unwrap_or(std::cmp::Ordering::Equal),
                (Value::Float(a), Value::Int(b)) => a
                    .partial_cmp(&(*b as f64))
                    .unwrap_or(std::cmp::Ordering::Equal),
                (Value::Text(a), Value::Text(b)) => a.cmp(b),
                _ => {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!("No se pueden comparar '{}' y '{}'", lv.type_name(), rv.type_name()),
                        span,
                    ));
                }
            };
            let res = match op {
                BinaryOp::Lt => cmp.is_lt(),
                BinaryOp::Lte => cmp.is_le(),
                BinaryOp::Gt => cmp.is_gt(),
                BinaryOp::Gte => cmp.is_ge(),
                _ => unreachable!(),
            };
            Ok(Value::Bool(res))
        }
        BinaryOp::Range => match (lv, rv) {
            (Value::Int(start), Value::Int(end)) => {
                if end.saturating_sub(start) > MAX_RANGE_LIST {
                    return Err(Diagnostic::new(
                        DiagnosticKind::RuntimeError,
                        format!(
                            "El rango {}..{} es demasiado grande para guardarlo en una lista",
                            start, end
                        ),
                        span,
                    )
                    .with_hint("Recórrelo directamente con 'loop i in a..b'"));
                }
                let items: Vec<Value> = (start..end).map(Value::Int).collect();
                Ok(Value::List(Rc::new(RefCell::new(items))))
            }
            (a, b) => Err(Diagnostic::new(
                DiagnosticKind::RuntimeError,
                format!(
                    "El rango '..' requiere enteros, se obtuvo '{}' y '{}'",
                    a.type_name(),
                    b.type_name()
                ),
                span,
            )),
        },
        BinaryOp::And | BinaryOp::Or => unreachable!("short-circuit handled above"),
    }
}
