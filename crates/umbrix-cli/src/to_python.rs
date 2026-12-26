//! `umbrix convertir programa.urx`: the way back, from Umbrix to Python. The work is done by
//! `convertidor/a_python.urx`; this gives it the type of each expression, which the type
//! checker knows, and receives the files.

use crate::lsp::json::{self, Json};
use crate::program::print_errors;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use umbrix_ast::visit::walk_stmts;
use umbrix_ast::{Program, Span, StmtKind, Type};
use umbrix_eval::modules::{load_tool, Project};
use umbrix_eval::{stdlib, Interpreter, Value, ValueMap};
use umbrix_typecheck::{infer, TypeChecker};

/// A file in Python, by its path from the folder of the result.
pub struct PythonFile {
    pub path: String,
    pub code: String,
    /// The program it comes from; the ones of the library come from none.
    pub from: Option<PathBuf>,
    /// What is worth a look, with its line in the original.
    pub notes: Vec<(usize, String)>,
}

/// The compiler written in Umbrix counts letters, and this one, bytes.
struct Letters(Vec<Vec<u32>>);

impl Letters {
    fn of(project: &Project) -> Self {
        let mut files = Vec::new();
        while let Some((_, text)) = project.sources.get(files.len() as u32) {
            let mut before = vec![0; text.len() + 1];
            let mut count = 0;
            for (at, c) in text.char_indices() {
                before[at..at + c.len_utf8()].fill(count);
                count += 1;
            }
            before[text.len()] = count;
            files.push(before);
        }
        Self(files)
    }

    /// `12-20`: where a piece of a file starts and ends.
    fn place(&self, file: u32, start: usize, end: usize) -> String {
        let at = |byte: usize| self.0.get(file as usize).and_then(|f| f.get(byte)).copied().unwrap_or(0);
        format!("{}-{}", at(start), at(end))
    }
}

/// `{"1": {"12-20": "int"}}`: by the number of the file and the place in it.
fn by_place(types: impl Iterator<Item = (u32, String, String)>) -> Value {
    let mut files: HashMap<u32, ValueMap> = HashMap::new();
    for (file, place, ty) in types {
        files.entry(file).or_default().insert(&place, json::text(ty));
    }
    let mut out = ValueMap::default();
    for (file, entries) in files {
        out.insert(file.to_string(), Value::map(entries));
    }
    Value::map(out)
}

/// The types that the program writes, or that were worked out. The one that an action gives
/// has an `r` before its place.
fn written(programs: &[Program], letters: &Letters) -> Vec<(u32, String, String)> {
    let mut out = Vec::new();
    let mut note = |span: Span, prefix: &str, ty: &Option<Type>| {
        if let Some(ty) = ty {
            out.push((span.file, format!("{}{}", prefix, letters.place(span.file, span.start, span.end)), ty.to_string()));
        }
    };
    for program in programs {
        walk_stmts(
            &program.stmts,
            &mut |s| match &s.kind {
                StmtKind::Binding { ty, .. } => note(s.span, "", ty),
                StmtKind::ActDecl { params, return_type, .. } => {
                    params.iter().for_each(|p| note(p.span, "", &p.ty));
                    note(s.span, "r", return_type);
                }
                StmtKind::ShapeDecl { fields, methods, .. } => {
                    fields.iter().for_each(|f| note(f.span, "", &f.ty));
                    for m in methods {
                        m.params.iter().for_each(|p| note(p.span, "", &p.ty));
                        note(m.span, "r", &m.return_type);
                    }
                }
                StmtKind::ContractDecl { methods, .. } => {
                    for m in methods {
                        m.params.iter().for_each(|p| note(p.span, "", &p.ty));
                        note(m.span, "r", &m.return_type);
                    }
                }
                StmtKind::EnumDecl { variants, .. } => {
                    variants.iter().flat_map(|v| &v.fields).for_each(|f| note(f.span, "", &f.ty));
                }
                _ => {}
            },
            &mut |_| {},
        );
    }
    out
}

/// The whole path, with the bars that every system understands.
fn plain(path: &Path) -> Result<String, String> {
    let whole = path.canonicalize().map_err(|e| format!("No se pudo leer '{}': {}", path.display(), e))?;
    Ok(whole.to_string_lossy().replace('\\', "/").replace("//?/", ""))
}

/// Every program of `files`, with what they import, as only one that uses them all.
fn load_all(files: &[PathBuf]) -> Result<(String, Project), String> {
    let mut code = String::new();
    for (i, file) in files.iter().enumerate() {
        code += &format!("usar {} como programa_{}\n", json::write(&json::text(plain(file)?)), i + 1);
    }
    let project = Project::load("<programa>", &code, Path::new(".")).map_err(|e| {
        print_errors(&e.sources, &e.errors);
        "El programa tiene errores: corrígelos y vuelve a convertirlo".to_string()
    })?;
    let modules: Vec<_> = project.modules.iter().map(|m| (&m.program, !m.is_std)).collect();
    if let Err(errors) = TypeChecker::check_project(&project.main, &modules, false) {
        print_errors(&project.sources, &errors);
        return Err("El programa tiene errores: corrígelos y vuelve a convertirlo".into());
    }
    Ok((code, project))
}

/// What each file of the library has from other conversions, whose programs still use it.
fn kept_names(folder: &Path) -> Value {
    let mut out = ValueMap::default();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let code = fs::read_to_string(entry.path()).unwrap_or_default();
        let Some(name) = name.strip_suffix(".py") else { continue };
        let names = code.lines().filter_map(|line| {
            let rest = line.strip_prefix("def ").or_else(|| line.strip_prefix("class ")).unwrap_or(line);
            let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_')?;
            let is_name = end > 0 && (rest.len() < line.len() || rest[end..].starts_with(" =") || rest[end..].starts_with(": "));
            is_name.then(|| json::text(&rest[..end]))
        });
        out.insert(name, json::list(names));
    }
    Value::map(out)
}

/// Converts programs of Umbrix, all together, to Python.
pub fn convert(files: &[PathBuf], root: &Path, folder: &Path) -> Result<Vec<PythonFile>, String> {
    let (code, project) = load_all(files)?;
    let mut mine = vec![false; project.modules.len() + 1];
    let programs: Vec<&Program> = project.modules.iter().map(|m| &m.program).collect();
    for module in &project.modules {
        if let Some(it) = mine.get_mut(module.file as usize) {
            *it = !module.is_std;
        }
    }
    let letters = Letters::of(&project);
    let (types, programs) = infer::types_of_project(&programs, &mine);
    let types = types
        .into_iter()
        .filter(|(_, ty)| *ty != Type::Any)
        .map(|((file, start, end), ty)| (file, letters.place(file, start, end), ty.to_string()));
    let request = json::write(&json::object([
        ("codigo", json::text(&code)),
        ("raiz", json::text(plain(root)?)),
        ("conservar", kept_names(&folder.join("umbrix_std"))),
        ("tipos", by_place(types)),
        ("escritos", by_place(written(&programs, &letters).into_iter())),
    ]));
    let tool = load_tool("convertidor/a_python.urx").map_err(|e| {
        print_errors(&e.sources, &e.errors);
        "El convertidor no se pudo abrir".to_string()
    })?;
    stdlib::set_program_args(vec![request]);
    let mut program = Interpreter::with_captured_output();
    let result = program.run_project(&tool);
    let said = program.take_output().join("\n");
    result.map_err(|e| program.format_error(&e))?;
    let answer = json::parse(&said).ok_or("El convertidor no respondió lo que se esperaba")?;
    Ok(answer.items().iter().map(|a| read_file(a, files)).collect())
}

fn read_file(answer: &Value, files: &[PathBuf]) -> PythonFile {
    let from = answer.text_at("origen").filter(|o| !o.is_empty()).map(PathBuf::from);
    let known = from.as_ref().and_then(|o| {
        files.iter().find(|f| f.canonicalize().ok().as_deref() == o.canonicalize().ok().as_deref()).cloned()
    });
    PythonFile {
        path: answer.text_at("ruta").unwrap_or_default(),
        code: answer.text_at("codigo").unwrap_or_default(),
        from: known.or(from),
        notes: answer
            .at("notas")
            .items()
            .iter()
            .map(|n| (n.at("linea").as_index().unwrap_or(0), n.text_at("texto").unwrap_or_default()))
            .collect(),
    }
}
