# Manual Completo de Umbrix (`.urx`) — v1.2.0

Guía oficial y definitiva para aprender, dominar y construir aplicaciones reales con **Umbrix**, un lenguaje de programación moderno, bilingüe (**Español ↔ Inglés corto**), seguro y con motor nativo en Rust (0 dependencias externas).

---

## Tabla de Contenidos

1. [Introducción y Filosofía de Umbrix](#1-introducción-y-filosofía-de-umbrix)
2. [Instalación y Actualización](#2-instalación-y-actualización)
3. [Tu Primer Programa y Orden Estructural](#3-tu-primer-programa-y-orden-estructural)
4. [Sintaxis Bilingüe (Español ↔ Corto)](#4-sintaxis-bilingüe-español--corto)
5. [Tipos de Datos, Variables e Interpolación](#5-tipos-de-datos-variables-e-interpolación)
6. [Acciones, Lambdas y Pipelines](#6-acciones-lambdas-y-pipelines)
7. [Control de Flujo y Bucles](#7-control-de-flujo-y-bucles)
8. [Estructuras (`estructura`), Métodos con `self` y Desestructuración](#8-estructuras-estructura-métodos-con-self-y-desestructuración)
9. [Manejo Seguro de Errores y Rigor Estilo Rust](#9-manejo-seguro-de-errores-y-rigor-estilo-rust)
10. [Concurrencia, Módulos y Librería Estándar (48 módulos)](#10-concurrencia-módulos-y-librería-estándar-48-módulos)
    - [10.1 Web y APIs](#101-web-y-apis)
    - [10.2 Aplicaciones de Escritorio](#102-aplicaciones-de-escritorio)
    - [10.3 Bases de Datos y Documentos](#103-bases-de-datos-y-documentos)
    - [10.4 IA y Machine Learning](#104-ia-y-machine-learning)
    - [10.5 Crear tu propio Instalador Setup `.exe`](#105-crear-tu-propio-instalador-setup-exe)
11. [Interoperabilidad Multi-Lenguaje](#11-interoperabilidad-multi-lenguaje)
12. [Guía Completa del CLI (`umbrix`)](#12-guía-completa-del-cli-umbrix)
13. [Uso en VS Code](#13-uso-en-vs-code)
14. [Errores Comunes y Soluciones Rápidas](#14-errores-comunes-y-soluciones-rápidas)

---

## 1. Introducción y Filosofía de Umbrix

**Umbrix** (`.urx`) nace con cuatro principios claros:

1. **Legibilidad total, incluso sin saber inglés:** Todas las palabras clave del lenguaje existen en **español natural** (`fijo`, `accion`, `si`, `bucle`, `dar`, `decir`) y en su **equivalente corto en inglés** (`def`, `act`, `when`, `loop`, `give`, `say`). Puedes programar en el estilo que prefieras; ambos compilan al mismo AST y bytecode.
2. **Seguridad y exigencia estilo Rust:** Sin `null` implícito, inmutabilidad por defecto con `fijo`/`def`, rescate explícito de errores (`??`, `or`, `si_falla`), tipo `Result<T, E>` en `std/result.urx`, y auditoría estricta con `umbrix check --strict` y `umbrix lint`.
3. **Un solo lenguaje para todo:** Web (APIs, SSR, HTML/CSS), aplicaciones de escritorio nativas estilo Tauri, bases de datos, ofimática (CSV, Excel, PDF, Markdown), IA/ML (tensores, embeddings, RAG, puente PyTorch/Ollama/OpenAI) e instaladores `.exe`.
4. **Cero fricción para el usuario final:** Cuando compilas una web (`umbrix build --web`) o empaquetas una app de escritorio/setup (`umbrix bundle`), las personas que la usen **no necesitan tener Umbrix instalado**.

### Arquitectura de ejecución

Umbrix incluye **4 modos de ejecución** dentro del mismo binario:

| Motor | Comando | Uso ideal |
|---|---|---|
| Intérprete AST | `umbrix run app.urx` | Desarrollo rápido, scripts, web servers, FFI |
| Máquina Virtual Bytecode | `umbrix vm app.urx` | Ejecución acelerada por bytecode (inspeccionable con `disasm`) |
| Compilador Nativo / Web | `umbrix build app.urx` / `--web` | Binario nativo optimizado o bundle HTML+JS autónomo |
| Empaquetador Standalone | `umbrix bundle app.urx -o MiApp.exe` | Ejecutable único `.exe` con `.urx` + `std/*.urx` + assets embebidos |

---

## 2. Instalación y Actualización

### Opción A: Instalador gráfico `.exe` en Windows (Recomendada)

1. Descarga **`Umbrix-Setup-v1.2.0.exe`** desde [GitHub Releases](https://github.com/codezxmax/Umbrix/releases/tag/v1.2.0).
2. Ejecútalo. El instalador copia automáticamente:
   - El binario `umbrix.exe` (con icono oficial azul moderno).
   - Los 48 módulos de la librería estándar en `%USERPROFILE%\.umbrix\std\`.
   - Añade Umbrix al `PATH` del usuario.
   - Instala la extensión oficial de VS Code si detecta `code`.
3. Abre una nueva terminal y verifica:

```powershell
umbrix --version
# Umbrix 1.2.0
```

### Opción B: Compilar desde código fuente (Windows / Linux / macOS)

Requiere [Rust y Cargo](https://rustup.rs/):

```powershell
git clone https://github.com/codezxmax/Umbrix.git
cd Umbrix
cargo build --release
```

En Windows puedes ejecutar `.\install.ps1` para instalar globalmente el binario compilado, la librería estándar y la extensión de VS Code.

### Actualización automática

Para comprobar e instalar nuevas versiones publicadas en GitHub Releases:

```powershell
umbrix update --check   # Solo consulta si hay una nueva versión
umbrix update           # Descarga la última versión, verifica su SHA-256 y la instala (Windows)
```

En Linux y macOS, `umbrix update` indica los comandos para actualizar desde el código fuente. Umbrix también avisa una vez al día, solo en terminales interactivas, si hay una versión nueva; desactívalo definiendo `UMBRIX_NO_UPDATE_CHECK=1`.

---

## 3. Tu Primer Programa y Orden Estructural

Crea un archivo llamado `hola.urx`:

```umbrix
# 1. USAR — Importa los módulos que necesitas
usar "std/text"

# 2. DATOS — Define constantes y datos inmutables
fijo lenguaje = "Umbrix"
fijo version = "1.2.0"

# 3. ACCIONES — Declara la lógica reutilizable
accion saludar(nombre: text) -> text => "Hola, {nombre}. Bienvenido a {lenguaje} v{version}"

# 4. EJECUTAR — Punto de entrada visible del programa
fijo mensaje = saludar("programador")
decir mensaje
```

Ejecútalo desde la terminal:

```powershell
umbrix run hola.urx
# o simplemente:
umbrix hola.urx
```

### La regla de las 4 secciones

Para que cualquier persona pueda leer tu código `.urx` en segundos —incluso si nunca ha programado en ese archivo— sigue siempre este orden estructural:

1. **`usar` (Importaciones):** qué librerías usa este archivo.
2. **`fijo` / `estructura` (Datos y modelos):** qué información existe y su forma.
3. **`accion` (Acciones):** qué operaciones se pueden realizar.
4. **Flujo principal (Ejecutar):** qué ocurre cuando se inicia el programa.

### Comentarios

```umbrix
# Comentario de una sola línea

###
  Comentario de bloque
  útil para documentar el propósito del archivo
  o de una sección completa.
###
```

---

## 4. Sintaxis Bilingüe (Español ↔ Corto)

Umbrix te permite escribir 100% en español, 100% en forma corta, o combinarlas (útil cuando lees código de la librería estándar):

| Español | Corto (Inglés) | Significado |
|---|---|---|
| `usar` | `use` | Importar módulo `.urx` |
| `fijo` | `def` | Variable inmutable (constante) |
| `dato` | `var` | Variable mutable |
| `estructura` | `shape` | Definición de estructura / modelo |
| `accion` | `act` | Declaración de función / acción |
| `dar` | `give` | Retornar un valor |
| `decir` | `say` | Imprimir en consola |
| `si` | `when` | Condicional `if` |
| `sino` | `else` | Rama alternativa |
| `segun` | `match` | Coincidencia de patrones (`switch`/pattern matching) |
| `bucle` | `loop` | Bucle iterativo |
| `en` | `in` | Iteración sobre colección o rango |
| `mientras` | `while` | Condición de bucle |
| `parar` | `stop` | Romper el bucle (`break`) |
| `seguir` | `skip` | Saltar a la siguiente iteración (`continue`) |
| `si_falla` | `or` / `??` | Rescate seguro si una expresión falla |
| `paralelo` | `spawn` | Ejecutar bloque en hilo paralelo |
| `puente` | `bridge` | Ejecutar código externo (Python, Node.js, etc.) |
| `verdadero` | `true` | Booleano verdadero |
| `falso` | `false` | Booleano falso |

> **Nota sobre colisiones:** Las palabras `bucle`, `seguir` y `estructura` evitan chocar con nombres comunes de funciones y parámetros como `repetir`, `saltar` o `modelo` en la librería estándar.

---

## 5. Tipos de Datos, Variables e Interpolación

### Tipos principales

| Tipo | Ejemplo | Descripción |
|---|---|---|
| `int` | `42`, `-7` | Entero de 64 bits |
| `float` | `3.14`, `0.5` | Número decimal de 64 bits |
| `bool` | `verdadero`, `falso` (`true`, `false`) | Valor lógico |
| `text` | `"Hola Umbrix"` | Cadena UTF-8 (**siempre comillas dobles**) |
| `[T]` | `[1, 2, 3]`, `["a", "b"]` | Lista ordenada |
| `map` | `{ nombre: "Ana", edad: 28 }` | Mapa / diccionario clave-valor |
| `Result<T, E>` | `ok(10)`, `err("falló")` | Resultado seguro (vía `std/result`) |

### `fijo` (inmutable) vs `dato` (mutable)

Por defecto usa **`fijo`/`def`**. Usa **`dato`/`var`** solo cuando el valor realmente deba cambiar:

```umbrix
fijo pi = 3.14159
# pi = 3.0  <- Error: no se puede reasignar una variable fija

dato contador = 0
contador = contador + 1
decir "Contador: {contador}"
```

### Interpolación y secuencias de escape

Dentro de comillas dobles `"..."`, cualquier `{expresion}` se evalúa e inserta en el texto:

```umbrix
fijo nombre = "Umbrix"
fijo a = 10
fijo b = 20
decir "Lenguaje: {nombre}, suma: {a + b}"
```

Secuencias de escape importantes:

| Escape | Resultado |
|---|---|
| `\"` | Comilla doble literal `"` |
| `\n` | Salto de línea |
| `\t` | Tabulación |
| `\\` | Barra invertida `\` |
| `\{` y `\}` | Llaves literales `{` y `}` (esencial para CSS, JS o JSON en texto) |

```umbrix
fijo css = "body \{ color: #38bdf8; font-family: sans-serif; \}"
decir css
```

> **Importante:** Umbrix **no** usa comillas simples `'...'` para cadenas, y no debes anidar comillas dobles dentro de una interpolación `{...}`. Si necesitas una expresión compleja, guárdala antes en una variable `fijo`.

---

## 6. Acciones, Lambdas y Pipelines

### Acciones de bloque y de una línea

```umbrix
# Acción de una sola línea (expresión con =>)
accion doble(x: int) -> int => x * 2

# Acción de bloque con retorno explícito 'dar'
accion clasificar_edad(edad: int) -> text {
    si edad < 18 => dar "Menor de edad"
    si edad < 65 => dar "Adulto"
    dar "Adulto mayor"
}

decir doble(21)
decir clasificar_edad(30)
```

### Lambdas (`\param => expr`)

```umbrix
fijo sumar = \a, b => a + b
fijo numeros = [1, 2, 3, 4, 5]
fijo cuadrados = map(numeros, \n => n * n)
decir cuadrados
```

### Pipelines (`|>`) y comodín (`_`)

El operador `|>` pasa el resultado de la izquierda como primer argumento de la función de la derecha. Si necesitas insertarlo en otra posición, usa el comodín `_`:

```umbrix
accion restar(a: int, b: int) -> int => a - b

fijo resultado = [1, 2, 3, 4, 5]
    |> map(\x => x * 10)
    |> filter(\x => x > 20)
    |> sum

decir "Total del pipeline: {resultado}"
decir "100 menos 15 = {15 |> restar(100, _)}"
```

---

## 7. Control de Flujo y Bucles

### Condicionales: `si` / `sino si` / `sino`

```umbrix
fijo nota = 6.2

si nota >= 6.0 {
    decir "Excelente"
} sino si nota >= 4.0 {
    decir "Aprobado"
} sino {
    decir "Reprobado"
}

# Forma abreviada de una línea
si nota >= 4.0 => decir "Pasaste el curso"
```

### Coincidencia de patrones: `segun` / `match`

```umbrix
fijo rol = "admin"

segun rol {
    "admin" => decir "Acceso total"
    "editor" => decir "Puede editar contenido"
    _ => decir "Solo lectura"
}
```

### Bucles: `bucle` / `loop`

Umbrix soporta 4 formas limpias de iterar:

```umbrix
# 1. Repetir N veces
bucle 3 {
    decir "Paso ejecutado"
}

# 2. Recorrer una lista
fijo frutas = ["manzana", "pera", "uva"]
bucle fruta en frutas {
    decir "Fruta: {fruta}"
}

# 3. Recorrer un rango numérico
bucle i en 0..5 {
    si i == 2 => seguir   # salta el 2
    si i == 4 => parar    # detiene al llegar a 4
    decir "Índice: {i}"
}

# 4. Bucle condicional mientras
dato n = 3
bucle mientras n > 0 {
    decir "Cuenta regresiva: {n}"
    n = n - 1
}
```

---

## 8. Estructuras (`estructura`), Métodos con `self` y Desestructuración

### Estructuras y métodos con `self`

```umbrix
estructura Cuenta {
    titular: text,
    saldo: float,

    accion resumen() -> text {
        dar "Titular: {self.titular} | Saldo: {self.saldo}"
    }
}

fijo cuenta = Cuenta { titular: "Camila", saldo: 1250.5 }
decir cuenta.resumen()
```

### Desestructuración de mapas y listas

```umbrix
fijo usuario = { nombre: "Diego", pais: "Chile", activo: verdadero }
fijo { nombre, pais } = usuario
decir "{nombre} vive en {pais}"

fijo coordenadas = [10, 20, 30]
fijo [x, y] = coordenadas
decir "x = {x}, y = {y}"
```

---

## 9. Manejo Seguro de Errores y Rigor Estilo Rust

### Cero `null` y rescate en una línea (`or` / `si_falla` / `??`)

Cuando una operación puede fallar (parsear un número inválido, dividir por cero, leer un archivo inexistente), resuelve el fallo en la misma línea:

```umbrix
fijo edad = int("no_es_numero") or 18
fijo division = (100 / 0) si_falla -1
fijo clave = os.env("MI_API_KEY") ?? "sin_configurar"

decir "edad={edad}, division={division}, clave={clave}"
```

### Tipo `Result<T, E>` (`std/result.urx`)

Para flujos explícitos similares a Rust:

```umbrix
usar "std/result"

accion dividir_seguro(a: float, b: float) {
    si b == 0.0 => dar err("División por cero prohibida")
    dar ok(a / b)
}

fijo r1 = dividir_seguro(10.0, 2.0)
fijo r2 = dividir_seguro(10.0, 0.0)

decir "r1: {obtener_o(r1, 0.0)}"
decir "r2 seguro: {obtener_o(r2, -1.0)} | detalle: {r2.error}"
```

### Verificación estricta y Linter

```powershell
umbrix check app.urx            # Sintaxis y tipos básicos
umbrix check app.urx --strict   # Verificación estricta estilo Rust
umbrix lint app.urx             # Auditoría de calidad y seguridad
```

La verificación incluye los módulos que importas con `usar`: los errores se muestran con el archivo y la línea donde ocurren.

---

## 10. Concurrencia, Módulos y Librería Estándar (48 módulos)

### Concurrencia con `paralelo` / `spawn`

```umbrix
paralelo {
    time.sleep(100)
    decir "Tarea en segundo plano finalizada"
}

decir "Hilo principal sigue activo"
time.sleep(250)
```

El bloque ve todas las variables que lo rodean, pero trabaja sobre **su propia copia**: lo que cambie dentro no se refleja fuera. Para compartir resultados usa un archivo o una base de datos.

### Cómo funcionan las importaciones (`usar` / `use`)

Cuando escribes `usar "std/math"`, Umbrix busca el módulo automáticamente en:

1. La carpeta actual de trabajo.
2. Las carpetas superiores del script que estás ejecutando.
3. La instalación global `%USERPROFILE%\.umbrix\std\`.

Por eso puedes ejecutar cualquier `.urx` desde cualquier carpeta (o con el botón ▶ de VS Code) sin errores de ruta.

### Recetas prácticas de la librería estándar

#### 10.1 Web y APIs

Servidor rápido en 1 línea (`examples/servidor_web.urx`):

```umbrix
http.serve(8080, \req => "Hola desde Umbrix v1.2.0! Método: {req.method}, Ruta: {req.path}")
```

API JSON + HTML con `std/web` y `std/ui`:

```umbrix
usar "std/web"
usar "std/ui"

accion rutas(req) {
    si req.path == "/api/estado" {
        dar ok_json({ servicio: "Umbrix API", activo: verdadero })
    }
    fijo hero = ui_hero("UMBRIX WEB", "Hola Mundo", "Servido en puro .urx", ui_badge("v1.2.0"))
    dar web.html(pagina_html("Inicio", hero))
}

web.serve(8080, rutas)
```

Cada petición `req` es un mapa con `method`, `path`, `query`, `headers` (nombres en minúsculas), `cookies` y `body`. Para añadir cabeceras o cookies a la respuesta:

```umbrix
usar "std/web"
usar "std/auth"
usar "std/session"

accion entrar(req) {
    fijo datos = json.parse(req.body) ?? { usuario: "", clave: "" }
    si !auth_login("usuarios.json", datos.usuario, datos.clave).ok => dar web.status(401, "Credenciales inválidas")
    fijo s = session_crear("sesiones.json", datos.usuario, "miembro")
    dar con_cookie(web.text("Bienvenido"), "sesion", s.token)
}

accion perfil(req) {
    fijo actual = session_leer("sesiones.json", req.cookies["sesion"] ?? "")
    si !actual.ok => dar web.status(401, "Inicia sesión")
    dar web.text("Hola " + actual.sesion.usuario)
}

web.serve(8080, { "POST /entrar": entrar, "GET /perfil": perfil })
```

**Seguridad que viene activada:**

- `auth_registrar` guarda las claves con PBKDF2-SHA256 y sal aleatoria; las sesiones vencen a las 24 horas.
- Los textos de `std/ui`, `std/html`, `std/forms`, `std/csv`, `std/charts` y `std/office` se escapan solos. Los parámetros que aceptan HTML (`cuerpo`, `contenido`, `acciones`...) no: pasa por `web.escape()` los datos de usuarios que pongas ahí.
- Otras páginas web no pueden leer tu servidor ni enviarle formularios. Si tu frontend está en otro dominio, autorízalo: `web.serve(8080, rutas, { cors: "https://mi-app.com" })`. También acepta una lista, o `"*"` para cualquiera.
- El cuerpo de una petición admite hasta 10 MB. Los clientes lentos no bloquean al resto, aunque las acciones se ejecutan de una en una.

También dispones de `std/router`, `std/ssr` (`ssr_si`, `ssr_tabla`, `ssr_escapar_html`), `std/session` (`session_crear`, `csrf_nuevo`), `std/cache`, `std/upload`, `std/template` y `std/forms` (`form_texto`, `form_ventana`).

#### 10.2 Aplicaciones de Escritorio

Con `std/desktop`, levantas una ventana nativa sin barra de navegador (estilo Tauri):

```umbrix
usar "std/desktop"
usar "std/web"
usar "std/ui"

accion app_rutas(req) {
    fijo tarjeta = ui_card("Panel Nativo", "Esta ventana corre sin Electron, en puro .urx.")
    dar web.html(pagina_html("Mi App", tarjeta))
}

desktop_app("Mi App Umbrix", 8090, 1024, 680, app_rutas)
```

#### 10.3 Bases de Datos y Documentos

Base de datos documental JSON nativa (0 dependencias) con `std/db`:

```umbrix
usar "std/db"

fijo base = db_abrir("datos_demo.json")
db_insertar(base, { nombre: "Ana", area: "Ingeniería" })
db_guardar(base)

fijo encontrados = db_buscar(base, "nombre", "Ana")
decir "Coincidencias: {len(encontrados)}"
```

`db_abrir` da error si el archivo existe pero está dañado, para no sobrescribir datos recuperables. Si prefieres continuar, rescátalo: `db_abrir(ruta) ?? { ruta: ruta, registros: [] }`.

SQLite mediante `std/sql`. Cuando la consulta lleve datos, usa siempre las versiones con parámetros (`?`), que evitan la inyección SQL:

```umbrix
usar "std/sql"

sql_exec("notas.sqlite", "CREATE TABLE IF NOT EXISTS notas (texto TEXT)")
sql_exec_params("notas.sqlite", "INSERT INTO notas VALUES (?)", ["Llamar a O'Brien"])
decir sql_query_params("notas.sqlite", "SELECT * FROM notas WHERE texto LIKE ?", ["%Brien%"])
```

Indexado documental con `std/docs`, y ofimática completa:
- `std/csv`: `csv_parse`, `csv_stringify`, `csv_tabla_html`.
- `std/office`: `doc_crear`, `doc_agregar_seccion`, `doc_a_markdown`, `doc_a_html`, `hoja_crear`, `hoja_exportar_csv`.
- `std/excel`: `excel_exportar` (usa `openpyxl` si está instalado, con fallback automático a CSV).
- `std/pdf`: `pdf_info`, `pdf_extraer_texto`, `pdf_unir` (vía `pypdf`).

#### 10.4 IA y Machine Learning

Entrenamiento de un modelo lineal 100% nativo en `.urx` (`std/tensor`):

```umbrix
usar "std/tensor"

fijo xs = [1.0, 2.0, 3.0, 4.0, 5.0]
fijo ys = [3.0, 5.0, 7.0, 9.0, 11.0]

fijo red = entrenar_lineal(xs, ys, 0.05, 400)
fijo pred = predecir_lineal(red, 10.0)

decir "w={red.w}, b={red.b}, predicción(10)={pred}"
```

Módulos adicionales de IA:
- `std/embeddings`: `similitud_texto` y `rag_buscar` (100% nativos).
- `std/ai`: `ai_ollama`, `ai_chat_payload`, `ai_openai_chat`.
- `std/pytorch`: `torch_info`, `torch_matmul_demo`, `torch_entrenar_mlp`.
- `std/ocr`: `ocr_disponible`, `ocr_leer_imagen`.

#### 10.5 Crear tu propio Instalador Setup `.exe`

Con `std/installer` y `umbrix bundle` puedes crear instaladores `.exe` independientes escritos 100% en Umbrix (`examples/mi_setup.urx`):

```umbrix
usar "std/installer"
usar "std/cli_ui"

installer_banner("MiApp Umbrix", "1.0.0")

fijo destino = path.join(os.env("TEMP") ?? ".", "MiApp_Instalada")
fijo archivos = [
    { nombre: "config.json", contenido: json.stringify({ app: "MiApp", version: "1.0.0" }) },
    { nombre: "LEEME.txt", contenido: "Instalado con un Setup escrito 100% en Umbrix (.urx)!" }
]

fijo copiados = installer_copiar_carpeta(destino, archivos)
decir cli_barra("Completado", 3, 3, 20)
decir "Instalados ({len(copiados)}) archivos en: {destino}"
```

Empaquétalo en un solo `.exe` que **no requiere Umbrix en el PC destino**:

```powershell
umbrix bundle examples/mi_setup.urx -o target/MiApp-Setup.exe
```

---

## 11. Interoperabilidad Multi-Lenguaje

### Ejecución desde Umbrix (`puente` / `bridge` y `std/interop`)

```umbrix
usar "std/interop"

decir py_run("print(2 + 2)")
decir js_run("console.log('Hola desde Node.js')")
decir shell_run("echo Hola desde la terminal")

fijo entorno = compat_detectar()
decir "Entornos detectados: {entorno}"
```

También están disponibles `ts_run` y `php_run` dentro de `std/interop.urx`.

Para pasar datos a un script de Python usa `py_valor`, nunca los pegues entre comillas: `py_run("print(len(" + py_valor(lista) + "))")`.

### Qué es nativo vs qué requiere runtime externo

| Categoría | Módulos |
|---|---|
| **100% Nativos (0 deps externas)** | `web.serve`, `desktop`, `ui`, `forms`, `charts`, `ssr`, `session`, `cache`, `upload`, `db`, `docs`, `office`, `csv`, `crypto` (SHA-256, Base64, UUID v4), `datetime`, `regex`, `tensor`, `embeddings`, `installer`, `selfhost`, `math`, `collections`, `text`, `result`, `test`, `validate`, `log` |
| **Con puente externo opcional** | `sql` (Python `sqlite3`), `pdf` (`pypdf`), `ocr` (`rapidocr_onnxruntime`), `pytorch` (`torch`), `image` (`PIL`), `excel` (`openpyxl`, fallback CSV), `email` (`smtplib`), `zip`, `interop` (`py_run`, `js_run`, `ts_run`, `php_run`) |

### Llamar a Umbrix desde C, Python, C#, Go y Node.js (`umbrix_ffi.dll`)

Umbrix exporta una librería C-ABI (`umbrix_ffi.dll` + `crates/umbrix-ffi/include/umbrix.h`) para incrustar el motor `.urx` en cualquier otro ecosistema. Consulta ejemplos completos en la carpeta `bridges/`:

- `bridges/c_demo.c`
- `bridges/python_demo.py`
- `bridges/csharp_demo.cs`
- `bridges/go_demo.go`
- `bridges/node_demo.mjs`

---

## 12. Guía Completa del CLI (`umbrix`)

| Comando | Descripción |
|---|---|
| `umbrix` | Inicia la consola interactiva (REPL) |
| `umbrix <archivo.urx>` | Ejecuta directamente un archivo Umbrix |
| `umbrix run <archivo.urx>` | Ejecuta con el intérprete AST completo |
| `umbrix vm <archivo.urx>` | Ejecuta en la Máquina Virtual de Bytecode |
| `umbrix disasm <archivo.urx>` | Muestra el bytecode desensamblado |
| `umbrix build <archivo.urx> [-o out]` | Compila a ejecutable nativo (`.exe`) |
| `umbrix build --web <archivo.urx>` | Compila a bundle web HTML+JS autónomo |
| `umbrix bundle <app.urx> [-o out.exe]` | Empaqueta app o setup en un `.exe` único independiente |
| `umbrix update [--check]` | Comprueba o instala la última versión desde GitHub Releases |
| `umbrix add github:usuario/repo` | Descarga un paquete en `.umbrix_modules/` y lo agrega a `umbrix.toml` |
| `umbrix install` | Descarga los paquetes de `umbrix.toml` que falten |
| `umbrix new <proyecto>` | Crea un proyecto nuevo con `umbrix.toml` |
| `umbrix fmt <archivo.urx>` | Formatea un archivo `.urx` |
| `umbrix check <archivo.urx> [--strict]` | Verifica sintaxis y tipos (modo estricto opcional) |
| `umbrix lint <archivo.urx>` | Auditoría estricta estilo Rust |
| `umbrix doc [carpeta] [-o api.html]` | Genera documentación HTML a partir de archivos `.urx` |
| `umbrix bench <archivo.urx>` | Compara rendimiento: Intérprete vs VM vs Nativo `.exe` |
| `umbrix dev <archivo.urx>` | Ejecución con Hot-Reload automático al guardar |
| `umbrix tokens <archivo.urx>` | Muestra la lista de tokens del lexer |
| `umbrix ast <archivo.urx>` | Muestra el árbol sintáctico abstracto (AST) |
| `umbrix repl` | Inicia el REPL interactivo explícitamente |
| `umbrix --version` | Muestra la versión instalada (`Umbrix 1.2.0`) |

### ¿Cuándo usar `run`, `vm`, `build` o `bundle`?

- **`run`**: Mientras desarrollas, pruebas APIs, apps de escritorio o scripts que usan FFI/HTTP/puentes.
- **`vm`** (experimental): Cuando quieres ejecutar scripts computacionales en la máquina virtual de bytecode (más rápida que AST para bucles y cálculo).
- **`build` / `build --web`**: Para generar un binario nativo rápido (`fib_nativo.urx`) o una página HTML+JS que cualquiera abre en un navegador sin instalar Umbrix.
- **`bundle`**: Para distribuir tu app de escritorio o tu instalador Setup como un **único archivo `.exe`** con todos tus módulos `.urx`, `std/*.urx` y assets empaquetados dentro.

---

### Qué admite cada motor

| | `run` / `bundle` | `build --web` | `vm` (experimental) | `build` (experimental) |
|---|---|---|---|---|
| Lenguaje | Completo | Completo | Sin mapas, estructuras, lambdas, rescates (`??`) ni hilos | Sin métodos, rescates, desestructuración ni puentes; conviene anotar los tipos |
| Funciones nativas | Todas | Sin `fs`, `os`, `web.serve`, `time.sleep` ni puentes | `len`, `text`, `int`, `split`, `join`... | `say`, `text`, `map`, `filter`, `sum` |
| Módulos `std` | Todos | Los que no usen lo anterior | Los que no usen lo anterior | Los que no usen lo anterior |

Si un programa usa algo que su motor no admite, Umbrix lo indica al compilar. En la web además avisa de las funciones que no existen en el navegador, y puedes rescatarlas con `??`. Ante la duda, `run` durante el desarrollo y `bundle` para distribuir funcionan siempre.

### Paquetes

`umbrix add github:usuario/repo` descarga el paquete y `usar "repo"` lo importa. El archivo principal es `lib.urx`, `src/lib.urx`, `repo.urx` o el `entry` de su `umbrix.toml`; con `usar "repo/otro"` importas un archivo concreto. Al clonar un proyecto, `umbrix install` descarga sus paquetes.

### Archivos dentro de un `bundle`

`umbrix bundle` incluye por sí solo los módulos que importa tu programa. Para otros archivos usa `--asset datos.json`; dentro de la app se leen así:

```umbrix
fijo carpeta = os.env("UMBRIX_BUNDLE_DIR") ?? "."
decir fs.read(path.join(carpeta, "datos.json")) ?? "sin datos"
```

---

## 13. Uso en VS Code

La extensión oficial **`umbrix-lang-1.0.0.vsix`** está incluida en `editors/` y en [GitHub Releases](https://github.com/codezxmax/Umbrix/releases/tag/v1.2.0).

Para instalarla manualmente:

```powershell
code --install-extension editors/umbrix-lang-1.0.0.vsix
```

Qué incluye:

- **Resaltado de sintaxis bilingüe** (español e inglés corto) con paleta azul moderna.
- **Botón ▶ Ejecutar** en la barra superior de cualquier archivo `.urx`.
- **Diagnósticos en vivo al guardar** (errores de sintaxis y tipos).
- **Autocompletado** de palabras clave y módulos de la librería estándar (`std/*`).
- **Icono oficial de Umbrix** para archivos `.urx`.

---

## 14. Errores Comunes y Soluciones Rápidas

| Síntoma / Error | Causa | Solución |
|---|---|---|
| Error léxico en comillas simples `'hola'` | Umbrix solo usa comillas dobles | Cambia `'hola'` por `"hola"` |
| Error de interpolación en CSS, JSON o PowerShell | Llaves `{ }` sin escapar dentro de `"..."` | Escribe `\{` y `\}` para llaves literales |
| Error dentro de `"{ ... }"` con texto | Comillas dobles anidadas dentro de interpolación | Asigna la subexpresión a un `fijo` previo e interpólalo |
| `no se puede reasignar variable fija` | Intentaste modificar un `fijo`/`def` | Declárala con `dato`/`var` si necesita mutar |
| No encuentra `std/...` al ejecutar desde otra carpeta | Versión antigua sin stdlib global | Ejecuta `umbrix update` o instala con `Umbrix-Setup-v1.2.0.exe` |
| Un módulo puente (`pdf`, `ocr`, `pytorch`, `sql`) devuelve error | Falta el runtime/paquete externo opcional | Instala Python y el paquete correspondiente (`pypdf`, `rapidocr_onnxruntime`, `torch`) |

---

## Recursos Adicionales

- [Guía rápida de aprendizaje](APRENDER_UMBRIX.md)
- [Especificación formal del lenguaje](UMBRIX_SPEC.md)
- [Referencia HTML generada de los 48 módulos](api.html)
- [Ejemplos ejecutables (`examples/`)](../examples)
- [Licencia MIT](../LICENSE)

Creado por **[codezxmax](https://github.com/codezxmax)**.
