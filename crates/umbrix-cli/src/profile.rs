//! `umbrix perfil`: how much time each action takes.

use crate::program::{self, load_and_check, shown_path};
use std::time::{Duration, Instant};
use umbrix_eval::modules::plain_name;
use umbrix_eval::Interpreter;

/// Rows of the table; the rest hardly takes any time.
const MAX_ROWS: usize = 40;

/// Runs a program and shows its times. Returns the exit code.
pub fn run(path: &str) -> i32 {
    let project = match load_and_check(path, false) {
        Ok(project) => project,
        Err(code) => return code,
    };
    program::run(path, &project, |interp| {
        interp.start_profile();
        let started = Instant::now();
        interp.before_exit(move |interp| show(interp, started.elapsed()));
    })
}

fn milliseconds(time: Duration) -> String {
    format!("{:.2}", time.as_secs_f64() * 1000.0)
}

fn show(interp: &mut Interpreter, elapsed: Duration) {
    let actions = interp.take_profile();
    let share = |time: Duration| 100.0 * time.as_secs_f64() / elapsed.as_secs_f64().max(1e-9);
    println!();
    println!("Perfil: {} ms en total", milliseconds(elapsed));
    if actions.is_empty() {
        println!("El programa no llamó a ninguna acción.");
        return;
    }
    println!(
        "{:>12}  {:>7}  {:>12}  {:>10}  Acción",
        "Propio (ms)", "%", "Total (ms)", "Llamadas"
    );
    for a in actions.iter().take(MAX_ROWS) {
        let file = interp.source(a.at.file).map_or("", |(name, _)| name);
        println!(
            "{:>12}  {:>7.1}  {:>12}  {:>10}  {}  ({}:{})",
            milliseconds(a.own),
            share(a.own),
            milliseconds(a.total),
            a.calls,
            plain_name(&a.name),
            shown_path(file),
            a.at.line
        );
    }
    if actions.len() > MAX_ROWS {
        println!("  ... y {} acciones más", actions.len() - MAX_ROWS);
    }
    let inside: Duration = actions.iter().map(|a| a.own).sum();
    let outside = elapsed.saturating_sub(inside);
    println!(
        "{:>12}  {:>7.1}  {:>12}  {:>10}  (fuera de las acciones)",
        milliseconds(outside),
        share(outside),
        "",
        ""
    );
}
