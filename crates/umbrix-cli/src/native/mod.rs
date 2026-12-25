//! `umbrix build`: turns a program into an executable of its own.
//!
//! `infer` works out what each variable can hold, `emit` and `exprs` write the program as
//! Rust, and `toolchain` compiles it with rustc against the same runtime that the
//! interpreter uses (values, natives, errors), so there is only one of each.

mod emit;
mod exprs;
mod infer;
mod repr;
mod toolchain;

use std::path::Path;
use umbrix_ast::Program;
use umbrix_eval::compiled::{native_globals, resolve_to_compile};
use umbrix_eval::modules::Project;

/// Makes an executable from a program that has already been checked, or tells why not.
/// `flat` is the program with the modules it uses.
pub fn build(project: &Project, flat: &Program, dir: &Path, out: &Path) -> Result<(), String> {
    let code = translate(project, flat, dir)
        .map_err(|what| format!("'umbrix build' aún no traduce {what}."))?;
    // To look at the translation while working on it.
    if let Some(path) = std::env::var_os("UMBRIX_GUARDAR_RS") {
        std::fs::write(path, &code).map_err(|e| e.to_string())?;
    }
    toolchain::compile(&code, out)
}

fn translate(project: &Project, flat: &Program, dir: &Path) -> Result<String, String> {
    let (main, parts) = resolve_to_compile(flat);
    let facts = infer::infer(&parts, &main, native_globals());
    let mut code = emit::emit(facts, &main)?;
    let packed = project.pack(dir);
    let files: Vec<(&str, &str)> =
        packed.files.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    let sizes = [parts.protos.len(), parts.shapes.len(), parts.variants.len()];
    code.push_str(&format!(
        "static PROGRAM: Program = Program {{\nfiles: &{files:?},\nmodules: &{:?},\nimports: &{:?},\n\
         code: &CODE,\ntexts: &T,\nparts: {sizes:?},\n}};\n\
         fn main() {{ std::process::exit(start(&PROGRAM)) }}\n",
        packed.modules, packed.imports,
    ));
    Ok(code)
}
