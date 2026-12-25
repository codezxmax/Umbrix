//! Finds the file behind `use "..."`. Shared by the interpreter, the type checker
//! front end and every compiler, so they all agree on what an import means.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use umbrix_ast::visit::collect_uses;
use umbrix_ast::{Diagnostic, DiagnosticKind, Program, Stmt, StmtKind};
use umbrix_lexer::Lexer;
use umbrix_parser::Parser;

/// Set while a bundled app runs: folder where its embedded files were unpacked.
pub const BUNDLE_DIR_VAR: &str = "UMBRIX_BUNDLE_DIR";
pub const PACKAGES_DIR: &str = ".umbrix_modules";

fn with_extension(rel: &str) -> PathBuf {
    let mut p = PathBuf::from(rel);
    if p.extension().is_none() {
        p.set_extension("urx");
    }
    p
}

/// Candidate roots for `std/` and installed packages, in priority order.
fn search_roots(base_dir: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    // A bundled app must use its own copy, never one from the user's folder.
    if let Some(dir) = std::env::var_os(BUNDLE_DIR_VAR) {
        roots.push(PathBuf::from(dir));
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let base = cwd.join(base_dir);
    roots.push(cwd);
    roots.extend(base.ancestors().map(Path::to_path_buf));
    roots
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

/// Folder holding `std/*.urx` as seen from `base_dir`.
pub fn find_std_dir(base_dir: &Path) -> Option<PathBuf> {
    search_roots(base_dir)
        .into_iter()
        .chain(home_dir().map(|h| h.join(".umbrix")))
        .map(|r| r.join("std"))
        .find(|d| d.is_dir())
}

/// Main file of an installed package.
fn package_entry(dir: &Path, name: &str) -> Option<PathBuf> {
    let declared = fs::read_to_string(dir.join("umbrix.toml"))
        .ok()
        .and_then(|toml| {
            toml.lines().find_map(|l| {
                let (key, value) = l.split_once('=')?;
                (key.trim() == "entry").then(|| value.trim().trim_matches('"').to_string())
            })
        })
        .filter(|rel| {
            Path::new(rel)
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        });
    let own_name = format!("{}.urx", name);
    ["lib.urx".to_string(), "src/lib.urx".to_string(), own_name]
        .into_iter()
        .chain(declared)
        .chain(["src/main.urx".to_string()])
        .map(|rel| dir.join(rel))
        .find(|p| p.is_file())
}

/// Resolves an import written in a file that lives in `base_dir`.
pub fn resolve_module(rel: &str, base_dir: &Path) -> Option<PathBuf> {
    let file = with_extension(rel);
    if rel.starts_with("std/") {
        return search_roots(base_dir)
            .into_iter()
            .chain(home_dir().map(|h| h.join(".umbrix")))
            .map(|r| r.join(&file))
            .find(|p| p.is_file());
    }
    let local = base_dir.join(&file);
    if local.is_file() {
        return Some(local);
    }
    search_roots(base_dir).into_iter().find_map(|root| {
        let packages = root.join(PACKAGES_DIR);
        let inside = packages.join(&file);
        if inside.is_file() {
            return Some(inside);
        }
        let dir = packages.join(rel);
        dir.is_dir().then(|| package_entry(&dir, rel)).flatten()
    })
}

pub fn not_found_message(rel: &str) -> String {
    if rel.starts_with("std/") {
        format!("No se encontró el módulo '{}' de la librería estándar", rel)
    } else {
        format!("No se encontró el módulo '{}'", rel)
    }
}

/// Every source file seen so far, indexed by `Span::file`.
#[derive(Clone)]
pub struct Sources(Vec<(String, Arc<str>)>);

impl Sources {
    pub fn new(main_name: &str, main_text: &str) -> Self {
        Self(vec![(main_name.to_string(), main_text.into())])
    }

    pub fn set_main(&mut self, name: &str, text: &str) {
        self.0[0] = (name.to_string(), text.into());
    }

    pub fn add(&mut self, name: String, text: &str) -> u32 {
        self.0.push((name, text.into()));
        (self.0.len() - 1) as u32
    }

    /// Formats a diagnostic against the file it belongs to.
    pub fn format(&self, err: &Diagnostic) -> String {
        let (name, text) = self.0.get(err.span.file as usize).unwrap_or(&self.0[0]);
        err.format_with_source(name, text)
    }
}

/// Tokenizes and parses a file, labelling every span with its number.
pub fn parse_file(source: &str, file: u32) -> Result<Program, Vec<Diagnostic>> {
    let label = |mut errs: Vec<Diagnostic>| {
        for e in &mut errs {
            e.span.file = file;
        }
        errs
    };
    let mut tokens = Lexer::tokenize(source).map_err(label)?;
    for tok in &mut tokens {
        tok.span.file = file;
    }
    Parser::parse(tokens).map_err(label)
}

pub struct Module {
    pub program: Program,
    pub path: PathBuf,
    /// Belongs to the standard library rather than to the user.
    pub is_std: bool,
    file: u32,
}

/// A program together with everything it imports, directly or not.
pub struct Project {
    pub main: Program,
    /// Dependencies come before the modules that use them.
    pub modules: Vec<Module>,
    pub sources: Sources,
    /// (importing file, path as written) -> imported file. The entry file is 0.
    imports: HashMap<(u32, String), u32>,
}

/// Errors found while loading, with the texts needed to show them.
pub struct LoadError {
    pub errors: Vec<Diagnostic>,
    pub sources: Sources,
}

impl Project {
    /// Parses `text` and, recursively, the modules it imports. `name` is the path of the
    /// file, or any label when the code does not come from one.
    pub fn load(name: &str, text: &str, base_dir: &Path) -> Result<Self, LoadError> {
        let mut loader = Loader {
            files: HashMap::new(),
            modules: Vec::new(),
            sources: Sources::new(name, text),
            imports: HashMap::new(),
            errors: Vec::new(),
        };
        if let Ok(path) = Path::new(name).canonicalize() {
            loader.files.insert(path, 0);
        }
        let main = match parse_file(text, 0) {
            Ok(p) => p,
            Err(errors) => {
                return Err(LoadError {
                    errors,
                    sources: loader.sources,
                })
            }
        };
        loader.follow(&main, 0, base_dir);
        if loader.errors.is_empty() {
            Ok(Self {
                main,
                modules: loader.modules,
                sources: loader.sources,
                imports: loader.imports,
            })
        } else {
            Err(LoadError {
                errors: loader.errors,
                sources: loader.sources,
            })
        }
    }

    /// Replaces each import with the contents of its module, for the compilers.
    pub fn flatten(&self) -> Result<Program, Diagnostic> {
        let mut stmts = Vec::new();
        self.flatten_into(&self.main.stmts, 0, &mut HashSet::from([0]), &mut stmts)?;
        let program = Program { stmts };
        match collect_uses(&program).first() {
            None => Ok(program),
            Some((_, span)) => Err(Diagnostic::new(
                DiagnosticKind::ParseError,
                "'use' dentro de un bloque solo funciona con 'umbrix run'",
                *span,
            )
            .with_hint("Mueve la importación al inicio del archivo")),
        }
    }

    fn flatten_into(
        &self,
        stmts: &[Stmt],
        file: u32,
        done: &mut HashSet<u32>,
        out: &mut Vec<Stmt>,
    ) -> Result<(), Diagnostic> {
        for stmt in stmts {
            let StmtKind::Use { path } = &stmt.kind else {
                out.push(stmt.clone());
                continue;
            };
            let target = self.imports[&(file, path.clone())];
            if done.insert(target) {
                if let Some(m) = self.modules.iter().find(|m| m.file == target) {
                    self.flatten_into(&m.program.stmts, target, done, out)?;
                }
            }
        }
        Ok(())
    }
}

struct Loader {
    files: HashMap<PathBuf, u32>,
    modules: Vec<Module>,
    sources: Sources,
    imports: HashMap<(u32, String), u32>,
    errors: Vec<Diagnostic>,
}

impl Loader {
    fn follow(&mut self, program: &Program, file: u32, base_dir: &Path) {
        for (rel, span) in collect_uses(program) {
            let Some(path) = resolve_module(&rel, base_dir) else {
                self.errors.push(Diagnostic::new(
                    DiagnosticKind::ParseError,
                    not_found_message(&rel),
                    span,
                ));
                continue;
            };
            let path = path.canonicalize().unwrap_or(path);
            if let Some(&known) = self.files.get(&path) {
                self.imports.insert((file, rel), known);
                continue;
            }
            let text = match fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) => {
                    self.errors.push(Diagnostic::new(
                        DiagnosticKind::ParseError,
                        format!("No se pudo leer el módulo '{}': {}", rel, e),
                        span,
                    ));
                    continue;
                }
            };
            let id = self.sources.add(path.display().to_string(), &text);
            self.files.insert(path.clone(), id);
            self.imports.insert((file, rel.clone()), id);
            match parse_file(&text, id) {
                Ok(program) => {
                    let dir = path.parent().unwrap_or(base_dir).to_path_buf();
                    self.follow(&program, id, &dir);
                    self.modules.push(Module {
                        program,
                        path,
                        is_std: rel.starts_with("std/"),
                        file: id,
                    });
                }
                Err(errs) => self.errors.extend(errs),
            }
        }
    }
}
