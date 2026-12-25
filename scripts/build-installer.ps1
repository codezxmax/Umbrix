# Script reutilizable para construir Umbrix-Setup-v<version>.exe con ícono azul incrustado
param(
    [string]$Version = "1.1.0"
)

$ErrorActionPreference = "Stop"
$root = (Get-Location).Path

Write-Host "[1/3] Compilando umbrix.exe y umbrix_ffi.dll en modo release..." -ForegroundColor Cyan
cargo build --release -p umbrix-cli -p umbrix-ffi

$rcExe = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\rc.exe" -ErrorAction SilentlyContinue | Sort-Object FullName -Descending | Select-Object -First 1
$resArg = @()
if ($rcExe) {
    $icoPath = (Join-Path $root "assets\umbrix-icon.ico").Replace('\', '\\')
    $rcFile = Join-Path $root "target\umbrix_setup_icon.rc"
    $resFile = Join-Path $root "target\umbrix_setup_icon.res"
    [System.IO.File]::WriteAllText($rcFile, "1 ICON `"$icoPath`"`r`n")
    & $rcExe.FullName /nologo /fo $resFile $rcFile | Out-Null
    $resArg = @("-C", "link-arg=$resFile")
}

Write-Host "[2/3] Empaquetando 48+ modulos std/*.urx + umbrix.exe + VSIX..." -ForegroundColor Cyan
$stdEntries = Get-ChildItem "std\*.urx" | Sort-Object Name | ForEach-Object {
    $full = $_.FullName.Replace('\', '\\')
    "    (`"$($_.Name)`", include_bytes!(`"$full`")),"
}
$stdBlock = $stdEntries -join "`n"
$umbrixBin = (Join-Path $root "target\release\umbrix.exe").Replace('\', '\\')
$vsixBin = (Join-Path $root "editors\umbrix-lang-1.0.0.vsix").Replace('\', '\\')

$setupRs = @"
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Command;

const UMBRIX_EXE: &[u8] = include_bytes!("$umbrixBin");
const VSIX_BYTES: &[u8] = include_bytes!("$vsixBin");
const STD_FILES: &[(&str, &[u8])] = &[
$stdBlock
];

fn main() {
    println!("======================================================");
    println!("   Instalador Oficial de Umbrix v$Version (.urx)");
    println!("   Autor: codezxmax | https://github.com/codezxmax/Umbrix");
    println!("======================================================");
    println!();

    let local_app = env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    let user_prof = env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
    let bin_dir = PathBuf::from(&local_app).join("Umbrix").join("bin");
    let std_dir = PathBuf::from(&user_prof).join(".umbrix").join("std");

    print!("[1/4] Instalando umbrix.exe en {} ... ", bin_dir.display());
    let _ = io::stdout().flush();
    fs::create_dir_all(&bin_dir).expect("No se pudo crear carpeta bin");
    fs::write(bin_dir.join("umbrix.exe"), UMBRIX_EXE).expect("No se pudo escribir umbrix.exe");
    println!("OK");

    print!("[2/4] Instalando {} modulos std/*.urx en {} ... ", STD_FILES.len(), std_dir.display());
    let _ = io::stdout().flush();
    fs::create_dir_all(&std_dir).expect("No se pudo crear carpeta std");
    for (name, bytes) in STD_FILES {
        fs::write(std_dir.join(name), bytes).expect("No se pudo escribir modulo std");
    }
    println!("OK");

    print!("[3/4] Agregando Umbrix al PATH de Windows ... ");
    let _ = io::stdout().flush();
    let ps_cmd = format!(
        "`$p = [Environment]::GetEnvironmentVariable('Path','User'); if (`$p -notlike '*{}*') {{ [Environment]::SetEnvironmentVariable('Path', `$p + ';{}', 'User') }}",
        bin_dir.display(), bin_dir.display()
    );
    let _ = Command::new("powershell").args(["-NoProfile", "-Command", &ps_cmd]).output();
    println!("OK");

    print!("[4/4] Instalando extension de VS Code (.urx) ... ");
    let _ = io::stdout().flush();
    let tmp_vsix = env::temp_dir().join("umbrix-lang-1.0.0.vsix");
    let _ = fs::write(&tmp_vsix, VSIX_BYTES);
    let code_cmd = PathBuf::from(&local_app).join("Programs\\Microsoft VS Code\\bin\\code.cmd");
    if code_cmd.exists() {
        let _ = Command::new(&code_cmd)
            .args(["--install-extension", &tmp_vsix.to_string_lossy(), "--force"])
            .output();
        println!("OK");
    } else {
        println!("(VS Code no detectado, omitido)");
    }
    let _ = fs::remove_file(&tmp_vsix);

    println!();
    println!("======================================================");
    println!("  Umbrix v$Version instalado correctamente!");
    println!("  Abre una terminal nueva y ejecuta: umbrix --version");
    println!("======================================================");
    print!("Presiona ENTER para salir...");
    let _ = io::stdout().flush();
    let mut buf = String::new();
    let _ = io::stdin().read_line(&mut buf);
}
"@

$safeVer = $Version.Replace('.', '_')
$setupSrc = Join-Path $root "target\umbrix_setup_v$safeVer.rs"
$setupExe = Join-Path $root "target\Umbrix-Setup-v$Version.exe"
[System.IO.File]::WriteAllText($setupSrc, $setupRs)

Write-Host "[3/3] Compilando $setupExe ..." -ForegroundColor Cyan
& rustc -C opt-level=3 -A warnings @resArg $setupSrc -o $setupExe
Get-Item $setupExe | Select-Object Name, Length
