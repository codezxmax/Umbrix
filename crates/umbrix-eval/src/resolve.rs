//! Turns the syntax tree into `ir`, deciding where each variable lives.

use crate::debug::{shown, DebugInfo};
use crate::ir::*;
use crate::link::plain_name;
use crate::native::Native;
use crate::text::Text;
use crate::value::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use umbrix_ast::visit::{in_effect_order, walk_expr, walk_stmts};
use umbrix_ast::{
    self as ast, AssignTarget, BinaryOp, Diagnostic, DiagnosticKind, Expr, ExprKind, MatchPattern,
    Program, Span, Stmt, StmtKind, TemplatePart, UnaryOp,
};

/// Goes in the key of a captured variable that another one with its name hides.
const HIDDEN: char = '\0';

/// Names with a number of their own: globals, shapes or contracts.
#[derive(Clone, Default)]
pub struct Symbols {
    ids: HashMap<Text, u32>,
    names: Vec<Text>,
}

impl Symbols {
    pub fn id(&mut self, name: &Text) -> u32 {
        if let Some(&id) = self.ids.get(name) {
            return id;
        }
        let id = self.names.len() as u32;
        self.ids.insert(name.clone(), id);
        self.names.push(name.clone());
        id
    }

    fn known(&self, name: &str) -> Option<u32> {
        self.ids.get(name).copied()
    }

    pub fn names(&self) -> &[Text] {
        &self.names
    }
}

/// What different files of one program share.
#[derive(Clone, Default)]
pub struct Names {
    pub globals: Symbols,
    pub shapes: Symbols,
    pub contracts: Symbols,
    /// Globals that still are what the runtime provides: functions...
    natives: HashMap<u32, Native>,
    /// ...and modules like `math`, with their functions.
    modules: HashMap<u32, Arc<HashMap<&'static str, Native>>>,
    /// One copy of each text, so comparing names is comparing addresses.
    texts: HashSet<Text>,
    /// Where each variable is, when someone wants to stop the program and look.
    pub(crate) debug: Option<DebugInfo>,
    /// Only to compile the program or to run it once compiled.
    pub compiled: Option<CompiledNames>,
}

/// What a compiled program needs from the resolver. Its variables never share a slot, so
/// each one can have its own type.
#[derive(Clone, Default)]
pub struct CompiledNames {
    pub parts: Parts,
    /// The code of each action, when it already exists.
    pub code: &'static [Compiled],
}

impl Names {
    /// Registers a global provided by the runtime.
    pub fn add_native(&mut self, name: &str, value: &Value) {
        let id = self.globals.id(&Text::from(name));
        match value {
            Value::Builtin(native) => {
                self.natives.insert(id, *native);
            }
            Value::Map(members) => {
                let members = members.borrow();
                let functions = members.values().filter_map(|v| match v {
                    Value::Builtin(n) => Some((n.name(), *n)),
                    _ => None,
                });
                self.modules.insert(id, Arc::new(functions.collect()));
            }
            _ => {}
        }
    }

    pub fn text(&mut self, s: &str) -> Text {
        if let Some(t) = self.texts.get(s) {
            return t.clone();
        }
        let t = Text::from(s);
        self.texts.insert(t.clone());
        t
    }

    /// The number of a new action, and its code if the program is compiled.
    fn new_proto(&mut self) -> (u32, Option<Compiled>) {
        let Some(compiled) = &mut self.compiled else {
            return (0, None);
        };
        let id = compiled.parts.protos.len();
        compiled.parts.protos.push(None);
        (id as u32, compiled.code.get(id).copied())
    }

    fn keep(&mut self, proto: Proto) -> Arc<Proto> {
        let proto = Arc::new(proto);
        if let Some(compiled) = &mut self.compiled {
            compiled.parts.protos[proto.id as usize] = Some(Arc::clone(&proto));
        }
        proto
    }
}

struct Var {
    place: Place,
    mutable: bool,
    /// Code of the same action only sees it after its declaration; inner actions, which run
    /// later, see it always.
    declared: bool,
}

#[derive(Default)]
struct Scope {
    vars: HashMap<String, Var>,
}

/// An action being resolved.
struct Frame {
    scopes: Vec<Scope>,
    /// Names used by actions inside this one. Their variables need a cell.
    shared: HashSet<String>,
    next_slot: u32,
    slots: u32,
    next_cell: u32,
    cells: u32,
    captures: Vec<Capture>,
    captured: HashMap<String, (u32, bool)>,
    /// Its number for the debugger.
    debug_id: u32,
}

impl Frame {
    fn new(shared: HashSet<String>) -> Self {
        Self {
            scopes: Vec::new(),
            shared,
            next_slot: 0,
            slots: 0,
            next_cell: 0,
            cells: 0,
            captures: Vec::new(),
            captured: HashMap::new(),
            debug_id: 0,
        }
    }

    fn new_place(&mut self, name: &str) -> Place {
        if self.shared.contains(name) {
            self.next_cell += 1;
            self.cells = self.cells.max(self.next_cell);
            Place::Cell(self.next_cell - 1)
        } else {
            self.next_slot += 1;
            self.slots = self.slots.max(self.next_slot);
            Place::Slot(self.next_slot - 1)
        }
    }
}

pub struct Resolver<'n> {
    names: &'n mut Names,
    /// Statement being resolved, noted in the actions it contains.
    at: Span,
    /// The file itself first, then each action around the current code.
    frames: Vec<Frame>,
}

/// Resolves a whole file. Its variables outside any block are globals.
pub fn resolve(program: &Program, names: &mut Names) -> Arc<Proto> {
    let (id, compiled) = names.new_proto();
    let mut r = Resolver {
        names,
        at: Span::default(),
        frames: vec![Frame::new(shared_names(&program.stmts))],
    };
    let steps = in_effect_order(&program.stmts)
        .into_iter()
        .map(|s| r.stmt(s))
        .collect();
    let frame = r.frames.pop().expect("the frame of the file");
    names.keep(Proto {
        id,
        compiled,
        name: Text::from("<programa>"),
        params: Vec::new(),
        required: 0,
        is_method: false,
        is_simple: compiled.is_none() && frame.cells == 0,
        slots: frame.slots as usize,
        cells: frame.cells as usize,
        captures: Vec::new(),
        at: Span::default(),
        body: Block { fresh: 0..0, steps },
    })
}

/// Every name used by the actions written inside `stmts`.
fn shared_names(stmts: &[Stmt]) -> HashSet<String> {
    let mut inner_stmts: Vec<&Stmt> = Vec::new();
    let mut inner_exprs: Vec<&Expr> = Vec::new();
    walk_stmts(
        stmts,
        &mut |s| {
            if matches!(s.kind, StmtKind::ActDecl { .. } | StmtKind::Spawn { .. }) {
                inner_stmts.push(s);
            }
        },
        &mut |e| {
            if matches!(e.kind, ExprKind::Lambda { .. } | ExprKind::Spawn { .. }) {
                inner_exprs.push(e);
            }
        },
    );
    let assigned = std::cell::RefCell::new(HashSet::new());
    let mut read = HashSet::new();
    let mut on_stmt = |s: &Stmt| {
        if let StmtKind::Assign {
            target: AssignTarget::Ident { name, .. },
            ..
        } = &s.kind
        {
            assigned.borrow_mut().insert(name.clone());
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
    read.extend(assigned.into_inner());
    read
}

/// Names that the statements of a block declare in it, and whether they can change.
fn declared_names(stmts: &[Stmt]) -> Vec<(&str, bool)> {
    let mut out = Vec::new();
    for s in stmts {
        match &s.kind {
            StmtKind::Binding { name, mutable, .. } => out.push((name.as_str(), *mutable)),
            StmtKind::ActDecl { name, .. } | StmtKind::EnumDecl { name, .. } => {
                out.push((name.as_str(), false))
            }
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
            } => out.extend(names.iter().chain(rest).map(|n| (n.as_str(), *mutable))),
            _ => {}
        }
    }
    out
}

fn runtime_error(message: String, span: Span) -> Box<Diagnostic> {
    Box::new(Diagnostic::new(DiagnosticKind::RuntimeError, message, span))
}

/// The `e` of `name = name + e`.
fn added_to<'e>(name: &str, value: &'e Expr) -> Option<&'e Expr> {
    match &value.kind {
        ExprKind::Binary {
            left,
            op: BinaryOp::Add,
            right,
        } if matches!(&left.kind, ExprKind::Ident(n) if n == name) => Some(right),
        _ => None,
    }
}

fn runs_code(e: &Expr) -> bool {
    let mut found = false;
    walk_expr(e, &mut |_| {}, &mut |e| {
        found |= matches!(
            e.kind,
            ExprKind::Call { .. } | ExprKind::Bridge { .. } | ExprKind::Spawn { .. }
        )
    });
    found
}

impl Resolver<'_> {
    fn frame(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("there is always a frame")
    }

    // ---------- Variables ----------

    /// Declares a variable in the current scope and returns its place.
    fn declare(&mut self, name: &str, mutable: bool) -> Place {
        let frame = self.frames.last_mut().expect("there is always a frame");
        if frame.scopes.is_empty() {
            let name = self.names.text(name);
            let id = self.names.globals.id(&name);
            self.names.natives.remove(&id);
            self.names.modules.remove(&id);
            return Place::Global(id);
        }
        let scope = frame.scopes.last().expect("checked above");
        let place = match scope.vars.get(name) {
            Some(var) => var.place,
            None => frame.new_place(name),
        };
        let var = Var {
            place,
            mutable,
            declared: true,
        };
        let scope = frame.scopes.last_mut().expect("checked above");
        scope.vars.insert(name.to_string(), var);
        place
    }

    fn lookup(&mut self, name: &str) -> (Place, bool) {
        let frame = self.frame();
        for scope in frame.scopes.iter().rev() {
            if let Some(var) = scope.vars.get(name).filter(|v| v.declared) {
                return (var.place, var.mutable);
            }
        }
        if let Some((i, mutable)) = self.capture(self.frames.len() - 1, name) {
            return (Place::Upvalue(i), mutable);
        }
        let name = self.names.text(name);
        // Whether a global can change is only known when the program runs.
        (Place::Global(self.names.globals.id(&name)), true)
    }

    /// Makes a variable of an outer action reachable from frame `at`.
    fn capture(&mut self, at: usize, name: &str) -> Option<(u32, bool)> {
        if at == 0 {
            return None;
        }
        if let Some(&found) = self.frames[at].captured.get(name) {
            return Some(found);
        }
        let outer = at - 1;
        let local = self.frames[outer]
            .scopes
            .iter()
            .rev()
            .find_map(|s| s.vars.get(name))
            .map(|v| (v.place, v.mutable));
        let (source, mutable) = match local {
            Some((Place::Cell(i), mutable)) => (Capture::Cell(i), mutable),
            Some(_) => unreachable!("names used by inner actions live in cells"),
            None => {
                let (i, mutable) = self.capture(outer, name)?;
                (Capture::Upvalue(i), mutable)
            }
        };
        let frame = &mut self.frames[at];
        let index = frame.captures.len() as u32;
        frame.captures.push(source);
        frame.captured.insert(name.to_string(), (index, mutable));
        Some((index, mutable))
    }

    /// The variable that an inner action finds while the one it names has not reached its
    /// declaration: `fijo x = map(xs, \n => n + x)`, where another `x` already exists.
    fn hidden(&mut self, name: &str) -> Option<Place> {
        let here = self.frames.len() - 1;
        let mut found_late = false;
        let mut earlier = None;
        'search: for (at, frame) in self.frames[..here].iter().enumerate().rev() {
            for var in frame.scopes.iter().rev().filter_map(|s| s.vars.get(name)) {
                match (found_late, var.declared, var.place) {
                    (false, true, _) => return None,
                    (false, false, _) => found_late = true,
                    (true, true, Place::Cell(cell)) => {
                        earlier = Some((at, cell));
                        break 'search;
                    }
                    (true, ..) => {}
                }
            }
        }
        if !found_late || self.frames[here].scopes.iter().any(|s| s.vars.contains_key(name)) {
            return None;
        }
        let Some((home, cell)) = earlier else {
            let id = self.names.globals.known(name)?;
            return Some(Place::Global(id));
        };
        let key = format!("{name}{HIDDEN}{home}:{cell}");
        let mut source = Capture::Cell(cell);
        let mut index = 0;
        for frame in &mut self.frames[home + 1..] {
            index = match frame.captured.get(&key) {
                Some((index, _)) => *index,
                None => {
                    let index = frame.captures.len() as u32;
                    frame.captures.push(source);
                    frame.captured.insert(key.clone(), (index, false));
                    index
                }
            };
            source = Capture::Upvalue(index);
        }
        Some(Place::Upvalue(index))
    }

    fn read(&mut self, name: &str, place: Place) -> Op {
        match self.hidden(name) {
            Some(earlier) => Op::ReadLate(place, earlier),
            None => Op::Read(place),
        }
    }

    // ---------- Scopes ----------

    /// Runs `inside` in a new scope and tells which cells it must renew.
    fn scoped<T>(
        &mut self,
        stmts: &[Stmt],
        inside: impl FnOnce(&mut Self) -> T,
        first: impl FnOnce(&mut Self),
    ) -> (std::ops::Range<u32>, T) {
        let frame = self.frame();
        let (slot, cell) = (frame.next_slot, frame.next_cell);
        frame.scopes.push(Scope::default());
        first(self);
        // Cells for the names this block will declare: an action may use one of them
        // before its line, like two actions that call each other.
        for (name, mutable) in declared_names(stmts) {
            let frame = self.frame();
            let scope = frame.scopes.last().expect("pushed above");
            if frame.shared.contains(name) && !scope.vars.contains_key(name) {
                let place = frame.new_place(name);
                let var = Var {
                    place,
                    mutable,
                    declared: false,
                };
                let scope = frame.scopes.last_mut().expect("pushed above");
                scope.vars.insert(name.to_string(), var);
            }
        }
        let fresh = cell..self.frame().next_cell;
        let out = inside(self);
        let is_compiled = self.names.compiled.is_some();
        let frame = self.frame();
        frame.scopes.pop();
        if !is_compiled {
            frame.next_slot = slot;
            frame.next_cell = cell;
        }
        (fresh, out)
    }

    fn block(&mut self, stmts: &[Stmt]) -> Block {
        self.block_with(stmts, |_| {})
    }

    /// A block whose first variables are declared by `first`, like the one of a loop.
    fn block_with(&mut self, stmts: &[Stmt], first: impl FnOnce(&mut Self)) -> Block {
        let (fresh, steps) = self.scoped(
            stmts,
            |r| {
                in_effect_order(stmts)
                    .into_iter()
                    .map(|s| r.stmt(s))
                    .collect()
            },
            first,
        );
        Block { fresh, steps }
    }

    /// Code with a frame of its own. `isolated` code only sees globals.
    fn proto(
        &mut self,
        name: &str,
        params: &[ast::Param],
        body: &[Stmt],
        method: bool,
        isolated: bool,
    ) -> Arc<Proto> {
        let at = self.at;
        let (id, compiled) = self.names.new_proto();
        let outer = if isolated {
            // Keep a frame without scopes at the bottom: that is what globals are.
            std::mem::replace(&mut self.frames, vec![Frame::new(HashSet::new())])
        } else {
            Vec::new()
        };
        let mut shared = shared_names(body);
        for p in params {
            if let Some(d) = &p.default {
                let give = Stmt::new(StmtKind::Give(Some(d.clone())), d.span);
                shared.extend(shared_names(std::slice::from_ref(&give)));
            }
        }
        let mut frame = Frame::new(shared);
        if let Some(debug) = &mut self.names.debug {
            frame.debug_id = debug.new_action();
        }
        self.frames.push(frame);
        let mut resolved = Vec::with_capacity(params.len() + 1);
        let block = self.block_with(body, |r| {
            // Slots of the parameters come first and in order: the caller fills them.
            let given = params.iter().filter(|p| !(method && p.name == "self"));
            let this = method.then_some("self");
            for (i, name) in this
                .into_iter()
                .chain(given.clone().map(|p| p.name.as_str()))
                .enumerate()
            {
                let frame = r.frame();
                frame.next_slot = i as u32 + 1;
                frame.slots = frame.slots.max(frame.next_slot);
                let place = if frame.shared.contains(name) {
                    frame.new_place(name)
                } else {
                    Place::Slot(i as u32)
                };
                let var = Var {
                    place,
                    mutable: false,
                    declared: false,
                };
                frame
                    .scopes
                    .last_mut()
                    .expect("inside a block")
                    .vars
                    .insert(name.to_string(), var);
                resolved.push(Param {
                    name: r.names.text(name),
                    place,
                    default: None,
                    ty: None,
                });
            }
            let reveal = |r: &mut Self, name: &str| {
                let vars = &mut r.frame().scopes.last_mut().expect("inside a block").vars;
                vars.get_mut(name).expect("declared above").declared = true;
            };
            if method {
                reveal(r, "self");
            }
            // A default may use the parameters before it.
            for (p, out) in given.zip(resolved.iter_mut().skip(method as usize)) {
                out.default = p.default.as_ref().map(|d| r.expr(d));
                out.ty = p.ty.clone();
                reveal(r, &p.name);
            }
        });
        let frame = self.frames.pop().expect("pushed above");
        if let Some(debug) = &mut self.names.debug {
            let outer = frame.captured.iter().filter(|(name, _)| !name.contains(HIDDEN));
            let outer = outer.map(|(name, (i, _))| (Text::from(shown(name)), Place::Upvalue(*i)));
            debug.note_captures(frame.debug_id, outer.collect());
        }
        if isolated {
            self.frames = outer;
        }
        let required = resolved
            .iter()
            .skip(method as usize)
            .filter(|p| p.default.is_none())
            .count();
        let name = self.names.text(&plain_name(name));
        self.names.keep(Proto {
            id,
            compiled,
            name,
            params: resolved,
            required,
            is_method: method,
            is_simple: compiled.is_none() && frame.cells == 0,
            slots: frame.slots as usize,
            cells: frame.cells as usize,
            captures: frame.captures,
            at,
            body: block,
        })
    }

    /// An expression that will run apart, with access to the globals only.
    fn detached(&mut self, expr: &Expr) -> Arc<Proto> {
        let give = Stmt::new(StmtKind::Give(Some(expr.clone())), expr.span);
        self.proto("<valor por defecto>", &[], &[give], false, true)
    }

    fn fields(&mut self, fields: &[ast::FieldDef]) -> Vec<FieldInfo> {
        fields
            .iter()
            .map(|f| FieldInfo {
                name: self.names.text(&f.name),
                default: f.default.as_ref().map(|d| self.detached(d)),
            })
            .collect()
    }

    /// Tells the debugger which variables a statement can use.
    fn note_variables(&mut self, at: Span) {
        let Some(debug) = &mut self.names.debug else {
            return;
        };
        let frame = self.frames.last().expect("there is always a frame");
        let scopes = frame.scopes.iter().rev();
        let mut visible: Vec<(Text, Place)> = Vec::new();
        for scope in scopes {
            let mut vars: Vec<_> = scope.vars.iter().filter(|(_, v)| v.declared).collect();
            vars.sort_by_key(|(name, _)| name.as_str());
            visible.extend(vars.iter().map(|(n, v)| (Text::from(shown(n)), v.place)));
        }
        debug.note(at, frame.debug_id, visible);
    }

    // ---------- Statements ----------

    fn stmt(&mut self, stmt: &Stmt) -> Step {
        self.at = stmt.span;
        self.note_variables(stmt.span);
        Step {
            kind: self.stmt_kind(stmt),
            span: stmt.span,
        }
    }

    fn stmt_kind(&mut self, stmt: &Stmt) -> StepKind {
        match &stmt.kind {
            StmtKind::Binding {
                name,
                mutable,
                value,
                ..
            } => {
                let value = self.expr(value);
                StepKind::Set {
                    place: self.declare(name, *mutable),
                    value,
                    mutable: *mutable,
                }
            }
            StmtKind::DestructureMap {
                names,
                rest,
                mutable,
                value,
            } => {
                let value = self.expr(value);
                StepKind::OpenMap {
                    names: names
                        .iter()
                        .map(|n| (self.names.text(&plain_name(n)), self.declare(n, *mutable)))
                        .collect(),
                    rest: rest.as_ref().map(|n| self.declare(n, *mutable)),
                    mutable: *mutable,
                    value,
                }
            }
            StmtKind::DestructureList {
                names,
                rest,
                mutable,
                value,
            } => {
                let value = self.expr(value);
                StepKind::OpenList {
                    names: names.iter().map(|n| self.declare(n, *mutable)).collect(),
                    rest: rest.as_ref().map(|n| self.declare(n, *mutable)),
                    mutable: *mutable,
                    value,
                }
            }
            StmtKind::Assign { target, value } => self.assign(target, value),
            StmtKind::ActDecl {
                name, params, body, ..
            } => {
                // Declared first, so it can call itself.
                let place = self.declare(name, false);
                let proto = self.proto(name, params, body, false, false);
                StepKind::Set {
                    place,
                    value: Node {
                        op: Op::Lambda(proto),
                        span: stmt.span,
                    },
                    mutable: false,
                }
            }
            StmtKind::ShapeDecl {
                name,
                contracts,
                fields,
                methods,
                ..
            } => {
                let id = self.names.text(name);
                let name = self.names.text(&plain_name(name));
                let code = ShapeCode {
                    id: self.names.shapes.id(&id),
                    contracts: contracts
                        .iter()
                        .map(|c| {
                            let c = self.names.text(c);
                            (self.names.contracts.id(&c), c)
                        })
                        .collect(),
                    fields: self.fields(fields),
                    methods: methods
                        .iter()
                        .map(|m| {
                            let proto = self.proto(&m.name, &m.params, &m.body, true, true);
                            (self.names.text(&m.name), proto)
                        })
                        .collect(),
                    name,
                };
                let code = Arc::new(code);
                if let Some(compiled) = &mut self.names.compiled {
                    compiled.parts.shapes.push(Arc::clone(&code));
                }
                StepKind::Shape(code)
            }
            StmtKind::ContractDecl { name, methods } => {
                let name = self.names.text(name);
                let id = self.names.contracts.id(&name);
                let methods: Vec<_> = methods
                    .iter()
                    .filter_map(|m| {
                        let body = m.body.as_ref()?;
                        let proto = self.proto(&m.name, &m.params, body, true, true);
                        Some((self.names.text(&m.name), proto))
                    })
                    .collect();
                if let Some(compiled) = &mut self.names.compiled {
                    compiled.parts.contracts.push((id, methods.clone()));
                }
                StepKind::Contract { id, methods }
            }
            StmtKind::EnumDecl { name, variants, .. } => {
                let set = self.names.text(&plain_name(name));
                let variants: Vec<_> = variants
                    .iter()
                    .map(|v| {
                        Arc::new(VariantInfo {
                            set: set.clone(),
                            name: self.names.text(&v.name),
                            fields: self.fields(&v.fields),
                        })
                    })
                    .collect();
                if let Some(compiled) = &mut self.names.compiled {
                    compiled.parts.variants.extend(variants.iter().cloned());
                }
                StepKind::Enum {
                    place: self.declare(name, false),
                    variants,
                }
            }
            StmtKind::Use { path, alias } => StepKind::Use {
                path: path.clone(),
                alias: alias.as_ref().map(|a| self.declare(a, false)),
            },
            StmtKind::Spawn { body } => {
                StepKind::Spawn(self.proto("<paralelo>", &[], body, false, false))
            }
            StmtKind::Give(value) => StepKind::Give(value.as_ref().map(|e| self.expr(e))),
            StmtKind::Say(value) => StepKind::Say(self.expr(value)),
            StmtKind::When {
                condition,
                then_branch,
                else_branch,
            } => StepKind::When {
                condition: self.expr(condition),
                then: self.block(then_branch),
                other: else_branch.as_ref().map(|b| self.block(b)),
            },
            StmtKind::Match { subject, arms } => StepKind::Match {
                subject: self.expr(subject),
                arms: arms
                    .iter()
                    .map(|arm| {
                        self.arm(&arm.pattern, arm.guard.as_ref(), |r| r.block(&arm.body))
                    })
                    .collect(),
            },
            StmtKind::LoopTimes { count, body } => StepKind::Times {
                count: self.expr(count),
                body: self.block(body),
            },
            StmtKind::LoopWhile { condition, body } => StepKind::While {
                condition: self.expr(condition),
                body: self.block(body),
            },
            StmtKind::LoopIn {
                var,
                value_var,
                iterable,
                body,
            } => {
                let iterable = self.expr(iterable);
                let mut places = (Place::Slot(0), None);
                let body = self.block_with(body, |r| {
                    places.0 = r.declare(var, false);
                    places.1 = value_var.as_ref().map(|v| r.declare(v, false));
                });
                match places {
                    (key, Some(value)) => StepKind::Pairs {
                        key,
                        value,
                        iterable,
                        body,
                    },
                    (var, None) => StepKind::Each {
                        var,
                        iterable,
                        body,
                    },
                }
            }
            StmtKind::Try {
                body,
                error,
                handler,
            } => {
                let body = self.block(body);
                let mut place = None;
                let handler = self.block_with(handler, |r| {
                    place = error.as_ref().map(|name| r.declare(name, false));
                });
                StepKind::Try {
                    body,
                    error: place,
                    handler,
                }
            }
            StmtKind::Stop => StepKind::Stop,
            StmtKind::Skip => StepKind::Skip,
            StmtKind::ExprStmt(e) => StepKind::Eval(self.expr(e)),
        }
    }

    /// The native module that an expression names, if it is one.
    fn native_module(&mut self, e: &Expr) -> Option<Arc<HashMap<&'static str, Native>>> {
        let ExprKind::Ident(name) = &e.kind else {
            return None;
        };
        match self.lookup(name).0 {
            Place::Global(id) => self.names.modules.get(&id).cloned(),
            _ => None,
        }
    }

    fn assign(&mut self, target: &AssignTarget, value: &Expr) -> StepKind {
        if let AssignTarget::Index { object, span, .. }
        | AssignTarget::Field { object, span, .. } = target
        {
            if self.native_module(object).is_some() {
                return StepKind::Fail(runtime_error(
                    "Los módulos de Umbrix no se pueden modificar".into(),
                    *span,
                ));
            }
        }
        match target {
            AssignTarget::Ident { name, span } => {
                let (place, mutable) = self.lookup(name);
                if !mutable {
                    return StepKind::Fail(runtime_error(
                        format!("No se puede modificar '{}' (definida con 'fijo')", name),
                        *span,
                    ));
                }
                match place {
                    Place::Global(global) => match added_to(name, value) {
                        // Whatever runs in between could change the global.
                        Some(more) if !runs_code(more) => StepKind::AddToGlobal {
                            global,
                            value: self.expr(more),
                        },
                        _ => StepKind::AssignGlobal {
                            global,
                            value: self.expr(value),
                        },
                    },
                    Place::Slot(slot) if added_to(name, value).is_some() => {
                        let more = added_to(name, value).expect("just checked");
                        StepKind::AddToSlot {
                            slot,
                            value: self.expr(more),
                        }
                    }
                    _ => StepKind::Set {
                        place,
                        value: self.expr(value),
                        mutable: true,
                    },
                }
            }
            AssignTarget::Index { object, index, .. } => StepKind::SetIndex {
                object: self.expr(object),
                index: self.expr(index),
                value: self.expr(value),
            },
            AssignTarget::Field { object, field, .. } => StepKind::SetField {
                object: self.expr(object),
                field: self.names.text(field),
                value: self.expr(value),
            },
        }
    }

    // ---------- Patterns ----------

    fn arm<T>(
        &mut self,
        pattern: &MatchPattern,
        guard: Option<&Expr>,
        body: impl FnOnce(&mut Self) -> T,
    ) -> Arm<T> {
        let mut resolved = Pattern::Anything;
        let (fresh, (guard, body)) = self.scoped(
            &[],
            |r| (guard.map(|g| r.expr(g)), body(r)),
            |r| {
                for name in pattern.bindings() {
                    r.declare(name, false);
                }
                resolved = r.pattern(pattern);
            },
        );
        Arm {
            fresh,
            pattern: resolved,
            guard,
            body,
        }
    }

    fn pattern(&mut self, pattern: &MatchPattern) -> Pattern {
        match pattern {
            MatchPattern::Wildcard => Pattern::Anything,
            MatchPattern::Expr(e) => match &e.kind {
                ExprKind::Binary {
                    left,
                    op: op @ (BinaryOp::Range | BinaryOp::UpTo),
                    right,
                } => Pattern::Within(self.expr(left), self.expr(right), *op == BinaryOp::UpTo),
                _ => Pattern::Equal(self.expr(e)),
            },
            MatchPattern::Bind { name, .. } => Pattern::Bind(self.lookup(name).0),
            MatchPattern::Variant { path, args, span } => Pattern::Variant {
                path: self.expr(path),
                args: args.iter().map(|p| self.pattern(p)).collect(),
                span: *span,
            },
            MatchPattern::List { items, rest, .. } => Pattern::List {
                items: items.iter().map(|p| self.pattern(p)).collect(),
                rest: rest
                    .as_ref()
                    .map(|name| name.as_ref().map(|n| self.lookup(n).0)),
            },
            MatchPattern::Map { fields, .. } => Pattern::Map(
                fields
                    .iter()
                    .map(|(k, p)| (self.names.text(k), self.pattern(p)))
                    .collect(),
            ),
            MatchPattern::Any(options) => {
                Pattern::Any(options.iter().map(|p| self.pattern(p)).collect())
            }
        }
    }

    // ---------- Expressions ----------

    fn boxed(&mut self, e: &Expr) -> Box<Node> {
        Box::new(self.expr(e))
    }

    fn item(&mut self, e: &Expr) -> Item {
        match &e.kind {
            ExprKind::Spread(inner) => Item {
                node: self.expr(inner),
                spread: true,
            },
            _ => Item {
                node: self.expr(e),
                spread: false,
            },
        }
    }

    fn expr(&mut self, e: &Expr) -> Node {
        Node {
            op: self.op(e),
            span: e.span,
        }
    }

    fn op(&mut self, e: &Expr) -> Op {
        match &e.kind {
            ExprKind::Int(v) => Op::Int(*v),
            ExprKind::Float(v) => Op::Float(*v),
            ExprKind::Bool(v) => Op::Bool(*v),
            ExprKind::Text(s) => Op::Text(self.names.text(s)),
            ExprKind::Null => Op::Void,
            ExprKind::Template(parts) => Op::Template(
                parts
                    .iter()
                    .map(|p| match p {
                        TemplatePart::Literal(s) => Piece::Literal(Text::from(s)),
                        TemplatePart::Expr(e) => Piece::Value(self.expr(e)),
                    })
                    .collect(),
            ),
            ExprKind::Ident(name) => {
                let place = self.lookup(name).0;
                self.read(name, place)
            }
            ExprKind::Placeholder => Op::Fail(runtime_error(
                "El comodín '_' solo puede usarse dentro de un pipeline '|>' o un 'segun'".into(),
                e.span,
            )),
            ExprKind::List(items) => Op::List(items.iter().map(|i| self.item(i)).collect()),
            ExprKind::Map(entries) => Op::Map(
                entries
                    .iter()
                    .map(|(k, v)| (self.names.text(k), self.item(v)))
                    .collect(),
            ),
            ExprKind::Spread(_) => Op::Fail(runtime_error(
                "'...' solo puede usarse en listas, mapas y argumentos".into(),
                e.span,
            )),
            ExprKind::Named { .. } => Op::Fail(runtime_error(
                "Los argumentos con nombre solo pueden usarse en una llamada".into(),
                e.span,
            )),
            ExprKind::Lambda { params, body } => {
                let params: Vec<ast::Param> = params
                    .iter()
                    .map(|p| ast::Param {
                        name: p.clone(),
                        ty: None,
                        default: None,
                        span: e.span,
                    })
                    .collect();
                Op::Lambda(self.proto("<lambda>", &params, body, false, false))
            }
            ExprKind::ShapeInit { name, fields } => {
                let name = self.names.text(name);
                Op::Shape {
                    id: self.names.shapes.id(&name),
                    fields: fields
                        .iter()
                        .map(|(k, v)| (self.names.text(k), self.expr(v)))
                        .collect(),
                }
            }
            ExprKind::FieldAccess { object, field } => Op::Field {
                object: self.boxed(object),
                name: self.names.text(field),
            },
            ExprKind::OptionalField { object, field } => Op::OptionalField {
                object: self.boxed(object),
                name: self.names.text(field),
            },
            ExprKind::Rescue { expr, fallback } => Op::Rescue {
                value: self.boxed(expr),
                fallback: self.boxed(fallback),
            },
            ExprKind::Bridge { lang, code } => Op::Bridge {
                lang: lang.clone(),
                code: self.boxed(code),
            },
            ExprKind::Grouping(inner) => self.op(inner),
            ExprKind::Unary { op, operand } => {
                let operand = self.boxed(operand);
                match op {
                    UnaryOp::Neg => Op::Neg(operand),
                    UnaryOp::Not => Op::Not(operand),
                }
            }
            ExprKind::Binary { left, op, right } => {
                let sides = Box::new([self.expr(left), self.expr(right)]);
                match op {
                    BinaryOp::And => Op::And(sides),
                    BinaryOp::Or => Op::Or(sides),
                    op => Op::Binary { op: *op, sides },
                }
            }
            ExprKind::Call { callee, args } => self.call(callee, args),
            ExprKind::Index { object, index } => Op::Index {
                object: self.boxed(object),
                index: self.boxed(index),
            },
            ExprKind::If {
                condition,
                then_value,
                else_value,
            } => Op::If(Box::new([
                self.expr(condition),
                self.expr(then_value),
                self.expr(else_value),
            ])),
            ExprKind::Match { subject, arms } => Op::Match {
                subject: self.boxed(subject),
                arms: arms
                    .iter()
                    .map(|arm| self.arm(&arm.pattern, arm.guard.as_ref(), |r| r.expr(&arm.value)))
                    .collect(),
            },
            ExprKind::Spawn { body } => {
                Op::Spawn(self.proto("<paralelo>", &[], body, false, false))
            }
        }
    }

    fn call(&mut self, callee: &Expr, args: &[Expr]) -> Op {
        let mixed = args
            .iter()
            .any(|a| matches!(a.kind, ExprKind::Spread(_) | ExprKind::Named { .. }));
        if mixed {
            let callee = self.boxed(callee);
            let mut items = Vec::new();
            let mut named = Vec::new();
            for a in args {
                match &a.kind {
                    ExprKind::Named { name, value } => {
                        named.push((self.names.text(name), self.expr(value)))
                    }
                    _ => items.push(self.item(a)),
                }
            }
            return Op::CallMixed {
                callee,
                args: items,
                named,
            };
        }
        match &callee.kind {
            ExprKind::FieldAccess { object, field } => {
                let native = self
                    .native_module(object)
                    .and_then(|m| m.get(field.as_str()).copied());
                let args = args.iter().map(|a| self.expr(a)).collect();
                match native {
                    Some(native) => Op::CallNative { native, args },
                    None => Op::CallField {
                        object: self.boxed(object),
                        name: self.names.text(field),
                        args,
                    },
                }
            }
            ExprKind::Ident(name) => {
                let (place, _) = self.lookup(name);
                let args = args.iter().map(|a| self.expr(a)).collect();
                match place {
                    Place::Global(global) => match self.names.natives.get(&global) {
                        Some(native) => Op::CallNative {
                            native: *native,
                            args,
                        },
                        None => Op::CallGlobal { global, args },
                    },
                    _ => Op::Call {
                        callee: Box::new(Node {
                            op: self.read(name, place),
                            span: callee.span,
                        }),
                        args,
                    },
                }
            }
            _ => Op::Call {
                callee: self.boxed(callee),
                args: args.iter().map(|a| self.expr(a)).collect(),
            },
        }
    }
}
