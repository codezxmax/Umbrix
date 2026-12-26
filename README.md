<p align="center">
  <img src="assets/umbrix-icon.svg" alt="Umbrix Logo" width="128" height="128" />
</p>

<h1 align="center">Umbrix (<code>.urx</code>)</h1>

<p align="center">
  <strong>Lenguaje de programación moderno, bilingüe (Español ↔ Inglés corto), seguro como Rust y listo para Web, Escritorio, Datos, IA e Instaladores.</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Lenguaje-Umbrix%20(.urx)-0ea5e9?style=flat-square" alt="Umbrix" />
  <img src="https://img.shields.io/badge/Versi%C3%B3n-v1.6.0-2563eb?style=flat-square" alt="v1.6.0" />
  <img src="https://img.shields.io/badge/Licencia-MIT-22c55e?style=flat-square" alt="MIT License" />
  <img src="https://img.shields.io/badge/Stdlib-89%20m%C3%B3dulos%20.urx-6366f1?style=flat-square" alt="89 módulos" />
  <img src="https://img.shields.io/badge/Pruebas-1842%20en%20.urx-10b981?style=flat-square" alt="1842 pruebas" />
  <a href="https://github.com/codezxmax/Umbrix/actions/workflows/ci.yml">
    <img src="https://github.com/codezxmax/Umbrix/actions/workflows/ci.yml/badge.svg" alt="CI Status" />
  </a>
</p>

---

## ¿Por qué Umbrix?

| Característica | Qué obtienes |
|---|---|
| **Bilingüe nativo** | Escribe en español natural (`fijo`, `accion`, `si`, `bucle`, `dar`, `decir`) o en forma corta (`def`, `act`, `when`, `loop`, `give`, `say`). |
| **Motor Rust con 0 deps externas** | Un motor propio, con una velocidad similar a la de Python, compilador a código nativo y a web, verificador de tipos y FFI C-ABI. Un solo archivo, sin instalar nada más. |
| **Seguridad estilo Rust** | `nulo` solo donde el tipo lo permite, desbordes detectados, casos de `segun` completos, contratos, tareas sin carreras de datos e inmutabilidad por defecto. |
| **Listo para usuarios finales** | Web (`build --web`) y apps/instaladores de escritorio (`bundle`) funcionan en cualquier PC **sin necesidad de tener Umbrix instalado**. |
| **Todo incluido (89 módulos)** | Web, WebSockets, sesiones, formularios, tablas sin escribir SQL, decimales exactos, juegos 2D, escritorio nativo, tareas programadas, Excel, PDF, imágenes, QR, APIs, IA/ML, criptografía e instaladores. |
| **Compatible con otros lenguajes** | Usa bibliotecas de Python, Node y C como si fueran módulos, y `umbrix convertir` pasa a Umbrix programas de Python, JavaScript y TypeScript, y a Python los de Umbrix. |
| **Seguro por defecto** | Los datos no se mezclan con el código (`html"..."`, `sql"..."`), `umbrix auditar` encuentra riesgos y `run --aislado` ejecuta sin dejar tocar nada. |
| **Entrena modelos** | Regresiones, árboles y redes neuronales en tu equipo, sin instalar nada. |
| **Escrito en sí mismo** | El [compilador de Umbrix](compiler) está hecho en Umbrix y se compila a sí mismo, como los de los lenguajes maduros. |
| **Extensión oficial de VS Code** | Errores mientras escribes con arreglos de un clic, autocompletado, ir a la definición, renombrar en todo el proyecto, formato y botón ▶ (`umbrix-lang-1.6.0.vsix`). Funciona con `umbrix lsp`, que sirve para cualquier editor. |
| **Herramientas completas** | Depurador paso a paso, perfil de rendimiento, pruebas con cobertura, formateador, documentación con buscador y paquetes con versiones fijas. |

---

**[Pruébalo en tu navegador, sin instalar nada](https://codezxmax.github.io/Umbrix/)**

## Instalación en 1 clic

### Windows (Recomendado)

Descarga y ejecuta **[`Umbrix-Setup-v1.6.0.exe`](https://github.com/codezxmax/Umbrix/releases/tag/v1.6.0)**. Instala automáticamente:

- `umbrix.exe` (con icono oficial azul moderno) y configuración del `PATH`.
- Los 89 módulos `std/*.urx` en `%USERPROFILE%\.umbrix\std\`.
- La extensión oficial de VS Code (`umbrix-lang-1.6.0.vsix`) si tienes `code` instalado.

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
- **[Especificación del Lenguaje (`docs/UMBRIX_SPEC.md`)](docs/UMBRIX_SPEC.md)** — Referencia completa: tipos, reglas y gramática.
- **[Referencia API de los 89 módulos (`docs/api.html`)](docs/api.html)** — Documentación HTML generada con `umbrix doc std -o docs/api.html`.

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

fijo app = Proyecto { nombre: "Umbrix", version: "1.6.0" }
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

accion rutas(req) => pagina_html("Mi App", ui_card("Hola", "Sin Electron, 100% .urx"))
desktop_app("Mi App Umbrix", 8090, 960, 640, rutas)
```

---

## CLI (`umbrix`)

| Comando | Descripción |
|---|---|
| `umbrix` / `umbrix repl` | Consola interactiva (REPL) |
| `umbrix <archivo.urx>` / `umbrix run <archivo.urx>` | Ejecuta el programa |
| `umbrix test [carpeta] [--cobertura] [--vigilar] [--filtro texto]` | Ejecuta las pruebas del proyecto |
| `umbrix depurar <archivo.urx>` | Ejecuta paso a paso, mostrando las variables |
| `umbrix perfil <archivo.urx>` | Muestra cuánto tarda cada acción |
| `umbrix build <archivo.urx> [-o out]` | Crea un programa independiente, en código nativo si se puede |
| `umbrix build --web <archivo.urx>` | Compila a bundle web HTML+JS autónomo |
| `umbrix build --node <archivo.urx> [-o app.js]` | Compila a un programa para Node.js |
| `umbrix bundle <app.urx> [-o out.exe]` | Empaqueta app o setup en un `.exe` único independiente |
| `umbrix update [--check]` | Actualiza Umbrix desde GitHub Releases |
| `umbrix add github:usuario/repo[@v1.0]` | Descarga un paquete, lo agrega a `umbrix.toml` y se importa con `usar "repo"` |
| `umbrix add python:numpy` / `umbrix add node:lodash` | Agrega al proyecto una biblioteca de otro lenguaje |
| `umbrix convertir <archivo o carpeta> [-o salida]` | Pasa a Umbrix programas de Python, JavaScript o TypeScript, y a Python los de Umbrix |
| `umbrix api <openapi.json> [-o cliente.urx]` | Escribe el cliente de una API desde su documento OpenAPI |
| `umbrix convertir-datos <de> <a>` | Pasa datos entre CSV, Excel, JSON, YAML, XML, SQLite y otros |
| `umbrix run --aislado <archivo.urx>` | Ejecuta sin dejar tocar archivos, red ni programas |
| `umbrix auditar [carpeta]` | Busca fallas de seguridad y dice cómo arreglarlas |
| `umbrix explicar <programa, código o pregunta>` | Cuenta qué hace un programa, explica un error o busca una función |
| `umbrix mcp` / `umbrix guia-ia` | Para programar con un asistente de IA |
| `umbrix install` | Descarga los paquetes del proyecto, en la versión exacta de `umbrix.lock` |
| `umbrix actualizar [paquete]` | Trae la última versión de los paquetes |
| `umbrix new <proyecto> [--plantilla web]` | Crea un proyecto: `consola`, `web`, `api` o `juego` |
| `umbrix fmt [rutas] [--revisar]` | Formatea el código |
| `umbrix check <archivo.urx> [--strict]` | Verifica sintaxis y tipos |
| `umbrix lint <archivo.urx>` | Auditoría estricta estilo Rust |
| `umbrix doc [carpeta] [-o api.html]` | Genera documentación HTML |
| `umbrix bench <archivo.urx>` | Mide cuánto tarda, también compilado |
| `umbrix dev <archivo.urx>` | Hot-Reload automático al guardar |
| `umbrix lsp` | Ayuda para editores: errores, autocompletado, renombrar... |
| `umbrix tokens <archivo.urx>` / `umbrix ast <archivo.urx>` | Inspección léxica y sintáctica |
| `umbrix --version` | Muestra la versión instalada |

---

## Librería Estándar (`std/*.urx` — 89 módulos)

| Categoría | Módulos |
|---|---|
| **Núcleo** (16) | `math`, `collections`, `text`, `result`, `conjunto`, `cola`, `regex`, `datetime`, `validate`, `config`, `argumentos`, `cli_ui`, `log`, `test`, `bytes`, `comando` |
| **Números y cuentas** (9) | `decimal`, `grande`, `fraccion`, `estadistica`, `finanzas`, `matrices`, `geometria`, `grafos`, `unidades` |
| **Web y APIs** (21) | `web`, `router`, `ws`, `formulario`, `session`, `auth`, `limite`, `cache`, `upload`, `template`, `html`, `html_lectura`, `ui`, `components`, `forms`, `ssr`, `site`, `api`, `openapi`, `github`, `mensajes` |
| **Escritorio, dibujos y juegos** (6) | `desktop`, `lienzo`, `fisica`, `charts`, `notify`, `installer` |
| **Datos y documentos** (26) | `tabla`, `sql`, `db`, `docs`, `datos`, `csv`, `excel`, `office`, `pdf`, `pdf_lectura`, `zip`, `yaml`, `xml`, `markdown`, `imagen`, `image`, `qr`, `audio`, `ics`, `vcard`, `validar`, `etl`, `scrape`, `email`, `cron`, `crypto` |
| **IA y Machine Learning** (10) | `ai`, `agente`, `embeddings`, `aprender`, `red`, `tensor`, `tokens`, `conversaciones`, `pytorch`, `ocr` |
| **Otros lenguajes** (1) | `interop` |

> La mayoría de los módulos son **100% nativos (0 dependencias externas)**. Solo `ocr`, `pytorch`, `image` y `email` necesitan Python, e `interop`, el lenguaje que le pidas.

---

## Estructura del Repositorio

```text
Umbrix/
├── assets/               # Icono oficial azul moderno (.svg, .png, .ico)
├── bridges/              # Ejemplos FFI: C, C#, Go, Node.js y Python
├── convertidor/          # Pasa programas de Python, JavaScript y TypeScript a Umbrix, y de Umbrix a Python; escrito en Umbrix
├── compiler/             # El compilador de Umbrix, escrito en Umbrix; se compila a sí mismo
├── crates/               # Motor Rust (0 deps externas):
│   ├── umbrix-ast/       #   Árbol sintáctico abstracto
│   ├── umbrix-cli/       #   CLI, bundler, updater, fmt, scaffold
│   ├── umbrix-eval/      #   Intérprete, HTTP server, crypto/regex nativos
│   ├── umbrix-ffi/       #   Librería C-ABI (umbrix_ffi.dll + umbrix.h)
│   ├── umbrix-lexer/     #   Tokenizador bilingüe
│   ├── umbrix-parser/    #   Parser recursivo
│   ├── umbrix-typecheck/ #   Verificador de tipos y modo estricto
│   └── umbrix-web/       #   Compilador a página web y editor en línea
├── docs/                 # Manual completo, guía rápida, spec y api.html
├── editors/              # Extensión VS Code (.vsix y código fuente)
├── examples/             # Ejemplos ejecutables; inventario/ es una app completa
├── scripts/              # Script generador de Umbrix-Setup-vX.Y.Z.exe
├── std/                  # 89 módulos de librería estándar en puro .urx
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
- **Rust Workspace:** pruebas unitarias de cada crate y pruebas de extremo a extremo (`crates/umbrix-cli/tests`) que cargan todos los módulos `std`, revisan los ejemplos y los fragmentos del manual, y comparan la salida del intérprete con la de la web.
- **Suite Umbrix (`.urx`):** `1842` comprobaciones en 33 archivos, `0` fallos. Si alguna falla, el comando termina con código `1`.

---

## Interoperabilidad

- **Bibliotecas de otros lenguajes:** `usar python "numpy" como np`, `usar node "lodash"` y `externo "libm" { ... }` para las de C.
- **Convertir lo que ya tienes:** `umbrix convertir mi_proyecto -o nuevo` pasa a Umbrix programas de Python, JavaScript y TypeScript. Y de vuelta: `umbrix convertir ventas.urx` escribe un programa de Python que no necesita Umbrix.
- **Desde Umbrix hacia otros lenguajes:** `puente` / `bridge` y `std/interop.urx` (`py_run`, `js_run`, `ts_run`, `php_run`, `shell_run`).
- **Desde otros lenguajes hacia Umbrix:** `umbrix_ffi.dll` + `crates/umbrix-ffi/include/umbrix.h` con ejemplos listos en [`bridges/`](bridges): `c_demo.c`, `csharp_demo.cs`, `go_demo.go`, `node_demo.mjs` y `python_demo.py`.

---

## Licencia

Distribuido bajo la **[Licencia MIT](LICENSE)**. Copyright © 2026 **codezxmax**.

---

## Autor y Contribuidores

- **[@codezxmax](https://github.com/codezxmax)** — Creador y mantenedor principal de Umbrix.

Las contribuciones, reportes de errores y sugerencias son bienvenidos: lee [CONTRIBUTING.md](CONTRIBUTING.md) y abre un issue o un pull request en [github.com/codezxmax/Umbrix](https://github.com/codezxmax/Umbrix).
