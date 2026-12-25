# Instalador oficial de 1 clic para Umbrix (.urx) en Windows
# Uso: powershell -ExecutionPolicy Bypass -File install.ps1

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
$version = (Select-String -Path "Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$modulos = (Get-ChildItem "std\*.urx").Count
Write-Host "==========================================" -ForegroundColor Cyan
Write-Host "  Instalando Umbrix v$version (.urx)..." -ForegroundColor Cyan
Write-Host "==========================================" -ForegroundColor Cyan

# 1. Instalar CLI global umbrix.exe
Write-Host "[1/3] Compilando e instalando umbrix.exe..." -ForegroundColor Yellow
cargo install --path crates/umbrix-cli --locked --force
if ($LASTEXITCODE -ne 0) { throw "No se pudo compilar umbrix.exe" }

# 2. Instalar librería estándar (std/*.urx)
Write-Host "[2/3] Instalando $modulos módulos de la librería estándar en $env:USERPROFILE\.umbrix\std ..." -ForegroundColor Yellow
$globalStd = Join-Path $env:USERPROFILE ".umbrix\std"
New-Item -ItemType Directory -Path $globalStd -Force | Out-Null
Copy-Item -Path "std\*.urx" -Destination $globalStd -Force

# 3. Instalar extensión de VS Code si está disponible
Write-Host "[3/3] Instalando extensión de VS Code (.urx)..." -ForegroundColor Yellow
$codeCmd = Join-Path $env:LOCALAPPDATA "Programs\Microsoft VS Code\bin\code.cmd"
$vsix = Get-ChildItem "editors\umbrix-lang-*.vsix" | Sort-Object { [version]($_.BaseName -replace "umbrix-lang-", "") } | Select-Object -Last 1
if ((Test-Path $codeCmd) -and $vsix) {
    & $codeCmd --install-extension $vsix.FullName --force
} else {
    Write-Host "  (VS Code no detectado; puedes instalar el .vsix manualmente más tarde)" -ForegroundColor DarkGray
}

Write-Host ""
Write-Host "Umbrix v$version instalado correctamente!" -ForegroundColor Green
umbrix --version
