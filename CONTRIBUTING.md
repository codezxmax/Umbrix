# Participar en Umbrix

Toda ayuda sirve: reportar un error, mejorar la documentación, proponer una idea o escribir código. No hace falta saber Rust: gran parte de Umbrix (`std/`, ejemplos y pruebas) está escrita en Umbrix.

## Reportar un error

Abre un [issue](https://github.com/codezxmax/Umbrix/issues/new/choose) con el programa más corto que lo reproduce. Si es un problema de seguridad, usa el [reporte privado](https://github.com/codezxmax/Umbrix/security/advisories/new).

## Preparar el proyecto

Necesitas [Rust](https://rustup.rs/) y, para la comparación con la versión web, Node.js.

```bash
git clone https://github.com/codezxmax/Umbrix.git
cd Umbrix
cargo build --release
./target/release/umbrix test
```

## Cómo está organizado

| Carpeta | Qué contiene |
|---|---|
| `std/` | La librería estándar, en Umbrix. Va incluida dentro del programa al compilarlo. |
| `examples/` | Programas de ejemplo. `inventario/` es una aplicación completa. |
| `tests/suite.urx` | Pruebas de la librería estándar. |
| `tests/programas/` | Programas que deben dar el mismo resultado en todos los motores. |
| `crates/umbrix-lexer`, `-parser`, `-ast` | Leen el código. |
| `crates/umbrix-typecheck` | Revisa los tipos y sugiere correcciones. |
| `crates/umbrix-eval` | El intérprete y las funciones nativas. |
| `crates/umbrix-web` | El compilador a página web, también usado por el editor en línea. |
| `crates/umbrix-cli` | El comando `umbrix`. Sus pruebas de extremo a extremo están en `tests/`, y la ayuda para editores en `src/lsp/`. |
| `compiler/` | Un compilador de Umbrix a JavaScript escrito en Umbrix, que se compila a sí mismo. |
| `site/` | El sitio web. |
| `editors/vscode-umbrix/` | La extensión de VS Code. |

## Agregar una función nativa

1. Declárala en `crates/umbrix-ast/src/natives.rs`, con su firma. De ahí la toman el intérprete, el verificador de tipos y el autocompletado.
2. Escríbela en `crates/umbrix-eval` y, si tiene sentido fuera del intérprete, en `crates/umbrix-web/src/` (`runtime.js` para todos, `browser.js` para la web y `node.js` para Node).
3. Úsala en `tests/programas/lenguaje.urx`: la prueba compara el resultado del intérprete y el de la web.
4. Actualiza el autocompletado: `UMBRIX_ACTUALIZAR=1 cargo test -p umbrix-cli vscode`.

## Cambiar la sintaxis

El lenguaje se lee en dos lugares: `crates/umbrix-lexer` y `-parser`, y `compiler/lexico.urx` y `sintaxis.urx`. Cambia los dos: las pruebas comparan ambos compiladores y comprueban que el de Umbrix siga compilándose a sí mismo. Actualiza también la gramática de `docs/UMBRIX_SPEC.md`.

## Antes de enviar un cambio

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
./target/release/umbrix test
```

- Agrega una prueba que falle sin tu cambio.
- Escribe los mensajes para las personas en español, y di qué hacer para corregir el problema.
- Si cambia el comportamiento de programas existentes, anótalo en `CHANGELOG.md`.

Al enviar un cambio aceptas que se publique con la [licencia MIT](LICENSE) del proyecto.

## Publicar una versión

1. Cambia el número en `Cargo.toml` y la fecha en `CHANGELOG.md`, y fusiona en `main`.
2. Si cambió la extensión, sube su versión y genera el paquete: `cd editors/vscode-umbrix && npx @vscode/vsce package --no-dependencies -o ../umbrix-lang-X.Y.Z.vsix`.
3. Publica un release en GitHub con la etiqueta `vX.Y.Z`. Los instaladores se compilan, se prueban y se adjuntan solos.
