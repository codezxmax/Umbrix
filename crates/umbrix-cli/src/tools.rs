use crate::codegen;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;
use umbrix_ast::{Program, StmtKind};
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
                            p_list.join(", "),
                            ret
                        ));
                    }
                }
            }
        }

        cards.push_str(&format!(
            r#"<div class="card"><h2>{}</h2><p class="desc">{}</p><ul>{}</ul></div>"#,
            name, summary, acts_html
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
pub fn run_benchmark(path: &str, program: &Program) {
    println!("=== Umbrix Benchmark: '{}' ===", path);

    // 1. AST Interpreter
    let t1 = Instant::now();
    let mut interp = Interpreter::with_captured_output();
    let ast_ok = interp.eval_program(program).is_ok();
    let ast_ms = t1.elapsed().as_secs_f64() * 1000.0;
    if ast_ok {
        println!("  [1] Intérprete AST   : {:8.3} ms", ast_ms);
    } else {
        println!("  [1] Intérprete AST   : (error)");
    }

    // 2. Bytecode VM
    let t2 = Instant::now();
    let mut vm = Vm::with_captured_output();
    let vm_ok = vm.run_program(program).is_ok();
    let vm_ms = t2.elapsed().as_secs_f64() * 1000.0;
    if vm_ok {
        println!("  [2] VM de Bytecode   : {:8.3} ms", vm_ms);
    } else {
        println!("  [2] VM de Bytecode   : (no soportado aún para este archivo)");
    }

    // 3. Native .exe
    let tmp_exe = std::env::temp_dir().join("umbrix_bench_native.exe");
    let base_dir = Path::new(path).parent().unwrap_or_else(|| Path::new("."));
    if codegen::build_native_exe(program, base_dir, &tmp_exe).is_ok() {
        let t3 = Instant::now();
        let _ = Command::new(&tmp_exe).output();
        let native_ms = t3.elapsed().as_secs_f64() * 1000.0;
        let _ = fs::remove_file(&tmp_exe);
        println!("  [3] Nativo (.exe O3) : {:8.3} ms", native_ms);
    } else {
        println!("  [3] Nativo (.exe O3) : (no soportado aún para este archivo)");
    }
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

/// `umbrix add <paquete>` — adds a dependency entry to `umbrix.toml`.
/// Supports remote GitHub packages via `umbrix add github:usuario/repo` (clones into `.umbrix_modules/`).
pub fn add_package(pkg: &str) -> Result<(), String> {
    let mut pkg_name = pkg.to_string();
    let mut pkg_spec = "\"1.0\"".to_string();

    if let Some(repo) = pkg.strip_prefix("github:") {
        let short_name = repo.split('/').last().unwrap_or(repo);
        let modules_dir = Path::new(".umbrix_modules");
        fs::create_dir_all(modules_dir)
            .map_err(|e| format!("No se pudo crear .umbrix_modules: {}", e))?;
        let dest = modules_dir.join(short_name);
        if !dest.exists() {
            let url = format!("https://github.com/{}.git", repo);
            let out = Command::new("git")
                .args(["clone", "--depth", "1", &url, &dest.to_string_lossy()])
                .output()
                .map_err(|e| format!("No se pudo ejecutar git clone: {}", e))?;
            if !out.status.success() {
                return Err(format!(
                    "Error descargando '{}': {}",
                    url,
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
        }
        pkg_name = short_name.to_string();
        pkg_spec = format!("\"github:{}\"", repo);
    }

    let manifest = Path::new("umbrix.toml");
    let mut content = if manifest.exists() {
        fs::read_to_string(manifest).map_err(|e| format!("No se pudo leer umbrix.toml: {}", e))?
    } else {
        "[project]\nname = \"mi_app\"\nversion = \"0.1.0\"\nentry = \"src/main.urx\"\numbrix = \"1.0\"\n".to_string()
    };

    if !content.contains("[dependencies]") {
        content.push_str("\n[dependencies]\n");
    }
    let entry = format!("{} = {}\n", pkg_name, pkg_spec);
    if !content.contains(&format!("{} =", pkg_name)) {
        content.push_str(&entry);
        fs::write(manifest, content).map_err(|e| format!("No se pudo actualizar umbrix.toml: {}", e))?;
    }
    Ok(())
}

/// `umbrix build --web <archivo.urx> [-o salida.html]`
/// Transpiles a `.urx` program into a standalone browser HTML+JS bundle!
pub fn build_web_bundle(src_path: &str, out_html: &Path) -> Result<(), String> {
    let source = fs::read_to_string(src_path)
        .map_err(|e| format!("No se pudo leer '{}': {}", src_path, e))?;

    let mut js_lines = Vec::new();
    for raw in source.lines() {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("use ") || t.starts_with("usar ") {
            continue;
        }
        if let Some(rest) = t.strip_prefix("def ").or_else(|| t.strip_prefix("fijo ")) {
            js_lines.push(format!("const {};", rest));
        } else if let Some(rest) = t.strip_prefix("var ").or_else(|| t.strip_prefix("dato ")) {
            js_lines.push(format!("let {};", rest));
        } else if let Some(rest) = t.strip_prefix("say ").or_else(|| t.strip_prefix("decir ")) {
            js_lines.push(format!("__ux_say({});", rest));
        }
    }

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="es">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width,initial-scale=1.0" />
<title>Umbrix Web App — {}</title>
<style>
  body {{ font-family: 'Segoe UI', system-ui, sans-serif; background: #070a12; color: #ebf1fb; padding: 32px; }}
  .box {{ max-width: 820px; margin: 0 auto; background: #101626; border: 1px solid #24304d; border-radius: 16px; padding: 24px; }}
  h1 {{ font-size: 22px; color: #22d3ee; margin: 0 0 12px; }}
  pre {{ background: #070a12; border: 1px solid #1e293b; padding: 16px; border-radius: 10px; font-family: Consolas, monospace; font-size: 14px; line-height: 1.6; }}
</style>
</head>
<body>
<div class="box">
  <h1>Umbrix v1.0 Web Bundle — {}</h1>
  <pre id="out"></pre>
</div>
<script>
const __out = document.getElementById('out');
function __ux_say(v) {{ __out.textContent += String(v) + "\n"; }}
{}
</script>
</body>
</html>"#,
        src_path,
        src_path,
        js_lines.join("\n")
    );

    if let Some(parent) = out_html.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    fs::write(out_html, html)
        .map_err(|e| format!("No se pudo escribir '{}': {}", out_html.display(), e))?;
    Ok(())
}
