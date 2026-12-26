//! Finds the file behind `use "..."`. Shared by the interpreter, the type checker
//! front end and every compiler, so they all agree on what an import means.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use crate::link;
use umbrix_ast::visit::{uses_in, walk_stmts};
use umbrix_ast::{Diagnostic, DiagnosticKind, Program, Stmt, StmtKind};
use umbrix_lexer::Lexer;
use umbrix_parser::Parser;

/// Set while a bundled app runs: folder where its embedded files were unpacked.
pub const BUNDLE_DIR_VAR: &str = "UMBRIX_BUNDLE_DIR";
pub const PACKAGES_DIR: &str = ".umbrix_modules";
/// Inside the previous one, the libraries of other languages. No package can be called so.
pub const PYTHON_DIR: &str = ".python";
pub const NODE_DIR: &str = ".node/node_modules";
/// Folder of the modules that travel inside the program.
const EMBEDDED: &str = "<umbrix>";

include!(concat!(env!("OUT_DIR"), "/embedded_std.rs"));

/// The modules that travel inside this program: name and text.
pub fn embedded_modules() -> &'static [(&'static str, &'static str)] {
    STD
}

/// A program that travels inside this one, like `convertidor/main.urx`, ready to run.
pub fn load_tool(name: &str) -> Result<Project, LoadError> {
    let (name, text) = TOOLS.iter().find(|(n, _)| *n == name).copied().unwrap_or((name, ""));
    let path = Path::new(EMBEDDED).join(name);
    let folder = path.parent().unwrap_or(&path);
    Project::load(&path.to_string_lossy(), text, folder)
}

/// A path without `.` nor `..`, which stays inside of where it starts.
fn plain_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(name) => out.push(name),
            _ => {}
        }
    }
    out
}

/// Files of `umbrix` itself that a program can read with `umbrix.recurso`: the standard
/// library and the JavaScript runtime. A compiler written in Umbrix needs both.
pub fn resources() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    JS.iter().chain(STD)
}

pub fn resource(name: &str) -> Option<&'static str> {
    resources().find(|(n, _)| *n == name).map(|(_, text)| *text)
}

/// Where a module was found.
#[derive(Debug, Clone, PartialEq)]
pub enum ModuleFile {
    Path(PathBuf),
    /// Part of the standard library inside this very program.
    Embedded(&'static str, &'static str),
}

impl ModuleFile {
    /// Identifies the module, however it was written in the import.
    pub fn id(&self) -> PathBuf {
        match self {
            Self::Path(p) => p.canonicalize().unwrap_or_else(|_| p.clone()),
            Self::Embedded(name, _) => Path::new(EMBEDDED).join(name),
        }
    }

    pub fn read(&self) -> std::io::Result<String> {
        match self {
            Self::Path(p) => fs::read_to_string(p),
            Self::Embedded(_, text) => Ok(text.to_string()),
        }
    }
}

fn with_extension(rel: &str) -> PathBuf {
    let mut p = PathBuf::from(rel);
    if p.extension().is_none() {
        p.set_extension("urx");
    }
    p
}

/// The folder of a bundled app, which must use its own copies of everything and never the
/// ones in the user's folder.
fn bundle_dir() -> Option<PathBuf> {
    std::env::var_os(BUNDLE_DIR_VAR).map(PathBuf::from)
}

/// Folders where a file of `base_dir` may have its packages: its own and the ones that
/// contain it, the closest first. The current folder does not count, because running a
/// program from the folder of someone else must not bring their code.
fn search_roots(base_dir: &Path) -> Vec<PathBuf> {
    if let Some(dir) = bundle_dir() {
        return vec![dir];
    }
    if base_dir.starts_with(EMBEDDED) {
        return Vec::new();
    }
    // Without `..`, which would leave among them folders that do not contain it.
    let mut full = PathBuf::new();
    for part in std::env::current_dir().unwrap_or_default().join(base_dir).components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                full.pop();
            }
            other => full.push(other),
        }
    }
    full.ancestors().map(Path::to_path_buf).collect()
}

/// Where the libraries of another language may be installed for a file of `base_dir`, the
/// closest first.
pub(crate) fn foreign_folders(base_dir: &Path, name: &str) -> Vec<PathBuf> {
    search_roots(base_dir)
        .into_iter()
        .map(|root| root.join(PACKAGES_DIR).join(name))
        .filter(|folder| folder.is_dir())
        .collect()
}

/// The folder whose `std/` goes before the one inside the program: the project of the file,
/// or Umbrix itself for the ones that work on it.
fn library_root(base_dir: &Path) -> Option<PathBuf> {
    bundle_dir().or_else(|| {
        let marks = ["umbrix.toml", "crates/umbrix-eval/Cargo.toml"];
        search_roots(base_dir)
            .into_iter()
            .find(|root| marks.iter().any(|m| root.join(m).is_file()))
    })
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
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
pub fn resolve_module(rel: &str, base_dir: &Path) -> Option<ModuleFile> {
    let file = with_extension(rel);
    if rel.starts_with("std/") {
        // The embedded library goes before the installed one, which may be from another
        // version; the latter still serves for modules added by the user.
        let on_disk = |root: PathBuf| {
            let path = root.join(&file);
            path.is_file().then_some(ModuleFile::Path(path))
        };
        return library_root(base_dir)
            .and_then(on_disk)
            .or_else(|| {
                STD.iter()
                    .find(|(name, _)| Path::new(name) == file)
                    .map(|(name, text)| ModuleFile::Embedded(name, text))
            })
            .or_else(|| on_disk(home_dir()?.join(".umbrix")));
    }
    if let Ok(inside) = base_dir.strip_prefix(EMBEDDED) {
        let wanted = plain_path(&inside.join(&file));
        return TOOLS
            .iter()
            .find(|(name, _)| Path::new(name) == wanted)
            .map(|(name, text)| ModuleFile::Embedded(name, text));
    }
    let local = base_dir.join(&file);
    if local.is_file() {
        return Some(ModuleFile::Path(local));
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
    .map(ModuleFile::Path)
}

pub fn not_found_message(rel: &str) -> String {
    if rel.starts_with("std/") {
        format!("No se encontró el módulo '{}' de la librería estándar", rel)
    } else {
        format!("No se encontró el módulo '{}'", rel)
    }
}

pub use crate::link::{is_private, plain_name, Meaning, Names};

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

    pub fn get(&self, file: u32) -> Option<(&str, &str)> {
        self.0
            .get(file as usize)
            .map(|(name, text)| (name.as_str(), &**text))
    }

    /// Formats a diagnostic against the file it belongs to.
    pub fn format(&self, err: &Diagnostic) -> String {
        let (name, text) = self.0.get(err.span.file as usize).unwrap_or(&self.0[0]);
        let mut out = err.format_with_source(name, text);
        let Some(trace) = &err.trace else {
            return plain_name(&out);
        };
        for frame in &trace.frames {
            let (file, _) = self.get(frame.call.file).unwrap_or(("<programa>", ""));
            out.push_str(&format!(
                "  en '{}', llamada desde {}:{}\n",
                frame.action, file, frame.call.line
            ));
        }
        if trace.more > 0 {
            out.push_str(&format!("  ... y {} llamadas más\n", trace.more));
        }
        plain_name(&out)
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
    /// Comes inside the `umbrix` program, not from a file.
    pub is_embedded: bool,
    /// Its number in the spans.
    pub file: u32,
}

/// A program together with everything it imports, directly or not.
pub struct Project {
    pub main: Program,
    /// Dependencies come before the modules that use them.
    pub modules: Vec<Module>,
    pub sources: Sources,
    /// (importing file, path as written) -> imported file. The entry file is 0.
    imports: HashMap<(u32, String), u32>,
    pub names: Names,
}

/// A project without its folders, to put the texts inside an executable.
pub struct Packed {
    /// Name and text of each file, by its number in the spans.
    pub files: Vec<(String, String)>,
    /// The number of each module, with its dependencies before it.
    pub modules: Vec<u32>,
    /// Importing file, path as written, imported file.
    pub imports: Vec<(u32, String, u32)>,
}

/// Errors found while loading, with the texts needed to show them.
pub struct LoadError {
    pub errors: Vec<Diagnostic>,
    pub sources: Sources,
}

/// Text of a file that the editor has open, which may not be saved yet.
pub type OpenFiles<'a> = &'a dyn Fn(&Path) -> Option<String>;

/// A program for the editor, which may have mistakes.
pub struct Draft {
    pub project: Project,
    pub errors: Vec<Diagnostic>,
    /// Every file was found and could be read whole.
    pub is_complete: bool,
}

impl Project {
    /// Loads as much as possible of a program, whatever its mistakes.
    pub fn load_anyway(name: &str, text: &str, base_dir: &Path, open: OpenFiles) -> Draft {
        let mut loader = Loader {
            files: HashMap::new(),
            modules: Vec::new(),
            sources: Sources::new(name, text),
            imports: HashMap::new(),
            errors: Vec::new(),
            open: Some(open),
        };
        if let Ok(path) = Path::new(name).canonicalize() {
            loader.files.insert(path, 0);
        }
        let mut main = loader.parse(text, 0).unwrap_or(Program { stmts: Vec::new() });
        loader.follow(&main, 0, base_dir);
        let (names, mistakes) = loader.link(&mut main);
        let is_complete = loader.errors.is_empty();
        Draft {
            project: Self {
                main,
                modules: loader.modules,
                sources: loader.sources,
                imports: loader.imports,
                names,
            },
            errors: if is_complete { mistakes } else { loader.errors },
            is_complete,
        }
    }

    /// The program as constant data, for an executable that carries it.
    pub fn pack(&self, base_dir: &Path) -> Packed {
        let base = base_dir.canonicalize().ok();
        // Where the files were is a matter of whoever wrote the program.
        let shown = |(at, (name, text)): (usize, &(String, Arc<str>))| {
            let inside = base.as_ref().filter(|_| at > 0);
            let inside = inside.and_then(|b| Path::new(name).strip_prefix(b).ok());
            let name = match (inside, Path::new(name).file_name()) {
                (Some(inside), _) => inside.to_string_lossy().replace('\\', "/"),
                (None, Some(file)) if at > 0 && !name.starts_with('<') => {
                    file.to_string_lossy().to_string()
                }
                _ => name.clone(),
            };
            (name, text.to_string())
        };
        let mut imports: Vec<(u32, String, u32)> = self
            .imports
            .iter()
            .map(|((from, path), to)| (*from, path.clone(), *to))
            .collect();
        imports.sort();
        Packed {
            files: self.sources.0.iter().enumerate().map(shown).collect(),
            modules: self.modules.iter().map(|m| m.file).collect(),
            imports,
        }
    }

    /// The program that `pack` turned into data. It had no mistakes then.
    pub fn unpack(
        files: &[(&str, &str)],
        modules: &[u32],
        imports: &[(u32, &str, u32)],
    ) -> Self {
        let (name, text) = files[0];
        let mut loader = Loader {
            files: HashMap::new(),
            modules: Vec::new(),
            sources: Sources::new(name, text),
            imports: HashMap::new(),
            errors: Vec::new(),
            open: None,
        };
        for (name, text) in &files[1..] {
            loader.sources.add(name.to_string(), text);
        }
        for (from, path, to) in imports {
            loader.imports.insert((*from, path.to_string()), *to);
        }
        let parse = |file: u32| {
            let text = files[file as usize].1;
            parse_file(text, file).unwrap_or(Program { stmts: Vec::new() })
        };
        let mut main = parse(0);
        for &file in modules {
            loader.modules.push(Module {
                program: parse(file),
                path: PathBuf::new(),
                is_std: false,
                is_embedded: true,
                file,
            });
        }
        let (names, _) = loader.link(&mut main);
        Self {
            main,
            modules: loader.modules,
            sources: loader.sources,
            imports: loader.imports,
            names,
        }
    }

    /// The file behind `usar "path"`, written in the file with number `from`.
    pub fn imported(&self, from: u32, path: &str) -> Option<u32> {
        self.imports.get(&(from, path.to_string())).copied()
    }

    /// Parses `text` and, recursively, the modules it imports. `name` is the path of the
    /// file, or any label when the code does not come from one.
    pub fn load(name: &str, text: &str, base_dir: &Path) -> Result<Self, LoadError> {
        Self::load_with(name, text, base_dir, true)
    }

    /// For the console, where each entry adds to the names of the ones before: the modules
    /// keep their names as written, and the interpreter runs them when they are imported.
    pub fn load_entry(name: &str, text: &str, base_dir: &Path) -> Result<Self, LoadError> {
        Self::load_with(name, text, base_dir, false)
    }

    fn load_with(
        name: &str,
        text: &str,
        base_dir: &Path,
        linked: bool,
    ) -> Result<Self, LoadError> {
        let mut loader = Loader {
            files: HashMap::new(),
            modules: Vec::new(),
            sources: Sources::new(name, text),
            imports: HashMap::new(),
            errors: Vec::new(),
            open: None,
        };
        if let Ok(path) = Path::new(name).canonicalize() {
            loader.files.insert(path, 0);
        }
        let mut main = match parse_file(text, 0) {
            Ok(p) => p,
            Err(errors) => {
                return Err(LoadError {
                    errors,
                    sources: loader.sources,
                })
            }
        };
        loader.follow(&main, 0, base_dir);
        let mut names = Names::default();
        if linked && loader.errors.is_empty() {
            (names, loader.errors) = loader.link(&mut main);
        }
        if loader.errors.is_empty() {
            Ok(Self {
                main,
                modules: loader.modules,
                sources: loader.sources,
                imports: loader.imports,
                names,
            })
        } else {
            Err(LoadError {
                errors: loader.errors,
                sources: loader.sources,
            })
        }
    }

    /// The program with the contents of its modules in place of the imports. An import
    /// inside a block takes effect right before the statement that contains it.
    pub fn flatten(&self) -> Program {
        let mut stmts = Vec::new();
        self.flatten_into(&self.main.stmts, 0, &mut HashSet::from([0]), &mut stmts);
        Program { stmts }
    }

    fn flatten_into(
        &self,
        stmts: &[Stmt],
        file: u32,
        done: &mut HashSet<u32>,
        out: &mut Vec<Stmt>,
    ) {
        for stmt in stmts {
            for (path, _) in uses_in(std::slice::from_ref(stmt)) {
                let target = self.imports[&(file, path)];
                if done.insert(target) {
                    if let Some(m) = self.modules.iter().find(|m| m.file == target) {
                        self.flatten_into(&m.program.stmts, target, done, out);
                    }
                }
            }
            if !matches!(stmt.kind, StmtKind::Use { .. }) {
                out.push(stmt.clone());
            }
        }
    }
}

struct Loader<'a> {
    files: HashMap<PathBuf, u32>,
    modules: Vec<Module>,
    sources: Sources,
    imports: HashMap<(u32, String), u32>,
    errors: Vec<Diagnostic>,
    /// Set for the editor, which also wants the good parts of files with mistakes.
    open: Option<OpenFiles<'a>>,
}

impl Loader<'_> {
    fn parse(&mut self, text: &str, file: u32) -> Option<Program> {
        match parse_file(text, file) {
            Ok(program) => Some(program),
            Err(errs) => {
                self.errors.extend(errs);
                self.open?;
                let (mut tokens, _) = Lexer::tokenize_anyway(text);
                for tok in &mut tokens {
                    tok.span.file = file;
                }
                Some(Parser::parse_anyway(tokens))
            }
        }
    }

    /// Gives each file its own names. See `link`.
    fn link(&mut self, main: &mut Program) -> (Names, Vec<Diagnostic>) {
        let imports = &self.imports;
        let file = |id: u32, program| -> link::File {
            let mut found = Vec::new();
            let program: &mut Program = program;
            walk_stmts(
                &program.stmts,
                &mut |s| {
                    if let StmtKind::Use { path, alias } = &s.kind {
                        // The editor also links programs with modules that do not exist.
                        if let Some(&target) = imports.get(&(id, path.clone())) {
                            found.push((path.clone(), alias.clone(), target));
                        }
                    }
                },
                &mut |_| {},
            );
            link::File {
                id,
                program,
                imports: found,
            }
        };
        let mut files = vec![file(0, main)];
        files.extend(self.modules.iter_mut().map(|m| file(m.file, &mut m.program)));
        link::link(files)
    }

    fn follow(&mut self, program: &Program, file: u32, base_dir: &Path) {
        for (rel, span) in uses_in(&program.stmts) {
            let Some(path) = resolve_module(&rel, base_dir) else {
                self.errors.push(Diagnostic::new(
                    DiagnosticKind::ParseError,
                    not_found_message(&rel),
                    span,
                ));
                continue;
            };
            let source = path;
            let path = source.id();
            if let Some(&known) = self.files.get(&path) {
                self.imports.insert((file, rel), known);
                continue;
            }
            let unsaved = self.open.and_then(|open| open(&path));
            let text = match unsaved.map_or_else(|| source.read(), Ok) {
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
            if let Some(program) = self.parse(&text, id) {
                let dir = path.parent().unwrap_or(base_dir).to_path_buf();
                self.follow(&program, id, &dir);
                self.modules.push(Module {
                    program,
                    path,
                    is_std: rel.starts_with("std/"),
                    is_embedded: matches!(source, ModuleFile::Embedded(..)),
                    file: id,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_folders_that_contain_the_file_are_searched() {
        let cwd = std::env::current_dir().unwrap();
        let parent = cwd.parent().unwrap();
        assert_eq!(search_roots(Path::new("a/./b"))[..3], [cwd.join("a/b"), cwd.join("a"), cwd.clone()]);
        assert_eq!(search_roots(Path::new("../x"))[..2], [parent.join("x"), parent.to_path_buf()]);
        assert!(search_roots(Path::new("<umbrix>/std")).is_empty());
    }
}
