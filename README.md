<p align="center">
  <img src="assets/umbrix-icon.svg" alt="Umbrix Logo" width="128" height="128" />
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Language-Umbrix%20(.urx)-2563EB?style=for-the-badge" alt="Umbrix (.urx)" />
  <img src="https://img.shields.io/badge/Version-v1.1.0-22D3EE?style=for-the-badge" alt="Version v1.1.0" />
  <img src="https://img.shields.io/badge/Stdlib-48%20m%C3%B3dulos%20.urx-1D4ED8?style=for-the-badge" alt="48 módulos .urx" />
  <img src="https://img.shields.io/badge/Tests-122%2F122%20.urx-10B981?style=for-the-badge" alt="122/122 Tests" />
</p>

# Umbrix (`.urx`) — v1.1.0

**Umbrix** es un lenguaje de programación moderno, **bilingüe (Español + Corto)**, seguro, compilado y con **compatibilidad universal**, con motor nativo construido desde cero en **Rust** (cero dependencias externas) y una librería estándar de **48 módulos escritos en puro `.urx`**.

Diseñado para crear **aplicaciones de escritorio nativas (estilo Tauri/VB6)**, **sitios y dashboards web modernos**, **gestores documentales con SQLite + RAG**, **Machine Learning / IA / PyTorch** y **automatización**, manteniendo interoperabilidad real con **Python, C/C++, C#, Go y JavaScript/TypeScript**.

---

## Características Principales

- **Bilingüe y ultra-legible:** escribe en español natural (`fijo`, `dato`, `accion`, `dar`, `decir`, `si`, `sino`, `bucle`, `estructura`, `usar`, `paralelo`, `si_falla`) o en forma corta (`def`, `var`, `act`, `give`, `say`, `when`, `else`, `loop`, `shape`, `use`, `spawn`, `or`).
- **Expresivo y moderno:** pipelines nativos (`|>`), comodín `_`, lambdas `\x => ...`, interpolación `"{...}"`, operador `??`, desestructuración (`fijo { a, b } = mapa`, `fijo [x, y] = lista`) y métodos con `self` en `estructura`/`shape`.
- **Seguridad estilo Rust:** inmutabilidad por defecto, cero `null`, `std/result.urx` (`ok`/`err`) y auditoría estricta (`umbrix lint` / `umbrix check --strict`).
- **3 Motores de Ejecución:**
  - `umbrix run <archivo.urx>` — Intérprete completo (stdlib, módulos, hilos, web/escritorio).
  - `umbrix vm <archivo.urx>` — Máquina Virtual de Bytecode (5× más rápida) + `umbrix disasm`.
  - `umbrix build <archivo.urx>` — Compilador a ejecutable nativo `.exe` optimizado (`O3`).
- **Tooling completo:** `umbrix dev` (Hot-Reload), `umbrix new`, `umbrix fmt`, `umbrix doc`, `umbrix bench`, `umbrix repl` y **Extensión oficial de VS Code** (colores bilingües, botón ▶ Ejecutar, errores en vivo y autocompletado).

---

## Ejemplo Rápido (`.urx`)

```umbrix
usar "std/tensor"

estructura Contador {
    valor: int
    accion sumar(self, n: int) -> int {
        self.valor = self.valor + n
        dar self.valor
    }
}

fijo { nombre, version } = { nombre: "Umbrix", version: "0.4" }
dato c = Contador { valor: 10 }
decir "Hola desde {nombre} v{version}! Total = {c.sumar(32)}"

# Pipeline nativo + lambdas
[1, 2, 3, 4, 5] |> map(\x => x * 10) |> filter(\x => x > 20) |> sum |> decir
```

---

## Comandos del CLI (`umbrix`)

| Comando | Descripción |
| :--- | :--- |
| `umbrix run <archivo.urx>` | Ejecuta un archivo Umbrix |
| `umbrix dev <archivo.urx>` | Hot-Reload automático al guardar en VS Code |
| `umbrix vm <archivo.urx>` | Ejecuta en la Máquina Virtual de Bytecode |
| `umbrix disasm <archivo.urx>` | Muestra el bytecode desensamblado |
| `umbrix build <archivo.urx>` | Compila a ejecutable nativo `.exe` (`O3`) |
| `umbrix build --web <archivo.urx>` | Compila a bundle web HTML+JS autónomo |
| `umbrix bundle <app.urx> [-o out.exe] [--asset ruta]` | Empaqueta cualquier app o instalador `.urx` en un solo `.exe` independiente |
| `umbrix update [--check]` | Actualiza Umbrix automáticamente desde GitHub Releases |
| `umbrix add <paquete>` | Agrega una dependencia a `umbrix.toml` |
| `umbrix bench <archivo.urx>` | Benchmark: Intérprete vs VM vs Nativo `.exe` |
| `umbrix check <archivo.urx> [--strict]` | Verifica sintaxis y tipos |
| `umbrix lint <archivo.urx>` | Auditoría estricta estilo Rust |
| `umbrix new <proyecto>` | Crea un proyecto con `umbrix.toml` |
| `umbrix fmt <archivo.urx>` | Formatea código `.urx` |
| `umbrix doc [std]` | Genera documentación web HTML (`docs/api.html`) |
| `umbrix repl` | Consola interactiva |

---

## Librería Estándar (`std/*.urx`)

| Categoría | Módulos en `std/` |
| :--- | :--- |
| **Núcleo y Seguridad** | `math`, `collections`, `text`, `result`, `test`, `validate`, `log`, `selfhost` |
| **Web y Escritorio** | `html`, `ui`, `components`, `forms`, `web`, `router`, `ssr`, `session`, `cache`, `upload`, `desktop`, `site`, `template`, `charts`, `cli_ui`, `notify` |
| **Datos y Ofimática** | `db`, `sql`, `docs`, `csv`, `excel`, `office`, `pdf`, `zip`, `etl`, `regex`, `datetime`, `crypto`, `auth`, `scrape`, `image`, `email`, `cron`, `installer` |
| **IA, ML e Interop** | `ai`, `tensor`, `pytorch`, `embeddings` (RAG), `ocr`, `interop` |

---

## Instalación y Pruebas

En Windows puedes descargar **`Umbrix-Setup-v1.1.0.exe`** desde [GitHub Releases](https://github.com/codezxmax/Umbrix/releases/latest) (no requiere Rust), o instalarlo desde código fuente:

```powershell
# Compilar e instalar globalmente
cargo install --path crates/umbrix-cli --force

# Actualizar a la última versión publicada en GitHub
umbrix update

# Empaquetar tu propia app o Setup Installer en un solo .exe
umbrix bundle examples/mi_setup.urx -o target/MiApp-Setup.exe

# Ejecutar pruebas del motor Rust
cargo test --workspace

# Ejecutar las 122 pruebas escritas 100% en .urx
umbrix run tests/suite.urx

# Probar apps de escritorio reales en .urx
umbrix run examples/umbrix_studio.urx
umbrix run examples/umbrix_docs_ai.urx
```

Consulta la guía visual para principiantes en [docs/APRENDER_UMBRIX.md](docs/APRENDER_UMBRIX.md) y la documentación generada en `docs/api.html`.

---

## Autor y Contribuidores

- **[@codezxmax](https://github.com/codezxmax)** — Creador y contribuidor principal de **Umbrix (`.urx`)**.
