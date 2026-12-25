//! Stopping a program between statements, for `umbrix depurar`. Names are only noted when
//! someone asks for it: the rest of the programs run without knowing how their variables
//! were called.

use crate::ir::Place;
use crate::link::{self, plain_name};
use crate::modules;
use crate::{Interpreter, Text, Value};
use std::collections::HashMap;
use umbrix_ast::{Diagnostic, Expr, ExprKind, Program, Span, Stmt, StmtKind};

/// Runs before each statement, with the program stopped there.
pub type Debugger = Box<dyn FnMut(&mut Interpreter, Span)>;

/// File, start and end of a statement.
type StepKey = (u32, usize, usize);

#[derive(Clone, Default)]
pub(crate) struct DebugInfo {
    steps: HashMap<StepKey, Visible>,
    /// Outer variables of each action, by its number.
    captures: HashMap<u32, Vec<(Text, Place)>>,
    actions: u32,
}

#[derive(Clone)]
struct Visible {
    /// The closest ones first.
    variables: Vec<(Text, Place)>,
    action: u32,
}

impl DebugInfo {
    pub fn new_action(&mut self) -> u32 {
        self.actions += 1;
        self.actions
    }

    pub fn note(&mut self, at: Span, action: u32, variables: Vec<(Text, Place)>) {
        let visible = Visible { variables, action };
        self.steps.insert((at.file, at.start, at.end), visible);
    }

    pub fn note_captures(&mut self, action: u32, captures: Vec<(Text, Place)>) {
        self.captures.insert(action, captures);
    }
}

impl Interpreter {
    /// Calls `debugger` before each statement. It must be asked for before running.
    pub fn start_debug(&mut self, debugger: Debugger) {
        self.names.debug = Some(DebugInfo::default());
        self.debugger = Some(debugger);
        self.is_watched = true;
        self.is_traced = true;
    }

    /// The actions that are running, the outermost first, with the place of each call.
    pub fn running(&self) -> &[(Text, Span)] {
        &self.running
    }

    /// Variables of the action that is running, as seen from the statement at `at`.
    pub fn local_variables(&self, at: Span) -> Vec<(String, Value)> {
        let Some(info) = &self.names.debug else {
            return Vec::new();
        };
        let Some(visible) = info.steps.get(&(at.file, at.start, at.end)) else {
            return Vec::new();
        };
        let outer = info.captures.get(&visible.action).into_iter().flatten();
        let mut out: Vec<(String, Value)> = Vec::new();
        for (name, place) in visible.variables.iter().chain(outer) {
            if out.iter().any(|(n, _)| n == name.as_str()) {
                continue;
            }
            if let Ok(value) = self.read(*place, at) {
                out.push((name.to_string(), value));
            }
        }
        out
    }

    /// Variables outside every action that already have a value, without the ones of the
    /// runtime.
    pub fn global_variables(&self) -> Vec<(String, Value)> {
        self.globals
            .iter()
            .skip(self.native_count)
            .filter_map(|g| Some((g.name.to_string(), g.value.clone()?)))
            .collect()
    }

    /// Evaluates an expression as if it were written in place of the statement at `at`.
    pub fn eval_at(
        &mut self,
        expr: &Expr,
        at: Span,
        names: &modules::Names,
    ) -> Result<Value, Vec<Diagnostic>> {
        let locals = self.local_variables(at);
        let (params, values): (Vec<String>, Vec<Value>) = locals.into_iter().unzip();
        let mut expr = expr.clone();
        let errors = link::link_expr(names, at.file, &params, &mut expr);
        if !errors.is_empty() {
            return Err(errors);
        }
        // An action whose parameters are the variables of this place.
        let give = Stmt::new(StmtKind::Give(Some(expr)), at);
        let action = Expr::new(
            ExprKind::Lambda {
                params,
                body: vec![give],
            },
            at,
        );
        let program = Program {
            stmts: vec![Stmt::new(StmtKind::ExprStmt(action), at)],
        };
        // This code is not part of the program: noting its variables would replace the ones
        // of the statement at the same place.
        let notes = self.names.debug.take();
        let result = self
            .run_part(&program)
            .and_then(|action| self.invoke_value(&action, values, at).map_err(|e| *e));
        self.names.debug = notes;
        result.map_err(|e| vec![e])
    }

    /// Lets the debugger decide what to do before a statement.
    pub(crate) fn stop_at(&mut self, at: Span) {
        // It is not there while it works, so what it evaluates does not stop.
        if let Some(mut debugger) = self.debugger.take() {
            debugger(self, at);
            self.debugger = Some(debugger);
        }
    }
}

/// The name of a variable as the person wrote it.
pub(crate) fn shown(name: &str) -> String {
    plain_name(name)
}
