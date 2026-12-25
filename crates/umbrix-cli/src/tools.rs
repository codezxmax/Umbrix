use crate::codegen;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;
use umbrix_ast::visit::prune_unused_acts;
use umbrix_ast::StmtKind;
use umbrix_eval::modules::{Project, PACKAGES_DIR};
use umbrix_eval::stdlib::escape_html;
use umbrix_eval::Interpreter;
use umbrix_lexer::Lexer;
use umbrix_parser::Parser;
use umbrix_vm::Vm;

/// `umbrix doc <dir> [-o docs/api.html]`
/// Scans all `.urx` files in `<dir>` and generates a modern dark HTML documentation site.
pub fn generate_docs(dir: &Path, output_html: &Path) -> Result<usize, String> {
    let mut files = Vec::new();
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("No se pudo leer la carpeta '{}': {}", dir.display(), e))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|s| s.to_str()) == Some("urx") {
            files.push(p);
        }
    }
    files.sort();

    let mut cards = String::new();
    for file in &files {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let src = fs::read_to_string(file).unwrap_or_default();
        let summary = extract_doc_header(&src);
        let mut acts_html = String::new();

        if let Ok(tokens) = Lexer::tokenize(&src) {
            if let Ok(prog) = Parser::parse(tokens) {
                for stmt in &prog.stmts {
                    if let StmtKind::ActDecl {
                        name: fn_name,
                        params,
                        return_type,
                        ..
                    } = &stmt.kind
                    {
                        if fn_name.starts_with("__") {
                            continue;
                        }
                        let p_list: Vec<String> = params
                            .iter()
                            .map(|p| match &p.ty {
                                Some(t) => format!("{}: {}", p.name, t),
                                None => p.name.clone(),
                            })
                            .collect();
                        let ret = return_type
                            .as_ref()
                            .map(|t| format!(" -> {}", t))
                            .unwrap_or_default();
                        acts_html.push_str(&format!(
                            "<li><code>act {}({}){}</code></li>",
                            fn_name,
                            escape_html(&p_list.join(", ")),
                            escape_html(&ret)
                        ));
                    }
                }
            }
        }

        cards.push_str(&format!(
            r#"<div class="card"><h2>{}</h2><p class="desc">{}</p><ul>{}</ul></div>"#,
            escape_html(&name),
            escape_html(&summary),
            acts_html
        ));
    }

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="es">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width,initial-scale=1.0" />
<title>Documentación Umbrix (.urx)</title>
<style>
  body {{ font-family: 'Segoe UI', system-ui, sans-serif; background: #070a12; color: #ebf1fb; margin: 0; padding: 32px; }}
  .wrap {{ max-width: 1100px; margin: 0 auto; }}
  h1 {{ font-size: 32px; margin-bottom: 6px; background: linear-gradient(135deg,#22d3ee,#7c5cff); -webkit-background-clip: text; -webkit-text-fill-color: transparent; }}
  .sub {{ color: #8fa3c4; margin-bottom: 24px; }}
  .grid {{ display: grid; grid-template-columns: repeat(auto-fill, minmax(320px, 1fr)); gap: 16px; }}
  .card {{ background: #101626; border: 1px solid #24304d; border-radius: 14px; padding: 18px; }}
  .card h2 {{ font-size: 17px; color: #22d3ee; margin: 0 0 8px; }}
  .desc {{ font-size: 13px; color: #9ab0d1; margin: 0 0 12px; line-height: 1.5; }}
  ul {{ list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 6px; }}
  code {{ font-family: 'Cascadia Code', Consolas, monospace; font-size: 12px; background: #090d16; padding: 4px 8px; border-radius: 6px; display: block; color: #d8e4ff; }}
</style>
</head>
<body>
<div class="wrap">
  <h1>Umbrix (.urx) — Documentación Oficial</h1>
  <p class="sub">Generada automáticamente por <code>umbrix doc</code> · {} módulos documentados</p>
  <div class="grid">{}</div>
</div>
</body>
</html>"#,
        files.len(),
        cards
    );

    if let Some(parent) = output_html.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(output_html, html)
        .map_err(|e| format!("No se pudo escribir '{}': {}", output_html.display(), e))?;
    Ok(files.len())
}

fn extract_doc_header(src: &str) -> String {
    let mut lines = src.lines();
    if lines.next().is_some_and(|l| l.trim().starts_with("###")) {
        let mut out = Vec::new();
        for l in lines {
            let t = l.trim();
            if t.starts_with("###") {
                break;
            }
            if !t.is_empty() {
                out.push(t.to_string());
            }
        }
        if !out.is_empty() {
            return out.join(" ");
        }
    }
    "Módulo Umbrix (.urx)".to_string()
}

/// `umbrix bench <archivo.urx>`
/// Benchmarks AST Interpreter vs Bytecode VM vs Native `.exe` side by side!
pub fn run_benchmark(path: &str, project: &Project) {
    println!("=== Umbrix Benchmark: '{}' ===", path);

    // 1. AST Interpreter
    let t1 = Instant::now();
    let mut interp = Interpreter::with_captured_output();
    if let Some(dir) = Path::new(path).parent() {
        interp.set_base_dir(dir);
    }
    let ast_ok = interp.eval_program(&project.main).is_ok();
    let ast_ms = t1.elapsed().as_secs_f64() * 1000.0;
    if ast_ok {
        println!("  [1] Intérprete AST   : {:8.3} ms", ast_ms);
    } else {
        println!("  [1] Intérprete AST   : (error)");
    }

    let flat = project.flatten().map(|p| prune_unused_acts(&p)).ok();

    // 2. Bytecode VM
    let t2 = Instant::now();
    let mut vm = Vm::with_captured_output();
    let vm_ok = flat.as_ref().is_some_and(|p| vm.run_program(p).is_ok());
    let vm_ms = t2.elapsed().as_secs_f64() * 1000.0;
    if vm_ok {
        println!("  [2] VM de Bytecode   : {:8.3} ms", vm_ms);
    } else {
        println!("  [2] VM de Bytecode   : (no soportado aún para este archivo)");
    }

    // 3. Native .exe
    let tmp_exe = std::env::temp_dir().join(format!("umbrix_bench_{}.exe", std::process::id()));
    if flat.is_some_and(|p| codegen::build_native_exe(&p, &tmp_exe).is_ok()) {
        let t3 = Instant::now();
        let _ = Command::new(&tmp_exe).output();
        let native_ms = t3.elapsed().as_secs_f64() * 1000.0;
        let _ = fs::remove_file(&tmp_exe);
        println!("  [3] Nativo (.exe O3) : {:8.3} ms", native_ms);
    } else {
        println!("  [3] Nativo (.exe O3) : (no soportado aún para este archivo)");
    }
}

/// Test files under `target`: everything in folders called `tests` or `pruebas`, plus
/// `test_*.urx`, `*_test.urx` and `*_prueba.urx` anywhere.
fn find_tests(target: &Path, inside_tests: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(target) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() {
            if !name.starts_with('.') && name != "target" && name != "node_modules" {
                let is_tests = inside_tests || name == "tests" || name == "pruebas";
                find_tests(&path, is_tests, out);
            }
        } else if let Some(stem) = name.strip_suffix(".urx") {
            let named = stem.starts_with("test_")
                || stem.ends_with("_test")
                || stem.starts_with("prueba_")
                || stem.ends_with("_prueba");
            if inside_tests || named {
                out.push(path);
            }
        }
    }
}

/// `umbrix test [ruta]`: runs each test file on its own and returns the exit code. A file
/// fails when it ends with an error or with a code other than 0, as `test_resumen` does.
pub fn run_tests(target: &Path) -> i32 {
    let mut files = Vec::new();
    if target.is_file() {
        files.push(target.to_path_buf());
    } else {
        let is_tests = target
            .canonicalize()
            .is_ok_and(|p| p.ends_with("tests") || p.ends_with("pruebas"));
        find_tests(target, is_tests, &mut files);
    }
    if files.is_empty() {
        eprintln!(
            "No se encontraron pruebas en '{}'. Guárdalas en una carpeta 'tests' o llámalas test_algo.urx.",
            target.display()
        );
        return 1;
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            eprintln!("No se pudo localizar umbrix: {}", e);
            return 1;
        }
    };
    let start = Instant::now();
    let mut failed = 0;
    for file in &files {
        let started = Instant::now();
        let shown = file.strip_prefix("./").unwrap_or(file).display();
        let result = Command::new(&exe).arg("run").arg(file).output();
        let secs = started.elapsed().as_secs_f64();
        match result {
            Ok(out) if out.status.success() => println!("  [OK]    {} ({:.2} s)", shown, secs),
            Ok(out) => {
                failed += 1;
                println!("  [FALLA] {} ({:.2} s)", shown, secs);
                // Only what helps to find the problem, not every test that passed.
                for text in [&out.stdout, &out.stderr] {
                    for line in String::from_utf8_lossy(text)
                        .lines()
                        .filter(|l| !l.trim_start().starts_with("[OK]"))
                    {
                        println!("          {}", line);
                    }
                }
            }
            Err(e) => {
                failed += 1;
                println!("  [FALLA] {}: {}", shown, e);
            }
        }
    }
    println!(
        "{} archivo(s): {} correctos, {} con fallas ({:.2} s)",
        files.len(),
        files.len() - failed,
        failed,
        start.elapsed().as_secs_f64()
    );
    i32::from(failed > 0)
}

/// `umbrix dev <archivo.urx>`
/// Watches `<archivo.urx>` and automatically restarts `umbrix run <archivo.urx>` on every save!
pub fn run_dev_watcher(path: &str) {
    let target = Path::new(path);
    if !target.exists() {
        eprintln!("No existe el archivo '{}'", path);
        return;
    }

    println!("================================================");
    println!("  Umbrix Dev (Hot-Reload) observando: {}", path);
    println!("  Guarda el archivo en VS Code para reiniciar.");
    println!("  Presiona Ctrl+C para detener.");
    println!("================================================");

    let exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("umbrix"));
    let mut last_mod = fs::metadata(target).and_then(|m| m.modified()).ok();
    let mut child = Command::new(&exe).args(["run", path]).spawn().ok();

    loop {
        std::thread::sleep(std::time::Duration::from_millis(400));
        let cur_mod = fs::metadata(target).and_then(|m| m.modified()).ok();
        if cur_mod != last_mod {
            last_mod = cur_mod;
            println!("\n[umbrix dev] Cambio detectado en '{}' — reiniciando...", path);
            if let Some(mut c) = child.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            child = Command::new(&exe).args(["run", path]).spawn().ok();
        }
    }
}

/// `umbrix add github:usuario/repo` clones a package into `.umbrix_modules/` and records
/// it in `umbrix.toml`. Returns the name to import it with.
pub fn add_package(spec: &str) -> Result<String, String> {
    let (repo, name) = parse_package_spec(spec)?;
    fetch_package(repo, name)?;

    let manifest = Path::new("umbrix.toml");
    let content = if manifest.exists() {
        fs::read_to_string(manifest).map_err(|e| format!("No se pudo leer umbrix.toml: {}", e))?
    } else {
        format!(
            "[project]\nname = \"mi_app\"\nversion = \"0.1.0\"\nentry = \"src/main.urx\"\numbrix = \"{}\"\n",
            env!("CARGO_PKG_VERSION")
        )
    };
    fs::write(manifest, with_dependency(&content, name, repo))
        .map_err(|e| format!("No se pudo actualizar umbrix.toml: {}", e))?;
    Ok(name.to_string())
}

/// `umbrix install`: downloads the packages listed in `umbrix.toml` that are missing.
pub fn install_packages() -> Result<usize, String> {
    let content = fs::read_to_string("umbrix.toml")
        .map_err(|e| format!("No se pudo leer umbrix.toml: {}", e))?;
    let mut installed = 0;
    for (_, value) in dependencies(&content) {
        let (repo, name) = parse_package_spec(value)?;
        if fetch_package(repo, name)? {
            println!("Instalado: {}", name);
            installed += 1;
        }
    }
    Ok(installed)
}

fn parse_package_spec(spec: &str) -> Result<(&str, &str), String> {
    let valid = |s: &str| {
        !s.is_empty()
            && !s.starts_with(['.', '-'])
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    let repo = spec.strip_prefix("github:").ok_or_else(|| {
        format!(
            "'{}' no es un paquete válido: Umbrix todavía no tiene un registro central. Usa 'github:usuario/repositorio'.",
            spec
        )
    })?;
    match repo.split_once('/') {
        Some((owner, name)) if valid(owner) && valid(name) => Ok((repo, name)),
        _ => Err(format!(
            "'{}' no es válido. Usa 'github:usuario/repositorio'.",
            spec
        )),
    }
}

/// Returns false when the package was already there.
fn fetch_package(repo: &str, name: &str) -> Result<bool, String> {
    let dest = Path::new(PACKAGES_DIR).join(name);
    if dest.exists() {
        return Ok(false);
    }
    fs::create_dir_all(PACKAGES_DIR)
        .map_err(|e| format!("No se pudo crear {}: {}", PACKAGES_DIR, e))?;
    let url = format!("https://github.com/{}.git", repo);
    let out = Command::new("git")
        .args(["clone", "--depth", "1", "--", &url])
        .arg(&dest)
        .output()
        .map_err(|e| format!("No se pudo ejecutar git clone: {}", e))?;
    if !out.status.success() {
        return Err(format!(
            "Error descargando '{}': {}",
            url,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(true)
}

/// Entries of the `[dependencies]` table as (name, value without quotes).
fn dependencies(toml: &str) -> Vec<(&str, &str)> {
    toml.lines()
        .map(str::trim)
        .skip_while(|l| *l != "[dependencies]")
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim().trim_matches('"')))
        .collect()
}

fn with_dependency(toml: &str, name: &str, repo: &str) -> String {
    if dependencies(toml).iter().any(|(k, _)| *k == name) {
        return toml.to_string();
    }
    let entry = format!("{} = \"github:{}\"", name, repo);
    let mut lines: Vec<&str> = toml.lines().collect();
    match lines.iter().position(|l| l.trim() == "[dependencies]") {
        Some(at) => lines.insert(at + 1, &entry),
        None => lines.extend(["", "[dependencies]", &entry]),
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_specs_cannot_escape_the_packages_folder() {
        assert_eq!(
            parse_package_spec("github:ana/util"),
            Ok(("ana/util", "util"))
        );
        for bad in [
            "util",
            "github:util",
            "github:ana/..",
            "github:ana/a/b",
            "github:-x/util",
            "github:ana/a b",
        ] {
            assert!(parse_package_spec(bad).is_err(), "{} debería fallar", bad);
        }
    }

    #[test]
    fn dependencies_stay_in_their_table() {
        let toml = "[project]\nutil = 1\n[dependencies]\n[otra]\nx = 1\n";
        let out = with_dependency(toml, "util", "ana/util");
        assert_eq!(dependencies(&out), vec![("util", "github:ana/util")]);
        assert_eq!(with_dependency(&out, "util", "ana/util"), out);
        assert!(with_dependency("[project]", "u", "a/u").contains("[dependencies]\nu = "));
    }
}
