# Umbrix para asistentes de IA

Umbrix (`.urx`) es un lenguaje de programación con palabras en español. **No es Python ni JavaScript**: usa llaves, tiene tipos, y las funciones reciben el valor en vez de ir después de un punto. Esta guía contiene todo lo necesario para escribirlo bien. Cada ejemplo se ejecuta en las pruebas de Umbrix, y lo que sigue a `# =>` es lo que muestra.

(EN: Umbrix is a Spanish-keyword language. Read this whole file before writing code: every example runs as shown.)

## Cómo trabajar

1. Escribe el programa y revísalo: `umbrix check programa.urx --json`. No supongas que está bien.
2. Cada error trae `codigo`, `linea`, `columna`, `mensaje`, `ayuda` y, a menudo, `arreglos` con el cambio exacto. `umbrix explicar U0301` da la página de un código.
3. ¿Existe una función para algo? `umbrix explicar "leer un csv"` busca por significado; `umbrix explicar std/csv` da un módulo entero. No inventes nombres.
4. Ejecuta con `umbrix run programa.urx`, prueba con `umbrix test` y ordena con `umbrix fmt`. Con `umbrix run --aislado programa.urx` no puede tocar archivos, red, programas ni variables, salvo lo que abra `--permitir=leer:datos,red:ejemplo.cl`.
5. Si recibe datos de otras personas, `umbrix auditar programa.urx` busca por dónde podrían hacer daño y dice cómo cerrarlo.

Estilo: nombres, textos y comentarios en español con sus tildes; `minusculas_con_guion` para variables y acciones, `Mayuscula` para tipos; un comentario `###` al comienzo del archivo que dice para qué es; primero `usar`, después datos y tipos, después acciones y al final lo que se ejecuta.

## Lo que más se confunde

| En otros lenguajes | En Umbrix | Error |
|---|---|---|
| `def f(x):` | `accion f(x) { }` | U0001 |
| `function f(x) { }` | `accion f(x) { }` | U0001 |
| `return x` | `dar x` | U0002 |
| `console.log(x)` | `decir x` | U0003 |
| `let x = 1` | `fijo x = 1` | U0004 |
| `x = 1` | `dato x = 1` | U0004 |
| `if x { }` | `si a { }` | U0005 |
| `si a { } elif b { }` | `si a { } sino si b { }` | U0005 |
| `for i in range(10):` | `bucle i en 0..10 { }` | U0006 |
| `while a { }` | `bucle mientras a { parar }` | U0006 |
| `try { f() } catch (e) { }` | `intentar { f(1) } si_falla e { }` | U0007 |
| `raise ValueError("mal")` | `si b { fallar("mal") }` | U0007 |
| `import math` | `usar "std/math"` | U0008 |
| `class A { }` | `estructura A { }` | U0009 |
| `decir a === b` | `decir a == b` | U0010 |
| `si a and b { }` | `si a && b { }` | U0011 |
| `si not a { }` | `si !a { }` | U0011 |
| `si x in xs { }` | `si contains(xs, x) { }` | U0011 |
| `// nota` | `# nota` | U0012 |
| `decir f"hola {x}"` | `decir "hola {x}"` | U0013 |
| `decir 'hola'` | `decir "hola"` | U0101 |
| `fijo r = a ? 1 : 2` | `fijo r = si a { 1 } sino { 2 }` | U0014 |
| `fijo g = x => x + 1` | `fijo g = \x => x + 1` | U0015 |
| `x++` | `x += 1` | U0016 |
| `si a:` | `si a { }` | U0017 |
| `decir xs[0:2]` | `decir cortar(xs, 0, 2)` | U0018 |
| `decir [y * 2 for y in xs]` | `decir map(xs, \y => y * 2)` | U0018 |
| `xs.append(4)` | `push(xs, 4)` | U0019 |
| `decir xs.length` | `decir len(xs)` | U0019 |
| `decir True` | `decir verdadero` | U0020 |
| `decir None` | `decir nulo` | U0020 |
| `bucle 3 { break }` | `bucle 3 { parar }` | U0020 |
| `decir new A(1)` | `decir A { }` | U0021 |

Trampas sin error, que cambian el resultado:

- `or` **no** es «o»: es la forma corta de `si_falla`, un respaldo. Usa `||`.
- `def` es la forma corta de `fijo` (una variable), no declara funciones.
- `7 / 2` con dos `int` da `3`. Para decimales: `7 / 2.0`.
- `print(x)` no pasa de línea. Usa `decir`.
- Las listas y los mapas se comparten: tras `fijo b = a`, cambiar `b` cambia `a`. Para copiar: `[...a]` o `{ ...a }`.
- `ordenar`, `reverse`, `map`, `filter` y `replace` dan un valor nuevo; `push`, `pop` y `quitar` cambian el que reciben.

## Variables, tipos y texto

```umbrix
fijo nombre = "Ana"              # no cambia
dato edad: int = 30              # puede cambiar; el tipo es opcional
edad += 1
fijo activa = verdadero          # bool: verdadero o falso
fijo precio = 1234.5             # float
decir "{nombre} tiene {edad}"    # => Ana tiene 31
decir "{precio:.2} {7:03} {0.25:%}"    # => 1234.50 007 25%
decir "{1234567:miles}"          # => 1.234.567
decir "Una llave: \{ y una comilla: \""               # => Una llave: { y una comilla: "
decir 7 / 2                      # => 3
decir 7 / 2.0                    # => 3.5
decir 7 % 3                      # => 1
decir int("42") + 1              # => 43
decir text(5) + "!"              # => 5!
decir int("x") ?? 0              # => 0
decir type_of(3.5)               # => float
```

Tipos: `int`, `float`, `bool`, `text`, `[T]` (lista), `map` (o `map<text, int>` si todos sus valores son de un tipo), `accion(A) -> B`, `T?` (puede ser `nulo`), `void`, `any`, y los que declares. Umbrix nunca convierte solo: `"a" + 5` es un error, y una condición tiene que ser `bool` (`si len(xs) > 0`, no `si len(xs)`).

```umbrix
fijo aviso = """
    Hola {upper("ana")}:
      la sangría común se quita.
    """
decir aviso
fijo css = '''body { color: red }'''     # tal cual, sin mirar las llaves
decir css                                # => body { color: red }
decir len("año")                         # => 3
decir "año"[0]                           # => a
decir split("a,b,c", ",")                # => [a, b, c]
decir join(["a", "b"], "-")              # => a-b
decir replace("casa", "a", "o")          # => coso
decir trim("  x  ") + upper("y")         # => xY
decir contains("hola", "ol")             # => true
decir starts_with("hola", "ho")          # => true
decir cortar("Umbrix", 0, 3)             # => Umb
decir cortar("Umbrix", -2)               # => ix
```

## Listas y mapas

```umbrix
fijo xs = [3, 1, 2]
push(xs, 5)
decir xs                                 # => [3, 1, 2, 5]
decir xs[0] + xs[len(xs) - 1]            # => 8
decir xs[9] ?? "no hay"                  # => no hay
decir ordenar(xs)                        # => [1, 2, 3, 5]
decir ordenar_por(xs, \x => -x)          # => [5, 3, 2, 1]
decir cortar(xs, 1, 3)                   # => [1, 2]
decir [...xs, 9]                         # => [3, 1, 2, 5, 9]
decir contains(xs, 2)                    # => true
decir posicion(xs, 2)                    # => 2
decir quitar(xs, 0)                      # => 3
decir sum(xs)                            # => 8
decir reducir(xs, 1, \total, x => total * x)          # => 10
decir xs |> filter(\x => x > 1) |> map(\x => x * 10)  # => [20, 50]
fijo [primero, ...resto] = xs
decir "{primero} y {resto}"              # => 1 y [2, 5]
```

`x |> f(a)` es `f(x, a)`: el valor de la izquierda entra como primer argumento, o donde esté `_`. Las listas no se suman con `+`: usa `[...a, ...b]`.

```umbrix
fijo persona: map = { nombre: "Ana", edad: 30 }
persona.ciudad = "Talca"                 # agrega una clave
persona["código postal"] = 346
decir persona.nombre                     # => Ana
decir persona["telefono"] ?? "sin dato"  # => sin dato
decir contains(persona, "edad")          # => true
quitar(persona, "código postal")
decir claves(persona)                    # => [nombre, edad, ciudad]
decir valores(persona)                   # => [Ana, 30, Talca]
bucle clave, valor en { a: 1, b: 2 } { decir "{clave}={valor}" }
fijo { nombre, ...otros } = persona
decir otros                              # => { edad: 30, ciudad: Talca }
decir { ...persona, edad: 31 }.edad      # => 31
```

Las claves son siempre texto. Leer una clave que no existe es un error: usa `??`.

## Decisiones

```umbrix
fijo nota = 5.5
si nota >= 6 {
    decir "muy bien"
} sino si nota >= 4 {
    decir "aprobada"                     # => aprobada
} sino {
    decir "reprobada"
}
fijo clase = si nota >= 4 { "sí" } sino { "no" }
decir clase                              # => sí
si nota > 5 && !(nota > 7) || falso => decir "bien"    # => bien
```

`segun` elige por el valor y su forma. Al usarlo como valor deben estar cubiertos todos los casos.

```umbrix
accion describir(x: any) -> text => segun x {
    0 => "cero"
    1..=9 => "una cifra"
    10 | 20 | 30 => "decena redonda"
    "hola" => "saludo"
    [] => "lista vacía"
    [a, b] => "un par: {a} y {b}"
    [a, ...resto] => "empieza con {a} y siguen {len(resto)}"
    { tipo: "circulo", radio } => "círculo de {radio}"
    _ si type_of(x) == "int" => "otro entero"
    _ => "otra cosa"
}
decir describir(7)                       # => una cifra
decir describir([1, 2])                  # => un par: 1 y 2
decir describir([1, 2, 3])               # => empieza con 1 y siguen 2
decir describir({ tipo: "circulo", radio: 4 })    # => círculo de 4
decir describir(99)                      # => otro entero
```

## Bucles

```umbrix
bucle 2 { print("hola ") }
decir "fin"                              # => hola hola fin
bucle i en 0..3 { print("{i} ") }        # sin incluir el 3
bucle i en 1..=3 { print("{i} ") }       # incluye el 3
bucle i en 10..0 paso -5 { print("{i} ") }
decir "fin"                              # => 0 1 2 1 2 3 10 5 fin
bucle i, letra en ["a", "b"] { decir "{i}:{letra}" }    # => 0:a
dato n = 0
bucle mientras verdadero {
    n += 1
    si n == 2 { seguir }                 # pasa a la vuelta siguiente
    si n > 3 { parar }                   # termina el bucle
}
decir n                                  # => 4
```

## Acciones

```umbrix
accion saludar(nombre: text, signo: text = "!") -> text {
    dar "Hola {nombre}{signo}"
}
accion doble(n: int) -> int => n * 2     # una sola expresión
decir saludar("Ana")                     # => Hola Ana!
decir saludar(signo: "?", nombre: "Leo") # => Hola Leo?
decir 5 |> doble |> doble                # => 20
fijo sumar = \a, b => a + b              # acción sin nombre
decir sumar(2, 3)                        # => 5
fijo limpiar = \t {
    fijo corto = trim(t)
    dar si corto == "" { "vacío" } sino { corto }
}
decir limpiar("  ")                      # => vacío
accion aplicar(f: accion(int) -> int, veces: int) -> int {
    dato r = 1
    bucle veces { r = f(r) }
    dar r
}
decir aplicar(\x => x * 3, 4)            # => 81
accion primero<T>(lista: [T], respaldo: T) -> T => lista[0] ?? respaldo
decir primero([], 7)                     # => 7
```

Una acción que declara `-> T` debe dar un valor por todos los caminos. Sin `dar`, da `nulo`. Las acciones ven y pueden cambiar los `dato` que las rodean, y se pueden llamar antes de la línea donde se escriben. No hay `async`: todo espera solo.

## Valores que pueden faltar

Solo un tipo `T?` admite `nulo`, y hay que tratar esa posibilidad antes de usar el valor.

```umbrix
estructura Persona { nombre: text, jefe: Persona? = nulo }
accion buscar(id: int) -> Persona? => si id == 1 { Persona { nombre: "Ana" } } sino { nulo }
fijo p = buscar(1)
si p != nulo { decir p.nombre }          # => Ana
decir buscar(2)?.nombre ?? "nadie"       # => nadie
accion largo(t: text?) -> int {
    si t == nulo { dar 0 }
    dar len(t)                           # aquí ya es text
}
decir largo(nulo)                        # => 0
```

`a ?? b` y `a si_falla b` dan `b` cuando `a` es `nulo` **o falla**.

## Errores

```umbrix
accion retirar(saldo: int, monto: int) -> int {
    si monto > saldo { fallar("Saldo insuficiente: hay {saldo}") }
    dar saldo - monto
}
intentar {
    decir retirar(100, 500)
} si_falla motivo {
    decir "No se pudo. {motivo}"         # => No se pudo. Saldo insuficiente: hay 100
}
decir retirar(100, 500) ?? 0             # => 0
fijo r = intentar(\() => retirar(100, 30))
decir "{r.ok} {r.valor}"                 # => true 70
```

`motivo` es un `text`. No hay tipos de error ni `finally`. Escribe mensajes que digan qué hacer.

## Tipos propios

```umbrix
contrato Figura {
    accion area(self) -> float
    accion resumen(self) -> text => "Área: {self.area():.1}"
}
estructura Cuadrado: Figura {
    lado: float = 1.0
    accion area(self) -> float => self.lado * self.lado
    accion crecer(self, cuanto: float) { self.lado += cuanto }
}
fijo c = Cuadrado { lado: 2.0 }
c.crecer(1.0)
decir c.resumen()                        # => Área: 9.0
decir c == Cuadrado { lado: 3.0 }        # => true

estructura Dinero {
    monto: int
    accion mas(self, otro: Dinero) -> Dinero => Dinero { monto: self.monto + otro.monto }
    accion comparar(self, otro: Dinero) -> int => self.monto - otro.monto
    accion a_texto(self) -> text => "${self.monto:miles}"
}
decir Dinero { monto: 1500 } + Dinero { monto: 500 }    # => $2.000
```

No hay constructores, herencia ni `new`: se crea con sus campos entre llaves. Dentro de una acción de la estructura los campos se leen con `self.`. Operadores: `mas`, `menos`, `por`, `entre`, `resto`, `negar`, `igual`, `comparar`, `a_texto`, y `siguiente` para `bucle`.

```umbrix
opciones Pago { Efectivo, Tarjeta(numero: text, cuotas: int = 1) }
accion detalle(p: Pago) -> text => segun p {
    Pago.Efectivo => "efectivo"
    Pago.Tarjeta(_, 1) => "tarjeta al contado"
    Pago.Tarjeta(n, cuotas) => "tarjeta {cortar(n, -4)} en {cuotas} cuotas"
}
decir detalle(Pago.Tarjeta("1234567812345678", 3))    # => tarjeta 5678 en 3 cuotas
decir detalle(Pago.Efectivo)             # => efectivo

estructura Pila<T> {
    elementos: [T] = []
    accion meter(self, x: T) { push(self.elementos, x) }
}
fijo turnos: Pila<int> = Pila {}
turnos.meter(3)                          # turnos.meter("tres") sería un error
decir turnos.elementos                   # => [3]
```

## Módulos

`usar "ruta"` importa un archivo `.urx` cercano, un paquete o un módulo de `std/`, y trae **todos** sus nombres. Con `como` quedan detrás de un punto. Lo que empieza con `_` es privado. Las variables de un módulo solo las cambia el módulo.

```umbrix
usar "std/text"
usar "std/estadistica" como est
decir capitalizar("ana")                 # => Ana
decir est.media([1, 2, 3, 4])            # => 2.5
```

`math`, `fs`, `path`, `json`, `time`, `crypto`, `regex`, `http`, `web`, `os`, `sqlite`, `canal` y `bits` están siempre, sin `usar`.

Las bibliotecas de otros lenguajes también se usan como módulos, si están instalados:

```umbrix revisar
usar python "statistics" como est
usar node "path" como ruta
externo "libm" { accion raiz(x: float) -> float = "sqrt" }

decir est.mean([1, 2, 3, 6])
decir ruta.basename("/a/b.txt")
decir raiz(2.0)
```

`umbrix add python:numpy` agrega una al proyecto. `umbrix convertir programa.py` pasa a Umbrix un programa de Python, JavaScript o TypeScript, y `umbrix convertir programa.urx` lo pasa a Python; lo que no sabe convertir queda con `# REVISAR`.

## Archivos, datos y fechas

```umbrix
usar "std/csv"
usar "std/datetime"

fijo carpeta = "datos_prueba"
fs.mkdir(carpeta)
fijo ruta = path.join(carpeta, "notas.json")
fs.write(ruta, json.stringify([{ nombre: "Ana", nota: 6.5 }]))
fijo notas = json.parse(fs.read(ruta)) ?? []
decir notas[0].nombre                    # => Ana
bucle archivo en fs.list(carpeta) { decir archivo.name }    # => notas.json
decir fs.read("no_existe.txt") ?? "sin archivo"             # => sin archivo
fs.remove_dir(carpeta, verdadero)

fijo filas = csv_parse("nombre,edad\nAna,30\nLeo,25")
decir filas[1].nombre                    # => Leo
decir int(filas[0].edad) + 1             # => 31
decir fecha_sumar("2026-12-25", 7)       # => 2027-01-01
decir time.format(time.parse("2026-12-25"), "DD/MM/YYYY")    # => 25/12/2026
```

Para guardar sin riesgo de dejar un archivo a medias usa `fs.replace`. Lo que llega de afuera (JSON, CSV, `input`) es `any` o `text`: revísalo antes de usarlo.

## Programas de terminal

```umbrix revisar
usar "std/argumentos"

fijo pedido = argumentos("saludar", "Saluda a una persona.")
    .posicional("nombre", "A quién se saluda")
    .opcion("veces", "Cuántas veces", corta: "n", defecto: 1)
    .bandera("mayusculas", "Saluda gritando", corta: "m")
    .leer()
bucle pedido.veces {
    fijo saludo = "Hola {pedido.nombre}"
    decir si pedido.mayusculas { upper(saludo) } sino { saludo }
}
fijo edad = int(input("¿Tu edad? ")) ?? 0
si edad < 18 { os.exit(1) }
```

`os.args()` da los argumentos sin interpretar, `os.env("CLAVE") ?? ""` una variable de entorno y `comando"git status".ejecutar()`, de `std/comando`, ejecuta otro programa y da `{ codigo, salida, error }`.

## Servidor web y peticiones

```umbrix revisar
usar "std/web"
usar "std/router"
usar "std/formulario"
usar "std/html"

fijo registro = formulario({ nombre: campo_texto(2, 60), edad: campo_entero(18, 120) })
fijo r = router_nuevo()
router_get(r, "/hola", \req => web.html(html"<h1>Hola, {req.query.nombre ?? "tú"}</h1>"))
router_get(r, "/personas/:id", \req => web.json({ id: int(req.params.id) ?? 0 }))
router_post(r, "/personas", \req {
    fijo datos = registro.revisar(json.parse(req.body) ?? {})
    si !datos.ok { dar con_codigo(web.json({ errores: datos.errores }), 400) }
    dar web.json({ creada: datos.datos.nombre })
})
router_iniciar(r, 8080)
```

`req` tiene `method`, `path`, `query`, `params`, `headers`, `cookies`, `ip`, `body`, y si viene de un formulario HTML, `form` y `files`. Una ruta da un texto o lo que dan `web.html`, `web.json`, `web.status(404, "...")` o `web.file`. Las páginas se arman siempre con la etiqueta `html"..."`, que cuida cada valor. `web.serve(8080, rutas, { obreros: 4 })` atiende varias peticiones a la vez, cada obrero con su copia de las variables; `max_mb`, `cors`, `proxy` y `direccion: "0.0.0.0"` son las otras opciones.

```umbrix revisar
fijo r = http.request("POST", "https://ejemplo.com/api", {
    headers: { Authorization: "Bearer {os.env("CLAVE") ?? ""}" },
    body: { pregunta: "hola" },
    timeout: 20
}) ?? { ok: falso, status: 0, body: "" }
si r.ok { decir json.parse(r.body) } sino { decir "Respondió {r.status}" }
```

`http.get(url)` y `http.post(url, datos)` dan solo el texto. Fallan si no hay conexión, pero no por un 404.

Para una API que habla JSON es mejor `std/api`: arma y lee los datos, insiste si está ocupada y no muestra la clave.

```umbrix revisar
usar "std/api"

fijo notas = api("https://api.ejemplo.com/v1", { clave_de: "NOTAS_CLAVE" })    # nombre de la variable de entorno
decir notas.get("/notas", { pagina: 1 })
notas.post("/notas", { titulo: "Hola" })
decir notas.get(api_ruta("/personas/\{id\}", { id: "a/b" }))                   # el valor va escapado
bucle nota en notas.todas("/notas", maximo: 200) { decir nota.titulo }          # junta las páginas
```

`umbrix api openapi.json -o cliente.urx` escribe el cliente completo de una API. También hay `std/github` y `std/mensajes` (Telegram, Discord, Slack).

## Base de datos

`std/tabla` guarda en SQLite sin escribir SQL. Para escribirlo está la etiqueta `sql"..."`, de `std/sql`: cada valor viaja aparte de la consulta.

```umbrix
usar "std/tabla"
usar "std/sql"
fijo bd = base_datos("tienda_prueba.sqlite")
fijo clientes = bd.tabla("clientes", { nombre: "text", correo: "text unico", edad: "int?" })
fijo ana = clientes.crear({ nombre: "Ana", correo: "ana@ejemplo.com" })
ana.edad = 30
clientes.guardar(ana)
decir clientes.donde("edad", ">=", 18).orden("nombre").todos()[0].nombre    # => Ana
fijo minimo = 18
decir sql"SELECT count(*) AS n FROM clientes WHERE edad > {minimo}".consultar("tienda_prueba.sqlite")[0].n    # => 1
fs.remove("tienda_prueba.sqlite")
```

## Varias cosas a la vez

`paralelo { }` ejecuta el bloque en otro hilo con una **copia** de las variables, y su resultado se lee con `esperar`. Para pasar valores entre tareas hay canales.

```umbrix
fijo tareas = map([1, 2, 3], \n => paralelo { dar n * n })
decir esperar(tareas)                    # => [1, 4, 9]
fijo c = canal.crear()
fijo obrero = paralelo {
    dato total = 0
    bucle n en c { total += n }
    dar total
}
bucle n en 1..=4 { canal.enviar(c, n) }
canal.cerrar(c)
decir esperar(obrero)                    # => 10
```

## Pruebas

Van en `tests/` o en archivos `algo_test.urx`, y se ejecutan con `umbrix test`.

```umbrix
usar "std/test"
accion mitad(n: int) -> float {
    si n < 0 { fallar("No puede ser negativo") }
    dar n / 2.0
}
test_igual("la mitad de 5", mitad(5), 2.5)
test_verdad("es positiva", mitad(4) > 0)
test_falla("no acepta negativos", \() => mitad(-1), "negativo")
test_resumen()                           # siempre al final
```

## Inteligencia artificial

`std/ai` habla con varios servicios de la misma forma (`openai`, `anthropic`, `gemini`, `ollama` o `compatible`), y `std/agente` deja que el modelo use acciones del programa. **La persona elige el servicio y el modelo**: no los escribas tú. La clave se lee del entorno.

```umbrix revisar
usar "std/ai"
usar "std/agente"
usar "std/embeddings"

fijo modelo = os.env("IA_MODELO") ?? fallar("Define IA_MODELO con el modelo que quieras usar")
fijo ia = ia_conectar(os.env("IA_SERVICIO") ?? "ollama", modelo, { limite_tokens: 50000 })
decir ia_preguntar(ia, "Resume en una frase qué es un decreto", sistema: "Responde en español")

fijo charla = ia_conversar(ia, "Eres un profesor paciente")     # recuerda lo anterior
charla.preguntar("¿Qué es un número primo?", al_recibir: \trozo => print(trozo))

fijo ficha = ia_estructurada(ia, "Ana tiene 30 años", { nombre: "text", edad: "int?", animo: "uno de: bien, mal, no se sabe" })
decir ficha.nombre                       # los datos ya vienen revisados

accion stock(producto: text) -> int => 3
accion encargar(producto: text, cantidad: int) -> text => "Pedido"
fijo ayudante = agente(ia, "Ayudas en una bodega.")
    .herramienta("Unidades que quedan de un producto", stock)
    .herramienta("Encarga unidades", encargar, cambia: verdadero)
    .confirmar(agente_confirmar_en_terminal)
fijo r = ayudante.responder("¿Queda harina?")
decir r.texto

fijo biblioteca = indice_documentos("documentos.sqlite")        # busca por palabras, sin modelo
biblioteca.agregar("manual.md", fs.read("manual.md"))
decir ia_preguntar(ia, "{biblioteca.contexto("cambiar la clave")}\n\n¿Cómo cambio la clave?")
```

Lo que responde un modelo es texto de otra persona: a una página va con `html"..."`, a una consulta con `sql"..."`, y nunca a `puente`.

## Seguridad

Un valor entra en HTML, en SQL o en la orden de otro programa **solo** con su etiqueta, que recibe aparte lo fijo y los valores. Nunca lo pongas en un texto común:

```umbrix
usar "std/html"
usar "std/sql"
usar "std/comando"

fijo nombre = "<b>Ana</b>'; DROP TABLE t"
decir html"<p>{nombre}</p>"
fijo consulta = sql"SELECT {nombre} AS n"
decir consulta.texto                          # => SELECT ? AS n
decir consulta.consultar("prueba.sqlite")[0].n == nombre    # => true
decir len(comando"echo {nombre}".argumentos)  # => 1
fs.remove("prueba.sqlite")
```

- **HTML**: `html"..."`. Una lista de `html"..."` se une sola: `html"<ul>{map(xs, \x => html"<li>{x}</li>")}</ul>"`.
- **SQL**: `sql"...".consultar(db)` da las filas y `.ejecutar(db)` cuántas cambió. O `std/tabla`.
- **Otros programas**: `comando"git log -- {archivo}".ejecutar()` da `{ codigo, salida, error }`. En el código de `puente` no va ningún dato.
- **Claves**: `os.env("CLAVE")`, nunca en el código. Contraseñas con `crypto.hash_password`.
- **Rutas**: `ruta_segura(carpeta, nombre)` de `std/web` antes de abrir un archivo que pidió otra persona.
- **Azar para claves**: `crypto.random_hex(16)`, no `math.random`.

## La respuesta de `--json`

`check`, `lint`, `test`, `run` y `fmt --revisar` aceptan `--json`. Es una línea: en la salida normal, salvo en `run --json archivo.urx`, donde la salida es del programa y la respuesta es la última línea de la salida de errores (si lo detuvo `--tiempo` o `--memoria` no la hay, y termina con código 124 o 137).

```json
{"esquema":1,"orden":"check","ok":false,"errores":[{"codigo":"U0301","gravedad":"error",
 "clase":"Error de tipos","mensaje":"Identificador no definido 'totl'","ayuda":"¿Quisiste decir 'total'?",
 "archivo":"src/main.urx","linea":2,"columna":7,"fin_linea":2,"fin_columna":11,
 "arreglos":[{"titulo":"Cambiar por 'total'","archivo":"src/main.urx",
  "cambios":[{"linea":2,"columna":7,"fin_linea":2,"fin_columna":11,"texto":"total"}]}]}]}
```

Las líneas y columnas empiezan en 1 y cuentan letras; el final no se incluye. `gravedad` es `error` o `aviso` (los de `lint`). Los errores al ejecutar pueden traer `llamadas`: la ruta de acciones hasta ahí. `test` agrega `archivos`, `correctos` y `fallas`; `fmt`, `por_formatear`. Con más de 200 errores se dan los primeros, y `omitidos` dice cuántos faltan. Los campos pueden aumentar, pero no cambian de significado sin cambiar `esquema`.
