use std::env;
use std::fs;
use std::io::IsTerminal;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use umbrix_ast::Span;
use umbrix_eval::modules::home_dir;
use umbrix_eval::{native_crypto, stdlib, Value};

const REPO_API: &str = "https://api.github.com/repos/codezxmax/Umbrix/releases/latest";
const DOWNLOADS: &str = "https://github.com/codezxmax/Umbrix/releases/download/";

pub fn run_update(current_version: &str, check_only: bool) -> Result<(), String> {
    println!(
        "Consultando actualizaciones de Umbrix en GitHub (actual: v{})...",
        current_version
    );
    let release = fetch_latest_release(15)?;
    let tag = release.tag.clone();
    let latest_clean = tag.trim_start_matches('v');

    if !is_newer(latest_clean, current_version) {
        println!(
            "Umbrix v{} ya está en la última versión disponible ({}).",
            current_version, tag
        );
        return Ok(());
    }

    println!(
        "¡Nueva versión disponible: {} (instalada: v{})!",
        tag, current_version
    );
    if check_only {
        println!("Ejecuta 'umbrix update' para descargar e instalar automáticamente.");
        return Ok(());
    }

    let Some(wanted) = download_name(&tag) else {
        println!(
            "No hay una descarga para este sistema. Actualiza desde el código fuente:\n  git pull && cargo install --path crates/umbrix-cli --locked --force"
        );
        return Ok(());
    };
    let page = format!("https://github.com/codezxmax/Umbrix/releases/tag/{}", tag);
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name == wanted)
        .ok_or_else(|| {
            format!(
                "El release {} no incluye '{}'. Revísalo en {}",
                tag, wanted, page
            )
        })?;
    let expected = asset.sha256.ok_or_else(|| {
        format!(
            "GitHub no publica el SHA-256 de '{}', así que no se puede verificar. Descárgalo manualmente en {}",
            wanted, page
        )
    })?;

    // Random folder: nobody can swap the file between the check and its use by guessing
    // where it is.
    let dir = env::temp_dir().join(format!("umbrix_update_{}", native_crypto::uuid_v4()?));
    fs::create_dir(&dir).map_err(|e| format!("No se pudo crear la carpeta temporal: {}", e))?;
    let file = dir.join(&wanted);
    println!("Descargando {} ...", asset.url);
    let result = download_verified(&asset.url, &file, &expected).and_then(|_| {
        println!("SHA-256 verificado.");
        if cfg!(windows) {
            launch_installer(&file)
        } else {
            replace_program(&file, &dir)
        }
    });
    // The Windows installer is still running from there.
    if result.is_err() || !cfg!(windows) {
        let _ = fs::remove_dir_all(&dir);
    }
    println!("{}", result?);
    Ok(())
}

/// File of the release made for this system, if there is one.
fn download_name(tag: &str) -> Option<String> {
    match (env::consts::OS, env::consts::ARCH) {
        ("windows", _) => Some(format!("Umbrix-Setup-{}.exe", tag)),
        (os @ "linux", arch @ "x86_64") | (os @ "macos", arch @ ("x86_64" | "aarch64")) => {
            Some(format!("umbrix-{}-{}.tar.gz", os, arch))
        }
        _ => None,
    }
}

fn launch_installer(setup: &Path) -> Result<String, String> {
    Command::new(setup)
        .spawn()
        .map(|_| {
            "Instalador iniciado. Sigue la ventana para completar la actualización.".to_string()
        })
        .map_err(|e| format!("No se pudo iniciar el instalador: {}", e))
}

/// Puts the downloaded program in the place of the running one.
fn replace_program(package: &Path, dir: &Path) -> Result<String, String> {
    let unpacked = Command::new("tar")
        .arg("-xzf")
        .arg(package)
        .arg("-C")
        .arg(dir)
        .status();
    if !unpacked.is_ok_and(|s| s.success()) {
        return Err("No se pudo descomprimir la descarga.".into());
    }
    let current = env::current_exe()
        .and_then(|p| p.canonicalize())
        .map_err(|e| format!("No se pudo localizar umbrix: {}", e))?;
    // Copied next to the old one and then renamed: the change is all or nothing, and
    // works while the old program is running.
    let fresh = current.with_extension("nuevo");
    fs::copy(dir.join("umbrix/umbrix"), &fresh)
        .and_then(|_| fs::rename(&fresh, &current))
        .map_err(|e| {
            let _ = fs::remove_file(&fresh);
            format!("No se pudo reemplazar '{}': {}", current.display(), e)
        })?;
    Ok(format!("Umbrix actualizado en {}.", current.display()))
}

fn download_verified(url: &str, dest: &Path, expected: &str) -> Result<(), String> {
    let status = Command::new("curl")
        .args(["-fsSL", "--proto", "=https", "-o"])
        .arg(dest)
        .args(["--url", url])
        .status()
        .map_err(|e| format!("Error invocando curl: {}", e))?;
    if !status.success() {
        return Err("Error descargando la actualización desde GitHub.".into());
    }
    let bytes = fs::read(dest).map_err(|e| format!("No se pudo leer la descarga: {}", e))?;
    let actual = native_crypto::sha256_hex(&bytes);
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(format!(
            "El archivo descargado no coincide con el publicado y no se usará.\n  SHA-256 esperado: {}\n  SHA-256 recibido: {}",
            expected, actual
        ));
    }
    Ok(())
}

/// Quick check at most once every 24h so users get notified when a new release is
/// published. Skipped in scripts, services and CI, and with UMBRIX_NO_UPDATE_CHECK set.
pub fn maybe_notify_update(current_version: &str) {
    if env::var_os("UMBRIX_NO_UPDATE_CHECK").is_some()
        || env::var_os("CI").is_some()
        || !std::io::stderr().is_terminal()
    {
        return;
    }
    let Some(home) = home_dir() else {
        return;
    };
    let stamp = home.join(".umbrix").join("last_update_check");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    if let Ok(prev) = fs::read_to_string(&stamp) {
        if let Ok(ts) = prev.trim().parse::<u64>() {
            if now.saturating_sub(ts) < 86_400 {
                return;
            }
        }
    }

    if let Some(parent) = stamp.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&stamp, now.to_string());

    if let Ok(release) = fetch_latest_release(2) {
        if is_newer(release.tag.trim_start_matches('v'), current_version) {
            eprintln!(
                "[Umbrix] Nueva versión {} disponible (actual: v{}). Ejecuta 'umbrix update' para actualizar.",
                release.tag, current_version
            );
        }
    }
}

struct Release {
    tag: String,
    assets: Vec<Asset>,
}

struct Asset {
    name: String,
    url: String,
    sha256: Option<String>,
}

fn fetch_latest_release(timeout_secs: u32) -> Result<Release, String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--proto", "=https", "--max-time"])
        .arg(timeout_secs.to_string())
        .args(["-H", "User-Agent: Umbrix-CLI", REPO_API])
        .output()
        .map_err(|e| format!("No se pudo consultar GitHub Releases: {}", e))?;
    if !out.status.success() {
        return Err("Error consultando la API de GitHub Releases.".into());
    }
    parse_release(&String::from_utf8_lossy(&out.stdout))
        .ok_or_else(|| "No se pudo leer la versión más reciente desde GitHub.".to_string())
}

fn field(value: &Value, name: &str) -> Option<Value> {
    match value {
        Value::Map(m) => m.borrow().get(name).cloned(),
        _ => None,
    }
}

fn text_field(value: &Value, name: &str) -> Option<String> {
    match field(value, name) {
        Some(Value::Text(s)) => Some(s.into()),
        _ => None,
    }
}

fn parse_release(json: &str) -> Option<Release> {
    let data = stdlib::parse_json(json, Span::default()).ok()?;
    let tag = text_field(&data, "tag_name")?;
    let assets = match field(&data, "assets") {
        Some(Value::List(l)) => l.borrow().clone(),
        _ => Vec::new(),
    };
    let assets = assets
        .iter()
        .filter_map(|a| {
            Some(Asset {
                name: text_field(a, "name")?,
                url: text_field(a, "browser_download_url").filter(|u| u.starts_with(DOWNLOADS))?,
                sha256: text_field(a, "digest")
                    .and_then(|d| d.strip_prefix("sha256:").map(str::to_string)),
            })
        })
        .collect();
    Some(Release { tag, assets })
}

fn is_newer(latest: &str, current: &str) -> bool {
    let parse = |s: &str| -> (u32, u32, u32) {
        let mut p = s.split('.').map(|n| n.parse::<u32>().unwrap_or(0));
        (
            p.next().unwrap_or(0),
            p.next().unwrap_or(0),
            p.next().unwrap_or(0),
        )
    };
    parse(latest) > parse(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_files_and_checksums_from_release() {
        let json = r#"{"tag_name":"v1.2.0","body":"\"tag_name\": \"v9.9.9\"","assets":[
            {"name":"umbrix_ffi.dll","digest":"sha256:aa","browser_download_url":"https://github.com/codezxmax/Umbrix/releases/download/v1.2.0/umbrix_ffi.dll"},
            {"name":"Umbrix-Setup-v1.2.0.exe","digest":"sha256:bb","browser_download_url":"https://github.com/codezxmax/Umbrix/releases/download/v1.2.0/Umbrix-Setup-v1.2.0.exe"}]}"#;
        let release = parse_release(json).unwrap();
        assert_eq!(release.tag, "v1.2.0");
        assert_eq!(release.assets[1].name, "Umbrix-Setup-v1.2.0.exe");
        assert_eq!(release.assets[1].sha256.as_deref(), Some("bb"));
    }

    #[test]
    fn ignores_downloads_from_elsewhere() {
        let json = r#"{"tag_name":"v1.2.0","assets":[{"name":"Umbrix-Setup-v1.2.0.exe","digest":null,"browser_download_url":"https://example.com/Umbrix-Setup-v1.2.0.exe"}]}"#;
        assert!(parse_release(json).unwrap().assets.is_empty());
    }

    #[test]
    fn compares_versions_by_number() {
        assert!(is_newer("1.10.0", "1.9.9"));
        assert!(!is_newer("1.1.0", "1.1.0"));
    }
}
