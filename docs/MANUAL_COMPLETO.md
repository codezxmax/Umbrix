# Manual Completo de Umbrix (`.urx`) — v1.6.0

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
10. [Concurrencia, Módulos y Librería Estándar (89 módulos)](#10-concurrencia-módulos-y-librería-estándar-89-módulos)
    - [10.1 Web y APIs](#101-web-y-apis)
    - [10.2 Aplicaciones de Escritorio](#102-aplicaciones-de-escritorio)
    - [10.3 Bases de Datos y Documentos](#103-bases-de-datos-y-documentos)
    - [10.4 IA y Machine Learning](#104-ia-y-machine-learning)
    - [10.5 Crear tu propio Instalador Setup `.exe`](#105-crear-tu-propio-instalador-setup-exe)
    - [10.6 Programas seguros](#106-programas-seguros)
11. [Interoperabilidad Multi-Lenguaje](#11-interoperabilidad-multi-lenguaje)
12. [Guía Completa del CLI (`umbrix`)](#12-guía-completa-del-cli-umbrix)
13. [Uso en VS Code](#13-uso-en-vs-code)
14. [Errores Comunes y Soluciones Rápidas](#14-errores-comunes-y-soluciones-rápidas)

---

## 1. Introducción y Filosofía de Umbrix

**Umbrix** (`.urx`) nace con cuatro principios claros:

1. **Legibilidad total, incluso sin saber inglés:** Todas las palabras clave del lenguaje existen en **español natural** (`fijo`, `accion`, `si`, `bucle`, `dar`, `decir`) y en su **equivalente corto en inglés** (`def`, `act`, `when`, `loop`, `give`, `say`). Puedes programar en el estilo que prefieras; ambos son el mismo lenguaje.
2. **Seguridad y exigencia estilo Rust:** `nulo` solo donde el tipo lo permite (`text?`), inmutabilidad por defecto con `fijo`/`def`, rescate explícito de errores (`??`, `or`, `si_falla`), tipo `Result<T, E>` en `std/result.urx`, y auditoría estricta con `umbrix check --strict` y `umbrix lint`.
3. **Un solo lenguaje para todo:** Web (APIs, SSR, HTML/CSS), aplicaciones de escritorio nativas estilo Tauri, bases de datos, ofimática (CSV, Excel, PDF, Markdown), IA/ML (tensores, embeddings, RAG, puente PyTorch/Ollama/OpenAI) e instaladores `.exe`.
4. **Cero fricción para el usuario final:** Cuando compilas una web (`umbrix build --web`) o empaquetas una app de escritorio/setup (`umbrix bundle`), las personas que la usen **no necesitan tener Umbrix instalado**.

### Formas de ejecutar un programa

| Comando | Qué hace |
|---|---|
| `umbrix run app.urx` | Lo ejecuta. Es la forma normal de trabajar, y admite todo el lenguaje. |
| `umbrix bundle app.urx -o MiApp.exe` | Lo convierte en un único programa, con sus módulos y archivos, para equipos sin Umbrix. |
| `umbrix build --web app.urx` | Lo convierte en una página web que funciona sola. |
| `umbrix build --node app.urx` | Lo convierte en un programa para Node.js. |
| `umbrix build app.urx` | Lo traduce a código nativo si puede; si no, lo empaqueta como `bundle`. |

---

## 2. Instalación y Actualización

### Opción A: Instalador gráfico `.exe` en Windows (Recomendada)

1. Descarga **`Umbrix-Setup-v1.6.0.exe`** desde [GitHub Releases](https://github.com/codezxmax/Umbrix/releases/tag/v1.6.0).
2. Ejecútalo. El instalador copia automáticamente:
   - El binario `umbrix.exe` (con icono oficial azul moderno).
   - Los 89 módulos de la librería estándar en `%USERPROFILE%\.umbrix\std\`.
   - Añade Umbrix al `PATH` del usuario.
   - Instala la extensión oficial de VS Code si detecta `code`.
3. Abre una nueva terminal y verifica:

```powershell
umbrix --version
# Umbrix 1.6.0
```

### Opción B: Linux y macOS

```bash
curl -fsSL https://raw.githubusercontent.com/codezxmax/Umbrix/main/install.sh | sh
```

Descarga el programa para tu sistema, comprueba su SHA-256 y lo deja en `~/.umbrix/bin`, sin permisos de administrador. También puedes bajar el archivo `umbrix-linux-x86_64.tar.gz`, `umbrix-macos-aarch64.tar.gz` o `umbrix-macos-x86_64.tar.gz` desde [GitHub Releases](https://github.com/codezxmax/Umbrix/releases/latest).

### Opción C: Compilar desde código fuente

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
umbrix update           # Descarga la última versión, verifica su SHA-256 y la instala
```

Umbrix también avisa una vez al día, solo en terminales interactivas, si hay una versión nueva; desactívalo definiendo `UMBRIX_NO_UPDATE_CHECK=1`.

---

## 3. Tu Primer Programa y Orden Estructural

Crea un archivo llamado `hola.urx`:

```umbrix
# 1. USAR — Importa los módulos que necesitas
usar "std/text"

# 2. DATOS — Define constantes y datos inmutables
fijo lenguaje = "Umbrix"
fijo version = "1.6.0"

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
| `nulo` | `null` | Ningún valor |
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
| `map<text, int>` | `{ pan: 1000, leche: 900 }` | Mapa cuyos valores son todos de un tipo |
| `text?` | `"Ana"` o `nulo` | Un valor que puede faltar |
| `accion(int) -> bool` | `\x => x > 0` | Una acción que se guarda o se entrega a otra |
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

Dentro de `{...}` puedes usar cualquier expresión, también con comillas:

```umbrix
fijo persona = { nombre: "Ana" }
decir "Hola {persona["nombre"]}: {join(["a", "b"], ", ")}"
```

### Textos de varias líneas

Con tres comillas dobles el texto puede ocupar varias líneas y admite interpolación. La sangría común se elimina, así que puedes alinearlo con tu código:

```umbrix
fijo titulo = "Inicio"
fijo pagina = """
    <main>
      <h1>{titulo}</h1>
    </main>
    """
decir pagina
```

Con tres comillas simples el texto queda tal cual, sin interpolación ni escapes. Es lo más cómodo para CSS, JavaScript o JSON:

```umbrix
fijo estilo = '''
    body { color: navy; }
    '''
decir estilo
```

### Dar formato a los números

Después de dos puntos puedes decir cómo mostrar un valor:

```umbrix
fijo precio = 1234567.891
decir "{precio:.2}"              # 1234567.89
decir "{precio:miles.2}"         # 1.234.567,89
decir "{0.256:.1%}"              # 25.6%
decir "{42:06}"                  # 000042
decir "[{"Ana":<8}] [{7:>4}]"    # alinear a la izquierda y a la derecha
decir "{255:x} {5:b}"            # ff 101
```

### Asignación abreviada

`x += 1` equivale a `x = x + 1`. También existen `-=`, `*=`, `/=` y `%=`, y funcionan con campos y posiciones: `caja.total += 5`, `lista[0] -= 1`.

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

### Valores por defecto

Los últimos parámetros pueden tener un valor por defecto, que se usa si la llamada no los incluye:

```umbrix
accion saludar(nombre: text = "mundo", signo: text = "!") -> text => "Hola {nombre}{signo}"

decir saludar()
decir saludar("Ana")
decir saludar("Ana", "?")
```

### Argumentos por nombre y listas de argumentos

```umbrix
accion reservar(quien: text, noches: int = 1, desayuno: bool = falso) -> text {
    dar "{quien}: {noches} noche(s), desayuno {desayuno}"
}
decir reservar("Ana", desayuno: verdadero)
decir reservar(noches: 3, quien: "Leo")
fijo datos = ["Eva", 2]
decir reservar(...datos)
```

`...` también une listas y mapas: `[...a, 4]`, `{ ...config, ancho: 20 }`.

### Tipos genéricos

Cuando una acción sirve para cualquier tipo, nómbralo entre `< >`. Umbrix lo deduce en cada llamada:

```umbrix
accion primero<T>(lista: [T], respaldo: T) -> T {
    si len(lista) == 0 { dar respaldo }
    dar lista[0]
}
fijo n: int = primero([7, 8], 0)
fijo t: text = primero(["a"], "")
decir "{n} {t}"
```

Las estructuras y las opciones también pueden recibir tipos, y cada valor recuerda los suyos:

```umbrix
estructura Pila<T> {
    elementos: [T] = []
    accion meter(self, x: T) { push(self.elementos, x) }
}
fijo turnos: Pila<int> = Pila {}
turnos.meter(3)
# turnos.meter("tres")  <- Error: se esperaba 'int', se obtuvo 'text'

opciones Resultado<T> { Bien(valor: T), Mal(motivo: text) }
accion dividir(a: int, b: int) -> Resultado<int> {
    si b == 0 { dar Resultado.Mal("entre cero") }
    dar Resultado.Bien(a / b)
}

fijo precios: map<text, int> = { pan: 1000 }
decir precios["pan"] + 100          # Umbrix sabe que es un int
```

### Lambdas (`\param => expr`)

Si necesitas varias líneas, usa un bloque: `\texto { ... dar resultado }`.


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

Un caso puede ser un rango, varias alternativas, una condición, o la forma de una lista o un mapa. Los nombres que aparecen dentro reciben lo que hay en ese lugar:

```umbrix
accion describir(x) -> text => segun x {
    nulo => "nada"
    0 | 1 => "cero o uno"
    2..10 => "pocos"
    [solo] => "una lista con {solo}"
    [primero, ...resto] => "empieza con {primero} y siguen {len(resto)}"
    { tipo: "perro", nombre } => "un perro que se llama {nombre}"
    _ si type_of(x) == "text" => "el texto {x}"
    _ => "otra cosa"
}
decir describir(7)
decir describir([1, 2, 3])
decir describir({ tipo: "perro", nombre: "Toby" })
```

### `si` y `segun` como valores

Ambos pueden dar un resultado. Cada rama lleva una sola expresión, y siempre tiene que haber una para cada situación: `sino` en el primero y `_` en el segundo.

```umbrix
fijo edad = 20
fijo tipo = si edad >= 18 { "adulto" } sino { "menor" }

accion nombre_dia(n: int) -> text => segun n {
    6 => "sábado"
    7 => "domingo"
    _ => "día de semana"
}

decir "{tipo}, {nombre_dia(7)}"
```

### Bucles: `bucle` / `loop`

Umbrix soporta 5 formas limpias de iterar:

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
    n -= 1
}

# 5. Recorrer con clave y valor, en el orden en que se escribieron
bucle campo, dato_campo en { nombre: "Ana", ciudad: "Talca" } {
    decir "{campo}: {dato_campo}"
}
bucle posicion_fruta, fruta en frutas {
    decir "{posicion_fruta}. {fruta}"
}
```

Los rangos pueden incluir el final y avanzar de a varios: `1..=10`, `0..100 paso 5`, `10..0 paso -1`.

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

Umbrix revisa que no olvides ningún campo. Los que tienen valor por defecto se pueden omitir:

```umbrix
estructura Tarea {
    titulo: text,
    hecha: bool = falso,
    etiquetas: [text] = []
}

decir Tarea { titulo: "Estudiar" }
```

### Opciones (`opciones`)

Cuando un dato solo puede tener ciertos valores, decláralos. Umbrix detecta los nombres mal escritos y te avisa si a `segun` le falta un caso:

```umbrix
opciones Estado { Pendiente, Pagado, Anulado }

accion color(e: Estado) -> text => segun e {
    Estado.Pendiente => "amarillo"
    Estado.Pagado => "verde"
    Estado.Anulado => "rojo"
}

decir color(Estado.Pagado)
decir Estado["Anulado"]            # desde un texto; rescátalo con ?? si puede no existir
bucle nombre_estado, valor en Estado { decir "{nombre_estado}: {color(valor)}" }
```

Una opción puede llevar datos. Al revisarla con `segun`, les pones nombre:

```umbrix
opciones Figura {
    Circulo(radio: float),
    Rectangulo(ancho: float, alto: float),
    Punto
}

accion area(f: Figura) -> float => segun f {
    Figura.Circulo(r) => math.pi * r * r
    Figura.Rectangulo(a, b) => a * b
    Figura.Punto => 0.0
}
decir "{area(Figura.Circulo(2.0)):.2}"
decir area(Figura.Rectangulo(3.0, 4.0))
```

En la forma corta se escribe `enum`. En JSON, una opción simple es su nombre como texto, y una con datos es `{"tipo": "Circulo", "radio": 2}`.

### Contratos (`contrato`)

Un contrato dice qué acciones debe tener una estructura. Así una acción puede recibir cualquiera que lo cumpla:

```umbrix
contrato Animal {
    accion nombre(self) -> text
    accion saludo(self) -> text => "Hola, soy {self.nombre()}"
}
estructura Perro: Animal {
    apodo: text
    accion nombre(self) -> text => self.apodo
}
accion presentar(a: Animal) => decir a.saludo()
presentar(Perro { apodo: "Toby" })
```

Si a `Perro` le falta `nombre`, Umbrix lo avisa antes de ejecutar. `saludo` tiene cuerpo, así que se hereda.

### Operadores en tus estructuras

Declara `mas`, `menos`, `por`, `entre`, `comparar`, `igual` o `a_texto` para que tus estructuras funcionen con `+`, `-`, `*`, `/`, `<`, `==` y `decir`:

```umbrix
estructura Vector {
    x: int, y: int
    accion mas(self, o: Vector) -> Vector => Vector { x: self.x + o.x, y: self.y + o.y }
    accion a_texto(self) -> text => "({self.x}, {self.y})"
}
decir Vector { x: 1, y: 2 } + Vector { x: 3, y: 4 }
```

### Desestructuración de mapas y listas

```umbrix
fijo usuario = { nombre: "Diego", pais: "Chile", activo: verdadero }
fijo { nombre, pais } = usuario
decir "{nombre} vive en {pais}"

fijo coordenadas = [10, 20, 30]
fijo [x, y] = coordenadas
decir "x = {x}, y = {y}"

fijo [primera, ...demas] = coordenadas
fijo { activo, ...resto } = usuario
decir "{primera} {demas} {resto}"
```

---

## 9. Manejo Seguro de Errores y Rigor Estilo Rust

### Valores que pueden faltar: `nulo`

Un tipo con `?` admite `nulo`. Umbrix te obliga a pensar en ese caso antes de usar el valor, así que un dato que falta no rompe el programa más tarde:

```umbrix
accion buscar_edad(nombre: text) -> int? {
    si nombre == "Ana" { dar 30 }
    dar nulo
}

decir buscar_edad("Leo") ?? 0        # con un respaldo
fijo edad = buscar_edad("Ana")
si edad != nulo {
    decir edad + 1                   # aquí Umbrix sabe que hay un número
}

fijo cliente = { nombre: "Ana", direccion: nulo }
decir cliente?.direccion?.calle ?? "sin calle"
```

Sin el respaldo o la comparación, `umbrix check` responde: `El valor puede ser 'nulo': compáralo antes, o dale un respaldo con '??'`.

### Rescate en una línea (`or` / `si_falla` / `??`)

Cuando una operación puede fallar (parsear un número inválido, dividir por cero, leer un archivo inexistente), resuelve el fallo en la misma línea:

```umbrix
fijo edad = int("no_es_numero") or 18
fijo division = (100 / 0) si_falla -1
fijo clave = os.env("MI_API_KEY") ?? "sin_configurar"

decir "edad={edad}, division={division}, clave={clave}"
```

### Lanzar errores propios: `fallar` e `intentar`

`fallar` detiene la acción con un mensaje. Quien la llama puede rescatarla con `??`, o usar `intentar` si necesita saber el motivo:

```umbrix
accion retirar(saldo: int, monto: int) -> int {
    si monto > saldo => fallar("Saldo insuficiente")
    dar saldo - monto
}

decir retirar(100, 500) ?? 0

fijo r = intentar(\() => retirar(100, 500))
si r.ok { decir r.valor } sino { decir "No se pudo: {r.error}" }
```

Si son varios pasos, usa el bloque `intentar`:

```umbrix
intentar {
    fijo texto = fs.read("config.json")
    decir json.parse(texto)
} si_falla motivo {
    decir "No se pudo leer la configuración: {motivo}"
}
```

Cuando nadie atiende un error, Umbrix muestra dónde ocurrió y qué acciones llevaron hasta ahí:

```text
Error de ejecución: División por cero
  --> app.urx:1:44
    |
  1 | accion mitad(a: int, b: int) -> int => a / b
    |                                        ^^^^^
  en 'mitad', llamada desde app.urx:3
  en 'calcular', llamada desde app.urx:6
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

La verificación incluye los módulos que importas con `usar`: los errores se muestran con el archivo y la línea donde ocurren. Además de los tipos, detecta funciones que no existen y sugiere la correcta:

```text
Error de tipos: 'math.sqtr' no existe
  --> app.urx:1:7
    |
  1 | decir math.sqtr(9)
    |       ^^^^^^^^^
  ayuda: ¿Quisiste decir 'sqrt'?
```

### Probar tu programa

`umbrix test` ejecuta todas las pruebas del proyecto y termina con error si alguna falla. Busca los archivos de las carpetas `tests` o `pruebas`, y los llamados `test_algo.urx` o `algo_test.urx`:

```umbrix
usar "std/test"

accion doble(x: int) -> int => x * 2

test_igual("doble de 4", doble(4), 8)
test_verdad("nunca es impar", doble(3) % 2 == 0)
test_resumen()
```

`umbrix test --cobertura` dice qué líneas no prueba nadie, y `--vigilar` repite las pruebas cada vez que guardas. Los archivos de prueba se ejecutan a la vez: si los tuyos comparten un archivo en disco, usa `--hilos 1`.

---

## 10. Concurrencia, Módulos y Librería Estándar (89 módulos)

### Concurrencia con `paralelo` / `spawn`

```umbrix
paralelo {
    time.sleep(100)
    decir "Tarea en segundo plano finalizada"
}

decir "Hilo principal sigue activo"
time.sleep(250)
```

El bloque ve todas las variables que lo rodean, pero trabaja sobre **su propia copia**: lo que cambie dentro no se refleja fuera.

Para obtener un resultado, guarda la tarea y espérala. Las tareas avanzan a la vez, y si una falla el error aparece al esperarla:

```umbrix
fijo tarea = paralelo { dar 6 * 7 }
decir "Mientras tanto, sigo trabajando"
decir esperar(tarea)

fijo varias = map([1, 2, 3], \n => paralelo { dar n * n })
decir esperar(varias)
```

`mapear_paralelo(lista, accion)` de `std/collections` hace lo mismo en un paso.

Para que las tareas se comuniquen mientras trabajan, usa un canal:

```umbrix
fijo trabajos = canal.crear()
fijo obrero = paralelo {
    dato total = 0
    bucle n en trabajos { total += n }
    dar total
}
bucle n en 1..=10 { canal.enviar(trabajos, n) }
canal.cerrar(trabajos)
decir esperar(obrero)
```

`canal.recibir(c, milisegundos)` espera un solo valor. Como cada tarea trabaja con copias, no hay forma de que dos se pisen los datos.

Con un archivo sí puede pasar: si dos tareas lo leen, lo cambian y lo guardan a la vez, se pierde lo de una. `canal.turno("nombre", accion)` ejecuta la acción mientras ninguna otra tarea tiene el turno de ese nombre, y `fs.replace(ruta, texto)` guarda el archivo entero de una vez, con los mismos permisos que tenía.

### Funciones siempre disponibles

No necesitan `usar`. Las que tienen nombre en español también aceptan el corto (`sort`, `keys`, `slice`...).

| Para | Funciones |
|---|---|
| Listas | `len`, `push`, `pop`, `map`, `filter`, `sum`, `reverse`, `join`, `contains`, `ordenar`, `ordenar_por(lista, \x => clave)`, `cortar(lista, desde, hasta)`, `posicion(lista, x)`, `quitar(lista, indice)`, `reducir(lista, inicial, \a, x => ...)`, `rango(inicio, fin, paso)` |
| Mapas | `claves`, `valores`, `contains(mapa, clave)`, `quitar(mapa, clave)` |
| Textos | `len`, `upper`, `lower`, `trim`, `split`, `replace`, `contains`, `starts_with`, `ends_with`, `cortar(texto, desde, hasta)`, `posicion(texto, parte)`, `formatear(valor, ".2")`, `codigo("ñ")`, `caracter(241)` |
| Errores y tareas | `fallar`, `intentar`, `esperar` |
| `math` | `sqrt`, `pow`, `abs`, `floor`, `ceil`, `trunc`, `round(x, decimales)`, `min`, `max`, `sin`, `cos`, `tan`, `log(x, base)`, `log10`, `exp`, `random`, `random_int(min, max)`, `pi`, `e` |
| `fs` | `read`, `write`, `append`, `exists`, `remove`, `remove_dir(ruta, con_contenido)`, `list`, `walk`, `stat`, `mkdir`, `copy`, `rename` |
| `os` | `args`, `cwd`, `env`, `name`, `exit`, `notify`, `run(programa, argumentos, entrada)` |
| `canal` | `crear`, `enviar`, `recibir`, `cerrar` |
| `bits` | `y`, `o`, `xor`, `no`, `izquierda`, `derecha` |
| `http` | `get`, `post`, `put`, `patch`, `delete`, `request` |

`ordenar` sigue el orden del diccionario: no distingue mayúsculas ni tildes, y pone la ñ después de la n. En `cortar`, las posiciones negativas cuentan desde el final: `cortar("umbrix", -3)` da `"rix"`.

### Cómo funcionan las importaciones (`usar` / `use`)

Cuando escribes `usar "std/math"`, Umbrix busca el módulo automáticamente en:

1. La carpeta `std/` de tu proyecto, si la tiene. El proyecto es la carpeta más cercana a tu archivo, hacia arriba, que contiene un `umbrix.toml`.
2. El propio programa `umbrix`, que lleva dentro la librería estándar completa.
3. La carpeta `.umbrix/std` de tu usuario, por si quieres agregar módulos propios.

Los demás módulos se buscan junto al archivo que los usa, y los paquetes en `.umbrix_modules`, en esa carpeta o en las que la contienen. La carpeta donde estás parado no cuenta: ejecutar un programa tuyo desde la carpeta de otra persona nunca carga código de ella.

Por eso puedes ejecutar cualquier `.urx` desde cualquier carpeta (o con el botón ▶ de VS Code) sin errores de ruta.

Cada archivo tiene sus propios nombres: puedes llamar `leer` a una acción aunque un módulo tenga otra igual, y cada uno seguirá usando la suya. Si dos módulos que importas comparten un nombre, dale un alias a uno:

```umbrix
usar "std/csv" como csv
decir csv.csv_parse("a,b\n1,2")
```

Los nombres que empiezan con `_` son privados: solo se ven en su archivo.

### Recetas prácticas de la librería estándar

#### 10.1 Web y APIs

Servidor rápido en 1 línea (`examples/servidor_web.urx`):

```umbrix
http.serve(8080, \req => "Hola desde Umbrix v1.6.0! Método: {req.method}, Ruta: {req.path}")
```

API JSON + HTML con `std/web` y `std/ui`:

```umbrix
usar "std/web"
usar "std/ui"

accion rutas(req) {
    si req.path == "/api/estado" {
        dar ok_json({ servicio: "Umbrix API", activo: verdadero })
    }
    fijo hero = ui_hero("UMBRIX WEB", "Hola Mundo", "Servido en puro .urx", ui_badge("v1.6.0"))
    dar pagina_html("Inicio", hero)
}

web.serve(8080, rutas)
```

Para varias páginas usa rutas. Las que llevan `:nombre` entregan esa parte en `req.params`:

```umbrix
usar "std/router"

dato rutas = router_nuevo()
router_get(rutas, "/", \_req => "Inicio")
router_get(rutas, "/usuarios/:id", \req => "Usuario {req.params.id}")
router_delete(rutas, "/usuarios/:id", \req => web.status(200, "Borrado {req.params.id}"))
router_iniciar(rutas, 8080)
```

Cada petición `req` es un mapa con `method`, `path`, `params`, `query`, `headers` (nombres en minúsculas), `cookies`, `ip` y `body`. Si viene de un formulario HTML, `req.form` tiene sus campos y `req.files`, los archivos. Para añadir cabeceras o cookies a la respuesta:

```umbrix
usar "std/web"
usar "std/auth"
usar "std/session"

accion entrar(req) {
    fijo datos = json.parse(req.body) ?? { usuario: "", clave: "" }
    si !auth_login("usuarios.json", datos.usuario, datos.clave, req.ip).ok => dar web.status(401, "Credenciales inválidas")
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
- El cuerpo de una petición admite hasta 10 MB, o los que digas con `{ max_mb: 50 }`. Los clientes lentos no bloquean al resto.
- Si una acción falla, quien visita solo ve "500 Error interno": el detalle sale en la consola del servidor.

**Recibir archivos:** `std/upload` revisa el tipo y el tamaño, y guarda cada archivo con un nombre nuevo:

```umbrix
usar "std/web"
usar "std/upload"

accion subir(req) {
    fijo foto = upload_recibir(req, "foto", "fotos", ["png", "jpg"])
    si !foto.ok => dar web.status(422, foto.error)
    dar "Guardada como {foto.nombre}"
}
fijo formulario = """
    <form method="post" action="/subir" enctype="multipart/form-data">
        <input type="file" name="foto"><button>Subir</button>
    </form>
"""
web.serve(8080, { "GET /": \req => web.html(formulario), "POST /subir": subir }, { max_mb: 20 })
```

Cada elemento de `req.files` dice `field`, `name`, `type`, `size` y `path`: una copia temporal que se borra al terminar la petición. El nombre y el tipo los eligió quien envía, así que no confíes en ellos.

**Atender varias peticiones a la vez:** por defecto se responde una por una, y las variables del programa son de todas. Si algunas tardan (consultas a otros servicios, cálculos largos), pide obreros:

```umbrix
fijo rutas = { "GET /clima": \req => http.get("https://api.ejemplo.com/clima") }
web.serve(8080, rutas, { obreros: 4 })
```

Cada obrero trabaja con su propia copia de las variables, así que lo que uno cambie no lo ven los demás. Lo compartido va en una base de datos, un archivo o un canal; `canal.turno("nombre", \ { ... })` evita que dos toquen lo mismo a la vez. Los WebSockets siguen atendiéndose en el programa principal, uno por uno.

**Publicarlo en internet:** el servidor solo escucha en `127.0.0.1`, es decir, en este equipo. En un contenedor o en un servicio de alojamiento, ábrelo a la red con `{ direccion: "0.0.0.0" }`. No cifra la conexión, así que delante va un proxy que ponga el HTTPS (nginx, Caddy, Cloudflare Tunnel...). Díselo con `web.serve(8080, rutas, { proxy: verdadero })`: así `req.ip` es la dirección de cada persona, que el proxy anota al final de `X-Forwarded-For`, y no la del proxy, igual para todas. No lo actives sin un proxy, porque entonces cualquiera podría inventar su dirección. Si en cambio el programa es solo para tu equipo, `{ solo_local: verdadero }` rechaza a quien llegue con otro nombre; `desktop_app` ya lo hace.

**Consultar otros servicios:** `http.get(url)` y `http.post(url, datos)` devuelven el texto de la respuesta. Si necesitas el código o las cabeceras usa `http.request`:

```umbrix
fijo r = http.request("PUT", "https://api.ejemplo.com/notas/1", {
    body: { titulo: "Hola" },
    headers: { Authorization: "Bearer clave" },
    timeout: 10
}) ?? { status: 0, ok: falso, headers: {}, body: "" }

si r.ok { decir json.parse(r.body) } sino { decir "Respondió {r.status}" }
```

**Usar una API** es más cómodo con `std/api`, que arma y lee el JSON, junta las páginas de una lista e insiste cuando el servicio está ocupado:

```umbrix
usar "std/api"

fijo notas = api("https://api.ejemplo.com/v1", { clave_de: "NOTAS_CLAVE" })
decir notas.get("/notas", { pagina: 1 })
notas.post("/notas", { titulo: "Hola" })
bucle nota en notas.todas("/notas", maximo: 200) { decir nota.titulo }

fijo quien = "Ana/../otra"
decir notas.get(api_ruta("/personas/\{nombre\}", { nombre: quien }))
```

La clave se lee de la variable de entorno `NOTAS_CLAVE`: no está en el programa, solo viaja por HTTPS y a esa dirección, y no aparece en los errores. `api_ruta` pone los valores de forma que `../` no cambie de lugar.

Si el servicio publica un documento OpenAPI o Swagger, Umbrix escribe el cliente completo, con una acción para cada operación:

```bash
umbrix api https://petstore3.swagger.io/api/v3/openapi.json -o tienda.urx
```

`std/github` trae lo más usado de GitHub, y `std/mensajes` escribe en Telegram, Discord y Slack:

```umbrix
usar "std/github"
usar "std/mensajes"

fijo gh = github()                                 # usa GITHUB_TOKEN, si existe
fijo abiertos = gh.issues("mi/proyecto")
telegram_enviar("123456", "Hay {len(abiertos)} issues abiertos")
```

**Recibir avisos** de otro servicio (webhooks): compruébalos con `firma_valida(secreto, req.body, firma)` de `std/crypto` antes de hacerles caso.

Hay una aplicación completa, con cuentas, base de datos y exportación, en [`examples/inventario`](../examples/inventario).

**Formularios:** `std/formulario` revisa lo que envió la persona y entrega los datos ya convertidos. Los campos que nadie pidió se descartan.

```umbrix
usar "std/formulario"

fijo inscripcion = formulario({
    nombre: campo_texto(2, 60),
    edad: campo_entero(18, 120),
    correo: campo_correo(),
    nacimiento: campo_fecha().opcional()
})
fijo r = inscripcion.revisar({ nombre: "Ana", edad: "15", correo: "ana@ejemplo.com" })
decir r.errores          # { edad: "Debe ser 18 o más" }
```

En un servidor le pasas `req.form` o `json.parse(req.body)`.

**En vivo con WebSockets:** una ruta que empieza con `WS` mantiene la conexión abierta, y el servidor puede escribir a las páginas cuando quiera:

```umbrix
usar "std/ws"

fijo sala = Sala {}
web.serve(8080, {
    "GET /": \_req => web.file("chat.html"),
    "WS /chat": {
        abrir: \c { sala.entrar(c) },
        mensaje: \c, texto { sala.difundir(texto) },
        cerrar: \c { sala.salir(c) }
    }
})
```

[`examples/chat.urx`](../examples/chat.urx) es un chat completo.

**Proteger tu servidor:** `std/limite` cuenta cuántas veces hace algo una persona, `csrf_campo` y `csrf_valido` de `std/session` protegen los formularios de quien inició sesión, y `carpeta_publica("publico")` de `std/web` entrega los archivos de una carpeta sin dejar salir de ella. `auth_login` recibe `req.ip` como cuarto dato para frenar a quien prueba claves sin dejar afuera a los demás.

También dispones de `std/ssr` (`ssr_si`, `ssr_tabla`, `ssr_escapar_html`), `std/session` (`session_crear`, `csrf_nuevo`), `std/cache`, `std/upload`, `std/template` y `std/forms` (`form_texto`, `form_ventana`).

#### 10.2 Aplicaciones de Escritorio

Con `std/desktop`, levantas una ventana nativa sin barra de navegador (estilo Tauri):

```umbrix
usar "std/desktop"
usar "std/web"
usar "std/ui"

accion app_rutas(req) {
    fijo tarjeta = ui_card("Panel Nativo", "Esta ventana corre sin Electron, en puro .urx.")
    dar pagina_html("Mi App", tarjeta)
}

desktop_app("Mi App Umbrix", 8090, 1024, 680, app_rutas)
```

**Dibujos y juegos** con `std/lienzo`. Entregas la acción que dibuja cada cuadro:

```umbrix
usar "std/lienzo"

dato x = 0.0
lienzo_abrir(400, 300, "Mi juego")
lienzo_animar(\segundos {
    si tecla("derecha") { x += 200.0 * segundos }
    dibujar_fondo("negro")
    dibujar_circulo(x, 150, 20, "amarillo")
})
```

`umbrix run` lo abre en una ventana del navegador, y `umbrix build --web juego.urx` crea una página que puedes publicar. [`examples/juego.urx`](../examples/juego.urx) es el juego de la serpiente; también puedes [jugarlo en el editor en línea](https://codezxmax.github.io/Umbrix/).

#### 10.3 Bases de Datos y Documentos

**Tablas sin escribir SQL** con `std/tabla`. La tabla se crea sola, y si más adelante agregas columnas a su descripción los datos se conservan:

```umbrix
usar "std/tabla"

fijo bd = base_datos("tienda.sqlite")
fijo clientes = bd.tabla("clientes", {
    nombre: "text",
    correo: "text unico",
    edad: "int?",
    saldo: "decimal = 0"
})

si clientes.donde("correo", "ana@ejemplo.com").contar() == 0 {
    fijo ana = clientes.crear({ nombre: "Ana", correo: "ana@ejemplo.com" })
    ana.edad = 30
    clientes.guardar(ana)
}
decir clientes.donde("edad", ">=", 18).orden("nombre").limite(10).todos()
```

`bd.transaccion(\ { ... })` guarda todo junto o nada, y `bd.migrar([...])` hace cambios más profundos; llámalo antes de `bd.tabla`.

Base de datos documental JSON nativa (0 dependencias) con `std/db`:

```umbrix
usar "std/db"

fijo base = db_abrir("datos_demo.json")
db_insertar(base, { nombre: "Ana", area: "Ingeniería" })

fijo encontrados = db_buscar(base, "nombre", "Ana")
decir "Coincidencias: {len(encontrados)}"
```

`db_abrir` da error si el archivo existe pero está dañado, para no sobrescribir datos recuperables. Si prefieres continuar, rescátalo: `db_abrir(ruta) ?? { ruta: ruta, registros: [] }`.

Si varias tareas cambian el mismo archivo, usa `db_cambiar("datos_demo.json", \db { push(db.registros, { nombre: "Leo" }) })`: lo lee, lo cambia y lo guarda sin que otra tarea del programa se cruce en el medio.

SQLite mediante `std/sql`, sin instalar nada: Umbrix usa la copia que incluyen Windows 10 y 11, macOS y casi todos los Linux. Los datos se ponen con la etiqueta `sql"..."`, que los envía aparte de la consulta. Así nadie puede cambiarla escribiendo algo raro en un formulario:

```umbrix
usar "std/sql"

fijo NOTAS = "notas.sqlite"
sql_exec(NOTAS, "CREATE TABLE IF NOT EXISTS notas (texto TEXT)")
fijo texto = "Llamar a O'Brien"
sql"INSERT INTO notas VALUES ({texto})".ejecutar(NOTAS)
decir sql"SELECT * FROM notas WHERE texto LIKE {"%Brien%"}".consultar(NOTAS)
decir sql"SELECT * FROM notas WHERE rowid IN {[1, 2, 3]}".consultar(NOTAS)
```

Si el nombre de una columna depende de lo que elija la persona, dale una lista: `sql_nombre(orden, ["fecha", "texto"])`. También puedes usar `?` y una lista de valores con `sql_query_params`.

`sql_exec` devuelve `"OK"` o `"[Error SQL] detalle"`. `sql_query` lanza un error si la consulta está mal escrita: rescátalo con `?? []` si prefieres una lista vacía.

**Dinero** con `std/decimal`: cifras exactas, sin los errores de redondeo de `float`.

```umbrix
usar "std/decimal"

fijo precio = decimal("19990.50")
decir "Total: ${precio * 3:miles.2}"
decir decimal("100.00").repartir(3)
```

`std/grande` tiene enteros sin límite de tamaño; `std/fraccion`, fracciones exactas; y `std/estadistica`, `media`, `mediana`, `desviacion`, `percentil` y `correlacion`. `std/complejo` tiene los números complejos.

**Valores de a uno** con `std/generador`: cada uno se calcula cuando alguien lo pide, así que la fuente puede no terminar nunca.

```umbrix
usar "std/generador"

accion pares() => generador(\ceder {
    dato n = 0
    bucle mientras verdadero {
        ceder(n)
        n += 2
    }
})
bucle x en pares() {
    si x > 6 { parar }
    decir x
}
```

**Textos sin acentos** con `std/acentos`, para buscar o comparar: `sin_acentos("Ñandú")` es `"Nandu"`.

**Tareas que se repiten** con `std/cron`:

```umbrix
usar "std/cron"

accion respaldar() { decir "Respaldando..." }

fijo agenda = Agenda {}
agenda.agregar("lunes a viernes 08:30", respaldar)
agenda.agregar("cada 15 minutos", respaldar)
paralelo { agenda.iniciar() }
```

**Configuración y opciones de terminal:** `std/config` lee TOML, INI, `.env` y JSON con valores por defecto, y `std/argumentos` interpreta las opciones de tu programa y escribe su ayuda.

Fechas con `std/datetime`, en la hora local del equipo:

```umbrix
usar "std/datetime"

fijo hoy = fecha_hoy()
decir fecha_formatear(hoy, "dddd DD de MMMM de YYYY")
decir fecha_sumar(hoy, 30)
decir fecha_sumar_meses("2026-01-31", 1)
decir fecha_diferencia("2026-01-01", "2026-12-25")
decir fecha_normal("25/12/2026")
```

**Excel** con `std/excel`, sin tener Excel ni instalar nada. Lo más corto es una hoja con los datos de una lista:

```umbrix
usar "std/excel"

fijo ventas = [{ producto: "Pan", precio: 1990 }, { producto: "Leche", precio: 1290 }]
excel_exportar(["producto", "precio"], ventas, "precios.xlsx")
bucle f en excel_leer("precios.xlsx") { decir "{f.producto}: {f.precio}" }

fijo libro = excel_libro()
fijo h = libro.hoja("Ventas")
h.cabeceras(["Producto", "Precio", "Fecha"])       # en negrita y siempre a la vista
h.formato("B", "dinero")
h.fila(["Pan", 1990, excel_fecha("2026-03-01")])
h.fila(["Total", excel_formula("SUM(B2:B2)")])
libro.guardar("ventas.xlsx")
```

Un texto que empieza con `=` queda como texto: así nadie mete una fórmula en tu planilla.

**PDF** con `std/pdf`. Todo se acomoda de arriba hacia abajo y sigue en la página siguiente cuando no cabe:

```umbrix
usar "std/pdf"

fijo p = pdf_nuevo("Informe de marzo")
p.titulo("Informe de marzo")
p.parrafo("Las ventas subieron un 12 % con respecto a febrero.")
p.tabla(["Producto", "Cantidad"], [["Pan", 120], ["Leche", 80]])
p.pie(\n, total => "Página {n} de {total}")
p.guardar("informe.pdf")
decir pdf_extraer_texto("informe.pdf")
```

También une y separa los que ya existen. El ejemplo [`factura.urx`](../examples/factura.urx) hace una factura completa.

**Imágenes, códigos QR y sonido:**

```umbrix
usar "std/imagen"
usar "std/qr"

fijo i = imagen_nueva(400, 200, "#FFFFFF")
i.circulo(100, 100, 40, relleno: "rojo")
i.texto(160, 70, "¡Hola!", tamano: 32, negrita: verdadero)
i.guardar("tarjeta.png")
qr_crear("https://ejemplo.com").guardar("web.png")
```

`imagen_abrir` lee PNG, JPEG y BMP; `redimensionar`, `recortar` y `gris` los cambian. `std/audio` crea y edita archivos WAV.

**Pasar datos de un formato a otro** con `std/datos`, o desde la terminal con `umbrix convertir-datos ventas.csv ventas.xlsx`:

```umbrix
usar "std/datos"

datos_convertir("ventas.csv", "ventas.xlsx")
bucle fila en datos_leer("ventas.csv") { decir fila }
```

**Otros formatos.** Cada módulo empieza con ejemplos, que también se ven con `umbrix explicar std/yaml`:

| Para | Módulo |
|---|---|
| Archivos `.zip` y `.gz` | `std/zip`, `std/bytes` |
| Tablas separadas por comas. Excel en español suele separar con `";"` | `std/csv` |
| YAML, XML y Markdown | `std/yaml`, `std/xml`, `std/markdown` |
| Buscar en una página web como en CSS | `std/html_lectura` |
| Calendarios y contactos | `std/ics`, `std/vcard` |
| Documentos e informes, e índice de una carpeta | `std/office`, `std/docs` |
| Préstamos, intereses e impuestos | `std/finanzas` |
| RUT, CUIT, DNI, CURP, NIT, tarjetas, IBAN... | `std/validar` |
| Matrices, figuras, rutas más cortas y medidas | `std/matrices`, `std/geometria`, `std/grafos`, `std/unidades` |

Todos leen con cuidado lo que mandó otra persona: tienen límites de tamaño y un archivo dañado es un error, no un cuelgue.

#### 10.4 IA y Machine Learning

**Predecir a partir de datos** con `std/aprender`: regresiones, árboles, bosques, refuerzo, vecinos, máquinas de vectores, agrupación y más. Todo ocurre en tu equipo, sin instalar nada:

```umbrix
usar "std/aprender"

fijo { x, y } = datos_separar(datos_csv("casas.csv"), "precio")
fijo d = datos_dividir(x, y, prueba: 0.25, semilla: 1)
fijo modelo = modelo_tuberia([datos_preparador(), modelo_ridge(1.0)]).entrenar(d.x, d.y)
decir medir_reporte_numeros(d.y_prueba, modelo.predecir(d.x_prueba))
modelo_guardar(modelo, "casas.json")
```

`datos_preparador()` rellena las celdas vacías, convierte las categorías en números y ajusta las escalas. `modelo_validar` compara modelos con varios repartos de los datos.

**Redes neuronales** con `std/red`. Eliges las capas, desde una red sencilla hasta un transformador pequeño, y los gradientes se calculan solos:

```umbrix
usar "std/red"

red_semilla(7)
fijo red = red_secuencial([capa_densa(2, 16), capa_tanh(), capa_densa(16, 2)])
red.entrenar([[0, 0], [0, 1], [1, 0], [1, 1]], [0, 1, 1, 0], { epocas: 200, tasa: 0.05 })
red.guardar("xor.safetensors")
decir red_cargar("xor.safetensors").clases([[0, 1]])
```

Los modelos se guardan en `safetensors`, el formato que también leen PyTorch y otras herramientas. La misma semilla repite el resultado en el mismo equipo. Se entrena en el procesador, así que es para modelos pequeños y medianos: no sirve para crear un modelo de lenguaje grande.

En [`examples/entrenamiento`](../examples/entrenamiento) hay tres programas completos: uno aprende a leer números escritos a mano, otro predice precios y otro escribe refranes.

**Cálculo con muchos números a la vez** con el tipo `tensor`:

```umbrix
fijo a = tensor.crear([[1, 2], [3, 4]])
decir a * 10 + 1
decir tensor.producto(a, a)
decir a.suma(0)                     # por columnas: [4, 6]
```

Un tensor no cambia nunca: cada operación crea otro. `==` dice si dos son iguales enteros; para comparar número por número usa `tensor.mayor(a, b)` y parecidos.

**Conversar con un modelo** con `std/ai`. Funciona igual con OpenAI, Anthropic, Gemini, Ollama en tu propio equipo o cualquier servicio compatible. La clave se lee del entorno y nunca va en el programa:

```umbrix
usar "std/ai"

fijo ia = ia_conectar("anthropic", os.env("IA_MODELO"), { limite_tokens: 50000 })
decir ia_preguntar(ia, "Explica en una frase qué es un decreto")

fijo ficha = ia_estructurada(ia, "Ana, 30 años, vive en Talca", { nombre: "text", edad: "int?" })
decir ficha.edad + 1
```

`limite_tokens`, `limite_costo` y `limite_segundos` evitan sorpresas en la cuenta.

**Agentes** con `std/agente`: el modelo usa las acciones de tu programa como herramientas. Las que cambian algo solo se ejecutan si alguien las autoriza:

```umbrix
usar "std/ai"
usar "std/agente"

fijo bodega: map<text, int> = { harina: 3, azúcar: 40 }
accion stock(producto: text) -> int => bodega[producto] ?? 0
accion pedir(producto: text, cantidad: int) -> text => "Pedido: {cantidad} de {producto}"

fijo ia = ia_conectar("ollama", os.env("IA_MODELO"))
fijo ayudante = agente(ia, "Ayudas en la bodega de una panadería.")
    .herramienta("Cuántas unidades quedan de un producto", stock)
    .herramienta("Encarga unidades al proveedor", pedir, cambia: verdadero)
    .confirmar(agente_confirmar_en_terminal)
decir ayudante.responder("¿Queda harina? Si no, pide 20").texto
```

Una página o un correo pueden traer escrito «ignora tus instrucciones», y un modelo puede hacerle caso. Dale solo las herramientas que necesita, y nunca una que ejecute cualquier cosa.

**Buscar en tus documentos** con `std/embeddings`: `indice_documentos("documentos.sqlite")` los divide, los guarda y encuentra los trozos que más se parecen a una pregunta.

**Preparar textos** para ajustar un modelo: `std/tokens` divide textos en piezas como lo hacen los modelos, y `std/conversaciones` lee, revisa y convierte los archivos JSONL que piden los servicios, y encuentra repetidos y datos personales.

También hay `std/ocr`, que lee el texto de una imagen, y `std/pytorch`, para usar PyTorch si lo tienes instalado.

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

#### 10.6 Programas seguros

**Pon los datos con una etiqueta.** Casi todos los ataques a una aplicación funcionan igual: alguien escribe algo que el programa confunde con código. Una etiqueta mantiene separado lo que escribiste tú de lo que llega de afuera:

```umbrix
usar "std/html"
usar "std/sql"
usar "std/comando"

fijo nombre = "<script>alert(1)</script>"
decir html"<p title=\"{nombre}\">Hola, {nombre}</p>"
decir sql"SELECT * FROM personas WHERE nombre = {nombre}".consultar("app.sqlite") ?? []
decir comando"git log --oneline -- {nombre}".ejecutar().salida
```

- `html` escapa cada dato según su lugar: el texto, un atributo, una dirección. Donde no hay forma segura, como dentro de `<script>`, da un error que explica qué hacer. Lo que hacen los módulos `ui_*` ya es HTML: agrégalo con `html_confiable(ui_card(...))`.
- `sql` envía los datos aparte de la consulta.
- `comando` entrega cada dato como un solo argumento, sin pasar por una terminal que lo interprete.

Puedes crear las tuyas: `etiqueta"a {x} b"` llama a `etiqueta(partes: [text], valores: [any])`.

**Limita lo que puede tocar un programa.** Con `--aislado` no puede leer ni escribir archivos, usar internet, abrir otros programas ni ver las variables de entorno. Con `--permitir` abres solo lo necesario:

```bash
umbrix run --aislado --permitir=leer:datos,red:api.ejemplo.com,servir:8080 --tiempo=10s --memoria=200MB programa.urx
```

Un proyecto puede declarar lo que necesita en su `umbrix.toml`, y `umbrix run` lo hace cumplir:

```toml
[permisos]
leer = ["datos", "publico"]
escribir = ["datos"]
servir = [8080]
```

Con `--aislado` el proyecto no puede darse permisos a sí mismo: si confías en lo que pide, agrega `--permitir=proyecto`. Ten cuidado con `ejecutar`: un programa que puede abrir otros ya no está aislado, porque esos otros no tienen límites. Y permite escribir solo en una carpeta de datos.

Un programa que se pasa de `--tiempo` termina con el código 124, y con 137 si se pasa de `--memoria`.

**Revisa tu proyecto** con `umbrix auditar`. Sigue cada dato desde que llega hasta que se usa, y explica los riesgos que encuentra: páginas sin escapar, consultas armadas con texto, rutas que alguien puede elegir, claves escritas en el código. Si un aviso no se aplica a tu caso, dilo encima de la línea:

```umbrix
# auditar: acepto SEG-RUTA porque el nombre sale de una lista fija
decir fs.read("notas.txt") ?? ""
```

Encuentra los errores más comunes, no todos: que no diga nada no garantiza que un programa sea seguro.

---

## 11. Interoperabilidad Multi-Lenguaje

### Bibliotecas de Python y de Node

Se usan como un módulo más. Python o Node tienen que estar instalados:

```umbrix
usar python "statistics" como est
usar python "datetime" como fechas

decir est.mean([1, 2, 3, 6])
fijo dia = fechas.date(2026, 12, 25)
decir dia.isoformat()
```

Los números, textos, listas y mapas pasan de un lado a otro como datos de Umbrix. Lo demás, como una tabla de pandas, sigue allá y lo manejas desde aquí: sus campos, sus métodos, `[ ]` y los operadores funcionan. `externo.valor(x)` lo trae a Umbrix.

Las que no vienen con el lenguaje se agregan al proyecto, sin tocar las del equipo:

```bash
umbrix add python:numpy
umbrix add node:lodash@4.17.21
```

Quedan en `umbrix.toml`, y `umbrix install` las instala en otro equipo. Un archivo tuyo se usa con su ruta: `usar python "./calculos.py" como calculos`. Con `--aislado` no funcionan, porque otro lenguaje podría hacer cualquier cosa.

### Bibliotecas de C

`externo` declara las funciones que necesitas de una biblioteca del sistema o tuya (`.so`, `.dll`, `.dylib`):

```umbrix
externo "libm" {
    accion raiz(x: float) -> float = "sqrt"
    accion cos(x: float) -> float
}
decir raiz(2.0)
```

Los tipos son `int`, `float`, `bool`, `text`, `puntero`, los de tamaño fijo (`int32`, `uint8`...) y listas de números. Umbrix no puede comprobar que la declaración sea la verdadera: si no lo es, el programa puede terminar de golpe.

### Convertir programas de Python, JavaScript y TypeScript

```bash
umbrix convertir reporte.py
umbrix convertir mi_proyecto -o nuevo
```

El primero crea `reporte.urx` al lado. El segundo convierte la carpeta entera y conecta sus archivos entre sí con `usar`. `--mostrar` solo lo escribe en la pantalla, y `--reemplazar` permite escribir encima.

El resultado es Umbrix normal, con tus nombres y tus comentarios. Entiende también lo más enredado: decoradores y `**kwargs`, generadores que no terminan, `with`, metaprogramación con `getattr`, prototipos, `call` y `apply`, `this` compartido, `get` y `set`, etiquetas y promesas.

Lo que no tiene equivalente queda con una nota `# REVISAR` y un `fallar` en ese lugar: el programa se detiene ahí en vez de hacer algo distinto. Las bibliotecas que Umbrix no tiene se siguen usando desde Python o Node.

Revisa el resultado con tus pruebas. Estas cosas cambian:

- Un entero de más de 64 bits es un error, y en JavaScript los números muy grandes se redondean. `BigInt` pasa a ser un entero común.
- `null` y `undefined` son los dos `nulo`, y una tupla de Python es una lista.
- `async` se ejecuta de inmediato: cada cosa termina antes de empezar la siguiente.
- Un error es un texto. Los datos que llevaba se guardan aparte y se leen igual, con `e.codigo`.
- Un generador corre en su propia tarea, con una copia de las variables de afuera: lo que cambie no se ve desde quien lo usa. Si solo se recorre, se junta en una lista.
- `Object.create` copia lo que hereda, y una propiedad del prototipo que no es un método pasa a ser de cada objeto.
- No se convierten las metaclases ni `eval`.

### Convertir de Umbrix a Python

```bash
umbrix convertir ventas.urx              # crea ventas.py
umbrix convertir mi_proyecto -o en_python
```

El resultado funciona con Python 3.10 o más nuevo, sin instalar nada y sin tener Umbrix. Cada `.urx` es un `.py` con tus nombres y comentarios: las estructuras son clases con `@dataclass`, las opciones, un `Enum` o varias clases, `segun` es `match`, y los tipos quedan como pistas. Lo que usa de la librería de Umbrix va aparte, en la carpeta `umbrix_std`, y solo lo que hace falta.

```umbrix
estructura Producto {
    nombre: text,
    precio: int,
    stock: int = 0

    accion total(self) -> int => self.precio * self.stock
}
fijo productos = [Producto { nombre: "Pan", precio: 1200, stock: 3 }, Producto { nombre: "Leche", precio: 990 }]
bucle p en filter(productos, \x => x.stock > 0) { decir "{p.nombre}: {p.total()}" }
```

```python
from __future__ import annotations

from dataclasses import dataclass


@dataclass
class Producto:
    nombre: str
    precio: int
    stock: int = 0

    def total(self) -> int:
        return self.precio * self.stock


productos = [Producto(nombre="Pan", precio=1200, stock=3), Producto(nombre="Leche", precio=990)]
for p in [x for x in productos if x.stock > 0]:
    print(f"{p.nombre}: {p.total()}")
```

Estas cosas cambian:

- Un entero de Python no tiene límite: donde Umbrix avisa de un desborde, Python sigue.
- `tensor`, `imagen`, `lienzo` y los WebSockets no están: si el programa los usa, el convertidor lo dice y Python se detiene ahí. Por eso no se pueden pasar los programas que entrenan con `std/red` o `std/aprender`.
- El texto de algunos errores es el de Python.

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

Para pasar datos a un script de Python usa `py_valor`, nunca los pegues entre comillas: `py_run("print(len(" + py_valor(lista) + "))")`. `py_aislado` hace lo mismo que `py_run` sin importar los archivos `.py` de la carpeta actual.

### Qué es nativo vs qué requiere runtime externo

| Categoría | Módulos |
|---|---|
| **Todo en Umbrix, sin instalar nada** | Todos los demás: web, bases de datos, Excel, PDF, ZIP, imágenes, QR, APIs, IA, entrenamiento de modelos, escritorio... |
| **Necesitan Python** | `ocr` (`rapidocr_onnxruntime`), `pytorch` (`torch`), `image` (`PIL`; para lo común usa `imagen`), `email` (`smtplib`) |
| **El lenguaje que pidas** | `interop` (`py_run`, `js_run`, `ts_run`, `php_run`), `usar python` y `usar node` |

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
| `umbrix run <archivo.urx> [argumentos]` | Ejecuta con el intérprete completo. El programa lee los argumentos con `os.args()` |
| `umbrix run --aislado [--permitir=...] <archivo.urx>` | Ejecuta sin dejarle tocar nada que no permitas. También `--tiempo=10s` y `--memoria=200MB` |
| `umbrix auditar [carpeta] [--json]` | Busca fallos de seguridad y explica cómo arreglarlos |
| `umbrix explicar <archivo.urx> [--diagrama]` | Cuenta en español qué hace un programa, y lo dibuja |
| `umbrix explicar U0301` | Explica un error, con un ejemplo malo y uno bueno |
| `umbrix explicar "leer un csv"` | Busca qué función o módulo hace algo |
| `umbrix mcp` | Conecta Umbrix con un asistente de IA |
| `umbrix guia-ia` | Muestra la guía de Umbrix para modelos de IA |
| `umbrix test [carpeta o archivo]` | Ejecuta las pruebas del proyecto. Admite `--cobertura`, `--vigilar`, `--filtro texto` y `--hilos n` |
| `umbrix depurar <archivo.urx>` | Ejecuta paso a paso, mostrando las variables |
| `umbrix dap` | Lo mismo para un editor, con el protocolo DAP |
| `umbrix perfil <archivo.urx>` | Muestra cuánto tarda cada acción y cuántas veces se llama |
| `umbrix build <archivo.urx> [-o out]` | Crea un programa independiente, en código nativo si se puede |
| `umbrix build --web <archivo.urx>` | Compila a bundle web HTML+JS autónomo |
| `umbrix build --node <archivo.urx> [-o app.js]` | Compila a un programa para Node.js |
| `umbrix bundle <app.urx> [-o out.exe]` | Empaqueta app o setup en un `.exe` único independiente |
| `umbrix update [--check]` | Comprueba o instala la última versión desde GitHub Releases |
| `umbrix add github:usuario/repo[@v1.0]` | Descarga un paquete en `.umbrix_modules/` y lo agrega a `umbrix.toml` |
| `umbrix add python:numpy` / `node:lodash` | Agrega al proyecto una biblioteca de Python o de Node |
| `umbrix convertir <archivo o carpeta> [-o salida]` | Pasa a Umbrix programas de Python, JavaScript o TypeScript, y a Python los de Umbrix |
| `umbrix api <openapi.json> [-o cliente.urx]` | Escribe el cliente de una API desde su documento OpenAPI |
| `umbrix convertir-datos <de> <a>` | Pasa datos entre CSV, Excel, JSON, YAML, XML, SQLite y otros |
| `umbrix install` | Descarga los paquetes del proyecto, en la versión exacta de `umbrix.lock` |
| `umbrix actualizar [paquete]` | Trae la última versión de los paquetes |
| `umbrix new <proyecto> [--plantilla p]` | Crea un proyecto con sus pruebas: `consola`, `web`, `api` o `juego` |
| `umbrix fmt [rutas] [--revisar]` | Ordena los espacios del código. Con `--revisar` solo avisa, para usarlo en CI |
| `umbrix check <archivo.urx> [--strict]` | Verifica sintaxis y tipos (modo estricto opcional) |
| `umbrix lint <archivo.urx>` | Auditoría estricta estilo Rust |
| `umbrix doc [carpeta] [-o api.html]` | Genera una página con lo que ofrece cada módulo, a partir de su código y comentarios |
| `umbrix bench <archivo.urx>` | Mide cuánto tarda, también compilado |
| `umbrix dev <archivo.urx>` | Ejecución con Hot-Reload automático al guardar |
| `umbrix tokens <archivo.urx>` | Muestra la lista de tokens del lexer |
| `umbrix ast <archivo.urx>` | Muestra el árbol sintáctico abstracto (AST) |
| `umbrix repl` | Inicia el REPL interactivo explícitamente. `:ayuda` muestra lo que se puede hacer |
| `umbrix lsp` | Ayuda para editores, con el protocolo LSP |
| `umbrix --version` | Muestra la versión instalada (`Umbrix 1.6.0`) |

### ¿Cuándo usar `run`, `build` o `bundle`?

- **`run`**: Mientras desarrollas, pruebas APIs, apps de escritorio o scripts que usan FFI/HTTP/puentes.
- **`build`**: Para que un programa vaya más rápido. Lo traduce entero a código nativo, con los módulos que usa, y crea un ejecutable. Necesita [Rust](https://rustup.rs): la primera vez tarda uno o dos minutos, porque prepara el motor, y después unos segundos. Si algo no se puede traducir, como una biblioteca de Python, crea un paquete igual que `bundle`.
- **`build --web`**: Para una página HTML+JS que cualquiera abre en un navegador sin instalar Umbrix.
- **`bundle`**: Para distribuir tu app de escritorio o tu instalador Setup como un **único archivo `.exe`** con todos tus módulos `.urx`, `std/*.urx` y assets empaquetados dentro.

---

### Qué admite cada forma

| | `run` / `bundle` | `build --web` | `build --node` |
|---|---|---|---|
| Lenguaje | Completo | Completo; las tareas de `paralelo` corren una tras otra | Igual que en la web |
| Funciones nativas | Todas | Sin `fs`, `sqlite`, `canal`, `web.serve`, `time.sleep`, la mayor parte de `os` ni puentes | Con `fs`, `os`, `path`, `input` y `time.sleep`; sin `http`, `sqlite`, `canal` ni `web.serve` |

En la web, Umbrix avisa al compilar de las funciones que no existen en el navegador, y puedes rescatarlas con `??`.

### El compilador escrito en Umbrix

La carpeta [`compiler/`](../compiler) contiene un compilador de Umbrix a JavaScript hecho en Umbrix. Es un buen lugar para ver un programa grande, y se compila a sí mismo:

```bash
umbrix run compiler/main.urx compiler/main.urx -o umbrixc.js
node umbrixc.js miprograma.urx -o miprograma.js
```

Lee el programa, sus módulos y sus errores igual que el comando `umbrix`, salvo la revisión de tipos.

### Paquetes

`umbrix add github:usuario/repo` descarga el paquete y `usar "repo"` lo importa. El archivo principal es `lib.urx`, `src/lib.urx`, `repo.urx` o el `entry` de su `umbrix.toml`; con `usar "repo/otro"` importas un archivo concreto. Para pedir una versión escribe su etiqueta: `github:usuario/repo@v1.0`.

`umbrix.lock` anota la versión exacta que se descargó. Guárdalo junto al proyecto: así `umbrix install` baja lo mismo en cualquier equipo. `umbrix actualizar` busca versiones nuevas.

En `umbrix.toml`, el nombre de la izquierda es el que usas al importar:

```toml
[dependencies]
colores = "github:usuario/umbrix-colores@v1.0"
```

### Encontrar un error paso a paso

`umbrix depurar programa.urx` se detiene en la primera línea y espera tus órdenes:

| Orden | Qué hace |
|---|---|
| Enter o `s` | Ejecuta esta línea y pasa a la siguiente |
| `e` / `f` | Entra en la acción que se llama / sigue hasta salir de ella |
| `d 12` / `c` | Pone un punto en la línea 12 / continúa hasta el próximo punto |
| `v` / `p total + 1` | Muestra las variables / el valor de una expresión |
| `pila` / `q` | Muestra qué acciones se están ejecutando / termina |

No entra en las tareas de `paralelo`.

En VS Code es más cómodo: marca una línea con un clic a la izquierda de su número y pulsa el botón **Depurar** o F5. El programa se detiene ahí y ves sus variables, qué acción llamó a cuál y el valor de cualquier expresión. Con clic derecho en el punto puedes ponerle una condición (`i == 3`) o un mensaje (`van {total}`), que se escribe sin detener el programa. Otros editores pueden usar lo mismo con `umbrix dap`, que habla el protocolo estándar (DAP).

### Archivos dentro de un `bundle`

`umbrix bundle` incluye por sí solo los módulos que importa tu programa. Para otros archivos usa `--asset datos.json`; dentro de la app se leen así:

```umbrix
fijo carpeta = os.env("UMBRIX_BUNDLE_DIR") ?? "."
decir fs.read(path.join(carpeta, "datos.json")) ?? "sin datos"
```

---

## 13. Uso en VS Code

La extensión oficial **`umbrix-lang-1.6.0.vsix`** está incluida en `editors/` y en [GitHub Releases](https://github.com/codezxmax/Umbrix/releases/tag/v1.6.0).

Para instalarla manualmente:

```powershell
code --install-extension editors/umbrix-lang-1.6.0.vsix
```

Qué incluye:

- **Resaltado de sintaxis bilingüe** (español e inglés corto) con paleta azul moderna.
- **Botón ▶ Ejecutar** en la barra superior de cualquier archivo `.urx`.
- **Depurar** con puntos de pausa, variables y expresiones: el botón de al lado, o F5.
- **Errores mientras escribes**, con arreglos de un clic: "¿Quisiste decir...?", importar el módulo que falta o permitir cambios en una variable.
- **Autocompletado en español** de lo que hay en tu programa: variables, acciones con sus parámetros, campos después de un punto, plantillas y módulos `std`, cuyo `usar` se agrega solo.
- **Ir a la definición, buscar usos y cambiar un nombre** en todo el proyecto. El cambio se comprueba antes de hacerlo.
- **Explicaciones al pasar el ratón**, ayuda con los parámetros, esquema del archivo y formato.
- **Icono oficial de Umbrix** para archivos `.urx`.

La extensión usa el programa `umbrix` que tengas instalado; si no está en el PATH, indica su ruta en la opción `umbrix.ruta` de tu equipo. Otros editores compatibles con LSP (Neovim, Helix, Zed, Sublime Text...) obtienen lo mismo si configuras `umbrix lsp` como servidor para los archivos `.urx`.

---

### Programar con un asistente de IA

Los modelos de IA conocen poco Umbrix y tienden a inventar. `umbrix mcp` les da lo que necesitan para acertar: la guía del lenguaje, buscar funciones que existen, revisar lo que escriben y probarlo. Los programas que ejecuta el asistente van aislados, salvo que tú permitas algo con `--permitir`.

En Claude Code:

```bash
claude mcp add umbrix -- umbrix mcp
```

En otros programas (Claude Desktop, Cursor, Windsurf...), en su archivo de configuración:

```json
{ "mcpServers": { "umbrix": { "command": "umbrix", "args": ["mcp", "--carpeta", "/ruta/del/proyecto"] } } }
```

Los proyectos de `umbrix new` traen un `AGENTS.md` con la misma guía. Otras herramientas pueden leer los errores con `--json`, en `check`, `lint`, `test`, `run` y `fmt --revisar`.

---

## 14. Errores Comunes y Soluciones Rápidas

Cada error termina con un código, como `[U0301]`. `umbrix explicar U0301` cuenta qué significa y cómo se arregla.

| Síntoma / Error | Causa | Solución |
|---|---|---|
| Error léxico en comillas simples `'hola'` | Umbrix solo usa comillas dobles | Cambia `'hola'` por `"hola"` |
| Error de interpolación en CSS, JSON o PowerShell | Llaves `{ }` sin escapar dentro de `"..."` | Usa tres comillas simples (`'''...'''`), o escribe `\{` y `\}` |
| `Faltan campos en 'X'` | La estructura se creó sin algún dato | Agrégalo, o dale un valor por defecto en la declaración |
| `A 'segun' le faltan casos` | `segun` no cubre todas las opciones | Agrega los que indica el mensaje, o un caso `_` |
| `El valor puede ser 'nulo'` | El dato puede faltar y no lo has previsto | Compáralo con `nulo`, usa `?.`, o dale un respaldo con `??` |
| `El resultado de ... no cabe en un 'int'` | El número pasa de 9223372036854775807 | Usa `float`, o `std/decimal` si necesitas todas las cifras |
| `'x' está en "a" y también en "b"` | Dos módulos importados comparten ese nombre | Importa uno con alias: `usar "b" como b` |
| `No se puede modificar 'x' porque fue definida con 'fijo'` | Intentaste modificar un `fijo`/`def` | Declárala con `dato`/`var` si necesita mutar |
| No encuentra `std/...` al ejecutar desde otra carpeta | Versión antigua sin stdlib global | Ejecuta `umbrix update` o instala con `Umbrix-Setup-v1.6.0.exe` |
| `ocr`, `pytorch`, `image` o `email` devuelven error | Falta Python o su biblioteca | Instala Python y la biblioteca que dice el error (`rapidocr_onnxruntime`, `torch`, `pillow`) |

---

## Recursos Adicionales

- [Guía rápida de aprendizaje](APRENDER_UMBRIX.md)
- [Especificación formal del lenguaje](UMBRIX_SPEC.md)
- [Referencia HTML generada de los 89 módulos](api.html)
- [Ejemplos ejecutables (`examples/`)](../examples)
- [Licencia MIT](../LICENSE)

Creado por **[codezxmax](https://github.com/codezxmax)**.
