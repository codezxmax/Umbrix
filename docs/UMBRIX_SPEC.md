# Referencia del lenguaje Umbrix

Este documento define qué es un programa Umbrix válido y qué significa. Para aprender el lenguaje empieza por la [guía rápida](APRENDER_UMBRIX.md) o el [manual](MANUAL_COMPLETO.md).

Los programas de [`tests/programas`](../tests/programas) son la parte ejecutable de esta referencia: el intérprete y la versión web deben mostrar lo mismo con cada uno.

## 1. Texto de un programa

Un programa es texto UTF-8, normalmente en un archivo `.urx`. Los saltos de línea separan instrucciones; también puede hacerlo `;`. Después de una `}` no hace falta ninguno de los dos.

- **Comentarios:** `#` hasta el final de la línea, y `###` ... `###` para varias líneas.
- **Nombres:** empiezan con una letra o `_`, y siguen con letras, números o `_`. Se admiten tildes y ñ. Los tipos empiezan con mayúscula.
- **Palabras del lenguaje:** cada una tiene una forma en español y otra corta, equivalentes. No pueden ser nombres de variables, pero sí de campos: `{ en: 1 }`, `punto.en`.

| Español | Corta | Español | Corta | Español | Corta |
|---|---|---|---|---|---|
| `fijo` | `def` | `si` | `when` | `parar` | `stop` |
| `dato` | `var` | `sino` | `else` | `seguir` | `skip` |
| `accion`, `acción` | `act` | `segun`, `según` | `match` | `paralelo` | `spawn` |
| `dar` | `give` | `bucle` | `loop` | `puente` | `bridge` |
| `decir` | `say` | `en` | `in` | `verdadero` | `true` |
| `estructura` | `shape` | `mientras` | `while` | `falso` | `false` |
| `usar` | `use` | `si_falla` | `or` | `nulo` | `null` |

`opciones` (`enum`), `contrato` (`contract`), `intentar` (`try`), `paso` (`step`) y `como` (`as`) solo son especiales en su lugar, así que un programa puede usarlas como nombres.

### Valores escritos

| Valor | Formas |
|---|---|
| Entero | `42`, `1_000_000`, `0xFF`, `0b1010` |
| Decimal | `3.14`, `1e9`, `2.5e-3` |
| Texto | `"hola"`, con escapes `\n` `\t` `\r` `\0` `\"` `\\` `\{` `\}` |
| Texto con valores | `"Total: {precio * 2}"`, `"{precio:.2}"` |
| Varias líneas | `"""..."""` con valores; `'''...'''` tal cual |
| Lista | `[1, 2, 3]` |
| Mapa | `{ nombre: "Ana", "con espacio": 1 }`; `{ nombre }` equivale a `{ nombre: nombre }` |

## 2. Tipos

| Tipo | Contiene |
|---|---|
| `int` | Enteros de 64 bits. Una operación cuyo resultado no cabe es un error, nunca un número equivocado. |
| `float` | Números decimales de 64 bits (IEEE 754). |
| `bool` | `verdadero` o `falso`. |
| `text` | Texto Unicode. Se mide y se recorre por caracteres. No se puede modificar en su lugar. |
| `[T]` | Lista de elementos de tipo `T`. |
| `map` | Pares de clave (texto) y valor, en el orden en que se agregaron. `map<text, int>` dice además de qué tipo son los valores. |
| `accion(A, B) -> R` | Acción que recibe `A` y `B`, y da `R`. `accion` a secas admite cualquiera. |
| `T?` | Un `T` o `nulo`. |
| `bytes` | Datos binarios: una lista de números de 0 a 255 que ocupa un byte por cada uno. |
| `tensor` | Muchos números en una o más dimensiones. No cambia: cada operación crea otro. |
| `void` | Ningún valor: `nulo`. |
| `any` | Cualquier valor, sin revisión. |
| `Nombre` | Una estructura, unas opciones o un contrato declarados. |
| `Nombre<int>` | Una estructura o unas opciones declaradas con tipos (`estructura Nombre<T>`), y los que recibió. |

Las anotaciones son opcionales. Donde no hay, Umbrix deduce el tipo si puede, y si no lo trata como `any`. Un `int` y un `float` se comparan por su valor exacto, y al operarlos entre sí el resultado es `float`. La división de dos `int` descarta los decimales.

Las listas, los mapas y las estructuras se comparten: tras `fijo b = a`, ambos nombres llevan a la misma lista. `fijo` impide cambiar la variable, no el contenido de la lista.

### `nulo`

Solo una variable de tipo `T?` puede ser `nulo`. El verificador exige tratar esa posibilidad antes de usar el valor, y sigue lo que se sabe de cada variable y de cada campo (`self.cabeza`) por todos los caminos del programa:

```umbrix
accion buscar(nombre: text) -> int? => si nombre == "Ana" { 30 } sino { nulo }

fijo edad = buscar("Ana")
si edad != nulo { decir edad + 1 }      # aquí ya es un int
decir buscar("Leo") ?? 0                # respaldo

accion doble(n: int?) -> int {
    si n == nulo { dar 0 }
    dar n * 2                           # y aquí también
}
decir doble(4)
```

Lo que se sabe se olvida cuando el valor pudo cambiar: al asignarle otra cosa, en la vuelta siguiente de un bucle que lo cambia, o al llamar a una acción si alguna del programa lo cambia. En ese caso, guárdalo antes en un `fijo`.

`objeto?.campo` da `nulo` si el objeto es `nulo` o si el mapa no tiene esa clave.

## 3. Variables y alcance

`fijo` declara un nombre que no cambia, y `dato` uno que sí. Un nombre existe desde su declaración hasta el final del bloque `{ }` que la contiene. Un bloque interior puede declarar otra vez el mismo nombre: es otra variable.

Las acciones, estructuras, opciones y contratos se pueden usar en todo su bloque, también antes de la línea donde se escriben. Una acción ve las variables que la rodean y las comparte: si una cambia, todas ven el cambio. Cada vuelta de un bucle tiene sus propias variables.

Las estructuras, las opciones y los contratos no pertenecen a una ejecución del bloque sino al programa: sus acciones y sus valores por defecto solo ven los nombres declarados fuera de cualquier bloque. Dos bloques pueden declarar tipos con el mismo nombre, y son tipos distintos.

```umbrix
accion contador() {
    dato n = 0
    accion subir() -> int {
        n += 1
        dar n
    }
    dar subir
}
fijo c = contador()
c()
decir c()                               # 2

fijo [primero, ...resto] = [1, 2, 3]
fijo { nombre, ...otros } = { nombre: "Ana", edad: 30, ciudad: "Talca" }
decir "{primero} {resto} {nombre} {otros}"
```

## 4. Acciones

```umbrix
accion saludar(nombre: text, signo: text = "!") -> text {
    dar "Hola {nombre}{signo}"
}
accion doble(x: int) -> int => x * 2
accion primero<T>(lista: [T], respaldo: T) -> T => si len(lista) > 0 { lista[0] } sino { respaldo }

decir saludar("Ana")
decir saludar(signo: "?", nombre: "Leo")
decir saludar(...["Eva", "."])
decir primero([7, 8], 0)

fijo sumar = \a, b => a + b
fijo limpiar = \texto {
    fijo t = trim(texto)
    dar si t == "" { "vacío" } sino { t }
}
decir [sumar(1, 2), limpiar("  ")]
```

- Los parámetros con valor por defecto van al final. Ese valor se calcula en cada llamada y puede usar los parámetros anteriores.
- Los argumentos por nombre van después de los demás.
- Una acción que declara `-> T` debe dar un valor por todos los caminos. Sin `dar`, el resultado es `nulo`.
- `<T>` nombra un tipo que cada llamada deduce de sus argumentos. También pueden llevarlo las acciones de una estructura. Al usar la acción como valor, sin llamarla, `T` admite cualquiera.
- `x |> f(a)` equivale a `f(x, a)`. Con `_` se elige el lugar: `x |> f(a, _)`. Puede ir más de una vez, y `x` se calcula una sola.

## 5. Decisiones y bucles

```umbrix
fijo n = 7
si n > 5 { decir "grande" } sino si n > 2 { decir "mediano" } sino { decir "chico" }
fijo clase = si n % 2 == 0 { "par" } sino { "impar" }

bucle 3 { decir "hola" }
bucle i en 0..3 { decir i }              # 0, 1, 2
bucle i en 1..=3 { decir i }             # 1, 2, 3
bucle i en 10..0 paso -5 { decir i }     # 10, 5
bucle clave, valor en { a: 1, b: 2 } { decir "{clave}={valor}" }
bucle mientras falso { }
decir clase
```

`bucle x en` recorre rangos, listas, textos (letra por letra), mapas (sus claves), canales y las estructuras que tengan la acción `siguiente(self)`, hasta que dé `nulo`. Si entre los valores puede haber un `nulo`, la estructura declara `proximo(self)`, que da `[valor]`, o `[]` al terminar. `parar` termina el bucle más cercano, y `seguir` pasa a la vuelta siguiente.

### `segun`

Prueba los casos en orden y usa el primero que coincide:

| Patrón | Coincide con |
|---|---|
| `5`, `"a"`, `Color.Rojo`, `nulo` | Un valor igual |
| `1..10`, `0.0..=4.5` | Un número desde 1 hasta antes de 10, o desde 0 hasta 4,5 inclusive |
| `a \| b` | Cualquiera de los dos |
| `Figura.Circulo(r)` | Esa opción, y nombra sus datos |
| `[x, y]`, `[x, ...resto]` | Una lista con ese largo, o al menos ese |
| `{ tipo: "a", nombre }` | Un mapa o estructura con esas claves |
| `_` | Cualquier valor |
| `patron si condicion` | Lo anterior, solo si además se cumple la condición |

Dentro de otro patrón, un nombre en minúscula recibe el valor que hay en ese lugar. Al usar `segun` como valor, o con unas opciones, deben estar cubiertos todos los casos, también los de adentro: `Figura.Punto(Color.Rojo)` no cubre los puntos de otro color. Si faltan, el error dice cuáles.

## 6. Estructuras, opciones y contratos

```umbrix
contrato Figura {
    accion area(self) -> float
    accion resumen(self) -> text => "Área: {self.area():.1}"
}
estructura Cuadrado: Figura {
    lado: float = 1.0
    accion area(self) -> float => self.lado * self.lado
}
opciones Envio {
    Retiro,
    Domicilio(calle: text, costo: int = 2990)
}

accion costo(e: Envio) -> int => segun e {
    Envio.Retiro => 0
    Envio.Domicilio(_, c) => c
}
decir Cuadrado { lado: 3.0 }.resumen()
decir costo(Envio.Domicilio("Sol 3"))
```

- Al crear una estructura hay que dar todos los campos sin valor por defecto.
- `self` es la estructura sobre la que se llama la acción. Escribirlo como parámetro es opcional.
- Un contrato enumera acciones que la estructura debe tener. Las que traen cuerpo se heredan si la estructura no las declara. El nombre del contrato sirve como tipo.
- Dos estructuras son iguales si son del mismo tipo y sus campos son iguales. Dos opciones, si son la misma con los mismos datos. Las listas y los mapas comparan cada elemento con estas mismas reglas.
- Un campo y una acción de una estructura no pueden llamarse igual.

### Operadores de una estructura

Una estructura define cómo se comporta con los operadores declarando estas acciones:

| Acción | Se usa en |
|---|---|
| `mas`, `menos`, `por`, `entre`, `resto` | `+`, `-`, `*`, `/`, `%` |
| `negar` | `-x` |
| `igual` → `bool` | `==`, `!=`, `segun`, `contains` y `posicion`, también dentro de listas y mapas |
| `comparar` → `int` (negativo, 0 o positivo) | `<`, `<=`, `>`, `>=` y `ordenar` |
| `a_texto` → `text` | `decir`, `text()` y `"{x}"` |
| `con_formato(formato)` → `text` | `"{x:.2}"` |
| `siguiente` → `T?`, o `proximo` → `[T]` | `bucle x en` |

## 7. Errores

Un error detiene la acción actual y las que la llamaron, hasta que alguien lo atiende.

```umbrix
accion retirar(saldo: int, monto: int) -> int {
    si monto > saldo { fallar("Saldo insuficiente") }
    dar saldo - monto
}

decir retirar(100, 500) ?? 0             # respaldo si falla o si es nulo

intentar {
    decir retirar(100, 500)
} si_falla motivo {
    decir "No se pudo: {motivo}"
}

fijo r = intentar(\() => retirar(100, 500))
decir [r.ok, r.error]
```

## 8. Módulos

`usar "ruta"` importa un archivo, relativo al que lo importa, un paquete instalado o un módulo de `std/`. Se ejecuta una sola vez, la primera vez que se importa.

- Cada archivo tiene sus propios nombres. Si tu programa declara una acción con el mismo nombre que una de un módulo, cada archivo sigue usando la suya.
- `usar "std/csv" como csv` deja sus nombres solo a través de `csv`: `csv.csv_parse(...)`. También funciona con tipos y contratos: `modulo.Tipo`. El nombre del módulo no puede ser a la vez el de otra cosa del archivo.
- Las variables de un módulo se pueden leer desde otro archivo, pero solo el módulo puede cambiarlas.
- Los nombres que empiezan con `_` son privados de su archivo.
- Usar un nombre que está en dos módulos importados es un error. Se resuelve con `como`.

### Bibliotecas de otros lenguajes

`usar python "modulo"` y `usar node "modulo"` importan una biblioteca, o un archivo con `"./ruta"`. Siempre quedan detrás de un nombre: el que diga `como`, o el del módulo. Lo que dan es `any`. Los números, textos, listas y mapas cruzan como copias; cualquier otro valor sigue en su lenguaje, y sus campos, llamadas, índices y operadores se piden allá.

`externo "biblioteca" { ... }` declara funciones de C. Cada una es una `accion` con el tipo de todos sus parámetros y sin cuerpo; `= "nombre"` dice cómo se llama en la biblioteca, si es distinto. Los tipos son `int`, `float`, `bool`, `text`, `puntero`, los enteros de tamaño fijo (`int8` a `uint64`), `float32`, y listas de números. `T?` admite un puntero nulo.

```umbrix
externo "libm" {
    accion raiz(x: float) -> float = "sqrt"
}
decir raiz(9.0)
```

## 9. Tareas y canales

`paralelo { ... }` ejecuta el bloque en otro hilo, con una copia de las variables que usa. Como valor, es una tarea cuyo resultado se lee con `esperar`. El programa no termina hasta que acaban todas sus tareas.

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

Los hilos no comparten memoria: los valores que pasan por un canal o que da una tarea son copias. Por eso un programa no puede tener carreras de datos. `canal.crear(n)` hace esperar a quien envía cuando ya hay `n` valores sin recibir.

## 10. Prioridad de los operadores

De mayor a menor. Los de una misma fila se agrupan de izquierda a derecha.

| Operadores |
|---|
| `f(x)`, `x[i]`, `x.campo`, `x?.campo` |
| `-x`, `!x` |
| `*`, `/`, `%` |
| `+`, `-` |
| `..`, `..=` |
| `<`, `<=`, `>`, `>=` |
| `==`, `!=` |
| `&&` |
| `\|\|` |
| `\|>` |
| `??`, `si_falla` |

`+` también une dos textos y dos listas: `[1] + [2]` es una lista nueva, `[1, 2]`. `&&` y `||` solo evalúan el lado derecho si hace falta. `valor["campo"]` lee un campo o un método de una estructura por su nombre. Una llamada `(` o un índice `[` deben empezar en la línea donde termina la expresión; un punto y los demás operadores pueden seguir en la siguiente.

## 11. Gramática

`{ x }` significa cero o más veces, `[ x ]` opcional, y `|` alternativas.

```text
programa    = { instruccion }
bloque      = "{" { instruccion } "}"
instruccion = variable | accion | estructura | opciones | contrato | importar
            | si | segun | bucle | intentar | asignacion | expresion
            | "dar" [ expresion ] | "decir" expresion | "parar" | "seguir"
            | "paralelo" bloque
variable    = ("fijo" | "dato") destino "=" expresion
destino     = NOMBRE [ ":" tipo ]
            | "{" nombres "}" | "[" nombres "]"
nombres     = [ NOMBRE { "," NOMBRE } ] [ "..." NOMBRE ]
asignacion  = lugar ("=" | "+=" | "-=" | "*=" | "/=" | "%=") expresion
accion      = "accion" NOMBRE [ genericos ] parametros [ "->" tipo ] cuerpo
genericos   = "<" NOMBRE { "," NOMBRE } ">"
parametros  = "(" [ parametro { "," parametro } ] ")"
parametro   = NOMBRE [ ":" tipo ] [ "=" expresion ]
cuerpo      = "=>" expresion | bloque
estructura  = "estructura" NOMBRE [ genericos ] [ ":" contratos ]
              "{" { parametro [ "," ] | accion } "}"
contratos   = NOMBRE [ "." NOMBRE ] { "," NOMBRE [ "." NOMBRE ] }
opciones    = "opciones" NOMBRE [ genericos ] "{" { NOMBRE [ parametros ] [ "," ] } "}"
contrato    = "contrato" NOMBRE "{" { "accion" NOMBRE [ genericos ] parametros [ "->" tipo ] [ cuerpo ] } "}"
importar    = "usar" TEXTO [ "como" NOMBRE ]
si          = "si" expresion rama [ "sino" ( si | rama ) ]
rama        = "=>" instruccion | bloque
segun       = "segun" expresion "{" { patron [ "si" expresion ] "=>" ( instruccion | bloque ) [ "," ] } "}"
bucle       = "bucle" ( expresion | "mientras" expresion | NOMBRE [ "," NOMBRE ] "en" expresion ) bloque
intentar    = "intentar" bloque "si_falla" [ NOMBRE ] bloque
lambda      = "\" [ sueltos | "(" [ sueltos ] ")" ] ( "=>" expresion | bloque )
sueltos     = NOMBRE { "," NOMBRE }
tipo        = ( NOMBRE [ "." NOMBRE ] [ "<" tipo { "," tipo } ">" ] | "[" tipo "]" | "accion" [ "(" [ tipo { "," tipo } ] ")" [ "->" tipo ] ] ) [ "?" ]
```

Cuando `si` y `segun` se usan como valor, cada rama lleva una sola expresión.
