//! `umbrix build`: turns a program into an executable or a web page.

use crate::program::{base_dir_of, load_and_check};
use crate::{bundle, default_exe_path, isolation, keep_program, native, option};
use std::fs;
use std::path::{Path, PathBuf};
use umbrix_ast::visit::prune_unused_acts;
use umbrix_ast::Program;
use umbrix_eval::modules::Project;

/// Runs the command and returns the exit code.
pub fn run(args: &[String]) -> i32 {
    let asked = |name: &str| args.iter().any(|a| a == name);
    let out = option(args, "-o");
    let mut files = args.iter().enumerate().filter(|(i, a)| {
        !a.starts_with('-') && (*i == 0 || args[i - 1] != "-o")
    });
    let Some((_, path)) = files.next() else {
        eprintln!("Uso: umbrix build <archivo.urx> [-o salida]");
        eprintln!("     umbrix build --web <archivo.urx> [-o salida.html]");
        eprintln!("     umbrix build --node <archivo.urx> [-o salida.js]");
        return 1;
    };
    let named = |extension| Path::new(path).with_extension(extension);
    let (build, default): (fn(&str, &Path) -> _, _) = if asked("--web") {
        (build_web_file, named("html"))
    } else if asked("--node") {
        (build_node_file, named("js"))
    } else {
        (build_file, default_exe_path(path))
    };
    let out = out.map_or(default, PathBuf::from);
    if let Err(e) = keep_program(Path::new(path), &out) {
        eprintln!("{}", e);
        return 1;
    }
    build(path, &out).err().unwrap_or(0)
}

/// The program and the parts of its modules that it uses, as a single unit.
pub fn flatten(project: &Project) -> Program {
    prune_unused_acts(&project.flatten())
}

fn build_file(path: &str, out_path: &Path) -> Result<(), i32> {
    let project = load_and_check(path, false)?;
    let has_limits = isolation::for_bundle(path).map_err(|e| {
        eprintln!("{}", e);
        1
    })?;
    let compiled = match has_limits {
        Some(_) => Err("El proyecto tiene [permisos], y solo el motor de Umbrix los hace cumplir.".into()),
        None => native::build(&project, &flatten(&project), base_dir_of(path), out_path),
    };
    let reason = match compiled {
        Ok(()) => {
            println!("Compilado nativamente: '{}'", out_path.display());
            return Ok(());
        }
        Err(reason) => reason,
    };
    // Whatever the native compiler cannot translate still becomes a program of its own.
    println!("{}", reason.lines().next().unwrap_or_default());
    println!("Se empaqueta junto con el motor de Umbrix:");
    match bundle::create_bundle(path, out_path, &[]) {
        Ok(_) => {
            println!("App empaquetada: '{}'", out_path.display());
            Ok(())
        }
        Err(e) => {
            eprintln!("{}", e);
            Err(1)
        }
    }
}

fn build_web_file(path: &str, out_path: &Path) -> Result<(), i32> {
    let project = load_and_check(path, false)?;
    let title = Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let page = umbrix_web::build_page(&flatten(&project), &title);
    warn_unavailable("el navegador", &page.unavailable);
    write_output(out_path, &page.html)?;
    println!("Bundle web generado: '{}'", out_path.display());
    Ok(())
}

fn build_node_file(path: &str, out_path: &Path) -> Result<(), i32> {
    let project = load_and_check(path, false)?;
    let script = umbrix_web::build_script(&flatten(&project));
    warn_unavailable("Node", &script.unavailable);
    warn_permissions(path, "Node");
    write_output(out_path, &script.js)?;
    println!("Programa para Node generado: '{}'", out_path.display());
    Ok(())
}

/// Nobody enforces them in the other engines.
fn warn_permissions(path: &str, place: &str) {
    if let Ok(Some(_)) = isolation::for_bundle(path) {
        eprintln!("Aviso: los [permisos] de umbrix.toml no se aplican en {}.", place);
    }
}

fn warn_unavailable(place: &str, names: &[String]) {
    if !names.is_empty() {
        eprintln!(
            "Aviso: el programa usa funciones que no existen en {} y fallarán al llamarlas: {}",
            place,
            names.join(", ")
        );
    }
}

fn write_output(path: &Path, text: &str) -> Result<(), i32> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(path, text).map_err(|e| {
        eprintln!("No se pudo escribir '{}': {}", path.display(), e);
        1
    })
}
