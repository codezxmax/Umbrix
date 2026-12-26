//! Stopping a program to look at it: in the console with `umbrix depurar`, or in an editor
//! that speaks the Debug Adapter Protocol, through `umbrix dap`.

pub mod adapter;
mod console;
mod remote;

use crate::coverage::statements;
use std::collections::BTreeMap;
use umbrix_ast::Span;
use umbrix_eval::modules::Project;
use umbrix_eval::{Interpreter, Value};
use umbrix_lexer::Lexer;
use umbrix_parser::Parser;

/// Where the adapter waits for the program: the port and a word that only they know.
const LINK: &str = "UMBRIX_DAP";

/// Runs the command and returns the exit code.
pub fn run(path: &str) -> i32 {
    match std::env::var(LINK) {
        Ok(link) => {
            // It is not for the programs that this one may start.
            std::env::remove_var(LINK);
            remote::run(path, &link)
        }
        Err(_) => console::run(path),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Stops at the next line, wherever it is.
    Into,
    /// Stops at the next line with this many actions running, or fewer.
    Over(usize),
    /// Only at a breakpoint.
    Free,
}

impl Mode {
    /// Until the action that is running ends.
    fn out(depth: usize) -> Self {
        // Outside every action there is nothing to leave.
        depth.checked_sub(1).map_or(Mode::Free, Mode::Over)
    }
}

/// A place in the program: file and line.
type Place = (u32, usize);

/// Where the statements of the user's files start, with their lines. Declarations are not
/// there: stopping at them shows nothing.
struct Lines(BTreeMap<u32, BTreeMap<usize, usize>>);

impl Lines {
    fn of(project: &Project) -> Self {
        let own = project.modules.iter().filter(|m| !m.is_std);
        Self(
            std::iter::once((0, &project.main))
                .chain(own.map(|m| (m.file, &m.program)))
                .map(|(file, program)| (file, statements(program).into_iter().collect()))
                .collect(),
        )
    }

    fn files(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.keys().copied()
    }

    /// Comments and closing braces do nothing: the next line that does.
    fn from(&self, file: u32, line: usize) -> Option<usize> {
        self.0[&file].values().copied().filter(|l| *l >= line).min()
    }

    fn contains(&self, at: Span) -> bool {
        self.0.get(&at.file).is_some_and(|s| s.contains_key(&at.start))
    }
}

/// Follows the program from line to line.
struct Walk {
    mode: Mode,
    /// The statement before the current one, and how many actions were running.
    last: Option<(Span, usize)>,
}

impl Walk {
    fn new(mode: Mode) -> Self {
        Self { mode, last: None }
    }

    /// If the statement begins a line where the program may stop, whether `mode` asks for it.
    fn arrive(&mut self, lines: &Lines, at: Span, depth: usize) -> Option<bool> {
        // Nobody wants to walk through the library.
        if !lines.contains(at) {
            return None;
        }
        // Several statements in a line are a single stop, except when it starts again.
        let goes_on = self.last.is_some_and(|(last, before)| {
            before == depth
                && (last.file, last.line) == (at.file, at.line)
                && at.start > last.start
        });
        self.last = Some((at, depth));
        if goes_on {
            return None;
        }
        Some(match self.mode {
            Mode::Into => true,
            Mode::Over(limit) => depth <= limit,
            Mode::Free => false,
        })
    }
}

/// The value of some code at a place of the program, or why it has none.
fn evaluate(
    interp: &mut Interpreter,
    project: &Project,
    at: Span,
    code: &str,
) -> Result<Value, String> {
    Lexer::tokenize(code)
        .and_then(Parser::parse_single_expr)
        .and_then(|expr| interp.eval_at(&expr, at, &project.names))
        .map_err(|errors| {
            let first = errors.first().map(|e| e.message.as_str()).unwrap_or_default();
            umbrix_eval::modules::plain_name(first)
        })
}

/// Neither actions nor sets of options change, so nobody needs to see them.
fn is_data((name, value): &(String, Value)) -> bool {
    !matches!(value, Value::Action(_) | Value::Builtin(_) | Value::Constructor(_))
        && !name.starts_with("__")
}

/// The actions that are running, the innermost first, with the place where each one is.
fn running(interp: &Interpreter, at: Span) -> Vec<(String, Span)> {
    let mut place = at;
    let mut out = Vec::new();
    for (name, call) in interp.running().iter().rev() {
        out.push((name.to_string(), place));
        place = *call;
    }
    out.push(("(programa)".to_string(), place));
    out
}
