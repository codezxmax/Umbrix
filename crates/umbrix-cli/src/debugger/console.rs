//! `umbrix depurar`: runs a program step by step in the console.

use super::{evaluate, is_data, running, Lines, Mode, Place, Walk};
use crate::program::{self, load_and_check, shown_path};
use std::collections::BTreeSet;
use std::io::{self, Write};
use std::rc::Rc;
use umbrix_ast::Span;
use umbrix_eval::modules::Project;
use umbrix_eval::{Interpreter, Value};

const HELP: &str = "\
  s, siguiente       Ejecuta esta línea y se detiene en la siguiente (también Enter)
  e, entrar          Como 's', pero entra en las acciones que llama
  f, fuera           Sigue hasta salir de esta acción
  c, continuar       Sigue hasta el próximo punto
  d, detener 12      Pone un punto en la línea 12, o lo quita. También 'd util.urx:12'
  d                  Muestra los puntos
  v, variables       Muestra las variables
  p, ver total + 1   Muestra el valor de una expresión
  l, lista           Muestra el código alrededor
  pila               Muestra qué acciones se están ejecutando
  q, terminar        Termina el programa";

/// Characters shown of each value in the list of variables.
const MAX_VALUE: usize = 200;

struct Session {
    project: Rc<Project>,
    lines: Lines,
    points: BTreeSet<Place>,
    walk: Walk,
}

/// Runs the command and returns the exit code.
pub fn run(path: &str) -> i32 {
    let project = match load_and_check(path, false) {
        Ok(project) => Rc::new(project),
        Err(code) => return code,
    };
    let mut session = Session {
        project: Rc::clone(&project),
        lines: Lines::of(&project),
        points: BTreeSet::new(),
        walk: Walk::new(Mode::Into),
    };
    println!("Depurando {}. Escribe 'ayuda' para ver las órdenes.", path);
    let code = program::run(path, &project, |interp| {
        interp.start_debug(Box::new(move |interp, at| session.before(interp, at)));
    });
    println!("El programa terminó.");
    code
}

impl Session {
    /// Called before each statement: decides whether the program stops there.
    fn before(&mut self, interp: &mut Interpreter, at: Span) {
        let depth = interp.running().len();
        let Some(stops) = self.walk.arrive(&self.lines, at, depth) else {
            return;
        };
        if stops || self.points.contains(&(at.file, at.line)) {
            self.show_line(at.file, at.line, true);
            self.attend(interp, at, depth);
        }
    }

    /// Reads orders until one of them lets the program go on.
    fn attend(&mut self, interp: &mut Interpreter, at: Span, depth: usize) {
        loop {
            print!("depurar> ");
            let _ = io::stdout().flush();
            let mut line = String::new();
            if !matches!(io::stdin().read_line(&mut line), Ok(n) if n > 0) {
                // Nobody is there: finish without stopping any more.
                println!();
                self.points.clear();
                self.walk.mode = Mode::Free;
                return;
            }
            let line = line.trim();
            let (order, rest) = line.split_once(' ').unwrap_or((line, ""));
            let rest = rest.trim();
            match order {
                "" | "s" | "siguiente" | "n" | "next" => {
                    self.walk.mode = Mode::Over(depth);
                    return;
                }
                "e" | "entrar" | "step" => {
                    self.walk.mode = Mode::Into;
                    return;
                }
                "f" | "fuera" | "out" => {
                    self.walk.mode = Mode::out(depth);
                    return;
                }
                "c" | "continuar" | "continue" => {
                    self.walk.mode = Mode::Free;
                    return;
                }
                "d" | "detener" | "b" | "break" => self.change_point(at.file, rest),
                "v" | "variables" => show_variables(interp, at),
                "p" | "ver" | "print" if rest.is_empty() => {
                    println!("Escribe qué quieres ver: p total + 1")
                }
                "p" | "ver" | "print" => self.show_value(interp, at, rest),
                "l" | "lista" | "list" => self.show_around(at),
                "pila" | "where" => self.show_running(interp, at),
                "q" | "terminar" | "quit" => std::process::exit(0),
                "ayuda" | "h" | "help" | "?" => println!("{}", HELP),
                other => println!(
                    "No existe la orden '{}'. Escribe 'ayuda' para verlas, o 'p {}' para ver su valor.",
                    other, line
                ),
            }
        }
    }

    fn name(&self, file: u32) -> String {
        let name = self.project.sources.get(file).map_or("", |(name, _)| name);
        shown_path(name)
    }

    fn show_line(&self, file: u32, line: usize, with_name: bool) {
        let text = self.project.sources.get(file).map_or("", |(_, text)| text);
        let text = text.lines().nth(line - 1).unwrap_or_default();
        if with_name {
            println!("{}:{}", self.name(file), line);
        }
        let point = if self.points.contains(&(file, line)) { "*" } else { " " };
        println!("{}{:>5} | {}", point, line, text);
    }

    fn show_around(&self, at: Span) {
        let text = self.project.sources.get(at.file).map_or("", |(_, text)| text);
        let last = text.lines().count();
        for line in at.line.saturating_sub(4).max(1)..=(at.line + 4).min(last) {
            print!("{}", if line == at.line { ">" } else { " " });
            self.show_line(at.file, line, false);
        }
    }

    fn show_running(&self, interp: &Interpreter, at: Span) {
        for (name, place) in running(interp, at) {
            println!("  {}  {}:{}", name, self.name(place.file), place.line);
        }
    }

    /// `12`, `util.urx:12` or nothing, to see the ones there are.
    fn change_point(&mut self, current: u32, text: &str) {
        if text.is_empty() {
            if self.points.is_empty() {
                println!("No hay puntos. Pon uno con 'd' y el número de una línea.");
            }
            for (file, line) in &self.points {
                println!("  {}:{}", self.name(*file), line);
            }
            return;
        }
        let (name, line) = text.rsplit_once(':').unwrap_or(("", text));
        let Ok(line) = line.trim().parse::<usize>() else {
            println!("Escribe el número de la línea: d 12, o d util.urx:12");
            return;
        };
        let file = if name.is_empty() {
            Some(current)
        } else {
            // The end of the path is enough.
            self.lines.files().find(|f| {
                let whole = self.name(*f);
                whole == name || whole.ends_with(&format!("/{}", name))
            })
        };
        let Some(file) = file else {
            println!("El programa no usa ningún archivo '{}'", name);
            return;
        };
        let Some(line) = self.lines.from(file, line) else {
            println!("Desde la línea {} no hay nada que ejecutar en {}", line, self.name(file));
            return;
        };
        let place = format!("{}:{}", self.name(file), line);
        if self.points.remove(&(file, line)) {
            println!("Ya no se detiene en {}", place);
        } else {
            self.points.insert((file, line));
            println!("Se detendrá en {}", place);
        }
    }

    fn show_value(&self, interp: &mut Interpreter, at: Span, code: &str) {
        match evaluate(interp, &self.project, at, code) {
            Ok(value) => println!("{}", interp.show_value(&value)),
            Err(why) => println!("{}", why),
        }
    }
}

fn show_variables(interp: &mut Interpreter, at: Span) {
    let locals: Vec<_> = interp.local_variables(at).into_iter().filter(is_data).collect();
    let globals: Vec<_> = interp.global_variables().into_iter().filter(is_data).collect();
    if locals.is_empty() && globals.is_empty() {
        println!("  Todavía no hay variables.");
    }
    let mut show = |title: &str, variables: Vec<(String, Value)>| {
        if variables.is_empty() {
            return;
        }
        println!("  {}", title);
        for (name, value) in variables {
            let text = interp.show_value(&value).replace('\n', "\\n");
            let short: String = text.chars().take(MAX_VALUE).collect();
            let more = if short.len() < text.len() { "..." } else { "" };
            println!("    {} = {}{}", name, short, more);
        }
    };
    show("De esta acción:", locals);
    show("Del programa:", globals);
}
