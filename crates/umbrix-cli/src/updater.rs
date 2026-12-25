use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const REPO_API: &str = "https://api.github.com/repos/codezxmax/Umbrix/releases/latest";

pub fn run_update(current_version: &str, check_only: bool) -> Result<(), String> {
    println!(
        "Consultando actualizaciones de Umbrix en GitHub (actual: v{})...",
        current_version
    );
    let json = fetch_latest_release_json()?;

    let tag = extract_json_str(&json, "tag_name")
        .ok_or_else(|| "No se pudo leer la versión más reciente desde GitHub.".to_string())?;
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

    let setup_url = find_setup_download_url(&json).ok_or_else(|| {
        format!(
            "No se encontró un instalador .exe en el release {}. Descárgalo manualmente en https://github.com/codezxmax/Umbrix/releases/tag/{}",
            tag, tag
        )
    })?;

    let tmp_setup = env::temp_dir().join(format!("Umbrix-Setup-{}.exe", tag));
    println!("Descargando {} ...", setup_url);
    let dl = Command::new("curl")
        .args(["-sL", "-o", &tmp_setup.to_string_lossy(), &setup_url])
        .status()
        .map_err(|e| format!("Error invocando curl: {}", e))?;

    if !dl.success() || !tmp_setup.exists() {
        return Err("Error descargando el instalador desde GitHub.".into());
    }

    println!("Ejecutando instalador {} ...", tmp_setup.display());
    Command::new(&tmp_setup)
        .spawn()
        .map_err(|e| format!("No se pudo iniciar el instalador: {}", e))?;
    println!(
        "Instalador iniciado. Sigue la ventana para completar la actualización a {}.",
        tag
    );
    Ok(())
}

/// Lightweight, non-blocking check at most once every 24h so users get notified
/// when a new Umbrix release is published on GitHub.
pub fn maybe_notify_update(current_version: &str) {
    let Ok(home) = env::var("USERPROFILE").or_else(|_| env::var("HOME")) else {
        return;
    };
    let stamp = PathBuf::from(home)
        .join(".umbrix")
        .join("last_update_check");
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

    if let Ok(json) = fetch_latest_release_json() {
        if let Some(tag) = extract_json_str(&json, "tag_name") {
            let latest = tag.trim_start_matches('v');
            if is_newer(latest, current_version) {
                eprintln!(
                    "[Umbrix] Nueva versión {} disponible (actual: v{}). Ejecuta 'umbrix update' para actualizar.",
                    tag, current_version
                );
            }
        }
    }
}

fn fetch_latest_release_json() -> Result<String, String> {
    let out = Command::new("curl")
        .args([
            "-sL",
            "--max-time",
            "5",
            "-H",
            "User-Agent: Umbrix-CLI",
            REPO_API,
        ])
        .output()
        .map_err(|e| format!("No se pudo consultar GitHub Releases: {}", e))?;
    if !out.status.success() {
        return Err("Error consultando la API de GitHub Releases.".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn extract_json_str(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let idx = json.find(&needle)?;
    let rest = &json[idx + needle.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    if !after.starts_with('"') {
        return None;
    }
    let val = &after[1..];
    let end = val.find('"')?;
    Some(val[..end].to_string())
}

fn find_setup_download_url(json: &str) -> Option<String> {
    let mut rest = json;
    while let Some(idx) = rest.find("\"browser_download_url\"") {
        rest = &rest[idx + 22..];
        let colon = rest.find(':')?;
        let after = rest[colon + 1..].trim_start();
        if after.starts_with('"') {
            let val = &after[1..];
            if let Some(end) = val.find('"') {
                let url = &val[..end];
                if url.contains("Umbrix-Setup") && url.ends_with(".exe") {
                    return Some(url.to_string());
                }
            }
        }
    }
    None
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
