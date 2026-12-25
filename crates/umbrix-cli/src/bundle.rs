use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use umbrix_eval::Interpreter;
use umbrix_lexer::Lexer;
use umbrix_parser::Parser;

const BUNDLE_MAGIC: &[u8; 16] = b"UMBRIX_BUNDLE_V1";

/// Checks if the current executable contains an appended Umbrix bundle.
/// If so, extracts its files into a temporary directory, runs `__entry.urx`,
/// cleans up, and returns `Some(exit_code)`.
pub fn try_run_embedded_bundle() -> Option<i32> {
    let exe_path = env::current_exe().ok()?;
    let data = fs::read(&exe_path).ok()?;
    if data.len() < 24 {
        return None;
    }

    let magic_start = data.len() - 16;
    if &data[magic_start..] != BUNDLE_MAGIC {
        return None;
    }

    let len_bytes: [u8; 8] = data[magic_start - 8..magic_start].try_into().ok()?;
    let payload_len = u64::from_le_bytes(len_bytes) as usize;
    if payload_len + 24 > data.len() {
        return None;
    }

    let payload_start = magic_start - 8 - payload_len;
    let payload = &data[payload_start..magic_start - 8];

    let temp_root = env::temp_dir().join(format!("umbrix_bundle_{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_root);
    if let Err(e) = unpack_payload(payload, &temp_root) {
        eprintln!("Error desempaquetando app Umbrix: {}", e);
        return Some(1);
    }

    let entry_path = temp_root.join("__entry.urx");
    let source = match fs::read_to_string(&entry_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error leyendo entrada del bundle: {}", e);
            let _ = fs::remove_dir_all(&temp_root);
            return Some(1);
        }
    };

    let code = match Lexer::tokenize(&source).and_then(Parser::parse) {
        Ok(program) => {
            let mut interp = Interpreter::new();
            interp.set_base_dir(&temp_root);
            match interp.eval_program(&program) {
                Ok(_) => 0,
                Err(err) => {
                    eprint!("{}", err.format_with_source("app.urx", &source));
                    1
                }
            }
        }
        Err(errs) => {
            for d in errs {
                eprint!("{}", d.format_with_source("app.urx", &source));
            }
            1
        }
    };

    let _ = fs::remove_dir_all(&temp_root);
    Some(code)
}

/// Bundles `<entry_urx>` + all `std/*.urx` modules + optional extra asset files
/// into a single standalone `.exe` that runs on any Windows PC without Umbrix or Rust!
pub fn create_bundle(
    entry_urx: &str,
    out_exe: &Path,
    extra_assets: &[String],
) -> Result<usize, String> {
    let entry_path = Path::new(entry_urx);
    if !entry_path.exists() {
        return Err(format!("No se encontró el archivo '{}'", entry_urx));
    }

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let entry_bytes =
        fs::read(entry_path).map_err(|e| format!("No se pudo leer '{}': {}", entry_urx, e))?;
    files.push(("__entry.urx".to_string(), entry_bytes));

    for asset in extra_assets {
        let p = Path::new(asset);
        let bytes = fs::read(p).map_err(|e| format!("No se pudo leer asset '{}': {}", asset, e))?;
        let rel = asset.replace('\\', "/");
        files.push((rel, bytes));
    }

    // Include all std/*.urx modules so the bundled .exe works 100% offline on any PC
    if let Some(std_dir) = locate_std_dir(entry_path) {
        if let Ok(entries) = fs::read_dir(&std_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|s| s.to_str()) == Some("urx") {
                    if let (Some(name), Ok(bytes)) =
                        (p.file_name().and_then(|s| s.to_str()), fs::read(&p))
                    {
                        files.push((format!("std/{}", name), bytes));
                    }
                }
            }
        }
    }

    let payload = pack_payload(&files);

    // Base runner bytes = current umbrix.exe (with blue icon embedded!)
    let current_exe =
        env::current_exe().map_err(|e| format!("Error localizando umbrix.exe: {}", e))?;
    let mut exe_bytes =
        fs::read(&current_exe).map_err(|e| format!("No se pudo leer umbrix.exe: {}", e))?;

    // Strip any existing trailer if invoked from a bundled exe
    if exe_bytes.len() >= 24 && &exe_bytes[exe_bytes.len() - 16..] == BUNDLE_MAGIC {
        let m = exe_bytes.len() - 16;
        let len_bytes: [u8; 8] = exe_bytes[m - 8..m].try_into().unwrap();
        let old_len = u64::from_le_bytes(len_bytes) as usize;
        exe_bytes.truncate(m - 8 - old_len);
    }

    if let Some(parent) = out_exe.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }

    let mut out = fs::File::create(out_exe)
        .map_err(|e| format!("No se pudo crear '{}': {}", out_exe.display(), e))?;
    out.write_all(&exe_bytes)
        .and_then(|_| out.write_all(&payload))
        .and_then(|_| out.write_all(&(payload.len() as u64).to_le_bytes()))
        .and_then(|_| out.write_all(BUNDLE_MAGIC))
        .map_err(|e| format!("Error escribiendo bundle '{}': {}", out_exe.display(), e))?;

    Ok(files.len())
}

fn locate_std_dir(entry_path: &Path) -> Option<PathBuf> {
    let cwd_std = PathBuf::from("std");
    if cwd_std.is_dir() {
        return Some(cwd_std);
    }
    if let Some(parent) = entry_path.parent() {
        for anc in parent.ancestors() {
            let cand = anc.join("std");
            if cand.is_dir() {
                return Some(cand);
            }
        }
    }
    if let Ok(home) = env::var("USERPROFILE").or_else(|_| env::var("HOME")) {
        let global_std = PathBuf::from(home).join(".umbrix").join("std");
        if global_std.is_dir() {
            return Some(global_std);
        }
    }
    None
}

fn pack_payload(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (rel_path, bytes) in files {
        let pbytes = rel_path.as_bytes();
        buf.extend_from_slice(&(pbytes.len() as u32).to_le_bytes());
        buf.extend_from_slice(pbytes);
        buf.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        buf.extend_from_slice(bytes);
    }
    buf
}

fn unpack_payload(payload: &[u8], dest: &Path) -> Result<(), String> {
    if payload.len() < 4 {
        return Err("Payload corrupto".into());
    }
    let count = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
    let mut cursor = 4usize;

    for _ in 0..count {
        if cursor + 4 > payload.len() {
            return Err("Payload truncado (path len)".into());
        }
        let plen = u32::from_le_bytes(payload[cursor..cursor + 4].try_into().unwrap()) as usize;
        cursor += 4;
        if cursor + plen + 8 > payload.len() {
            return Err("Payload truncado (path/data len)".into());
        }
        let rel = std::str::from_utf8(&payload[cursor..cursor + plen])
            .map_err(|_| "Ruta UTF-8 inválida en bundle".to_string())?;
        cursor += plen;
        let dlen = u64::from_le_bytes(payload[cursor..cursor + 8].try_into().unwrap()) as usize;
        cursor += 8;
        if cursor + dlen > payload.len() {
            return Err("Payload truncado (data)".into());
        }
        let fdata = &payload[cursor..cursor + dlen];
        cursor += dlen;

        let target = dest.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&target, fdata).map_err(|e| e.to_string())?;
    }
    Ok(())
}
