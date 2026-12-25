# Los errores de Umbrix, uno por uno

Lo muestra `umbrix explicar U0301`. Cada página tiene: qué significa, un ejemplo que da ese
error, el mismo corregido y por qué es así. Las pruebas ejecutan todos los ejemplos.

Después de `mal` o `bien` puede ir: `lint` (se revisa con `umbrix lint`), `revisar` (solo se
revisa, no se ejecuta) o `archivo=nombre.urx` (otro archivo del mismo ejemplo).

## U0001 — Una acción se declara con `accion`

Otros lenguajes usan `def`, `function`, `func` o `fn`. En Umbrix la palabra es `accion` (o `act`, su forma corta), y el cuerpo va entre llaves o después de `=>`.

```mal
def saludar(nombre):
    print("Hola " + nombre)
```

```bien
accion saludar(nombre: text) {
    decir "Hola {nombre}"
}
saludar("Ana")
```

`def` existe en Umbrix, pero es la forma corta de `fijo`: `def x = 1` declara una variable.

## U0002 — El resultado se entrega con `dar`

`return` no existe en Umbrix. Una acción entrega su resultado con `dar`.

```mal
accion doble(n: int) -> int {
    return n * 2
}
```

```bien
accion doble(n: int) -> int {
    dar n * 2
}
decir doble(4)
```

Si la acción es una sola expresión, no hace falta: `accion doble(n: int) -> int => n * 2`.

## U0003 — Para mostrar algo se usa `decir`

`decir` muestra un valor y pasa a la línea siguiente. No lleva paréntesis ni comas: los valores se ponen dentro del texto con `{...}`.

```mal
fijo total = 5
console.log("Total:", total)
```

```bien
fijo total = 5
decir "Total: {total}"
```

También existe `print(x)`, que muestra sin pasar a la línea siguiente. Casi siempre se quiere `decir`.

## U0004 — Una variable se declara con `fijo` o `dato`

La primera vez que aparece una variable lleva `fijo` (su valor no cambia) o `dato` (puede cambiar). Después se escribe sola.

```mal
contador = 0
contador = contador + 1
```

```bien
dato contador = 0
contador = contador + 1
decir contador
```

Así, un nombre mal escrito es un error y no una variable nueva que nadie quería. `let` y `const` no existen, y el tipo va después del nombre: `fijo n: int = 3`.

## U0005 — Las condiciones se escriben con `si`, `sino` y `segun`

`if` es `si`, `else` es `sino`, `elif` o `else if` es `sino si`, y `switch` es `segun`. Los paréntesis no hacen falta y las llaves sí.

```mal
fijo n = 3
si n > 5 { decir "grande" } elif n > 2 { decir "mediano" }
```

```bien
fijo n = 3
si n > 5 { decir "grande" } sino si n > 2 { decir "mediano" } sino { decir "chico" }
```

`si` también da un valor: `fijo clase = si n > 5 { "grande" } sino { "chico" }`.

## U0006 — Para repetir se usa `bucle`

Hay una sola palabra para repetir: `bucle 3 { }` repite un número de veces, `bucle x en lista { }` recorre algo y `bucle mientras condición { }` sigue mientras se cumpla.

```mal
for i in range(3):
    decir i
```

```bien
bucle i en 0..3 {
    decir i
}
```

`0..3` llega hasta 2, igual que `range(3)`. Para incluir el final se escribe `0..=3`. Se sale con `parar` y se pasa a la vuelta siguiente con `seguir`.

## U0007 — Los errores se atienden con `intentar` y `si_falla`

`try/except` y `try/catch` son `intentar { } si_falla motivo { }`, donde `motivo` es el texto del error. Para producir uno se usa `fallar("mensaje")`.

```mal
try:
    decir int("x")
except ValueError as e:
    decir e
```

```bien
intentar {
    decir int("x")
} si_falla motivo {
    decir motivo
}
```

Cuando solo se quiere otro valor, basta un respaldo: `int("x") ?? 0`.

## U0008 — Los módulos se importan con `usar`

`import`, `from` y `require` son `usar`, con la ruta entre comillas.

```mal
import math
```

```bien
usar "std/estadistica" como est
decir est.media([1, 2, 3])
```

Todos los nombres del módulo quedan disponibles; con `como` quedan detrás de un punto. Las funciones incluidas, como `math.sqrt` o `json.parse`, no necesitan `usar`.

## U0009 — Los tipos propios son `estructura`, `opciones` y `contrato`

Una clase es una `estructura`: sus campos y sus acciones. Una interfaz es un `contrato`, y una enumeración son `opciones`.

```mal
class Perro {
    nombre: text
}
```

```bien
estructura Perro {
    nombre: text
    accion ladrar(self) -> text => "{self.nombre}: guau"
}
decir Perro { nombre: "Toby" }.ladrar()
```

No hay herencia ni constructores: se crea dando los campos entre llaves, y un campo puede tener valor por defecto.

## U0010 — Para comparar se usan `==` y `!=`

`===`, `!==` y `<>` no existen.

```mal
si 1 === 1 { decir "iguales" }
```

```bien
si 1 == 1 { decir "iguales" }
```

`==` nunca convierte los valores: `1 == "1"` es falso. Las listas, los mapas y las estructuras se comparan por su contenido.

## U0011 — Las condiciones se unen con `&&`, `||` y `!`

`and`, `or`, `not`, `is` e `in` no son operadores de Umbrix. Para saber si algo está en una lista, un texto o un mapa está `contains(donde, que)`.

```mal
fijo edad = 20
si edad > 18 and edad < 65 { decir "adulto" }
```

```bien
fijo edad = 20
si edad > 18 && edad < 65 { decir "adulto" }
si !contains([1, 2, 3], edad) { decir "no está" }
```

Cuidado: `or` sí existe, pero es la forma corta de `si_falla` (un respaldo cuando algo falla o es `nulo`), no un «o».

## U0012 — Los comentarios empiezan con `#`

`//`, `/* */` y `--` no son comentarios. Para varias líneas se usa `###` al comienzo y al final.

```mal
// saluda
decir "Hola"
```

```bien
# saluda
decir "Hola"
###
  Esto también
  es un comentario.
###
```

`//` tampoco es la división entera: con dos `int`, `7 / 2` ya da `3`.

## U0013 — Los textos van entre comillas dobles, sin letras delante

Todo texto entre `"` ya muestra los valores que tiene entre llaves: no hacen falta `f"..."` ni `` `...` ``, y no lleva `$`.

```mal
fijo nombre = "Ana"
decir f"Hola {nombre}"
```

```bien
fijo nombre = "Ana"
decir "Hola {nombre}"
decir "Una llave tal cual: \{ \}"
```

`"""` permite varias líneas con valores, y `'''` varias líneas tal cual, sin mirar las llaves: sirve para CSS o JSON.

## U0014 — Un valor según una condición empieza con `si`

`condición ? a : b` y `a if condición else b` se escriben con `si` y `sino`, que también dan un valor.

```mal
fijo edad = 20
fijo tipo = edad >= 18 ? "adulto" : "menor"
```

```bien
fijo edad = 20
fijo tipo = si edad >= 18 { "adulto" } sino { "menor" }
decir tipo
```

## U0015 — Una acción sin nombre empieza con `\`

`lambda x: ...`, `x => ...` y `function(x) { ... }` se escriben con una barra invertida delante, sin paréntesis.

```mal
decir map([1, 2, 3], x => x * 2)
```

```bien
decir map([1, 2, 3], \x => x * 2)
decir reducir([1, 2, 3], 0, \total, x => total + x)
fijo hola = \() => "sin datos"
decir hola()
```

Con varias instrucciones lleva llaves y `dar`: `\x { fijo y = x + 1; dar y * 2 }`.

## U0016 — No hay `++`, `--` ni `**`

Para sumar uno se escribe `+= 1`, y una potencia es `math.pow(base, exponente)`.

```mal
dato i = 0
i++
```

```bien
dato i = 0
i += 1
decir math.pow(2, 10)
```

## U0017 — Los bloques van entre llaves

Umbrix no usa `:` ni la sangría para saber qué hay dentro de un bloque, ni palabras como `then` o `end`: abre con `{` y cierra con `}`.

```mal
si 1 < 2:
    decir "sí"
```

```bien
si 1 < 2 {
    decir "sí"
}
```

La sangría es solo para las personas. `umbrix fmt` la ordena.

## U0018 — Las partes de una lista se sacan con `cortar`

`xs[1:3]`, `xs[-1]` y `[f(x) for x in xs]` son costumbres de Python. En Umbrix son acciones: `cortar`, `map` y `filter`.

```mal
fijo xs = [1, 2, 3, 4]
decir xs[1:3]
```

```bien
fijo xs = [1, 2, 3, 4]
decir cortar(xs, 1, 3)
decir xs[len(xs) - 1]
decir xs |> filter(\x => x > 2) |> map(\x => x * 10)
```

En `cortar` los números negativos sí cuentan desde el final: `cortar(xs, -2)` da los dos últimos.

## U0019 — Las acciones reciben el valor, no van después de un punto

Los textos, las listas y los mapas no tienen acciones propias: `xs.append(3)` se escribe `push(xs, 3)`, y `texto.length` es `len(texto)`.

```mal
fijo xs = [1, 2]
xs.append(3)
```

```bien
fijo xs = [1, 2]
push(xs, 3)
decir len(xs)
decir "hola" |> upper |> split("")
```

Para encadenar se usa `|>`, que pone el valor de la izquierda como primer argumento. Solo las estructuras tienen acciones propias después de un punto.

## U0020 — Aquí se llama de otra forma

Ese nombre es de otro lenguaje. Los más comunes: `True` es `verdadero`, `None` es `nulo`, `str` es `text`, `break` es `parar`, `sorted` es `ordenar`.

```mal
fijo listo = True
decir str(5)
```

```bien
fijo listo = verdadero
decir text(5)
```

`true`, `false` y `null`, en minúscula, sí existen: son las formas cortas.

## U0021 — Una estructura se crea sin `new`

Se escribe el nombre y los campos entre llaves. Tampoco hace falta `await`: las acciones siempre esperan su resultado.

```mal
estructura Punto { x: int, y: int }
fijo p = new Punto(1, 2)
```

```bien
estructura Punto { x: int, y: int }
fijo p = Punto { x: 1, y: 2 }
decir p.x
```

Escribir el nombre de cada campo evita darlos en el orden equivocado.

## U0022 — Varios valores juntos son una lista

Umbrix no tiene tuplas. Se dan y se reciben listas, entre corchetes.

```mal
accion limites() => 1, 10
fijo menor, mayor = 1, 10
```

```bien
accion limites() -> [int] => [1, 10]
fijo [menor, mayor] = limites()
decir "{menor} a {mayor}"
```

Si los valores significan cosas distintas, un mapa o una estructura se leen mejor: `fijo { nombre, edad } = persona`.

## U0023 — Esa instrucción no existe en Umbrix

Son de otros lenguajes, y aquí se hacen de otra forma: `with open(...)` es `fs.read(ruta)`; `pass` es un bloque vacío `{ }`; `del mapa["x"]` es `quitar(mapa, "x")`; `global` no hace falta, porque una acción ya ve y cambia los `dato` que la rodean; `assert` está en `std/test`; y en lugar de `yield` se da una lista, o una estructura con la acción `siguiente(self)`.

```mal
fijo m = { a: 1, b: 2 }
del m["a"]
```

```bien
fijo m = { a: 1, b: 2 }
quitar(m, "a")
decir m
```

## U0101 — Comillas simples

Los textos van entre comillas dobles.

```mal
decir 'hola'
```

```bien
decir "hola"
```

Tres comillas simples sí sirven: `'''...'''` guarda varias líneas exactamente como están escritas, con sus llaves.

## U0102 — Un texto sin cerrar

Falta la comilla que cierra el texto antes de que termine la línea.

```mal
decir "Hola
decir "Chao"
```

```bien
decir "Hola"
decir """
    Un texto de
    varias líneas
    """
```

Un texto entre `"` termina en su misma línea, así que el error se encuentra donde ocurre y no al final del archivo.

## U0103 — Una combinación con `\` que no existe

Después de `\` dentro de un texto solo pueden ir `n` (línea nueva), `t` (tabulación), `r`, `0`, `"`, `\`, `{` y `}`.

```mal
decir "C:\datos\juan"
```

```bien
decir "C:\\datos\\juan"
decir '''C:\datos\juan'''
```

En rutas de archivos conviene `/`, que también funciona en Windows.

## U0104 — Una `{` sin cerrar dentro de un texto

Dentro de un texto, `{` empieza un valor. Falta la `}` que lo termina, o esa llave era parte del texto.

```mal
decir "nombre: {nombre"
```

```bien
fijo nombre = "Ana"
decir "nombre: {nombre}"
decir "una llave: \{"
decir '''body { color: red }'''
```

## U0105 — Un comentario `###` sin cerrar

Los comentarios de varias líneas empiezan y terminan con `###`.

```mal
### Este programa saluda
decir "Hola"
```

```bien
### Este programa saluda ###
decir "Hola"
```

Para una sola línea basta un `#`.

## U0106 — Un signo que Umbrix no usa

Hay un carácter que no significa nada fuera de un texto. A veces llega al copiar desde un documento, como las comillas inclinadas “ ”.

```mal
fijo precio = 100€
```

```bien
fijo precio = 100
decir "{precio}€"
```

## U0107 — Un número mal escrito

Un número no puede tener letras pegadas, ni un nombre empezar con un número.

```mal
fijo 2do = "Ana"
```

```bien
fijo segundo = "Ana"
fijo color = 0xFF
fijo millon = 1_000_000
decir [segundo, color, millon]
```

## U0108 — Un número demasiado grande

Un `int` llega hasta 9223372036854775807.

```mal
fijo estrellas = 100000000000000000000000
```

```bien
usar "std/grande"
fijo aproximado = 1e23
decir aproximado
```

Con decimales (`float`) caben números mucho mayores, aunque redondeados. Para enteros exactos de cualquier tamaño está `std/grande`.

## U0200 — Aquí iba otra cosa

El programa no se puede leer: en ese lugar hacía falta el signo que dice el mensaje. Muchas veces lo que sobra o falta está justo antes.

```mal
accion doble(n: int => n * 2
```

```bien
accion doble(n: int) => n * 2
decir doble(3)
```

## U0201 — Falta una `}`

El archivo terminó y quedó un bloque abierto. El error se marca al final, pero la llave que falta puede ir mucho antes.

```mal
si 1 < 2 {
    decir "sí"
```

```bien
si 1 < 2 {
    decir "sí"
}
```

`umbrix fmt` ayuda a encontrarla: la sangría muestra qué quedó dentro de qué.

## U0202 — Sobra algo, o falta algo antes

En una línea va una sola instrucción. Lo que sigue no puede ser parte de ella.

```mal
fijo total = 5
decir "Total:" total
```

```bien
fijo total = 5
decir "Total: {total}"
fijo a = 1; fijo b = 2
decir a + b
```

Para poner dos instrucciones en la misma línea se separan con `;`.

## U0203 — Una expresión que no se entiende

Ahí tenía que empezar un valor: un número, un texto, un nombre, una lista... y hay otra cosa. Suele pasar cuando queda un operador suelto.

```mal
decir 3 +
```

```bien
decir 3 + 4
```

## U0204 — Una palabra del lenguaje usada como nombre

Las palabras de Umbrix, en español o en su forma corta, no pueden ser nombres de variables ni de acciones: `fijo`, `dato`, `dar`, `en`, `si`, `in`, `act`...

```mal
fijo dato = 3
```

```bien
fijo mi_dato = 3
decir mi_dato
decir { dato: 3 }.dato
```

Sí pueden ser claves de un mapa o campos de una estructura.

## U0205 — Falta un nombre

Ahí iba un nombre: el de una variable, una acción, un parámetro o un campo.

```mal
fijo = 5
```

```bien
fijo edad = 5
decir edad
```

Un nombre empieza con una letra o `_`, y sigue con letras, números o `_`. Se admiten tildes y ñ.

## U0206 — Falta un tipo

Después de `:` o de `->` va un tipo: `int`, `float`, `text`, `bool`, `map`, `any`, una lista como `[int]`, o el nombre de una estructura.

```mal
accion doble(n: 5) => n
```

```bien
accion doble(n: int = 5) => n * 2
decir doble()
```

Los tipos se pueden omitir. El valor por defecto va después de `=`.

## U0207 — Un `si` que da un valor necesita `sino`

Al usar `si` como valor, tiene que haber uno en todos los casos.

```mal
fijo edad = 20
fijo tipo = si edad >= 18 { "adulto" }
```

```bien
fijo edad = 20
fijo tipo = si edad >= 18 { "adulto" } sino { "menor" }
decir tipo
```

Si de verdad puede no haber valor, dilo: `sino { nulo }`.

## U0208 — A eso no se le puede dar un valor

A la izquierda de `=` va una variable, una posición `lista[i]` o un campo `persona.nombre`. Con `+=` y los demás, tampoco puede haber llamadas a acciones.

```mal
dato total = 0
total + 1 = 5
```

```bien
dato total = 0
total = 5 - 1
decir total
```

## U0209 — Un nombre repetido

Dos parámetros, dos campos, dos argumentos o dos opciones se llaman igual, y no se sabría cuál es cuál.

```mal
accion sumar(a: int, a: int) => a + a
```

```bien
accion sumar(a: int, b: int) => a + b
decir sumar(1, 2)
```

## U0210 — Los parámetros con valor por defecto van al final

Si un parámetro tiene valor por defecto, los que siguen también deben tenerlo.

```mal
accion saludar(signo: text = "!", nombre: text) => "Hola {nombre}{signo}"
```

```bien
accion saludar(nombre: text, signo: text = "!") => "Hola {nombre}{signo}"
decir saludar("Ana")
```

Los argumentos se reparten en orden, y así se sabe cuáles se omitieron.

## U0211 — Los argumentos con nombre van al final

Primero van los argumentos en orden y después los que llevan nombre.

```mal
accion saludar(nombre: text, signo: text) => "Hola {nombre}{signo}"
decir saludar(signo: "!", "Ana")
```

```bien
accion saludar(nombre: text, signo: text) => "Hola {nombre}{signo}"
decir saludar("Ana", signo: "!")
decir saludar(signo: "!", nombre: "Ana")
```

## U0212 — Las alternativas de un caso nombran cosas distintas

En `a | b => ...`, lo que sigue usa los nombres que recibe el caso, así que las dos alternativas deben dar los mismos.

```mal
segun [1, 2] {
    [1, x] | [y, 1] => decir "uno"
    _ => decir "nada"
}
```

```bien
segun [1, 2] {
    [1, x] | [x, 1] => decir "uno y {x}"
    _ => decir "nada"
}
```

## U0213 — Eso no puede ser un caso de `segun`

Un caso es un valor, un rango, una opción con sus datos, una lista, un mapa o `_`. En una lista, `...resto` solo va al final.

```mal
segun [1, 2, 3] {
    [...resto, 3] => decir resto
    _ => decir "otra cosa"
}
```

```bien
segun [1, 2, 3] {
    [primero, ...resto] => decir "{primero} y {resto}"
    _ => decir "otra cosa"
}
```

Para una condición más complicada se agrega `si`: `[a, b] si a > b => ...`.

## U0214 — Demasiados niveles

Hay cientos de paréntesis o bloques unos dentro de otros. Ese código no lo escribe una persona, y leerlo entero agotaría la memoria. Divídelo en acciones o guarda partes en variables.

## U0215 — Un formato que no existe

Después de `:` dentro de `{...}` va un formato: `.2` (decimales), `miles` (separador de miles), `05` (ceros), `>10`, `<10` o `^10` (alinear).

```mal
fijo precio = 1234.5
decir "{precio:dinero}"
```

```bien
fijo precio = 1234.5
decir "{precio:.2} {precio:miles}"
```

Si `:` era parte de un cálculo, ponlo entre paréntesis.

## U0216 — `usar` necesita una ruta entre comillas

La ruta de un módulo es un texto.

```mal
usar std/math
```

```bien
usar "std/math"
decir factorial(5)
```

## U0217 — `_` fuera de lugar

`_` es el lugar del valor en `|>`, y «cualquier otro» en `segun`. En otra parte no significa nada.

```mal
decir _ + 1
```

```bien
accion restar(a: int, b: int) => a - b
10 |> restar(100, _) |> decir
```

## U0218 — `...` o un argumento con nombre fuera de lugar

`...lista` reparte los elementos dentro de otra lista, un mapa o una llamada: `[...a, 3]`, `{ ...m, x: 1 }`, `f(...datos)`. Y `nombre: valor` solo va en una llamada o en un mapa: `f(alto: 3)`.

## U0219 — `parar` o `seguir` fuera de un bucle

Esas palabras hablan del `bucle` que las contiene. Una acción dentro del bucle ya está fuera de él.

```mal
bucle 3 {
    fijo f = \() { parar }
    f()
}
```

```bien
bucle i en 0..3 {
    si i == 1 { parar }
    decir i
}
```

Para salir antes de una acción se usa `dar`.

## U0220 — Esa declaración de C no es correcta

`externo` dice qué funciones de una biblioteca de C se van a usar, con el tipo de cada dato. Va fuera de cualquier bloque, y los tipos son `int`, `float`, `text`, `bool`, `puntero` y los que miden los bytes, como `int32`. Una función de C no puede dar una lista: da un `puntero`, o llena la lista que recibe.

```mal
externo "libm" {
    accion cos(x: double) -> double
}
```

```bien revisar
externo "libm" {
    accion cos(x: float) -> float
}
```

## U0301 — Un nombre que no existe

Se usa algo que no está declarado. Puede estar mal escrito, faltar un `usar`, o haberse declarado dentro de otro bloque.

```mal
fijo precio = 100
decir precoi
```

```bien
fijo precio = 100
decir precio
```

Un nombre existe desde su declaración hasta el final del bloque `{ }` que la contiene.

## U0302 — Se cambia una variable que no existe

A la izquierda de `=` hay un nombre sin declarar, parecido a otro que sí existe.

```mal
dato total = 0
totla = 5
```

```bien
dato total = 0
total = 5
decir total
```

Para declararla, la primera vez lleva `fijo` o `dato`.

## U0303 — Se cambia algo declarado con `fijo`

`fijo` promete que el nombre siempre vale lo mismo. Si tiene que cambiar, se declara con `dato`.

```mal
fijo intentos = 0
intentos += 1
```

```bien
dato intentos = 0
intentos += 1
decir intentos
```

`fijo` cuida el nombre, no lo que hay dentro: a una lista declarada con `fijo` se le puede hacer `push`.

## U0304 — No se encuentra el módulo

No hay un archivo en esa ruta. Se busca junto al archivo que lo usa, entre los paquetes instalados y, si empieza con `std/`, en la librería.

```mal
usar "std/matematicas"
```

```bien
usar "std/math"
decir factorial(4)
```

La extensión `.urx` se puede omitir. Los paquetes se agregan con `umbrix add`.

## U0305 — No se puede leer el módulo

El archivo existe, pero no se pudo abrir: no hay permiso, o no es texto UTF-8. Guárdalo como UTF-8 desde el editor.

## U0306 — El mismo nombre en dos módulos

Dos módulos importados tienen algo con ese nombre, y no se sabe cuál quieres.

```mal archivo=perros.urx
accion sonido() => "guau"
```

```mal archivo=gatos.urx
accion sonido() => "miau"
```

```mal
usar "perros"
usar "gatos"
decir sonido()
```

```bien archivo=perros.urx
accion sonido() => "guau"
```

```bien archivo=gatos.urx
accion sonido() => "miau"
```

```bien
usar "perros"
usar "gatos" como gatos
decir sonido()
decir gatos.sonido()
```

## U0307 — El módulo no tiene eso

El módulo se importó con `como`, pero no tiene nada con ese nombre, o es privado porque empieza con `_`.

```mal
usar "std/math" como m
decir m.factoriales(4)
```

```bien
usar "std/math" como m
decir m.factorial(4)
```

`umbrix guia-ia` lista los módulos, y el editor muestra lo que tiene cada uno al escribir el punto.

## U0308 — El nombre de un módulo no es un valor

Un módulo importado con `como` solo sirve para llegar a lo que contiene, y su nombre no se puede usar para otra cosa en el mismo archivo.

```mal
usar "std/math" como m
decir m
```

```bien
usar "std/math" como m
decir m.factorial(3)
```

## U0309 — Un módulo cuida sus variables

Las variables de un módulo se pueden leer desde otro archivo, pero solo el módulo puede cambiarlas.

```mal archivo=cuenta.urx
dato total = 0
```

```mal
usar "cuenta" como cuenta
cuenta.total = 5
```

```bien archivo=cuenta.urx
dato total = 0
accion sumar(n: int) { total += n }
```

```bien
usar "cuenta" como cuenta
cuenta.sumar(5)
decir cuenta.total
```

Así, para saber por qué cambió algo basta mirar un archivo.

## U0310 — Esa función no existe

El módulo incluido en Umbrix, como `math`, `fs` o `json`, no tiene una función con ese nombre.

```mal
decir math.raiz(16)
```

```bien
decir math.sqrt(16)
```

El mensaje dice las que hay, o la más parecida.

## U0311 — Ese tipo no existe

Los tipos son `int`, `float`, `text`, `bool`, `map`, `any`, `void`, listas como `[text]`, y los que declara el programa.

```mal
accion saludar(nombre: string) => "Hola {nombre}"
```

```bien
accion saludar(nombre: text) => "Hola {nombre}"
decir saludar("Ana")
```

## U0312 — Esa estructura no existe

Se quiere crear una estructura que nadie declaró, o que está en un módulo sin importar.

```mal
fijo p = Persona { nombre: "Ana" }
```

```bien
estructura Persona { nombre: text }
fijo p = Persona { nombre: "Ana" }
decir p.nombre
```

Si solo quieres juntar datos, un mapa no necesita declaración: `{ nombre: "Ana" }`.

## U0313 — Una estructura no es un valor

El nombre de una estructura sirve para crearla o como tipo, no como si fuera un valor.

```mal
estructura Punto { x: int }
decir Punto
```

```bien
estructura Punto { x: int }
decir Punto { x: 1 }
```

## U0314 — Desde una estructura no se ve esa variable

Las acciones de una estructura solo ven lo declarado fuera de cualquier bloque, porque la estructura es de todo el programa y no de ese bloque.

```mal
accion crear() {
    fijo base = 10
    estructura Caja { v: int, accion total(self) => self.v + base }
    dar Caja { v: 1 }.total()
}
decir crear()
```

```bien
fijo base = 10
estructura Caja { v: int, accion total(self) => self.v + base }
decir Caja { v: 1 }.total()
```

## U0315 — No se cambia lo que viene con Umbrix

`math`, `json` y los demás módulos incluidos son iguales en todos los programas.

```mal
math.pi = 3
```

```bien
fijo mi_pi = 3
decir mi_pi
```

## U0316 — Una variable usada antes de tiempo

Una acción usó una variable cuya declaración todavía no se ejecutaba. Las acciones se pueden llamar antes de la línea donde se escriben, pero las variables no tienen valor hasta la suya.

```mal
accion prueba() {
    accion ver() => limite
    decir ver()
    fijo limite = 10
}
prueba()
```

```bien
accion prueba() {
    fijo limite = 10
    accion ver() => limite
    decir ver()
}
prueba()
```

## U0317 — Tipos de más o de menos entre `<` y `>`

Lo que va entre `<` y `>` son los tipos que recibe una estructura, unas opciones o `map`, y tienen que ser tantos como declaró.

```mal
estructura Caja<T> { valor: T }
fijo c: Caja<int, text> = Caja { valor: 1 }
```

```bien
estructura Caja<T> { valor: T }
fijo c: Caja<int> = Caja { valor: 1 }
decir c.valor + 1
```

`map` recibe dos, y el primero es siempre `text`: `map<text, int>`. Los demás tipos no llevan ninguno.

## U0401 — Leer un campo de algo que puede ser `nulo`

El valor puede faltar, y `nulo` no tiene campos.

```mal
estructura Persona { nombre: text }
accion buscar(id: int) -> Persona? => si id == 1 { Persona { nombre: "Ana" } } sino { nulo }
decir buscar(2).nombre
```

```bien
estructura Persona { nombre: text }
accion buscar(id: int) -> Persona? => si id == 1 { Persona { nombre: "Ana" } } sino { nulo }
decir buscar(2)?.nombre ?? "no está"
fijo p = buscar(1)
si p != nulo { decir p.nombre }
```

`?.` da `nulo` en vez de fallar, y `??` pone un respaldo. Después de compararlo con `nulo`, Umbrix ya sabe que hay un valor.

## U0402 — Una posición de algo que puede ser `nulo`

La lista, el texto o el mapa puede faltar.

```mal
accion notas() -> [int]? => nulo
decir notas()[0]
```

```bien
accion notas() -> [int]? => nulo
fijo hay = notas() ?? []
decir si len(hay) > 0 { hay[0] } sino { "sin notas" }
```

## U0403 — Llamar a algo que puede ser `nulo`

La acción puede faltar, por ejemplo si es un parámetro opcional.

```mal
fijo avisar: accion(text)? = nulo
avisar("listo")
```

```bien
fijo avisar: accion(text)? = nulo
si avisar != nulo { avisar("listo") }
```

Un parámetro opcional también puede tener por defecto una acción que no hace nada.

## U0404 — La acción puede terminar sin dar nada

La acción promete un resultado con `->`, pero hay un camino que llega al final sin `dar`.

```mal
accion signo(n: int) -> text {
    si n > 0 { dar "positivo" }
    si n < 0 { dar "negativo" }
}
```

```bien
accion signo(n: int) -> text {
    si n > 0 { dar "positivo" }
    si n < 0 { dar "negativo" }
    dar "cero"
}
decir signo(0)
```

Si a veces no hay resultado, dilo en el tipo: `-> text?`.

## U0501 — El valor no es del tipo de la variable

La variable tiene un tipo escrito y el valor es de otro.

```mal
fijo edad: int = "20"
```

```bien
fijo edad: int = int("20")
decir edad + 1
```

`text(x)`, `int(x)` y `float(x)` convierten. Umbrix nunca lo hace por su cuenta, para que `"2" + 3` no dé una sorpresa.

## U0502 — Una variable no cambia de tipo

La variable empezó con un tipo y se le quiere dar un valor de otro.

```mal
dato total = 0
total = "cinco"
```

```bien
dato total = 0
total = 5
dato promedio = 0.0
promedio = total / 2.0
decir promedio
```

Si va a tener decimales, empieza con `0.0`. Si de verdad puede ser cualquier cosa, declara `dato x: any = 0`.

## U0503 — La lista o el mapa es de otro tipo

Todos los elementos de una lista `[int]`, y todos los valores de un `map<text, int>`, son `int`.

```mal
fijo notas: [int] = [5, 6]
notas[0] = "siete"
```

```bien
fijo notas: [int] = [5, 6]
notas[0] = 7
fijo precios: map<text, int> = { pan: 1200 }
precios.leche = 900
decir "{notas} {precios}"
```

Para mezclar tipos declara `[any]`, o `map` a secas.

## U0504 — El campo espera otro tipo

El campo de la estructura se declaró con un tipo y se le da otro.

```mal
estructura Producto { nombre: text, precio: int }
fijo p = Producto { nombre: "Pan", precio: "1200" }
```

```bien
estructura Producto { nombre: text, precio: int }
fijo p = Producto { nombre: "Pan", precio: 1200 }
decir p.precio * 2
```

## U0505 — La acción da otro tipo

Lo que se entrega con `dar` no es del tipo que promete `->`.

```mal
accion mitad(n: int) -> int => n / 2.0
```

```bien
accion mitad(n: int) -> float => n / 2.0
decir mitad(5)
```

Cambia el tipo prometido o convierte el resultado, por ejemplo con `int(x)`.

## U0506 — El argumento es de otro tipo

La acción pide un tipo y recibe otro.

```mal
accion doble(n: int) -> int => n * 2
decir doble("4")
```

```bien
accion doble(n: int) -> int => n * 2
decir doble(int("4"))
```

Lo que se lee con `input()` siempre es texto: conviértelo con `int(...)` o `float(...)`.

## U0507 — Faltan o sobran argumentos

La acción se llama con más o menos valores de los que recibe.

```mal
accion sumar(a: int, b: int) => a + b
decir sumar(1)
```

```bien
accion sumar(a: int, b: int = 10) => a + b
decir sumar(1)
decir sumar(1, 2)
```

Un parámetro con valor por defecto se puede omitir.

## U0508 — Un argumento con un nombre que no existe

Al dar un argumento por su nombre, tiene que ser el de un parámetro, y solo una vez.

```mal
accion caja(ancho: int, alto: int) => ancho * alto
decir caja(ancho: 2, largo: 3)
```

```bien
accion caja(ancho: int, alto: int) => ancho * alto
decir caja(ancho: 2, alto: 3)
```

## U0509 — El valor por defecto es de otro tipo

El valor por defecto de un parámetro o de un campo tiene que ser del tipo declarado.

```mal
accion saludar(veces: int = "una") => veces
```

```bien
accion saludar(veces: int = 1) => veces
decir saludar()
```

## U0510 — Esa operación no va entre esos tipos

Los números se operan con números. Los textos solo se unen con textos.

```mal
decir "Total: " + 5
```

```bien
decir "Total: {5}"
decir "Total: " + text(5)
```

Dentro de un texto, `{...}` convierte cualquier valor.

## U0511 — No se pueden comparar

`<`, `<=`, `>` y `>=` comparan números con números y textos con textos.

```mal
decir "10" > 9
```

```bien
decir int("10") > 9
decir "10" == "9"
```

`==` sí acepta tipos distintos: simplemente son diferentes. Una estructura se puede ordenar si declara `accion comparar(self, otro) -> int`.

## U0512 — La condición no es verdadero o falso

Una condición tiene que ser `bool`. Umbrix no trata a `0`, `""` o `[]` como falsos.

```mal
fijo nombres = ["Ana"]
si len(nombres) { decir "hay" }
```

```bien
fijo nombres = ["Ana"]
si len(nombres) > 0 { decir "hay" }
```

Escribir la comparación deja claro qué se pregunta.

## U0513 — Eso no se puede recorrer

`bucle x en` recorre rangos, listas, textos, mapas, canales y estructuras con la acción `siguiente(self)`.

```mal
bucle i en 5 { decir i }
```

```bien
bucle i en 0..5 { decir i }
```

## U0514 — `bucle N` necesita un entero

Para repetir un número de veces, ese número es un `int`.

```mal
bucle 2.5 { decir "hola" }
```

```bien
bucle 2 { decir "hola" }
bucle int("3") { decir "chao" }
```

## U0515 — Un rango va entre enteros

`a..b` cuenta de uno en uno, así que sus dos límites son `int`. El `paso` no puede ser 0.

```mal
bucle x en 0.0..1.0 { decir x }
```

```bien
bucle i en 0..10 paso 5 { decir i / 10.0 }
```

## U0516 — Eso no es una acción

Los paréntesis después de un valor lo llaman, y ese valor no es una acción.

```mal
fijo total = 5
decir total(2)
```

```bien
fijo total = 5
decir total * 2
```

Pasa también al tapar una acción con una variable del mismo nombre.

## U0517 — Eso no tiene posiciones

Los corchetes leen una posición de una lista o un texto, con un `int`, o una clave de un mapa, con un `text`.

```mal
fijo xs = ["a", "b"]
decir xs["0"]
```

```bien
fijo xs = ["a", "b"]
decir xs[0]
decir { a: 1 }["a"]
```

## U0518 — Eso no tiene campos

Solo las estructuras, los mapas y los módulos tienen algo después de un punto.

```mal
fijo n = 5
decir n.doble
```

```bien
fijo n = 5
decir n * 2
decir { doble: n * 2 }.doble
```

Las acciones para números, textos y listas reciben el valor: `len(texto)`.

## U0519 — Eso no se puede repartir

`fijo [a, b] = ...` reparte una lista, y `fijo { a, b } = ...` un mapa o una estructura.

```mal
fijo [a, b] = 12
```

```bien
fijo [a, b] = [1, 2]
fijo { nombre } = { nombre: "Ana" }
decir "{a} {b} {nombre}"
```

## U0520 — Ese signo no va con ese valor

`-x` es para números y `!x` para `bool`.

```mal
decir -"5"
```

```bien
decir -5
decir -int("5")
```

## U0521 — `...` espera otra cosa

`...` reparte una lista dentro de una lista o de una llamada, y un mapa dentro de un mapa.

```mal
fijo n = 5
decir [1, ...n]
```

```bien
fijo n = [5, 6]
decir [1, ...n]
decir { a: 1, ...{ b: 2 } }
```

## U0522 — El código de `puente` es un texto

`puente` ejecuta código de otro lenguaje, que se escribe como texto.

```mal
fijo r = puente python 5
```

```bien revisar
fijo r = puente python "print(5)"
decir r
```

Nunca armes ese código con datos de otras personas: se ejecutarían. Pásalos con las acciones de `std/interop`.

## U0523 — Un texto no se cambia por partes

Los textos no se modifican: se crea otro.

```mal
dato palabra = "gato"
palabra[0] = "p"
```

```bien
dato palabra = "gato"
palabra = "p" + cortar(palabra, 1)
decir palabra
decir replace("gato", "g", "p")
```

## U0524 — Ese texto con etiqueta no se puede armar

En `html"<p>{nombre}</p>"` la etiqueta es una acción que recibe dos listas: las partes fijas del texto y los valores que van entre medio.

```mal
accion grito(texto: text) -> text => upper(texto)
decir grito"hola {1 + 1}"
```

```bien
accion grito(partes: [text], valores: [any]) -> text {
    dato salida = partes[0]
    bucle i, valor en valores { salida += upper("{valor}") + partes[i + 1] }
    dar salida
}
fijo nombre = "Ana"
decir grito"Hola {nombre}"
```

Para HTML, SQL y órdenes del sistema ya existen `html`, `sql` y `comando`, en `std/html`, `std/sql` y `std/comando`.

## U0525 — Los números de un tensor no se cambian uno por uno

Un tensor no cambia nunca: cada operación crea otro. Así varias tareas pueden usar el mismo a la vez, y se calcula mucho más rápido con todos los números juntos.

```mal
fijo t = tensor.crear([1, 2, 3])
t[0] = 9
```

```bien
fijo numeros = [1, 2, 3]
numeros[0] = 9
fijo t = tensor.crear(numeros)
decir t * 2
```

## U0601 — Faltan campos

Al crear una estructura se dan todos los campos que no tienen valor por defecto.

```mal
estructura Persona { nombre: text, edad: int }
fijo p = Persona { nombre: "Ana" }
```

```bien
estructura Persona { nombre: text, edad: int = 0 }
fijo p = Persona { nombre: "Ana" }
decir p
```

## U0602 — La estructura no tiene ese campo

El campo no está declarado, o está mal escrito.

```mal
estructura Persona { nombre: text }
fijo p = Persona { nombre: "Ana" }
decir p.nonbre
```

```bien
estructura Persona { nombre: text }
fijo p = Persona { nombre: "Ana" }
decir p.nombre
```

A una estructura no se le agregan campos después de crearla. Para eso está `map`.

## U0603 — Esa opción no existe

El conjunto de `opciones` no tiene ese caso.

```mal
opciones Color { Rojo, Verde }
decir Color.Azul
```

```bien
opciones Color { Rojo, Verde, Azul }
decir Color.Azul
```

## U0604 — La opción lleva otros datos

Una opción se crea, y se reconoce en `segun`, con la cantidad de datos con que se declaró.

```mal
opciones Figura { Circulo(radio: float), Punto }
segun Figura.Circulo(2.0) {
    Figura.Circulo(r, color) => decir r
    Figura.Punto => decir "punto"
}
```

```bien
opciones Figura { Circulo(radio: float), Punto }
segun Figura.Circulo(2.0) {
    Figura.Circulo(r) => decir r
    Figura.Punto => decir "punto"
}
```

Para un dato que no interesa se escribe `_`.

## U0605 — Quedan casos sin atender

`segun` tiene que decir qué hacer con todos los valores posibles si da un valor o si elige entre `opciones`.

```mal
opciones Estado { Listo, Pendiente, Fallido }
accion ver(e: Estado) -> text => segun e {
    Estado.Listo => "bien"
    Estado.Pendiente => "espera"
}
```

```bien
opciones Estado { Listo, Pendiente, Fallido }
accion ver(e: Estado) -> text => segun e {
    Estado.Listo => "bien"
    Estado.Pendiente => "espera"
    Estado.Fallido => "mal"
}
decir ver(Estado.Fallido)
```

Al agregar una opción, este error muestra cada lugar que hay que actualizar. `_` atiende todo lo demás.

## U0606 — Un caso que nunca ocurre

El caso es de otro tipo que el valor, así que nunca van a coincidir.

```mal
fijo n = 3
segun n {
    "3" => decir "tres"
    _ => decir "otro"
}
```

```bien
fijo n = 3
segun n {
    3 => decir "tres"
    _ => decir "otro"
}
```

## U0607 — La estructura no cumple el contrato

Un contrato dice qué acciones debe tener la estructura, con qué parámetros y qué dan.

```mal
contrato Figura { accion area(self) -> float }
estructura Cuadrado: Figura { lado: float }
```

```bien
contrato Figura { accion area(self) -> float }
estructura Cuadrado: Figura {
    lado: float
    accion area(self) -> float => self.lado * self.lado
}
decir Cuadrado { lado: 2.0 }.area()
```

## U0608 — Ese contrato no existe

Después de `:` va el nombre de un `contrato` declarado o importado.

```mal
estructura Perro: Animal { nombre: text }
```

```bien
contrato Animal { accion sonido(self) -> text }
estructura Perro: Animal {
    nombre: text
    accion sonido(self) -> text => "guau"
}
decir Perro { nombre: "Toby" }.sonido()
```

Umbrix no tiene herencia: un contrato pide acciones, no hereda campos.

## U0609 — `self` no se reemplaza

`self` es la estructura sobre la que se llamó la acción. Se cambian sus campos, no ella entera.

```mal
estructura Contador {
    n: int = 0
    accion reiniciar(self) { self = Contador {} }
}
Contador {}.reiniciar()
```

```bien
estructura Contador {
    n: int = 0
    accion reiniciar(self) { self.n = 0 }
}
fijo c = Contador { n: 5 }
c.reiniciar()
decir c.n
```

## U0610 — Los datos de una opción no cambian

Para otro valor se crea otra opción.

```mal
opciones Figura { Circulo(radio: float) }
dato f = Figura.Circulo(1.0)
f.radio = 2.0
```

```bien
opciones Figura { Circulo(radio: float) }
dato f = Figura.Circulo(1.0)
f = Figura.Circulo(2.0)
decir f
```

## U0611 — Un campo o una acción repetidos

En una estructura, cada campo y cada acción tiene su propio nombre.

```mal
estructura Caja {
    valor: int
    accion valor(self) => 1
}
```

```bien
estructura Caja {
    valor: int
    accion doble(self) => self.valor * 2
}
decir Caja { valor: 2 }.doble()
```

## U0612 — Una acción especial da otra cosa

`igual` decide si dos estructuras son iguales y da `bool`; `comparar` las ordena y da un `int`: negativo, 0 o positivo.

```mal
estructura Nota {
    v: int
    accion igual(self, otra) => self.v - otra.v
}
decir Nota { v: 1 } == Nota { v: 2 }
```

```bien
estructura Nota {
    v: int
    accion igual(self, otra) -> bool => self.v == otra.v
    accion comparar(self, otra) -> int => self.v - otra.v
}
decir Nota { v: 1 } < Nota { v: 2 }
```

## U0701 — Una variable que nadie usa

Es un aviso de `umbrix lint`. Puede ser un nombre mal escrito más abajo, o código que ya no hace falta.

```mal lint
accion total(precio: int) -> int {
    fijo descuento = 10
    dar precio
}
decir total(100)
```

```bien lint
accion total(precio: int) -> int {
    fijo descuento = 10
    dar precio - descuento
}
decir total(100)
```

Si es a propósito, empieza su nombre con `_`.

## U0702 — Un `dato` que nunca cambia

Es un aviso de `umbrix lint`. Con `fijo` se sabe, sin leer el resto, que ese valor es siempre el mismo.

```mal lint
dato limite = 10
decir limite
```

```bien lint
fijo limite = 10
decir limite
```

## U0703 — Un parámetro sin tipo

Es un aviso de `umbrix lint`. El tipo dice qué se puede pasar, y deja que Umbrix encuentre los errores antes de ejecutar.

```mal lint
accion doble(n) => n * 2
decir doble(2)
```

```bien lint
accion doble(n: int) => n * 2
decir doble(2)
```

Si acepta cualquier cosa, dilo con `any`.

## U0704 — Código que nunca se ejecuta

Es un aviso de `umbrix lint`. Lo que está después de `dar`, `parar`, `seguir` o `fallar` en el mismo bloque no llega a ejecutarse.

```mal lint
accion saludar() -> text {
    dar "hola"
    decir "nunca"
}
decir saludar()
```

```bien lint
accion saludar() -> text {
    decir "ahora sí"
    dar "hola"
}
decir saludar()
```

## U0800 — Un error al ejecutar

Algo que solo se sabe al ejecutar salió mal, y el mensaje dice qué. Se puede atender con `intentar { } si_falla motivo { }`, o con un respaldo: `accion() ?? valor`.

```mal
decir crypto.b64_decode("¿?")
```

```bien
fijo texto = crypto.b64_decode("aG9sYQ==") ?? ""
decir texto
```

## U0801 — El programa se detuvo a propósito

El propio programa, o un módulo de `std`, llamó a `fallar(mensaje)`. El mensaje lo escribió quien hizo esa parte.

```mal
accion retirar(saldo: int, monto: int) -> int {
    si monto > saldo { fallar("Saldo insuficiente") }
    dar saldo - monto
}
decir retirar(100, 500)
```

```bien
accion retirar(saldo: int, monto: int) -> int {
    si monto > saldo { fallar("Saldo insuficiente") }
    dar saldo - monto
}
intentar {
    decir retirar(100, 500)
} si_falla motivo {
    decir "No se pudo: {motivo}"
}
```

Las líneas `en '...', llamada desde` dicen cómo se llegó ahí.

## U0802 — División por cero

No se puede dividir por 0, tampoco para obtener el resto con `%`.

```mal
accion promedio(notas: [int]) => sum(notas) / len(notas)
decir promedio([])
```

```bien
accion promedio(notas: [int]) => si len(notas) == 0 { 0 } sino { sum(notas) / len(notas) }
decir promedio([])
```

## U0803 — El resultado no cabe en un `int`

El cálculo dio un número mayor que 9223372036854775807. Umbrix se detiene en vez de dar un número equivocado.

```mal
dato n = 1
bucle 70 { n = n * 2 }
decir n
```

```bien
dato n = 1.0
bucle 70 { n = n * 2 }
decir n
```

Para enteros exactos sin límite usa `std/grande`, y para dinero `std/decimal`.

## U0804 — La posición no existe

La lista o el texto es más corto. Las posiciones van desde 0 hasta su largo menos 1.

```mal
fijo dias = ["lunes", "martes"]
decir dias[2]
```

```bien
fijo dias = ["lunes", "martes"]
decir dias[1]
decir dias[2] ?? "no hay"
```

`fijo [a, ...resto] = lista` y `bucle x en lista` evitan contar posiciones.

## U0805 — El mapa no tiene esa clave

Se lee una clave que nadie puso.

```mal
fijo persona = json.parse("\{\"nombre\": \"Ana\"\}")
decir persona["edad"]
```

```bien
fijo persona = json.parse("\{\"nombre\": \"Ana\"\}")
decir persona["edad"] ?? 0
si contains(persona, "nombre") { decir persona.nombre }
```

En los datos que llegan de afuera, cualquier clave puede faltar.

## U0806 — La estructura no tiene esa acción

Se descubrió al ejecutar, porque el tipo del valor no se conocía antes. Con tipos en los parámetros se sabría al revisar.

```mal
estructura Perro { nombre: text }
accion hablar(animal) => animal.hablar()
hablar(Perro { nombre: "Toby" })
```

```bien
contrato Animal { accion hablar(self) -> text }
estructura Perro: Animal { nombre: text, accion hablar(self) -> text => "guau" }
accion hablar(animal: Animal) => animal.hablar()
decir hablar(Perro { nombre: "Toby" })
```

## U0807 — La acción se llama a sí misma sin fin

Falta el caso que la detiene, o nunca se llega a él.

```mal
accion factorial(n: int) -> int => n * factorial(n - 1)
decir factorial(5)
```

```bien
accion factorial(n: int) -> int => si n <= 1 { 1 } sino { n * factorial(n - 1) }
decir factorial(5)
```

Para recorrer algo muy largo conviene un `bucle`.

## U0808 — No se puede convertir

El texto no es un número, o el valor no se puede medir o convertir así.

```mal
decir int("doce")
```

```bien
decir int("doce") ?? 0
decir int(" 12 ")
```

Lo que escribe una persona puede ser cualquier cosa: siempre dale un respaldo o vuelve a preguntar.

## U0809 — Ese texto no es JSON

El mensaje dice en qué parte está el problema. En JSON las claves y los textos van entre comillas dobles, y no hay comas al final.

```mal
decir json.parse('''{nombre: "Ana"}''')
```

```bien
decir json.parse('''{"nombre": "Ana"}''')
decir json.parse("esto no") ?? {}
```

## U0810 — Un problema con un archivo

No existe, no hay permiso, o la carpeta no está. El mensaje incluye lo que dijo el sistema.

```mal
decir fs.read("no_existe.txt")
```

```bien
decir fs.read("no_existe.txt") ?? "sin datos"
si fs.exists("no_existe.txt") { decir "está" }
```

Las rutas se cuentan desde la carpeta donde se ejecuta el programa, no desde la del archivo `.urx`.

## U0811 — No se pudo conectar

La dirección no respondió: no hay internet, está mal escrita, o tardó más que `timeout`. Una respuesta como 404 no da este error; está en `status`.

```mal
decir http.get("http://127.0.0.1:1/")
```

```bien
fijo r = http.request("GET", "http://127.0.0.1:1/", { timeout: 5 }) ?? { status: 0 }
decir r.status
```

## U0812 — Falta una variable de entorno

El programa lee un dato del sistema que nadie definió.

```mal
decir os.env("UMBRIX_NO_DEFINIDA")
```

```bien
decir os.env("UMBRIX_NO_DEFINIDA") ?? "valor de prueba"
```

Es la forma correcta de dar claves a un programa: nunca las escribas en el código.

## U0813 — No se pudo iniciar otro programa

`os.run` no encontró el programa: no está instalado o no está en el `PATH`.

```mal
os.run("programa_que_no_existe", [])
```

```bien
fijo r = os.run("programa_que_no_existe", []) ?? { codigo: 1, salida: "" }
decir r.codigo
```

## U0814 — Falló el código de otro lenguaje

El programa de `puente`, o la biblioteca de `usar python "..."` y `usar js "..."`, terminó con un error, que está en el mensaje. También pasa si ese lenguaje o esa biblioteca no están instalados: el mensaje dice cómo instalarlos.

```mal
fijo r = puente cobol "DISPLAY 1"
```

```bien revisar
decir puente python "print(1)" ?? "Python no está instalado"
```

## U0815 — No se pudo iniciar el servidor

El puerto está ocupado por otro programa, no existe, o las opciones de `web.serve` no son correctas.

```mal
web.serve(70000, { "GET /": \pedido => "hola" })
```

```bien revisar
web.serve(8080, { "GET /": \pedido => "hola" })
```

Los puertos van de 1 a 65535, y los menores de 1024 piden permisos especiales.

## U0816 — Los dibujos necesitan una página

Las acciones de `lienzo` dibujan en una página que abre `lienzo.abrir`.

```mal
lienzo.circulo(10, 10, 5, "rojo")
```

```bien revisar
lienzo.abrir(400, 300)
lienzo.circulo(10, 10, 5, "red")
```

## U0817 — Una expresión regular mal escrita

El mensaje dice qué parte no se entiende. Umbrix no admite referencias a grupos (`\1`) ni condiciones como `(?=...)`.

```mal
decir regex.is_match("(abc", "abc")
```

```bien
decir regex.is_match("(abc)", "abc")
decir regex.is_match('''\d+''', "a12")
```

Escribirla entre `'''` evita repetir las barras.

## U0818 — Una fecha que no se entiende

Las fechas se escriben `AAAA-MM-DD HH:mm:ss`, y tienen que existir en el calendario.

```mal
decir time.parse("2026-02-30")
```

```bien
decir time.format(time.parse("2026-02-28"), "DD/MM/YYYY")
decir time.parse("mañana") ?? 0
```

## U0819 — Un problema entre tareas

El canal ya estaba cerrado, nadie envió nada a tiempo, o lo que se espera no es una tarea.

```mal
fijo c = canal.crear()
canal.cerrar(c)
canal.enviar(c, 1)
```

```bien
fijo c = canal.crear()
canal.enviar(c, 1)
canal.cerrar(c)
bucle x en c { decir x }
```

Lo cierra quien envía, cuando ya no queda nada por enviar.

## U0820 — No queda nada que sacar

`pop` quita el último elemento, y la lista está vacía.

```mal
fijo xs: [int] = []
decir pop(xs)
```

```bien
fijo xs: [int] = []
decir pop(xs) ?? "vacía"
bucle mientras len(xs) > 0 { decir pop(xs) }
```

## U0821 — Un rango enorme

Guardar en una lista un rango tan grande agotaría la memoria. Recorrerlo con `bucle` no la usa.

```mal
fijo todos = rango(0, 9000000000)
```

```bien
bucle i en 0..9000000000 {
    si i == 3 { parar }
}
decir "listo"
```

## U0822 — Un problema con la base de datos

SQLite rechazó la consulta, y el mensaje es el suyo: una tabla que no existe, un dato repetido, un error de escritura.

```mal
decir sqlite.query(":memory:", "SELECT * FROM nada")
```

```bien
decir sqlite.query(":memory:", "SELECT ? AS nombre", ["Ana"])
```

Los valores siempre van en la lista y nunca dentro del SQL: así, lo que escribe otra persona no puede cambiar la consulta.

## U0823 — Un módulo no se pudo cargar

Un módulo que se importa mientras el programa ya está en marcha, como en la consola, tiene un error o no se puede leer. Revísalo con `umbrix check archivo.urx`.

## U0824 — Valores de tipos distintos en una lista

Para ordenar o sumar, todos los elementos deben ser del mismo tipo.

```mal
fijo xs: [any] = [3, "a", 1]
decir ordenar(xs)
```

```bien
fijo xs: [any] = [3, "a", 1]
decir ordenar_por(xs, \x => text(x))
```

## U0825 — Esa función esperaba otros valores

Una función incluida en Umbrix recibió algo que no le sirve. Se descubrió al ejecutar, porque el tipo no se conocía antes.

```mal
fijo datos = json.parse("[1]")
decir upper(datos[0])
```

```bien
fijo datos = json.parse("[1]")
decir upper(text(datos[0]))
```

## U0826 — El programa está aislado

Se ejecutó con `--aislado`, o su `umbrix.toml` tiene una tabla `[permisos]`, y quiso tocar algo que nadie le permitió: un archivo, una dirección de internet, otro programa o una variable de entorno.

El consejo del error dice qué opción lo permitiría, como `umbrix run --aislado --permitir=leer:datos programa.urx`. Úsala solo si entiendes para qué lo necesita: si el programa no es tuyo, puede que el aislamiento te esté protegiendo.

## U0827 — Las formas de los tensores no calzan

La forma dice cuánto mide cada eje: `[2, 3]` son dos filas de tres números. Para sumar o multiplicar número por número, las formas deben ser iguales, o medir 1 en el eje que se repite. Para `tensor.producto`, las columnas de la primera matriz deben ser tantas como las filas de la segunda.

Mira la forma de cada uno con `tensor.forma(t)`.

```mal
fijo a = tensor.ceros([2, 3])
fijo b = tensor.ceros([2, 3])
decir tensor.producto(a, b)
```

```bien
fijo a = tensor.ceros([2, 3])
fijo b = tensor.ceros([2, 3])
decir tensor.producto(a, tensor.transponer(b))
```

## U0828 — Un dato binario no es lo que se esperaba

Un valor de `bytes` guarda números de 0 a 255. Este error sale al poner otro número, al leer más allá del final, o al pedir como texto unos bytes que no están en esa codificación.

Si el archivo viene de otro programa o de Windows, `bytes.codificacion(datos)` dice cuál es la más probable.

```mal
fijo datos = bytes.de_texto("año", "windows-1252")
decir bytes.a_texto(datos)
```

```bien
fijo datos = bytes.de_texto("año", "windows-1252")
decir bytes.a_texto(datos, bytes.codificacion(datos))
```

## U0829 — Un archivo está dañado o no es del formato que se esperaba

Una imagen, un XML o unos datos comprimidos llegaron incompletos, cambiados, o son de otro formato aunque su nombre diga otra cosa. También sale cuando al descomprimir ocupan más que el máximo permitido: unos pocos bytes pueden estar hechos para llenar la memoria.

Si el archivo lo mandó otra persona, atiéndelo con `intentar` y pídele que lo envíe de nuevo.

```mal
fijo recibido = bytes.de_texto("esto no es una foto")
decir imagen.info(recibido).ancho
```

```bien
fijo recibido = bytes.de_texto("esto no es una foto")
fijo r = intentar(\() => imagen.info(recibido))
decir si r.ok { r.valor.ancho } sino { "No se pudo leer la imagen: {r.error}" }
```

## U0830 — No se pudo usar esa función de C

Falta la biblioteca que dice `externo`, no tiene esa función, o recibió algo que no calza con los tipos declarados. Una biblioteca que no viene con el sistema se busca por la ruta de su archivo, desde la carpeta del programa.

```mal
externo "no_existe" { accion nada(x: int) -> int }
decir nada(1)
```

```bien
externo "no_existe" { accion nada(x: int) -> int }
decir nada(1) ?? "falta la biblioteca"
```
