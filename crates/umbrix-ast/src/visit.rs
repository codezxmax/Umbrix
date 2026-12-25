//! Read-only traversal of the AST, shared by the module loader and the compilers.

use crate::ast::{AssignTarget, Expr, ExprKind, Program, Stmt, StmtKind, TemplatePart};
use crate::span::Span;
use std::collections::{HashMap, HashSet};

/// Calls `on_stmt` / `on_expr` for every node under `stmts`, parents first.
pub fn walk_stmts<'a>(
    stmts: &'a [Stmt],
    on_stmt: &mut dyn FnMut(&'a Stmt),
    on_expr: &mut dyn FnMut(&'a Expr),
) {
    for s in stmts {
        on_stmt(s);
        match &s.kind {
            StmtKind::Binding { value, .. }
            | StmtKind::DestructureMap { value, .. }
            | StmtKind::DestructureList { value, .. } => walk_expr(value, on_stmt, on_expr),
            StmtKind::Assign { target, value } => {
                match target {
                    AssignTarget::Ident { .. } => {}
                    AssignTarget::Index { object, index, .. } => {
                        walk_expr(object, on_stmt, on_expr);
                        walk_expr(index, on_stmt, on_expr);
                    }
                    AssignTarget::Field { object, .. } => walk_expr(object, on_stmt, on_expr),
                }
                walk_expr(value, on_stmt, on_expr);
            }
            StmtKind::ActDecl { params, body, .. } => {
                for d in params.iter().filter_map(|p| p.default.as_ref()) {
                    walk_expr(d, on_stmt, on_expr);
                }
                walk_stmts(body, on_stmt, on_expr)
            }
            StmtKind::Spawn { body } => walk_stmts(body, on_stmt, on_expr),
            StmtKind::Try { body, handler, .. } => {
                walk_stmts(body, on_stmt, on_expr);
                walk_stmts(handler, on_stmt, on_expr);
            }
            StmtKind::ContractDecl { methods, .. } => {
                for m in methods {
                    for d in m.params.iter().filter_map(|p| p.default.as_ref()) {
                        walk_expr(d, on_stmt, on_expr);
                    }
                    walk_stmts(m.body.as_deref().unwrap_or_default(), on_stmt, on_expr);
                }
            }
            StmtKind::EnumDecl { variants, .. } => {
                for d in variants
                    .iter()
                    .flat_map(|v| &v.fields)
                    .filter_map(|f| f.default.as_ref())
                {
                    walk_expr(d, on_stmt, on_expr);
                }
            }
            StmtKind::ShapeDecl {
                fields, methods, ..
            } => {
                for d in fields.iter().filter_map(|f| f.default.as_ref()) {
                    walk_expr(d, on_stmt, on_expr);
                }
                for m in methods {
                    for d in m.params.iter().filter_map(|p| p.default.as_ref()) {
                        walk_expr(d, on_stmt, on_expr);
                    }
                    walk_stmts(&m.body, on_stmt, on_expr);
                }
            }
            StmtKind::Give(Some(e)) | StmtKind::Say(e) | StmtKind::ExprStmt(e) => {
                walk_expr(e, on_stmt, on_expr)
            }
            StmtKind::When {
                condition,
                then_branch,
                else_branch,
            } => {
                walk_expr(condition, on_stmt, on_expr);
                walk_stmts(then_branch, on_stmt, on_expr);
                if let Some(b) = else_branch {
                    walk_stmts(b, on_stmt, on_expr);
                }
            }
            StmtKind::Match { subject, arms } => {
                walk_expr(subject, on_stmt, on_expr);
                for arm in arms {
                    for e in arm.pattern.exprs().into_iter().chain(&arm.guard) {
                        walk_expr(e, on_stmt, on_expr);
                    }
                    walk_stmts(&arm.body, on_stmt, on_expr);
                }
            }
            StmtKind::LoopTimes { count: e, body }
            | StmtKind::LoopWhile { condition: e, body }
            | StmtKind::LoopIn {
                iterable: e, body, ..
            } => {
                walk_expr(e, on_stmt, on_expr);
                walk_stmts(body, on_stmt, on_expr);
            }
            StmtKind::Use { .. }
            | StmtKind::Give(None)
            | StmtKind::Stop
            | StmtKind::Skip => {}
        }
    }
}

pub fn walk_expr<'a>(
    expr: &'a Expr,
    on_stmt: &mut dyn FnMut(&'a Stmt),
    on_expr: &mut dyn FnMut(&'a Expr),
) {
    on_expr(expr);
    match &expr.kind {
        ExprKind::Template(parts) => {
            for p in parts {
                if let TemplatePart::Expr(e) = p {
                    walk_expr(e, on_stmt, on_expr);
                }
            }
        }
        ExprKind::List(items) => items.iter().for_each(|e| walk_expr(e, on_stmt, on_expr)),
        ExprKind::Map(fields) | ExprKind::ShapeInit { fields, .. } => {
            fields.iter().for_each(|(_, e)| walk_expr(e, on_stmt, on_expr))
        }
        ExprKind::Lambda { body, .. } => walk_stmts(body, on_stmt, on_expr),
        ExprKind::Spread(e)
        | ExprKind::Named { value: e, .. }
        | ExprKind::OptionalField { object: e, .. }
        | ExprKind::FieldAccess { object: e, .. }
        | ExprKind::Bridge { code: e, .. }
        | ExprKind::Unary { operand: e, .. }
        | ExprKind::Grouping(e) => walk_expr(e, on_stmt, on_expr),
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
            walk_expr(a, on_stmt, on_expr);
            walk_expr(b, on_stmt, on_expr);
        }
        ExprKind::Call { callee, args } => {
            walk_expr(callee, on_stmt, on_expr);
            args.iter().for_each(|e| walk_expr(e, on_stmt, on_expr));
        }
        ExprKind::If {
            condition,
            then_value,
            else_value,
        } => {
            for e in [condition, then_value, else_value] {
                walk_expr(e, on_stmt, on_expr);
            }
        }
        ExprKind::Match { subject, arms } => {
            walk_expr(subject, on_stmt, on_expr);
            for arm in arms {
                for e in arm.pattern.exprs().into_iter().chain(&arm.guard) {
                    walk_expr(e, on_stmt, on_expr);
                }
                walk_expr(&arm.value, on_stmt, on_expr);
            }
        }
        ExprKind::Spawn { body } => walk_stmts(body, on_stmt, on_expr),
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Text(_)
        | ExprKind::Ident(_)
        | ExprKind::Placeholder => {}
    }
}

/// The statements of a block in the order they take effect: first the declarations that do
/// not run any code, so an action may be used above the line where it is written.
pub fn in_effect_order(stmts: &[Stmt]) -> Vec<&Stmt> {
    let turn = |s: &Stmt| match s.kind {
        StmtKind::ContractDecl { .. } => 0,
        StmtKind::ShapeDecl { .. } => 1,
        StmtKind::EnumDecl { .. } => 2,
        StmtKind::ActDecl { .. } => 3,
        _ => 4,
    };
    let mut out: Vec<&Stmt> = stmts.iter().collect();
    out.sort_by_key(|s| turn(s));
    out
}

/// Every `use "..."` in the statements, including the ones inside blocks.
pub fn uses_in(stmts: &[Stmt]) -> Vec<(String, Span)> {
    let mut out = Vec::new();
    walk_stmts(
        stmts,
        &mut |s| {
            if let StmtKind::Use { path, .. } = &s.kind {
                out.push((path.clone(), s.span));
            }
        },
        &mut |_| {},
    );
    out
}

fn referenced_names(stmts: &[Stmt]) -> HashSet<String> {
    let mut names = HashSet::new();
    walk_stmts(stmts, &mut |_| {}, &mut |e| {
        if let ExprKind::Ident(n) = &e.kind {
            names.insert(n.clone());
        }
    });
    names
}

/// Drops top-level acts that nothing reachable refers to, so importing a module
/// only brings in what is used. Name based, therefore conservative.
pub fn prune_unused_acts(program: &Program) -> Program {
    let mut acts: HashMap<&str, Vec<&Stmt>> = HashMap::new();
    let mut pending: Vec<String> = Vec::new();
    for s in &program.stmts {
        if let StmtKind::ActDecl { name, .. } = &s.kind {
            acts.entry(name).or_default().push(s);
        } else {
            pending.extend(referenced_names(std::slice::from_ref(s)));
        }
    }
    let mut live: HashSet<String> = HashSet::new();
    while let Some(name) = pending.pop() {
        if live.insert(name.clone()) {
            for decl in acts.get(name.as_str()).into_iter().flatten() {
                pending.extend(referenced_names(std::slice::from_ref(*decl)));
            }
        }
    }
    Program {
        stmts: program
            .stmts
            .iter()
            .filter(|s| match &s.kind {
                StmtKind::ActDecl { name, .. } => live.contains(name),
                _ => true,
            })
            .cloned()
            .collect(),
    }
}
