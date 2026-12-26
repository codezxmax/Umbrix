//! `umbrix explicar`: what an error code means, what a program does, or what a word of the
//! language, a function or a module is for.

mod diagram;
mod pages;
mod phrases;
mod program;

use crate::catalog;
use crate::lsp::{docs, json};
use std::path::Path;

pub use pages::{all as all_pages, find as page, BOOK};
pub use program::Overview;

const USAGE: &str = "Uso: umbrix explicar <código, archivo.urx, palabra, función o módulo> [--json]
  umbrix explicar U0301           Qué significa un error y cómo se corrige
  umbrix explicar programa.urx    Qué hace un programa, paso a paso
                  --diagrama      Dibuja quién llama a quién (.svg y .mmd)
  umbrix explicar segun           Una palabra del lenguaje
  umbrix explicar math.round      Una función incluida
  umbrix explicar std/csv         Un módulo de la librería
  umbrix explicar errores         La lista de todos los errores";

/// Whether a text is written like the code of an error.
fn is_code(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(chars.next(), Some('U' | 'u')) && text.len() == 5 && chars.all(|c| c.is_ascii_digit())
}

/// Runs the command and returns the exit code.
pub fn run(args: &[String]) -> i32 {
    let as_data = args.iter().any(|a| a == "--json");
    // What follows `-o` is not what to explain.
    let topic = args
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with('-') && (*i == 0 || args[i - 1] != "-o"));
    let Some((_, topic)) = topic else {
        eprintln!("{}", USAGE);
        return 1;
    };
    if is_code(topic) {
        let Some(page) = page(topic) else {
            eprintln!(
                "No existe el error '{}'. Mira la lista con: umbrix explicar errores",
                topic.to_uppercase()
            );
            return 1;
        };
        if as_data {
            println!("{}", json::write(&page.data()));
        } else {
            print!("{}", page.show());
        }
        return 0;
    }
    if topic == "errores" {
        for page in all_pages() {
            println!("{}  {}", page.code, page.title);
        }
        return 0;
    }
    if topic.ends_with(".urx") || Path::new(topic).is_file() {
        return explain_file(topic, args);
    }
    match describe(topic) {
        Some(text) => {
            println!("{}", text);
            0
        }
        None => {
            // Not a name: maybe what the person wants to do.
            let question: Vec<&str> =
                args.iter().map(String::as_str).filter(|a| !a.starts_with("--")).collect();
            let found = catalog::search(&question.join(" "), 6);
            if found.is_empty() {
                eprintln!("No se conoce '{}'.\n\n{}", topic, USAGE);
                return 1;
            }
            println!("No hay nada llamado así. Esto es lo más parecido:");
            for (entry, _) in found {
                println!("\n{}", entry.show());
            }
            0
        }
    }
}

fn explain_file(path: &str, args: &[String]) -> i32 {
    let project = match crate::program::load_and_check(path, false) {
        Ok(project) => project,
        Err(code) => return code,
    };
    let overview = program::Overview::new(&project);
    let shown = crate::program::shown_path(path);
    if !args.iter().any(|a| a == "--diagrama") {
        print!("{}", overview.show(&shown));
        return 0;
    }
    let base = match args.iter().position(|a| a == "-o").map(|i| args.get(i + 1)) {
        None => path.trim_end_matches(".urx").to_string(),
        Some(Some(out)) => out.trim_end_matches(".svg").trim_end_matches(".mmd").to_string(),
        Some(None) => {
            eprintln!("A '-o' le falta el nombre del dibujo");
            return 1;
        }
    };
    let name = Path::new(path).file_name().unwrap_or_default().to_string_lossy();
    let title = format!("Quién llama a quién en {}", name);
    let drawings = [("svg", diagram::svg(&overview, &title)), ("mmd", diagram::mermaid(&overview))];
    for (extension, text) in drawings {
        let out = format!("{}.{}", base, extension);
        if let Err(e) = std::fs::write(&out, text) {
            eprintln!("No se pudo escribir '{}': {}", out, e);
            return 1;
        }
        println!("Diagrama guardado: '{}'", out);
    }
    0
}

/// What a word, a function or a module is for.
pub fn describe(topic: &str) -> Option<String> {
    if let Some(word) = docs::word(topic) {
        return Some(format!(
            "{} (forma corta: {})\n\n{}\n\n{}",
            word.name,
            word.short,
            word.meaning,
            indented(word.example)
        ));
    }
    let (module, name) = topic.split_once('.').unwrap_or(("", topic));
    if let Some(native) = docs::native(module, name) {
        let mut out = docs::label(native, name);
        if let Some(meaning) = docs::meaning(native) {
            out.push_str(&format!("\n\n{}", meaning));
        }
        return Some(out);
    }
    if let Some(module) = catalog::module(topic) {
        return Some(module.show());
    }
    let mut entries = catalog::modules().iter().flat_map(|m| &m.entries);
    entries.find(|e| e.name == name).map(catalog::Entry::show)
}

/// What a program does, in plain words.
pub fn explain_text(name: &str, text: &str, base: &Path) -> Result<String, String> {
    match crate::program::load(name, text, base, false) {
        Ok(project) => Ok(program::Overview::new(&project).show(name)),
        Err(e) => Err(format!(
            "Primero hay que corregir sus errores:\n{}",
            crate::answers::errors_as_text(&e.errors, &e.sources)
        )),
    }
}

fn indented(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(|l| format!("    {}", l)).collect();
    lines.join("\n")
}
