# Especificación Oficial del Lenguaje **Umbrix** (`.urx`)

> **Versión del diseño:** 0.1 (Diseño original desde cero)  
> **Extensión oficial:** `.urx`

## 1. Filosofía de Umbrix

**Umbrix** está diseñado para ser:
1. **Original y expresivo:** palabras clave cortas y naturales (`def`, `var`, `act`, `give`, `say`, `when`, `loop`, `stop`, `skip`).
2. **Flujo de datos en primer plano:** operador nativo de *pipeline* (`|>`) para encadenar transformaciones de izquierda a derecha sin paréntesis anidados.
3. **Limpio para código corto y escalable para código grande:** funciones y condiciones de una línea con `=>` y bloques completos con `{ ... }`.
4. **Rápido y conectado:** pensado para evolucionar de intérprete AST → VM de bytecode → compilador nativo, con interoperabilidad vía `bridge` para Python, C/C++, C#, Go y JavaScript/TypeScript.

---

## 2. Tabla de Palabras Clave

| Palabra clave | Significado | Ejemplo |
| :--- | :--- | :--- |
| `def` | Valor inmutable (constante) | `def nombre = "Umbrix"` |
| `var` | Variable mutable | `var puntos = 0` |
| `act` | Declara una acción / función | `act doble(x: int) => x * 2` |
| `give` | Devuelve un valor desde un `act` | `give resultado` |
| `say` | Imprime en pantalla con salto de línea | `say "Hola mundo"` |
| `when` | Condicional (`if`) | `when x > 0 => say "Positivo"` |
| `else` | Rama alternativa | `else { say "Cero o negativo" }` |
| `loop` | Bucle unificado (`N`, `in`, `while`) | `loop i in 0..5 { say i }` |
| `in` | Iteración sobre listas o rangos | `loop item in lista { ... }` |
| `while` | Condición de bucle | `loop while activo { ... }` |
| `stop` | Detiene un bucle (`break`) | `when x == 5 => stop` |
| `skip` | Salta a la siguiente iteración (`continue`) | `when x % 2 == 0 => skip` |
| `true` / `false` | Valores booleanos | `def ok = true` |
| `bridge` | *(Hito 3)* Enlace con Python, C/C++, C#, Go, JS/TS | `bridge python "math" as py_math` |

---

## 3. Comentarios

```umbrix
# Comentario de una línea

###
Comentario de bloque
en varias líneas
###
```

---

## 4. Variables y Tipos

Tipos base de Umbrix: `int`, `float`, `bool`, `text`, `void`, `[T]` (lista), `any`.  
La anotación de tipo es **opcional** (Umbrix infiere el tipo automáticamente):

```umbrix
def lenguaje = "Umbrix"          # inmutable, inferido como text
def version: float = 0.1         # inmutable, tipo explícito
var contador = 0                 # mutable, inferido como int
var etiquetas: [text] = ["rápido", "claro"]
```

---

## 5. Acciones (`act`) y Retorno (`give`)

### Forma corta de una línea (`=>`)
```umbrix
act doble(x: int) -> int => x * 2
act sumar(a: int, b: int) -> int => a + b
act saludar(quien: text) => "Hola, " + quien + "!"
```

### Forma de bloque (`{ ... }`)
```umbrix
act fib(n: int) -> int {
    when n <= 1 => give n
    give fib(n - 1) + fib(n - 2)
}
```

---

## 6. Pipelines Nativos (`|>`)

El operador `|>` pasa el resultado de la izquierda como **primer argumento** de la acción a la derecha:

```umbrix
# Encadenamiento de funciones
5 |> doble |> sumar(3) |> say      # imprime 13

# Transformación de colecciones
[1, 2, 3, 4, 5]
    |> map(doble)
    |> filter(es_mayor_a_4)
    |> say
```

---

## 7. Control de Flujo (`when` y `loop`)

```umbrix
when puntos >= 100 {
    say "Nivel máximo"
} else when puntos >= 50 {
    say "Buen avance"
} else {
    say "A seguir practicando"
}

# Repetir N veces
loop 3 {
    say "Umbrix!"
}

# Iterar sobre rango o lista
loop i in 1..6 {
    when i == 3 => skip
    say i
}

# Bucle condicional
var n = 3
loop while n > 0 {
    say n
    n = n - 1
}
```

---

## 8. Interoperabilidad Multi-Lenguaje (`bridge` — Hoja de ruta)

```umbrix
# Fase futura (Hito 3):
bridge c "libm" {
    act sqrt(x: float) -> float
}
bridge python "json" as py_json
bridge js "./helpers.ts" as helpers
```
