//! The interactive console.

use crate::lsp::docs;
use crate::program::print_errors;
use std::collections::HashSet;
use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use umbrix_ast::visit::in_effect_order;
use umbrix_ast::{Diagnostic, Program, Stmt};
use umbrix_eval::modules::{home_dir, parse_file, Project};
use umbrix_eval::{Interpreter, Value};
use umbrix_lexer::{Lexer, TokenKind};
use umbrix_parser::Parser;
use umbrix_typecheck::TypeChecker;

/// Entries remembered between sessions.
const MAX_HISTORY: usize = 1000;
/// Entries that `:historial` shows.
const SHOWN_HISTORY: usize = 30;

const HELP: &str = "\
Escribe código Umbrix y presiona Enter. Lo que defines sigue ahí en la línea siguiente.
Si queda abierta una llave, un paréntesis o un texto de varias líneas, la consola espera
el resto.

  :tipo expresión    Muestra el tipo de una expresión, o los parámetros de una acción
  :cargar archivo    Ejecuta un archivo y deja aquí sus nombres
  :borrar            Olvida todo lo definido
  :historial         Muestra lo último que escribiste
  :repetir n         Vuelve a ejecutar una línea del historial
  :cancelar          Descarta el bloque que estás escribiendo
  :salir             Termina (también Ctrl+D, o Ctrl+Z y Enter en Windows)";

/// Whether the text is the beginning of something longer.
fn is_unfinished(text: &str) -> bool {
    let (tokens, errors) = Lexer::tokenize_anyway(text);
    // Only what can take several lines: a text between simple quotes cannot.
    let is_long = |d: &Diagnostic| {
        let opening = text.get(d.span.start..).unwrap_or_default();
        d.message.contains("sin cerrar")
            && ["\"\"\"", "'''", "###"].iter().any(|q| opening.starts_with(q))
    };
    if !errors.is_empty() {
        return errors.iter().any(is_long);
    }
    let mut depth = 0i32;
    for t in &tokens {
        match t.kind {
            TokenKind::LBrace | TokenKind::LParen | TokenKind::LBracket => depth += 1,
            TokenKind::RBrace | TokenKind::RParen | TokenKind::RBracket => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            // Nothing that follows can fix it.
            return false;
        }
    }
    let last = tokens.iter().rev().nth(1).map(|t| &t.kind);
    depth > 0
        || matches!(
            last,
            Some(
                TokenKind::Pipe
                    | TokenKind::FatArrow
                    | TokenKind::Arrow
                    | TokenKind::Eq
                    | TokenKind::Comma
                    | TokenKind::Plus
                    | TokenKind::Minus
                    | TokenKind::Star
                    | TokenKind::Slash
                    | TokenKind::AndAnd
                    | TokenKind::OrOr
                    | TokenKind::QuestionQuestion
            )
        )
}

struct History {
    entries: Vec<String>,
    file: Option<PathBuf>,
}

impl History {
    fn load() -> Self {
        let file = home_dir().map(|h| h.join(".umbrix").join("historial"));
        let text = file.as_ref().and_then(|f| fs::read_to_string(f).ok());
        let text = text.unwrap_or_default();
        let mut entries: Vec<String> = text.lines().map(unescape).collect();
        let extra = entries.len().saturating_sub(MAX_HISTORY);
        entries.drain(..extra);
        let history = Self { entries, file };
        if extra > MAX_HISTORY {
            let all: String = history.entries.iter().map(|e| escape(e) + "\n").collect();
            if let Some(file) = &history.file {
                let _ = fs::write(file, all);
            }
        }
        history
    }

    fn add(&mut self, entry: &str) {
        if self.entries.last().is_some_and(|last| last == entry) {
            return;
        }
        self.entries.push(entry.to_string());
        // The console works the same without a place to remember.
        let Some(file) = &self.file else {
            return;
        };
        if let Some(folder) = file.parent() {
            let _ = fs::create_dir_all(folder);
        }
        let mut options = fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            // What someone types is nobody else's business.
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        if let Ok(mut f) = options.open(file) {
            let _ = writeln!(f, "{}", escape(entry));
        }
    }

    fn show(&self) {
        let from = self.entries.len().saturating_sub(SHOWN_HISTORY);
        for (i, entry) in self.entries.iter().enumerate().skip(from) {
            println!("{:>5}  {}", i + 1, entry.replace('\n', "\n       "));
        }
    }
}

/// One line per entry, whatever it has inside.
fn escape(entry: &str) -> String {
    entry.replace('\\', "\\\\").replace('\n', "\\n")
}

fn unescape(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            },
            c => out.push(c),
        }
    }
    out
}

struct Console {
    interp: Interpreter,
    checker: TypeChecker,
    /// Modules whose names the checker already knows.
    imported: HashSet<PathBuf>,
    count: usize,
}

impl Console {
    fn new() -> Self {
        Self {
            interp: Interpreter::new(),
            checker: TypeChecker::new(),
            imported: HashSet::new(),
            count: 0,
        }
    }

    /// Runs some code that adds to what there was. A mistake in it changes nothing, except
    /// what the lines before the mistake had already done.
    fn run(&mut self, name: Option<&str>, code: &str, folder: &Path) {
        self.count += 1;
        let label = match name {
            Some(name) => name.to_string(),
            None => format!("<consola {}>", self.count),
        };
        let project = match Project::load_entry(&label, code, folder) {
            Ok(p) => p,
            Err(e) => return print_errors(&e.sources, &e.errors),
        };
        let mut checker = self.checker.clone();
        let mut imported = self.imported.clone();
        for module in &project.modules {
            if imported.insert(module.path.clone()) {
                checker.import(&module.program);
            }
        }
        let before = checker.clone();
        if let Err(errs) = checker.check(&project.main) {
            return print_errors(&project.sources, &errs);
        }
        // Each entry is a file of its own, so an error in an action shows the line where
        // it was written, however long ago.
        let file = self.interp.add_source(&label, code);
        let Ok(program) = parse_file(code, file) else {
            return;
        };
        self.interp.set_base_dir(folder);
        let steps = in_effect_order(&program.stmts);
        let mut result = Ok(Value::Void);
        let mut done = 0;
        for step in &steps {
            result = self.interp.eval_entry(&one(step));
            if result.is_err() {
                break;
            }
            done += 1;
        }
        self.interp.set_base_dir(".");
        match result {
            Ok(value) => {
                self.checker = checker;
                self.imported = imported;
                if !matches!(value, Value::Void) {
                    println!("=> {}", self.interp.show_value(&value));
                }
            }
            Err(err) => {
                print_errors(self.interp.sources(), std::slice::from_ref(&err));
                // The checker must know exactly what the interpreter has.
                self.checker = before;
                self.imported = imported;
                for step in &steps[..done] {
                    let _ = self.checker.check(&one(step));
                }
            }
        }
    }

    fn show_type(&self, code: &str) {
        let parsed = Lexer::tokenize(code).and_then(Parser::parse_single_expr);
        let found = parsed.and_then(|expr| self.checker.clone().describe_expr(&expr));
        match found {
            Ok(text) => {
                // The functions of Umbrix have names for their parameters.
                let (module, name) = code.trim().split_once('.').unwrap_or(("", code.trim()));
                let is_own = self.checker.is_own(if module.is_empty() { name } else { module });
                match docs::native(module, name).filter(|_| !is_own) {
                    Some(n) => {
                        println!("{}", docs::label(n, name));
                        if let Some(meaning) = docs::meaning(n) {
                            println!("{}", meaning.replace('`', "'"));
                        }
                    }
                    None => println!("{}", text),
                }
            }
            Err(errs) => {
                for e in errs {
                    eprint!("{}", e.format_with_source("<consola>", code));
                }
            }
        }
    }

    fn load(&mut self, path: &str) {
        let path = path.trim_matches('"');
        match fs::read_to_string(path) {
            Ok(code) => self.run(Some(path), &code, crate::program::base_dir_of(path)),
            Err(e) => eprintln!("No se pudo leer '{}': {}", path, e),
        }
    }
}

fn one(step: &Stmt) -> Program {
    Program {
        stmts: vec![step.clone()],
    }
}

pub fn run() {
    println!(
        "Umbrix {} — Consola interactiva (REPL)",
        env!("CARGO_PKG_VERSION")
    );
    println!("Escribe código Umbrix (.urx), ':ayuda' para ver qué se puede hacer o ':salir' para terminar.");
    println!();

    let mut console = Console::new();
    let mut history = History::load();
    let stdin = io::stdin();
    let mut entry = String::new();
    loop {
        print!("{}", if entry.is_empty() { "umbrix> " } else { "   ...> " });
        let _ = io::stdout().flush();
        let mut line = String::new();
        let ended = match stdin.read_line(&mut line) {
            Ok(n) => n == 0,
            Err(e) => {
                eprintln!("Error leyendo entrada: {}", e);
                true
            }
        };
        let line = line.trim_end_matches(['\r', '\n']);
        let command = line.trim();
        if ended && entry.is_empty() {
            if stdin.is_terminal() {
                println!();
            }
            break;
        }
        if matches!(command, ":salir" | ":exit" | ":quit" | ":q") {
            break;
        }
        if command == ":cancelar" {
            entry.clear();
            continue;
        }
        if entry.is_empty() {
            if command.is_empty() {
                continue;
            }
            if command.starts_with(':') {
                if let Some(again) = attend(&mut console, &history, command) {
                    println!("{}", again);
                    history.add(&again);
                    console.run(None, &again, Path::new("."));
                }
                continue;
            }
        } else if !ended {
            entry.push('\n');
        }
        entry.push_str(line);
        if !ended && is_unfinished(&entry) {
            continue;
        }
        let code = std::mem::take(&mut entry);
        let code = code.trim();
        history.add(code);
        console.run(None, code, Path::new("."));
    }
}

/// Runs a `:command`. Returns the code to run again, if it asks for that.
fn attend(console: &mut Console, history: &History, command: &str) -> Option<String> {
    let (name, rest) = command.split_once(' ').unwrap_or((command, ""));
    let rest = rest.trim();
    match name {
        ":ayuda" | ":help" | ":?" => println!("{}", HELP),
        ":tipo" | ":type" if rest.is_empty() => eprintln!("Escribe la expresión: :tipo len([1, 2])"),
        ":tipo" | ":type" => console.show_type(rest),
        ":cargar" | ":load" if rest.is_empty() => eprintln!("Escribe el archivo: :cargar programa.urx"),
        ":cargar" | ":load" => console.load(rest),
        ":borrar" | ":clear" => {
            *console = Console::new();
            println!("Se olvidó todo lo definido.");
        }
        ":historial" | ":history" => history.show(),
        ":repetir" => {
            let number = rest.parse::<usize>().ok();
            let found = number.and_then(|n| history.entries.get(n.checked_sub(1)?));
            if found.is_none() {
                eprintln!("Escribe un número de los que muestra :historial, por ejemplo :repetir 3");
            }
            return found.cloned();
        }
        other => eprintln!("No existe '{}'. Escribe :ayuda para ver qué se puede hacer.", other),
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_blocks_wait_for_the_rest() {
        for open in [
            "accion f() {",
            "decir (1 +",
            "fijo x = [1,\n 2,",
            "decir \"\"\"\nhola",
            "fijo css = '''\nbody {",
            "### nota",
            "fijo x =",
            "[1, 2] |>",
            "accion f(x) =>",
        ] {
            assert!(is_unfinished(open), "{open}");
        }
        for whole in [
            "decir 1",
            "decir \"abierto",
            "decir \"{\"",
            "}",
            "decir ) (",
            "accion f() { dar 1 }",
            "fijo x = 'a'",
            "",
        ] {
            assert!(!is_unfinished(whole), "{whole}");
        }
    }

    #[test]
    fn history_keeps_entries_of_several_lines() {
        for entry in ["decir 1", "si x {\n  decir \"a\\n\\\\\"\n}", "\\", "map(xs, \\n => n)"] {
            assert_eq!(unescape(&escape(entry)), entry);
            assert!(!escape(entry).contains('\n'));
        }
    }
}
