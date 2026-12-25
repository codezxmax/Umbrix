//! What is known at each point of a program: which paths leave an action, and which values
//! cannot be `nulo` there.

use crate::TypeChecker;
use std::collections::{HashMap, HashSet};
use umbrix_ast::visit::{walk_expr, walk_stmts};
use umbrix_ast::{AssignTarget, BinaryOp, Expr, ExprKind, MatchPattern, Span, Stmt, StmtKind, Type, UnaryOp};

/// A variable or a field reached from one, like `self.cabeza`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Place {
    /// The scope where the variable is declared: another one may use the same name.
    scope: usize,
    path: String,
}

impl Place {
    fn variable(&self) -> &str {
        self.path.split('.').next().unwrap_or_default()
    }

    /// Whether its variable belongs to one of the first scopes.
    pub(crate) fn is_within(&self, scopes: usize) -> bool {
        self.scope < scopes
    }

    fn goes_through(&self, field: impl Fn(&str) -> bool) -> bool {
        self.path.split('.').skip(1).any(field)
    }
}

/// Places that have a value for sure.
pub(crate) type Facts = HashSet<Place>;

/// Everything that a program assigns.
#[derive(Debug, Clone, Default)]
pub(crate) struct Assigned {
    /// File and position of each assignment to a variable, by its name.
    places: HashMap<String, Vec<(u32, usize)>>,
    fields: HashSet<String>,
    /// Variables that an action changes without having declared them.
    from_actions: HashSet<String>,
}

/// What some code may change.
#[derive(Default)]
pub(crate) struct Changes {
    pub names: HashSet<String>,
    fields: HashSet<String>,
    /// It calls actions of the program, which may change more things.
    calls: bool,
}

impl Assigned {
    pub(crate) fn add(&mut self, stmts: &[Stmt]) {
        walk_stmts(
            stmts,
            &mut |s| match &s.kind {
                StmtKind::Assign { target, .. } => match target {
                    AssignTarget::Ident { name, span } => {
                        let places = self.places.entry(name.clone()).or_default();
                        places.push((span.file, span.start));
                    }
                    AssignTarget::Field { field, .. } => {
                        self.fields.insert(field.clone());
                    }
                    AssignTarget::Index { .. } => {}
                },
                StmtKind::ActDecl { body, .. } => self.from_actions.extend(changed_outside(body)),
                StmtKind::ShapeDecl { methods, .. } => {
                    for m in methods {
                        self.from_actions.extend(changed_outside(&m.body));
                    }
                }
                StmtKind::ContractDecl { methods, .. } => {
                    for body in methods.iter().filter_map(|m| m.body.as_deref()) {
                        self.from_actions.extend(changed_outside(body));
                    }
                }
                _ => {}
            },
            &mut |_| {},
        );
        walk_stmts(stmts, &mut |_| {}, &mut |e| {
            if let ExprKind::Lambda { body, .. } = &e.kind {
                self.from_actions.extend(changed_outside(body));
            }
        });
    }
}

/// Variables that the body of an action assigns but does not declare.
fn changed_outside(body: &[Stmt]) -> HashSet<String> {
    let mut assigned = HashSet::new();
    let mut declared: HashSet<&str> = HashSet::new();
    walk_stmts(
        body,
        &mut |s| {
            declared.extend(crate::declared_variables(s).map(|(name, _)| name));
            if let StmtKind::Assign {
                target: AssignTarget::Ident { name, .. },
                ..
            } = &s.kind
            {
                assigned.insert(name.clone());
            }
        },
        &mut |_| {},
    );
    assigned.retain(|name| !declared.contains(name.as_str()));
    assigned
}

/// Calls that never return.
fn never_returns(e: &Expr) -> bool {
    let ExprKind::Call { callee, .. } = &e.kind else {
        return false;
    };
    match &callee.kind {
        ExprKind::Ident(name) => matches!(name.as_str(), "fallar" | "fail"),
        ExprKind::FieldAccess { object, field } => {
            field == "exit" && matches!(&object.kind, ExprKind::Ident(m) if m == "os")
        }
        _ => false,
    }
}

/// Whether some `stop` inside the statements ends the loop around them.
pub(crate) fn stops_loop(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Stop => true,
        StmtKind::When {
            then_branch,
            else_branch,
            ..
        } => stops_loop(then_branch) || else_branch.as_deref().is_some_and(stops_loop),
        StmtKind::Match { arms, .. } => arms.iter().any(|a| stops_loop(&a.body)),
        StmtKind::Try { body, handler, .. } => stops_loop(body) || stops_loop(handler),
        _ => false,
    })
}

/// A value compared with `nulo`, and whether the comparison is `==`.
fn null_test(condition: &Expr) -> Option<(&Expr, bool)> {
    let ExprKind::Binary { left, op, right } = &condition.kind else {
        return None;
    };
    let equal = match op {
        BinaryOp::Eq => true,
        BinaryOp::Neq => false,
        _ => return None,
    };
    match (&left.kind, &right.kind) {
        (_, ExprKind::Null) => Some((left, equal)),
        (ExprKind::Null, _) => Some((right, equal)),
        _ => None,
    }
}

/// Whether `nulo` may enter a case of `segun`.
pub(crate) fn may_take_null(pattern: &MatchPattern) -> bool {
    match pattern {
        MatchPattern::Wildcard | MatchPattern::Bind { .. } => true,
        MatchPattern::Variant { .. } | MatchPattern::List { .. } | MatchPattern::Map { .. } => {
            false
        }
        MatchPattern::Any(options) => options.iter().any(may_take_null),
        MatchPattern::Expr(e) => !matches!(
            e.kind,
            ExprKind::Int(_)
                | ExprKind::Float(_)
                | ExprKind::Bool(_)
                | ExprKind::Text(_)
                | ExprKind::Template(_)
                | ExprKind::Unary { .. }
                | ExprKind::Binary { .. }
        ),
    }
}

/// What is known after several paths meet: what all of them know. The ones that leave do
/// not count.
pub(crate) fn meet(paths: Vec<(Facts, bool)>) -> Facts {
    let mut arriving = paths.iter().filter(|(_, leaves)| !leaves).map(|(f, _)| f);
    let Some(first) = arriving.next() else {
        // Nothing follows: whatever the last one knew is good enough.
        return paths.into_iter().next_back().map(|(f, _)| f).unwrap_or_default();
    };
    arriving.fold(first.clone(), |known, other| {
        known.intersection(other).cloned().collect()
    })
}

fn key(span: Span) -> (u32, usize, usize) {
    (span.file, span.start, span.end)
}

impl TypeChecker {
    /// Whether the statements never reach their end: they give, fail, or leave the loop.
    /// They must have been checked before.
    pub(crate) fn leaves(&self, stmts: &[Stmt], loops_count: bool) -> bool {
        stmts.iter().any(|s| match &s.kind {
            StmtKind::Give(_) => true,
            StmtKind::Stop | StmtKind::Skip => loops_count,
            StmtKind::ExprStmt(e) => never_returns(e),
            StmtKind::When {
                then_branch,
                else_branch: Some(other),
                ..
            } => self.leaves(then_branch, loops_count) && self.leaves(other, loops_count),
            StmtKind::Match { subject, arms } => {
                self.complete.contains(&key(subject.span))
                    && arms.iter().all(|a| self.leaves(&a.body, loops_count))
            }
            StmtKind::Try { body, handler, .. } => {
                self.leaves(body, loops_count) && self.leaves(handler, loops_count)
            }
            StmtKind::LoopWhile { condition, body } => {
                condition.kind == ExprKind::Bool(true) && !stops_loop(body)
            }
            _ => false,
        })
    }

    /// Notes that a `segun` has a case for every value.
    pub(crate) fn note_complete(&mut self, subject: Span) {
        self.complete.insert(key(subject));
    }

    // ---------- Values that are not `nulo` ----------

    fn place_of(&self, e: &Expr) -> Option<Place> {
        match &e.kind {
            ExprKind::Grouping(inner) => self.place_of(inner),
            ExprKind::Ident(name) => Some(Place {
                scope: self.scopes.iter().rposition(|s| s.contains_key(name))?,
                path: name.clone(),
            }),
            ExprKind::FieldAccess { object, field } | ExprKind::OptionalField { object, field } => {
                let mut place = self.place_of(object)?;
                place.path = format!("{}.{}", place.path, field);
                Some(place)
            }
            _ => None,
        }
    }

    /// The type of `e`, without `nulo` if it is known to have a value here.
    pub(crate) fn known_here(&mut self, e: &Expr, ty: Type) -> Type {
        let Type::Optional(inner) = &ty else {
            return ty;
        };
        match self.place_of(e) {
            Some(place) if self.facts.contains(&place) => (**inner).clone(),
            Some(place) => {
                if self.forgotten.contains(&place) {
                    self.doubtful.push(e.span);
                }
                ty
            }
            None => ty,
        }
    }

    /// Advice for an error at `span` caused by a value that may be missing.
    pub(crate) fn missing_hint(&self, span: Span, usual: &str) -> String {
        let forgotten = self
            .doubtful
            .iter()
            .any(|s| s.file == span.file && s.start >= span.start && s.end <= span.end);
        if forgotten {
            "Pudo cambiar después de la comparación, al llamar a otra acción. Guárdalo antes en una variable: fijo valor = ...".into()
        } else {
            usual.into()
        }
    }

    /// From here on this place has a value.
    pub(crate) fn assume(&mut self, e: &Expr) {
        if let Some(place) = self.place_of(e) {
            self.facts.insert(place);
        }
        // `a?.b` only has a value if `a` does.
        match &e.kind {
            ExprKind::Grouping(inner) => self.assume(inner),
            ExprKind::OptionalField { object, .. } => self.assume(object),
            _ => {}
        }
    }

    /// Learns what follows from a condition that turned out to be `outcome`.
    pub(crate) fn assume_when(&mut self, condition: &Expr, outcome: bool) {
        if let Some((value, equal)) = null_test(condition) {
            if equal != outcome {
                self.assume(value);
            }
            return;
        }
        match &condition.kind {
            ExprKind::Grouping(inner) => self.assume_when(inner, outcome),
            ExprKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => self.assume_when(operand, !outcome),
            // `a && b` is true when both are; `a || b` is false when both are.
            ExprKind::Binary { left, op, right }
                if (*op == BinaryOp::And && outcome) || (*op == BinaryOp::Or && !outcome) =>
            {
                self.assume_when(left, outcome);
                self.assume_when(right, outcome);
            }
            _ => {}
        }
    }

    /// A variable or a field receives a value of this type.
    pub(crate) fn note_assignment(&mut self, target: &AssignTarget, ty: &Type) {
        let target = match target {
            AssignTarget::Ident { name, span } => Expr::new(ExprKind::Ident(name.clone()), *span),
            AssignTarget::Field {
                object,
                field,
                span,
            } => Expr::new(
                ExprKind::FieldAccess {
                    object: Box::new(object.clone()),
                    field: field.clone(),
                },
                *span,
            ),
            AssignTarget::Index { .. } => return,
        };
        let place = self.place_of(&target);
        match &target.kind {
            // Another name may lead to the same object, so every path with this field goes.
            ExprKind::FieldAccess { field, .. } => {
                self.facts.retain(|p| !p.goes_through(|f| f == field))
            }
            _ => {
                if let Some(place) = &place {
                    self.forget_variable(place.scope, place.variable());
                }
            }
        }
        if !matches!(ty, Type::Void | Type::Optional(_)) {
            self.facts.extend(place);
        }
    }

    /// What was known of a variable no longer holds.
    pub(crate) fn forget_variable(&mut self, scope: usize, name: &str) {
        self.facts
            .retain(|p| p.scope != scope || p.variable() != name);
    }

    pub(crate) fn is_native_call(&self, callee: &Expr) -> bool {
        match &callee.kind {
            ExprKind::Ident(name) => self
                .lookup(name)
                .is_some_and(|s| s.foreign && s.at.line == 0),
            ExprKind::FieldAccess { object, .. } => matches!(&object.kind, ExprKind::Ident(m)
                if self.lookup(m).is_some_and(|s| s.is_native_module)),
            _ => false,
        }
    }

    pub(crate) fn changes_of(&self, stmts: &[Stmt], expr: Option<&Expr>) -> Changes {
        let mut out = Changes::default();
        let Changes {
            names,
            fields,
            calls,
        } = &mut out;
        let mut on_stmt = |s: &Stmt| {
            if let StmtKind::Assign { target, .. } = &s.kind {
                match target {
                    AssignTarget::Ident { name, .. } => names.insert(name.clone()),
                    AssignTarget::Field { field, .. } => fields.insert(field.clone()),
                    AssignTarget::Index { .. } => false,
                };
            }
        };
        let mut on_expr = |e: &Expr| {
            if let ExprKind::Call { callee, .. } = &e.kind {
                *calls |= !self.is_native_call(callee);
            }
        };
        walk_stmts(stmts, &mut on_stmt, &mut on_expr);
        if let Some(e) = expr {
            walk_expr(e, &mut on_stmt, &mut on_expr);
        }
        out
    }

    /// Forgets what this code, which may have run, could have changed.
    pub(crate) fn forget(&mut self, changes: &Changes) {
        self.facts.retain(|p| {
            !changes.names.contains(p.variable())
                && !p.goes_through(|f| changes.fields.contains(f))
        });
        if changes.calls {
            self.forget_after_call();
        }
    }

    /// An action of the program may change the variables it sees and any field.
    pub(crate) fn forget_after_call(&mut self) {
        let (scopes, assigned) = (&self.scopes, &self.assigned);
        let (kept, gone): (Facts, Facts) = self.facts.drain().partition(|p| {
            let name = p.variable();
            let changes = assigned.from_actions.contains(name)
                && scopes[p.scope].get(name).is_some_and(|s| s.mutable);
            !changes && !p.goes_through(|f| assigned.fields.contains(f))
        });
        self.facts = kept;
        self.forgotten.extend(gone);
    }

    /// What an action declared at `at` may rely on when it runs, which can be much later:
    /// values that nothing changes after that point.
    pub(crate) fn enter_action(&mut self, at: Span) {
        let (scopes, assigned) = (&self.scopes, &self.assigned);
        let in_loops = &self.loop_changes;
        self.facts.retain(|p| {
            let name = p.variable();
            let fixed = scopes[p.scope].get(name).is_some_and(|s| !s.mutable);
            let later = || {
                let places = assigned.places.get(name).into_iter().flatten();
                places.into_iter().any(|(file, start)| *file == at.file && *start > at.start)
                    || in_loops.iter().any(|names| names.contains(name))
                    || assigned.from_actions.contains(name)
            };
            (fixed || !later()) && !p.goes_through(|f| assigned.fields.contains(f))
        });
    }
}
