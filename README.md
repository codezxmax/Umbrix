<p align="center">
  <img src="assets/umbrix-icon.svg" alt="Umbrix Logo" width="128" height="128" />
</p>

<h1 align="center">Umbrix (<code>.urx</code>)</h1>

<p align="center">
  <strong>Lenguaje de programación moderno, bilingüe (Español ↔ Inglés corto), seguro como Rust y listo para Web, Escritorio, Datos, IA e Instaladores.</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Lenguaje-Umbrix%20(.urx)-0ea5e9?style=flat-square" alt="Umbrix" />
  <img src="https://img.shields.io/badge/Versi%C3%B3n-v1.3.0-2563eb?style=flat-square" alt="v1.3.0" />
  <img src="https://img.shields.io/badge/Licencia-MIT-22c55e?style=flat-square" alt="MIT License" />
  <img src="https://img.shields.io/badge/Stdlib-48%20m%C3%B3dulos%20.urx-6366f1?style=flat-square" alt="48 módulos" />
  <img src="https://img.shields.io/badge/Tests-148%2F148%20.urx-10b981?style=flat-square" alt="148/148 tests" />
  <a href="https://github.com/codezxmax/Umbrix/actions/workflows/ci.yml">
    <img src="https://github.com/codezxmax/Umbrix/actions/workflows/ci.yml/badge.svg" alt="CI Status" />
  </a>
</p>

---

## ¿Por qué Umbrix?

| Característica | Qué obtienes |
|---|---|
| **Bilingüe nativo** | Escribe en español natural (`fijo`, `accion`, `si`, `bucle`, `dar`, `decir`) o en forma corta (`def`, `act`, `when`, `loop`, `give`, `say`). |
| **Motor Rust con 0 deps externas** | Lexer, parser, typechecker, intérprete AST, VM de bytecode, compilador nativo, generador web `--web` y FFI C-ABI en un solo workspace. |
| **Seguridad estilo Rust** | Sin `null` implícito, inmutabilidad por defecto, rescate explícito (`or` / `si_falla` / `??`), `Result<T, E>`, `check --strict` y `lint`. |
| **Listo para usuarios finales** | Web (`build --web`) y apps/instaladores de escritorio (`bundle`) funcionan en cualquier PC **sin necesidad de tener Umbrix instalado**. |
| **Todo incluido (48 módulos)** | Web, SSR, sesiones, UI moderna, escritorio nativo estilo Tauri, BD documental, SQL, CSV/Excel/PDF, IA/ML, RAG, criptografía SHA-256, regex, instaladores y self-hosting. |
| **Extensión oficial de VS Code** | Colores bilingües, botón ▶ Ejecutar, diagnósticos al guardar y autocompletado (`umbrix-lang-1.1.0.vsix`). |

---

**[Pruébalo en tu navegador, sin instalar nada](https://codezxmax.github.io/Umbrix/)**

## Instalación en 1 clic

### Windows (Recomendado)

Descarga y ejecuta **[`Umbrix-Setup-v1.3.0.exe`](https://github.com/codezxmax/Umbrix/releases/tag/v1.3.0)**. Instala automáticamente:

- `umbrix.exe` (con icono oficial azul moderno) y configuración del `PATH`.
- Los 48 módulos `std/*.urx` en `%USERPROFILE%\.umbrix\std\`.
- La extensión oficial de VS Code (`umbrix-lang-1.1.0.vsix`) si tienes `code` instalado.

### Linux y macOS

```bash
curl -fsSL https://raw.githubusercontent.com/codezxmax/Umbrix/main/install.sh | sh
```

### Desde código fuente (Windows / Linux / macOS)

```powershell
git clone https://github.com/codezxmax/Umbrix.git
cd Umbrix
cargo build --release
```

En Windows, ejecuta `.\install.ps1` para instalar globalmente el binario, la librería estándar y la extensión de VS Code.

### Actualizar Umbrix

```powershell
umbrix update --check   # Consulta si hay una nueva versión
umbrix update           # Descarga la última versión, verifica su SHA-256 y la instala
```

---

## Documentación y Manuales

- **[Manual Completo de Umbrix (`docs/MANUAL_COMPLETO.md`)](docs/MANUAL_COMPLETO.md)** — Guía paso a paso con 14 secciones, tabla bilingüe, recetas reales de Web, Escritorio, BD, IA/ML, Setup `.exe`, CLI completo y errores frecuentes.
- **[Aprender Umbrix rápido (`docs/APRENDER_UMBRIX.md`)](docs/APRENDER_UMBRIX.md)** — Introducción ágil con ejemplos esenciales.
- **[Especificación del Lenguaje (`docs/UMBRIX_SPEC.md`)](docs/UMBRIX_SPEC.md)** — Reglas y sintaxis de referencia.
- **[Referencia API de los 48 módulos (`docs/api.html`)](docs/api.html)** — Documentación HTML generada con `umbrix doc std -o docs/api.html`.

---

## Ejemplo Rápido

```umbrix
# Sintaxis bilingüe, pipelines, estructuras con self y manejo seguro de errores
usar "std/result"

estructura Proyecto {
    nombre: text,
    version: text,

    accion etiqueta() -> text => "{self.nombre} v{self.version}"
}

fijo app = Proyecto { nombre: "Umbrix", version: "1.3.0" }
fijo total = [1, 2, 3, 4, 5]
    |> map(\x => x * 10)
    |> filter(\x => x > 20)
    |> sum

fijo edad = int("invalido") si_falla 18
decir "{app.etiqueta()} | total={total} | edad segura={edad}"
```

### App de Escritorio nativa en 5 líneas

```umbrix
usar "std/desktop"
usar "std/web"
usar "std/ui"

accion rutas(req) => web.html(pagina_html("Mi App", ui_card("Hola", "Sin Electron, 100% .urx")))
desktop_app("Mi App Umbrix", 8090, 960, 640, rutas)
```

---

## CLI (`umbrix`)

| Comando | Descripción |
|---|---|
| `umbrix` / `umbrix repl` | Consola interactiva (REPL) |
| `umbrix <archivo.urx>` / `umbrix run <archivo.urx>` | Ejecuta con el intérprete AST completo |
| `umbrix test [carpeta]` | Ejecuta las pruebas del proyecto |
| `umbrix vm <archivo.urx>` | Ejecuta en la Máquina Virtual de Bytecode (experimental, [subconjunto del lenguaje](docs/MANUAL_COMPLETO.md#qué-admite-cada-motor)) |
| `umbrix disasm <archivo.urx>` | Muestra el bytecode desensamblado |
| `umbrix build <archivo.urx> [-o out]` | Compila a ejecutable nativo con `rustc` (experimental, [subconjunto del lenguaje](docs/MANUAL_COMPLETO.md#qué-admite-cada-motor)) |
| `umbrix build --web <archivo.urx>` | Compila a bundle web HTML+JS autónomo |
| `umbrix bundle <app.urx> [-o out.exe]` | Empaqueta app o setup en un `.exe` único independiente |
| `umbrix update [--check]` | Actualiza Umbrix desde GitHub Releases |
| `umbrix add github:usuario/repo` | Descarga un paquete, lo agrega a `umbrix.toml` y se importa con `usar "repo"` |
| `umbrix install` | Descarga los paquetes que faltan de `umbrix.toml` |
| `umbrix new <proyecto>` | Crea un proyecto nuevo con `umbrix.toml` |
| `umbrix fmt <archivo.urx>` | Formatea código `.urx` |
| `umbrix check <archivo.urx> [--strict]` | Verifica sintaxis y tipos |
| `umbrix lint <archivo.urx>` | Auditoría estricta estilo Rust |
| `umbrix doc [carpeta] [-o api.html]` | Genera documentación HTML |
| `umbrix bench <archivo.urx>` | Compara Intérprete vs VM vs Nativo `.exe` |
| `umbrix dev <archivo.urx>` | Hot-Reload automático al guardar |
| `umbrix tokens <archivo.urx>` / `umbrix ast <archivo.urx>` | Inspección léxica y sintáctica |
| `umbrix --version` | Muestra la versión instalada |

---

## Librería Estándar (`std/*.urx` — 48 módulos)

| Categoría | Módulos |
|---|---|
| **Núcleo y Seguridad** (8) | `math`, `collections`, `text`, `result`, `test`, `validate`, `log`, `selfhost` |
| **Web y Escritorio** (16) | `html`, `ui`, `components`, `forms`, `web`, `router`, `ssr`, `session`, `cache`, `upload`, `desktop`, `site`, `template`, `charts`, `cli_ui`, `notify` |
| **Datos y Ofimática** (18) | `db`, `sql`, `docs`, `csv`, `excel`, `office`, `pdf`, `zip`, `etl`, `regex`, `datetime`, `crypto`, `auth`, `scrape`, `image`, `email`, `cron`, `installer` |
| **IA, ML e Interop** (6) | `ai`, `tensor`, `pytorch`, `embeddings`, `ocr`, `interop` |

> La mayoría de los módulos son **100% nativos (0 dependencias externas)**. Los puentes opcionales (`pdf`, `ocr`, `pytorch`, `image`, `excel`, `email`, `zip`, `interop`) se conectan automáticamente con Python, Node.js, TypeScript o PHP si están presentes.

---

## Estructura del Repositorio

```text
Umbrix/
├── assets/               # Icono oficial azul moderno (.svg, .png, .ico)
├── bridges/              # Ejemplos FFI: C, C#, Go, Node.js y Python
├── compiler/             # Compilador self-hosted en puro .urx (main.urx)
├── crates/               # Motor Rust (0 deps externas):
│   ├── umbrix-ast/       #   Árbol sintáctico abstracto
│   ├── umbrix-cli/       #   CLI, bundler, updater, fmt, scaffold
│   ├── umbrix-eval/      #   Intérprete, HTTP server, crypto/regex nativos
│   ├── umbrix-ffi/       #   Librería C-ABI (umbrix_ffi.dll + umbrix.h)
│   ├── umbrix-lexer/     #   Tokenizador bilingüe
│   ├── umbrix-parser/    #   Parser recursivo
│   ├── umbrix-typecheck/ #   Verificador de tipos y modo estricto
│   ├── umbrix-vm/        #   Máquina Virtual de bytecode + desensamblador
│   └── umbrix-web/       #   Compilador a página web y editor en línea
├── docs/                 # Manual completo, guía rápida, spec y api.html
├── editors/              # Extensión VS Code (.vsix y código fuente)
├── examples/             # Ejemplos ejecutables; inventario/ es una app completa
├── scripts/              # Script generador de Umbrix-Setup-vX.Y.Z.exe
├── std/                  # 48 módulos de librería estándar en puro .urx
├── tests/                # Suite en puro Umbrix (suite.urx) y programas de comparación entre motores
├── install.ps1           # Instalador local por PowerShell
└── LICENSE               # Licencia MIT
```

---

## Pruebas

```powershell
cargo test --workspace
umbrix test
```

Resultado actual verificado:
- **Rust Workspace:** pruebas unitarias de cada crate y pruebas de extremo a extremo (`crates/umbrix-cli/tests`) que cargan todos los módulos `std`, revisan los ejemplos y los fragmentos del manual, y comparan la salida del intérprete, la VM y la web.
- **Suite Umbrix (`.urx`):** `148/148` pruebas aprobadas, `0` fallos. Si alguna falla, el comando termina con código `1`.

---

## Interoperabilidad

- **Desde Umbrix hacia otros lenguajes:** `puente` / `bridge` y `std/interop.urx` (`py_run`, `js_run`, `ts_run`, `php_run`, `shell_run`).
- **Desde otros lenguajes hacia Umbrix:** `umbrix_ffi.dll` + `crates/umbrix-ffi/include/umbrix.h` con ejemplos listos en [`bridges/`](bridges): `c_demo.c`, `csharp_demo.cs`, `go_demo.go`, `node_demo.mjs` y `python_demo.py`.

---

## Licencia

Distribuido bajo la **[Licencia MIT](LICENSE)**. Copyright © 2026 **codezxmax**.

---

## Autor y Contribuidores

- **[@codezxmax](https://github.com/codezxmax)** — Creador y mantenedor principal de Umbrix.

Las contribuciones, reportes de errores y sugerencias son bienvenidos: lee [CONTRIBUTING.md](CONTRIBUTING.md) y abre un issue o un pull request en [github.com/codezxmax/Umbrix](https://github.com/codezxmax/Umbrix).
