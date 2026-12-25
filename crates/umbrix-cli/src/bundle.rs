use crate::isolation;
use std::env;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path};
use umbrix_eval::modules::{Project, BUNDLE_DIR_VAR, PACKAGES_DIR};
use umbrix_eval::{stdlib, Interpreter};

const ENTRY_NAME: &str = "__entry.urx";
/// What the app may do, if it has limits.
const PERMISSIONS_NAME: &str = "__permisos";
const BUNDLE_MAGIC: &[u8; 16] = b"UMBRIX_BUNDLE_V1";

/// Checks if the current executable contains an appended Umbrix bundle.
/// If so, extracts its files into a temporary directory, runs `__entry.urx`,
/// cleans up, and returns `Some(exit_code)`.
pub fn try_run_embedded_bundle() -> Option<i32> {
    let payload = read_embedded_payload()?;
    match run_payload(&payload) {
        Ok(code) => Some(code),
        Err(e) => {
            eprintln!("Error iniciando la app Umbrix: {}", e);
            Some(1)
        }
    }
}

/// Layout: `<umbrix executable><payload><payload length: u64><magic>`. Only the trailer
/// is read unless there is a payload, since this runs on every start of the CLI.
fn read_embedded_payload() -> Option<Vec<u8>> {
    let mut exe = fs::File::open(env::current_exe().ok()?).ok()?;
    let size = exe.metadata().ok()?.len();
    let trailer_start = size.checked_sub(24)?;
    exe.seek(SeekFrom::Start(trailer_start)).ok()?;
    let mut trailer = [0u8; 24];
    exe.read_exact(&mut trailer).ok()?;
    if &trailer[8..] != BUNDLE_MAGIC {
        return None;
    }
    let len = u64::from_le_bytes(trailer[..8].try_into().ok()?);
    exe.seek(SeekFrom::Start(trailer_start.checked_sub(len)?)).ok()?;
    let mut payload = vec![0u8; len as usize];
    exe.read_exact(&mut payload).ok()?;
    Some(payload)
}

fn run_payload(payload: &[u8]) -> Result<i32, String> {
    // Random name, created by us: nobody else can have prepared the folder beforehand.
    let id = umbrix_eval::native_crypto::uuid_v4()?;
    let root = env::temp_dir().join(format!("umbrix_bundle_{}", id));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut folder = fs::DirBuilder::new();
    // The app may bring data that is only for whoever runs it.
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    folder
        .create(&root)
        .map_err(|e| format!("no se pudo crear '{}': {}", root.display(), e))?;
    let on_exit = root.clone();
    umbrix_eval::set_exit_hook(move || {
        let _ = fs::remove_dir_all(&on_exit);
    });

    let result = unpack_payload(payload, &root).and_then(|_| {
        // Lets the app find the files added with --asset.
        env::set_var(BUNDLE_DIR_VAR, &root);
        stdlib::set_program_args(env::args().skip(1).collect());
        let entry = root.join(ENTRY_NAME);
        let source = fs::read_to_string(&entry).map_err(|e| e.to_string())?;
        let project = match Project::load(ENTRY_NAME, &source, &root) {
            Ok(p) => p,
            Err(e) => {
                e.errors.iter().for_each(|d| eprint!("{}", e.sources.format(d)));
                return Ok(1);
            }
        };
        if let Ok(carried) = fs::read_to_string(root.join(PERMISSIONS_NAME)) {
            isolation::enter_bundle(&carried, &root)?;
        }
        let mut interp = Interpreter::new();
        interp.set_base_dir(&root);
        interp.set_main_source(ENTRY_NAME, &source);
        Ok(match interp.run_project(&project) {
            Ok(_) => 0,
            Err(err) => {
                eprint!("{}", interp.format_error(&err));
                1
            }
        })
    });
    let _ = fs::remove_dir_all(&root);
    result
}

/// `umbrix bundle <app.urx> [-o salida] [--asset ruta]...`. Returns the exit code.
pub fn run(args: &[String]) -> i32 {
    let mut path = None;
    let mut out = None;
    let mut assets: Vec<String> = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-o" => out = args.next(),
            "--asset" => assets.extend(args.next().cloned()),
            _ => path = path.or(Some(arg)),
        }
    }
    let Some(path) = path else {
        eprintln!("Uso: umbrix bundle <archivo.urx> [-o salida] [--asset ruta]...");
        return 1;
    };
    let out = out.map_or_else(|| crate::default_exe_path(path), std::path::PathBuf::from);
    crate::report(create_bundle(path, &out, &assets).map(|n| {
        println!(
            "App empaquetada independientemente: '{}' ({} archivos incrustados)",
            out.display(),
            n
        );
    }))
}

/// Files inside a bundle must stay inside its folder.
fn is_safe_relative(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.contains(['\\', ':'])
        && Path::new(rel)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// Bundles `<entry_urx>`, the modules it imports and the optional asset files into a
/// single executable that runs without Umbrix or Rust installed. The standard library
/// already travels inside the program.
pub fn create_bundle(
    entry_urx: &str,
    out_exe: &Path,
    extra_assets: &[String],
) -> Result<usize, String> {
    let entry_path = Path::new(entry_urx);
    if !entry_path.exists() {
        return Err(format!("No se encontró el archivo '{}'", entry_urx));
    }
    crate::keep_program(entry_path, out_exe)?;

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let entry_bytes =
        fs::read(entry_path).map_err(|e| format!("No se pudo leer '{}': {}", entry_urx, e))?;
    let entry_text = std::str::from_utf8(&entry_bytes)
        .map_err(|_| format!("'{}' no es un archivo de texto UTF-8", entry_urx))?;
    let entry_dir = match entry_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let project = Project::load(entry_urx, entry_text, entry_dir).map_err(|e| {
        e.errors
            .iter()
            .map(|d| e.sources.format(d))
            .collect::<String>()
    })?;
    let root = entry_dir.canonicalize().map_err(|e| e.to_string())?;
    for module in project.modules.iter().filter(|m| !m.is_embedded) {
        let bytes = fs::read(&module.path)
            .map_err(|e| format!("No se pudo leer '{}': {}", module.path.display(), e))?;
        // A module of `std/` found on disk replaces the embedded one: keep that version.
        if module.is_std {
            let name = module.path.file_name().unwrap_or_default().to_string_lossy();
            files.push((format!("std/{}", name), bytes));
            continue;
        }
        // Installed packages may live in a parent folder; everything else hangs from the app.
        let packaged = module
            .path
            .ancestors()
            .find(|a| a.file_name().is_some_and(|n| n == PACKAGES_DIR))
            .and_then(Path::parent);
        let rel = module
            .path
            .strip_prefix(packaged.unwrap_or(&root))
            .map_err(|_| {
                format!(
                    "El módulo '{}' está fuera de la carpeta de la app ('{}') y no se puede empaquetar",
                    module.path.display(),
                    root.display()
                )
            })?;
        files.push((rel.to_string_lossy().replace('\\', "/"), bytes));
    }
    files.push((ENTRY_NAME.to_string(), entry_bytes));
    if let Some(carried) = isolation::for_bundle(entry_urx)? {
        files.push((PERMISSIONS_NAME.to_string(), carried.into_bytes()));
    }

    for asset in extra_assets {
        let bytes =
            fs::read(asset).map_err(|e| format!("No se pudo leer asset '{}': {}", asset, e))?;
        let rel = asset.replace('\\', "/");
        let rel = rel.strip_prefix("./").unwrap_or(&rel).to_string();
        if !is_safe_relative(&rel) {
            return Err(format!(
                "La ruta del asset '{}' debe ser relativa a la carpeta actual y sin '..'",
                asset
            ));
        }
        files.push((rel, bytes));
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
    drop(out);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(out_exe, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("No se pudo hacer ejecutable '{}': {}", out_exe.display(), e))?;
    }

    Ok(files.len())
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
        if dlen > payload.len() - cursor {
            return Err("Payload truncado (data)".into());
        }
        let fdata = &payload[cursor..cursor + dlen];
        cursor += dlen;

        if !is_safe_relative(rel) {
            return Err(format!("Ruta no permitida en el bundle: '{}'", rel));
        }
        let target = dest.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&target, fdata).map_err(|e| e.to_string())?;
    }
    Ok(())
}
