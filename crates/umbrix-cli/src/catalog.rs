//! Everything that a program can use (words, native functions and the library) and a way to
//! find it by what it does, in Spanish or English.

use crate::doc;
use crate::lsp::docs;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use umbrix_ast::natives::NATIVES;
use umbrix_eval::modules::{embedded_modules, parse_file};

pub struct Entry {
    /// `std/csv`, or nothing for what is always there.
    pub module: String,
    /// What to write: `csv_parse`, `math.sqrt` or `segun`.
    pub name: String,
    pub signature: String,
    pub about: String,
    /// A word of the language, whose signature is an example.
    pub is_word: bool,
}

pub struct Module {
    pub path: String,
    pub about: String,
    pub entries: Vec<Entry>,
}

/// The modules of the library with what each one offers, in the order of its file.
pub fn modules() -> &'static [Module] {
    static MODULES: OnceLock<Vec<Module>> = OnceLock::new();
    MODULES.get_or_init(|| embedded_modules().iter().map(|(file, text)| read(file, text)).collect())
}

fn read(file: &str, text: &str) -> Module {
    let path = file.trim_end_matches(".urx").to_string();
    let stmts = parse_file(text, 0).map(|p| p.stmts).unwrap_or_default();
    let entry = |s: &umbrix_ast::Stmt| {
        let signature = doc::signature(s)?;
        let name = signature
            .trim_start_matches("estructura ")
            .trim_start_matches("opciones ")
            .trim_start_matches("contrato ")
            .trim_start_matches("fijo ");
        let end = name.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(name.len());
        Some(Entry {
            module: path.clone(),
            name: name[..end].to_string(),
            signature: signature.clone(),
            about: doc::comment_above(text, s.span.line),
            is_word: false,
        })
    };
    Module {
        entries: stmts.iter().filter_map(entry).collect(),
        about: doc::header(text),
        path,
    }
}

/// The words of the language and the functions of the runtime.
pub fn builtins() -> &'static [Entry] {
    static BUILTINS: OnceLock<Vec<Entry>> = OnceLock::new();
    BUILTINS.get_or_init(|| {
        let words = docs::WORDS.iter().map(|w| Entry {
            module: String::new(),
            name: w.name.to_string(),
            signature: w.example.to_string(),
            about: w.meaning.to_string(),
            is_word: true,
        });
        let natives = NATIVES.iter().map(|n| {
            // The Spanish name is the last one, except those that only the parser writes.
            let name = n.aliases.iter().rfind(|a| !a.starts_with("__")).unwrap_or(&n.name);
            let full = match n.module {
                "" => name.to_string(),
                module => format!("{}.{}", module, name),
            };
            Entry {
                module: String::new(),
                name: full,
                signature: docs::label(n, name),
                about: docs::meaning(n).unwrap_or_default().to_string(),
                is_word: false,
            }
        });
        words.chain(natives).collect()
    })
}

pub fn module(path: &str) -> Option<&'static Module> {
    let path = path.trim_end_matches(".urx");
    modules().iter().find(|m| m.path == path || m.path.strip_prefix("std/") == Some(path))
}

impl Entry {
    /// What to write, where it is and what it does.
    pub fn show(&self) -> String {
        let place = match self.module.as_str() {
            "" => String::new(),
            module => format!("  (usar \"{}\")", module),
        };
        let about = if self.about.is_empty() { "" } else { "\n    " };
        format!("{}{}{}{}", self.signature, place, about, self.about)
    }
}

impl Module {
    /// Its documentation as text.
    pub fn show(&self) -> String {
        let mut out = format!("usar \"{}\"\n\n{}\n", self.path, self.about.trim());
        for entry in &self.entries {
            out.push_str(&format!("\n{}\n", entry.signature));
            if !entry.about.is_empty() {
                out.push_str(&format!("    {}\n", entry.about));
            }
        }
        out.trim_end().to_string()
    }
}

// ---------- Search ----------

/// Words that say nothing about what is looked for.
const EMPTY: &[&str] = &[
    "de", "la", "el", "los", "las", "un", "una", "unos", "en", "y", "o", "a", "al", "del", "con",
    "para", "por", "que", "como", "se", "si", "su", "es", "lo", "mi", "the", "of", "to", "in",
    "and", "or", "an", "with", "for", "how", "is", "it", "my", "do", "from", "on", "cada", "este",
    "esta", "desde", "umbrix", "std", "urx",
];

/// Without accents nor capitals.
pub fn plain(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

/// What a word has in common with its other forms: `leyendo` is not worth it, but `archivos`
/// and `ordenada` are.
fn stem(word: &str) -> String {
    let mut out = word;
    if out.len() > 4 {
        out = out.strip_suffix("es").or(out.strip_suffix('s')).unwrap_or(out);
    }
    for ending in ["arla", "arlo", "erla", "erlo", "irla", "irlo", "ando", "iendo", "ado", "ada", "ido", "ida", "ing", "ar", "er", "ir", "o", "a", "e"] {
        if out.len() > ending.len() + 3 {
            if let Some(root) = out.strip_suffix(ending) {
                return root.to_string();
            }
        }
    }
    out.to_string()
}

fn words(text: &str) -> Vec<String> {
    plain(text)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() > 1 && !EMPTY.contains(w))
        .map(stem)
        .collect()
}

/// For each word, the ideas it belongs to.
fn ideas() -> &'static HashMap<String, Vec<usize>> {
    static IDEAS: OnceLock<HashMap<String, Vec<usize>>> = OnceLock::new();
    IDEAS.get_or_init(|| {
        let mut out: HashMap<String, Vec<usize>> = HashMap::new();
        let lines = include_str!("sinonimos.txt").lines().filter(|l| !l.starts_with('#'));
        for (i, line) in lines.enumerate() {
            for word in line.split_whitespace() {
                out.entry(stem(word)).or_default().push(i);
            }
        }
        out
    })
}

/// Something that can be found: where its words are and how much each place matters.
struct Record {
    /// Word -> weight.
    terms: HashMap<String, f64>,
    ideas: HashMap<usize, f64>,
}

impl Record {
    fn new(parts: &[(&str, f64)]) -> Self {
        let mut terms: HashMap<String, f64> = HashMap::new();
        let mut found: HashMap<usize, f64> = HashMap::new();
        for (text, weight) in parts {
            for word in words(text) {
                for idea in ideas().get(&word).into_iter().flatten() {
                    let known = found.entry(*idea).or_default();
                    *known = known.max(*weight);
                }
                let known = terms.entry(word).or_default();
                *known = known.max(*weight);
            }
        }
        Self {
            terms,
            ideas: found,
        }
    }
}

/// Every entry with its words, and how rare each word is.
type Index = (Vec<(&'static Entry, Record)>, HashMap<String, f64>);

fn index() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut records = Vec::new();
        for e in builtins() {
            records.push((e, Record::new(&[(&e.name, 3.0), (&e.about, 1.5)])));
        }
        // Only converted programs use the ones that act like another language.
        for m in modules().iter().filter(|m| !m.path.starts_with("std/como_")) {
            for e in &m.entries {
                let parts = [(e.name.as_str(), 3.0), (&e.about, 1.5), (&m.path, 1.2), (&m.about, 0.4)];
                records.push((e, Record::new(&parts)));
            }
        }
        // A word that is everywhere says little.
        let mut seen: HashMap<String, f64> = HashMap::new();
        for (_, record) in &records {
            for word in record.terms.keys() {
                *seen.entry(word.clone()).or_default() += 1.0;
            }
        }
        let total = records.len() as f64;
        for count in seen.values_mut() {
            *count = (1.0 + total / *count).ln();
        }
        (records, seen)
    })
}

/// The entries that best answer a question, with how well they do.
pub fn search(question: &str, limit: usize) -> Vec<(&'static Entry, f64)> {
    let (records, rarity) = index();
    let asked: HashSet<String> = words(question).into_iter().collect();
    let exact = plain(question.trim());
    let mut found: Vec<(&Entry, f64)> = Vec::new();
    for (entry, record) in records {
        let mut score = 0.0;
        let mut answered = 0.0;
        for word in &asked {
            let rare = rarity.get(word).copied().unwrap_or(3.0);
            let same = record.terms.get(word).copied().unwrap_or(0.0) * rare;
            let ideas = ideas().get(word).into_iter().flatten();
            let similar = ideas
                .filter_map(|i| record.ideas.get(i))
                .fold(0.0f64, |a, b| a.max(*b));
            let best = same.max(similar * 2.2);
            score += best;
            answered += f64::from(best > 0.0);
        }
        // Better something about the whole question than a lot about one of its words.
        score *= (answered / asked.len().max(1) as f64).powf(1.5);
        if entry.module.is_empty() {
            score *= 1.25;
        }
        let name = plain(&entry.name);
        if name == exact || name.rsplit('.').next() == Some(&exact) {
            score += 50.0;
        }
        if score > 0.0 {
            found.push((entry, score));
        }
    }
    found.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.name.cmp(&b.0.name)));
    // What barely has to do with the question only makes noise.
    let best = found.first().map_or(0.0, |f| f.1);
    found.retain(|f| f.1 >= best * 0.35);
    found.truncate(limit);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What someone would ask, and the name that must be among the first five.
    #[test]
    fn things_are_found_by_what_they_do_in_both_languages() {
        let mut missing = Vec::new();
        for (question, expected) in [
            ("leer un archivo", "fs.read"),
            ("read a file", "fs.read"),
            ("borrar carpeta", "fs.remove_dir"),
            ("convert to uppercase", "upper"),
            ("ordenar una lista", "ordenar"),
            ("sort a list", "ordenar"),
            ("raíz cuadrada", "math.sqrt"),
            ("random number", "math.random"),
            ("hash a password", "crypto.hash_password"),
            ("guardar contraseña", "crypto.hash_password"),
            ("download a web page", "http.get"),
            ("consulta sqlite", "sqlite.query"),
            ("current date", "time.today"),
            ("largo de un texto", "len"),
            ("promedio de una lista", "media"),
            ("start a web server", "web.serve"),
            ("probar que algo falla", "test_falla"),
            ("repeat something", "bucle"),
            ("enviar correo", "email_enviar_smtp"),
            ("parse json", "json.parse"),
            ("esperar una tarea", "esperar"),
            ("split text", "split"),
        ] {
            let found: Vec<&str> =
                search(question, 5).iter().map(|(e, _)| e.name.as_str()).collect();
            if !found.contains(&expected) {
                missing.push(format!("{question}: {found:?}"));
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
        assert!(search("", 5).is_empty());
        assert!(search("xyzzy qwerty", 5).is_empty());
        assert_eq!(search("math.sqrt", 1)[0].0.name, "math.sqrt");
    }

    #[test]
    fn modules_know_what_they_offer() {
        let csv = module("csv").unwrap();
        assert_eq!(csv.path, "std/csv");
        assert!(csv.entries.iter().any(|e| e.name == "csv_parse"));
        assert!(csv.show().starts_with("usar \"std/csv\""));
        assert!(module("std/nada").is_none());
    }
}
