use crate::compile::flatten;
use crate::native;
use crate::program::base_dir_of;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Instant;
use umbrix_eval::modules::Project;
use umbrix_eval::Interpreter;

/// `umbrix bench <archivo.urx>`: times the program, also compiled if that is possible.
pub fn run_benchmark(path: &str, project: &Project) {
    if let Err(e) = crate::isolation::enter(path) {
        eprintln!("{}", e);
        return;
    }
    println!("=== Umbrix Benchmark: '{}' ===", path);

    let t1 = Instant::now();
    let mut interp = Interpreter::with_captured_output();
    if let Some(dir) = Path::new(path).parent() {
        interp.set_base_dir(dir);
    }
    let ast_ok = interp.run_project(project).is_ok();
    let ast_ms = t1.elapsed().as_secs_f64() * 1000.0;
    if ast_ok {
        println!("  umbrix run   : {:8.3} ms", ast_ms);
    } else {
        println!("  umbrix run   : (error)");
    }

    let flat = flatten(project);
    let tmp_exe = std::env::temp_dir().join(format!("umbrix_bench_{}.exe", std::process::id()));
    if native::build(project, &flat, base_dir_of(path), &tmp_exe).is_ok() {
        let t3 = Instant::now();
        let _ = Command::new(&tmp_exe).output();
        let native_ms = t3.elapsed().as_secs_f64() * 1000.0;
        let _ = fs::remove_file(&tmp_exe);
        println!("  umbrix build : {:8.3} ms", native_ms);
    } else {
        println!("  umbrix build : (este programa no se puede compilar a código nativo)");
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
    let flags = crate::isolation::flags().written;
    let start = || Command::new(&exe).arg("run").args(&flags).arg(path).spawn().ok();
    let mut child = start();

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
            child = start();
        }
    }
}
