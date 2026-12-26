//! The type of every expression of a program that has no mistakes, for who translates it to
//! another language. What the program leaves without a type is worked out from how it is used:
//! the arguments of each call, the values of each shape and what goes into each list.

use crate::{join_types, ExprTypes, TypeChecker};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use umbrix_ast::natives::NATIVES;
use umbrix_ast::visit::walk_stmts;
use umbrix_ast::{AssignTarget, Expr, ExprKind, Program, Span, Stmt, StmtKind, Type};

/// Where a type can be written: the parameter, the field or the variable that lacks it.
type Place = (u32, usize, usize);

/// What a program leaves without a type, by its place.
type Guesses = HashMap<Place, Type>;

fn place(span: Span) -> Place {
    (span.file, span.start, span.end)
}

/// More rounds than this only help programs where each type depends on another.
const ROUNDS: usize = 5;

/// The types of a project, and its programs with the ones that they do not say but can only be
/// those. `mine` tells, by the number of the file, in which ones to look for them.
pub fn types_of_project(programs: &[&Program], mine: &[bool]) -> (ExprTypes, Vec<Program>) {
    let mut programs: Vec<Program> = programs.iter().map(|p| (*p).clone()).collect();
    let mut guesses = Guesses::new();
    let (mut types, mut mistakes) = check(&programs);
    for _ in 0..ROUNDS {
        let mut found: Vec<(Place, Type)> = guess(&programs, mine, &types)
            .into_iter()
            .filter(|(at, ty)| guesses.get(at) != Some(ty))
            .collect();
        if found.is_empty() {
            break;
        }
        found.sort_by_key(|(at, _)| *at);
        accept(&mut programs, &found, &mut guesses, &mut mistakes);
        types = check(&programs).0;
    }
    (types, programs)
}

fn check(programs: &[Program]) -> (ExprTypes, usize) {
    let mut tc = TypeChecker::new();
    for program in programs {
        tc.declare_names(program);
    }
    tc.types = Some(ExprTypes::new());
    let mut mistakes = 0;
    for program in programs {
        mistakes += tc.check(program).err().map_or(0, |errors| errors.len());
        tc.forget_aliases(program);
    }
    (tc.types.take().unwrap_or_default(), mistakes)
}

/// Keeps the types that the rest of the program agrees with.
fn accept(programs: &mut Vec<Program>, found: &[(Place, Type)], guesses: &mut Guesses, mistakes: &mut usize) {
    let before = programs.clone();
    write_types(programs, &found.iter().cloned().collect());
    if check(programs).1 <= *mistakes {
        guesses.extend(found.iter().cloned());
        return;
    }
    *programs = before;
    if found.len() > 1 {
        let (first, last) = found.split_at(found.len() / 2);
        accept(programs, first, guesses, mistakes);
        accept(programs, last, guesses, mistakes);
    }
}

fn write_types(programs: &mut [Program], types: &Guesses) {
    for program in programs {
        write_in(&mut program.stmts, types);
    }
}

fn write_in(stmts: &mut [Stmt], types: &Guesses) {
    for stmt in stmts {
        let at = place(stmt.span);
        match &mut stmt.kind {
            StmtKind::Binding { ty, .. } => {
                if let Some(found) = types.get(&at) {
                    *ty = Some(found.clone());
                }
            }
            StmtKind::ActDecl { params, body, .. } => {
                for p in params {
                    if let Some(found) = types.get(&place(p.span)) {
                        p.ty = Some(found.clone());
                    }
                }
                write_in(body, types);
            }
            StmtKind::ShapeDecl { fields, methods, .. } => {
                for f in fields {
                    if let Some(found) = types.get(&place(f.span)) {
                        f.ty = Some(found.clone());
                    }
                }
                for m in methods {
                    for p in &mut m.params {
                        if let Some(found) = types.get(&place(p.span)) {
                            p.ty = Some(found.clone());
                        }
                    }
                    write_in(&mut m.body, types);
                }
            }
            StmtKind::Try { body, handler, .. } => {
                write_in(body, types);
                write_in(handler, types);
            }
            StmtKind::When { then_branch, else_branch, .. } => {
                write_in(then_branch, types);
                if let Some(other) = else_branch {
                    write_in(other, types);
                }
            }
            StmtKind::Match { arms, .. } => arms.iter_mut().for_each(|a| write_in(&mut a.body, types)),
            StmtKind::Spawn { body }
            | StmtKind::LoopTimes { body, .. }
            | StmtKind::LoopWhile { body, .. }
            | StmtKind::LoopIn { body, .. } => write_in(body, types),
            _ => {}
        }
    }
}

/// What is known of the values that reach a place.
#[derive(Default)]
struct Seen(RefCell<HashMap<Place, Option<Type>>>);

impl Seen {
    fn add(&self, at: Place, ty: Option<&Type>) {
        let mut seen = self.0.borrow_mut();
        let known = ty.filter(|t| !is_unknown(t)).cloned();
        let joined = match (seen.remove(&at), known) {
            (None, known) => known,
            (Some(Some(a)), Some(b)) => Some(join_types(a, b)).filter(|t| !is_unknown(t)),
            _ => None,
        };
        seen.insert(at, joined);
    }

    fn of(&self, at: Place) -> Option<Type> {
        self.0.borrow().get(&at).cloned().flatten()
    }
}

/// Whether nothing is known. A list of who knows what is still a list.
fn is_unknown(ty: &Type) -> bool {
    match ty {
        Type::Any | Type::Number | Type::Enum(_) => true,
        Type::Optional(t) => is_unknown(t),
        _ => false,
    }
}

fn is_only_void(ty: &Type) -> bool {
    match ty {
        Type::Void => true,
        Type::List(t) | Type::Map(t) => is_only_void(t),
        _ => false,
    }
}

/// Whether every name in the type is one of the program: `T` only has a meaning where it is.
fn is_real(ty: &Type, declared: &HashSet<&str>) -> bool {
    match ty {
        Type::Shape(name) => declared.contains(name.as_str()),
        Type::Generic { name, args } => declared.contains(name.as_str()) && args.iter().all(|a| is_real(a, declared)),
        Type::List(t) | Type::Map(t) | Type::Optional(t) => is_real(t, declared),
        Type::Act { params, ret, .. } => params.iter().chain([&**ret]).all(|t| is_real(t, declared)),
        _ => true,
    }
}

/// A parameter or a field, and whether its type is missing.
struct Slot {
    name: String,
    at: Place,
    is_open: bool,
}

#[derive(Default)]
struct Declared<'a> {
    /// Actions declared once in the whole program, where a call can only be to them.
    acts: HashMap<&'a str, Vec<Slot>>,
    shapes: HashMap<&'a str, Vec<Slot>>,
    methods: HashMap<(&'a str, &'a str), Vec<Slot>>,
    bodies: HashMap<&'a str, &'a [Stmt]>,
    types: HashSet<&'a str>,
    /// How many times each name is declared, in any place.
    times: HashMap<&'a str, usize>,
}

fn slots(params: &[umbrix_ast::Param]) -> Vec<Slot> {
    params
        .iter()
        .map(|p| Slot { name: p.name.clone(), at: place(p.span), is_open: p.ty.is_none() })
        .collect()
}

impl<'a> Declared<'a> {
    fn note(&mut self, stmt: &'a Stmt) {
        let mut seen = |name: &'a str| *self.times.entry(name).or_default() += 1;
        match &stmt.kind {
            StmtKind::Binding { name, .. } => seen(name),
            StmtKind::DestructureMap { names, rest, .. } | StmtKind::DestructureList { names, rest, .. } => {
                names.iter().chain(rest).for_each(|n| seen(n));
            }
            StmtKind::LoopIn { var, value_var, .. } => std::iter::once(var).chain(value_var).for_each(|n| seen(n)),
            StmtKind::ActDecl { name, params, body, .. } => {
                seen(name);
                self.bodies.insert(name, body);
                params.iter().for_each(|p| seen(&p.name));
                self.acts.insert(name, slots(params));
            }
            StmtKind::ShapeDecl { name, fields, methods, .. } => {
                self.types.insert(name);
                let fields = fields
                    .iter()
                    .map(|f| Slot { name: f.name.clone(), at: place(f.span), is_open: f.ty.is_none() })
                    .collect();
                self.shapes.insert(name, fields);
                for m in methods {
                    let own = slots(&m.params).into_iter().filter(|p| p.name != "self").collect();
                    self.methods.insert((name, &m.name), own);
                }
            }
            StmtKind::ContractDecl { name, .. } | StmtKind::EnumDecl { name, .. } => {
                self.types.insert(name);
            }
            _ => {}
        }
    }
}

fn guess(programs: &[Program], mine: &[bool], types: &ExprTypes) -> Guesses {
    let mut declared = Declared::default();
    for program in programs {
        let mut lambdas = Vec::new();
        walk_stmts(&program.stmts, &mut |s| declared.note(s), &mut |e| {
            if let ExprKind::Lambda { params, .. } = &e.kind {
                lambdas.extend(params.iter().map(String::as_str));
            }
        });
        for name in lambdas {
            *declared.times.entry(name).or_default() += 1;
        }
    }
    let type_of = |e: &Expr| types.get(&place(e.span));
    let seen = Seen::default();
    // Actions that are also values: who calls them is not known.
    let mut loose: HashSet<&str> = HashSet::new();
    let mut callees: HashSet<Place> = HashSet::new();
    let mut changed: HashSet<&str> = HashSet::new();
    for program in programs {
        walk_stmts(
            &program.stmts,
            &mut |s| {
                if let StmtKind::Assign { target, value } = &s.kind {
                    match target {
                        AssignTarget::Ident { name, .. } => {
                            changed.insert(name);
                        }
                        AssignTarget::Field { object, field, .. } => {
                            let owner = type_of(object).and_then(|t| t.named()).map(|(n, _)| n);
                            for (name, fields) in &declared.shapes {
                                if owner.is_none_or(|o| o == *name) {
                                    if let Some(slot) = fields.iter().find(|f| f.name == *field) {
                                        seen.add(slot.at, type_of(value));
                                    }
                                }
                            }
                        }
                        AssignTarget::Index { .. } => {}
                    }
                }
            },
            &mut |e| match &e.kind {
                ExprKind::Call { callee, args } => {
                    let target = match &callee.kind {
                        ExprKind::Ident(name) => {
                            callees.insert(place(callee.span));
                            declared.acts.get(name.as_str())
                        }
                        ExprKind::FieldAccess { object, field } => type_of(object)
                            .and_then(|t| t.named())
                            .and_then(|(owner, _)| declared.methods.get(&(owner, field.as_str()))),
                        _ => None,
                    };
                    let Some(params) = target else { return };
                    if args.iter().any(|a| matches!(a.kind, ExprKind::Spread(_))) {
                        params.iter().for_each(|p| seen.add(p.at, None));
                        return;
                    }
                    for (i, arg) in args.iter().enumerate() {
                        let (slot, value) = match &arg.kind {
                            ExprKind::Named { name, value } => (params.iter().find(|p| p.name == *name), &**value),
                            _ => (params.get(i), arg),
                        };
                        if let Some(slot) = slot {
                            seen.add(slot.at, type_of(value));
                        }
                    }
                }
                ExprKind::ShapeInit { name, fields } => {
                    for (field, value) in fields {
                        let slot = declared.shapes.get(name.as_str());
                        if let Some(slot) = slot.and_then(|s| s.iter().find(|f| f.name == *field)) {
                            seen.add(slot.at, type_of(value));
                        }
                    }
                }
                _ => {}
            },
        );
    }
    for program in programs {
        walk_stmts(&program.stmts, &mut |_| {}, &mut |e| {
            if let ExprKind::Ident(name) = &e.kind {
                if !callees.contains(&place(e.span)) {
                    loose.insert(name);
                }
            }
        });
        // The values that come without a call.
        walk_stmts(
            &program.stmts,
            &mut |s| match &s.kind {
                StmtKind::ActDecl { params, .. } => {
                    for p in params {
                        if let Some(value) = &p.default {
                            seen.add(place(p.span), type_of(value));
                        }
                    }
                }
                StmtKind::ShapeDecl { fields, .. } => {
                    for f in fields {
                        if let Some(value) = &f.default {
                            seen.add(place(f.span), type_of(value));
                        }
                    }
                }
                _ => {}
            },
            &mut |_| {},
        );
    }
    let mut out = Guesses::new();
    let mut keep = |slot: &Slot| {
        let is_mine = mine.get(slot.at.0 as usize).copied().unwrap_or(false);
        if let (true, true, Some(ty)) = (slot.is_open, is_mine, seen.of(slot.at)) {
            if !is_only_void(&ty) && is_real(&ty, &declared.types) {
                out.insert(slot.at, ty);
            }
        }
    };
    for (name, params) in &declared.acts {
        if declared.times.get(name) == Some(&1) && !loose.contains(name) {
            params.iter().filter(|p| !changed.contains(p.name.as_str())).for_each(&mut keep);
        }
    }
    declared.shapes.values().flatten().for_each(&mut keep);
    for params in declared.methods.values() {
        params.iter().filter(|p| !changed.contains(p.name.as_str())).for_each(&mut keep);
    }
    let mut blocks: Vec<&[Stmt]> = programs.iter().map(|p| p.stmts.as_slice()).collect();
    for program in programs {
        let inside = RefCell::new(Vec::new());
        walk_stmts(&program.stmts, &mut |s| inside.borrow_mut().extend(blocks_of(s)), &mut |e| {
            if let ExprKind::Lambda { body, .. } | ExprKind::Spawn { body } = &e.kind {
                inside.borrow_mut().push(body);
            }
        });
        blocks.extend(inside.into_inner());
    }
    for block in blocks {
        guess_block(block, mine, &type_of, &declared, &mut out);
    }
    out
}

fn blocks_of(stmt: &Stmt) -> Vec<&[Stmt]> {
    match &stmt.kind {
        StmtKind::ActDecl { body, .. }
        | StmtKind::Spawn { body }
        | StmtKind::LoopTimes { body, .. }
        | StmtKind::LoopWhile { body, .. }
        | StmtKind::LoopIn { body, .. } => vec![body],
        StmtKind::ShapeDecl { methods, .. } => methods.iter().map(|m| m.body.as_slice()).collect(),
        StmtKind::Try { body, handler, .. } => vec![body, handler],
        StmtKind::When { then_branch, else_branch, .. } => {
            std::iter::once(then_branch.as_slice()).chain(else_branch.as_deref()).collect()
        }
        StmtKind::Match { arms, .. } => arms.iter().map(|a| a.body.as_slice()).collect(),
        _ => Vec::new(),
    }
}

/// Whether an action may put something in the list or the map it receives.
fn may_fill(declared: &Declared, act: &str, index: usize, asked: &mut HashSet<(String, usize)>) -> bool {
    if !asked.insert((act.to_string(), index)) {
        return false;
    }
    let (Some(slots), Some(body)) = (declared.acts.get(act), declared.bodies.get(act)) else {
        return true;
    };
    let Some(slot) = slots.get(index) else { return true };
    let found = Cell::new(false);
    let is_it = |e: &Expr| matches!(&e.kind, ExprKind::Ident(n) if *n == slot.name);
    let passed = RefCell::new(Vec::new());
    walk_stmts(
        body,
        &mut |s| match &s.kind {
            StmtKind::Assign { target: AssignTarget::Index { object, .. } | AssignTarget::Field { object, .. }, .. }
                if is_it(object) =>
            {
                found.set(true);
            }
            StmtKind::Binding { value, .. } if is_it(value) => found.set(true),
            _ => {}
        },
        &mut |e| match &e.kind {
            ExprKind::Call { callee, args } => {
                for (i, _) in args.iter().enumerate().filter(|(_, a)| is_it(a)) {
                    match &callee.kind {
                        ExprKind::Ident(f) if f == "push" => found.set(true),
                        ExprKind::Ident(f) if is_native(f) => {}
                        ExprKind::Ident(f) => passed.borrow_mut().push((f.clone(), i)),
                        _ => found.set(true),
                    }
                }
            }
            ExprKind::ShapeInit { fields, .. } | ExprKind::Map(fields) if fields.iter().any(|(_, v)| is_it(v)) => {
                found.set(true);
            }
            _ => {}
        },
    );
    found.get() || passed.into_inner().iter().any(|(f, i)| may_fill(declared, f, *i, asked))
}

fn is_native(name: &str) -> bool {
    NATIVES.iter().any(|n| n.module.is_empty() && (n.name == name || n.aliases.contains(&name)))
}

/// `fijo xs = []` holds what the code after it puts there.
fn guess_block<'a>(
    block: &'a [Stmt],
    mine: &[bool],
    type_of: &dyn Fn(&Expr) -> Option<&'a Type>,
    declared: &Declared,
    out: &mut Guesses,
) {
    for (i, stmt) in block.iter().enumerate() {
        let StmtKind::Binding { name, ty: None, value, .. } = &stmt.kind else { continue };
        if !mine.get(stmt.span.file as usize).copied().unwrap_or(false) {
            continue;
        }
        let is_list = matches!(&value.kind, ExprKind::List(items) if items.is_empty());
        let is_map = matches!(&value.kind, ExprKind::Map(items) if items.is_empty());
        if !is_list && !is_map {
            continue;
        }
        let at = place(stmt.span);
        let inner = |t: Option<&Type>| match t {
            Some(Type::List(t)) if is_list => Some((**t).clone()),
            Some(Type::Map(t)) if is_map => Some((**t).clone()),
            _ => None,
        };
        let is_it = |e: &Expr| matches!(&e.kind, ExprKind::Ident(n) if n == name);
        // Another variable with the same name would be taken for this one.
        let is_clear = Cell::new(true);
        let seen = Seen::default();
        let any = Cell::new(false);
        let add = |ty: Option<&Type>| {
            any.set(true);
            seen.add(at, ty);
        };
        walk_stmts(
            &block[i + 1..],
            &mut |s| match &s.kind {
                StmtKind::Binding { name: other, .. } if other == name => is_clear.set(false),
                StmtKind::LoopIn { var, value_var, .. } if var == name || value_var.as_ref() == Some(name) => {
                    is_clear.set(false);
                }
                StmtKind::ActDecl { params, .. } if params.iter().any(|p| p.name == *name) => is_clear.set(false),
                StmtKind::DestructureMap { names, rest, .. } | StmtKind::DestructureList { names, rest, .. }
                    if names.contains(name) || rest.as_ref() == Some(name) =>
                {
                    is_clear.set(false);
                }
                StmtKind::Assign { target: AssignTarget::Ident { name: other, .. }, value } if other == name => {
                    let empty = matches!(&value.kind, ExprKind::List(v) if v.is_empty())
                        || matches!(&value.kind, ExprKind::Map(v) if v.is_empty());
                    if !empty {
                        add(inner(type_of(value)).as_ref());
                    }
                }
                StmtKind::Assign {
                    target: AssignTarget::Index { object, .. } | AssignTarget::Field { object, .. },
                    value,
                } if is_it(object) => add(type_of(value)),
                _ => {}
            },
            &mut |e| match &e.kind {
                ExprKind::Lambda { params, .. } if params.contains(name) => is_clear.set(false),
                ExprKind::Call { callee, args } => {
                    for (i, _) in args.iter().enumerate().filter(|(_, a)| is_it(a)) {
                        match &callee.kind {
                            ExprKind::Ident(f) if f == "push" => {
                                if i == 0 {
                                    add(args.get(1).and_then(type_of));
                                }
                            }
                            ExprKind::Ident(f) if is_native(f) => {}
                            ExprKind::Ident(f) if !may_fill(declared, f, i, &mut HashSet::new()) => {}
                            _ => add(None),
                        }
                    }
                }
                _ => {}
            },
        );
        if !is_clear.get() || !any.get() {
            continue;
        }
        if let Some(ty) = seen.of(at) {
            if !is_only_void(&ty) && is_real(&ty, &declared.types) {
                out.insert(at, if is_list { Type::List(Box::new(ty)) } else { Type::Map(Box::new(ty)) });
            }
        }
    }
}
