# Aprende **Umbrix (`.urx`)** en 2 minutos (sin saber inglés)

Umbrix está diseñado para leerse **como español normal** (y también acepta su forma corta internacional si prefieres escribir menos).

## 1. Estructura recomendada de todo archivo `.urx`

```umbrix
# 1. USAR      -> Librerías que necesitas
# 2. DATOS     -> Modelos y valores
# 3. ACCIONES  -> Qué sabe hacer tu programa
# 4. EJECUTAR  -> Lo que ocurre al correr el archivo
```

---

## 2. Diccionario visual (Español ↔ Corto)

| Qué quieres hacer | En Español | Forma corta | Ejemplo |
| :--- | :--- | :--- | :--- |
| Importar librería | `usar` | `use` | `usar "std/math"` |
| Valor fijo (no cambia) | `fijo` | `def` | `fijo nombre = "Ana"` |
| Valor que cambia | `dato` | `var` | `dato puntos = 0` |
| Mostrar en pantalla | `decir` | `say` | `decir "Hola {nombre}"` |
| Crear una acción/función | `accion` | `act` | `accion doble(x) => x * 2` |
| Devolver resultado | `dar` | `give` | `dar resultado` |
| Decidir | `si` / `sino` | `when` / `else` | `si puntos > 5 { decir "Bien" }` |
| Elegir entre casos | `segun` | `match` | `segun nivel { 1 => decir "Inicio" }` |
| Repetir | `bucle` | `loop` | `bucle 3 { decir "Hola" }` |
| Recorrer lista/rango | `en` | `in` | `bucle x en 1..5 { decir x }` |
| Mientras se cumpla | `mientras` | `while` | `bucle mientras x > 0 { ... }` |
| Detener / Saltar | `parar` / `seguir` | `stop` / `skip` | `si x == 3 => parar` |
| Rescate si hay error | `si_falla` | `or` | `fijo n = int(x) si_falla 0` |
| Definir estructura | `estructura` | `shape` | `estructura Persona { nombre: text }` |
| Definir opciones | `opciones` | `enum` | `opciones Estado { Activo, Inactivo }` |
| Recorrer con clave | `bucle a, b en` | `loop a, b in` | `bucle clave, valor en mapa { decir clave }` |
| Sumar a un valor | `+=` | `+=` | `puntos += 10` |
| Elegir un valor | `si ... sino` | `when ... else` | `fijo tipo = si edad > 17 { "adulto" } sino { "menor" }` |
| Valor que falta | `nulo` | `null` | `fijo jefe: text? = nulo` |
| Respaldo si falta o falla | `??` | `??` | `decir jefe ?? "nadie"` |
| Formas con datos | `opciones` | `enum` | `opciones Pago { Efectivo, Tarjeta(cuotas: int) }` |
| Atender un error | `intentar` | `try` | `intentar { abrir() } si_falla e { decir e }` |
| Lanzar un error | `fallar` | `fail` | `fallar("Falta el nombre")` |
| Ordenar | `ordenar` | `sort` | `ordenar(["b", "a"])` |
| Ejecutar en paralelo | `paralelo` | `spawn` | `paralelo { decir "Hilo" }` |
| Pasar dato al siguiente paso | `|>` | `|>` | `"hola" |> upper |> decir` |

---

## 3. Orden de carpetas del proyecto Umbrix

- `std/` → **Librería estándar escrita 100% en `.urx`** (`math`, `text`, `collections`, `db`, `docs`, `ui`, `desktop`, `web`, `ai`, `csv`, `pdf`, `site`, `auth`, `interop`, `test`).
- `examples/` → **Programas y apps listas para probar** (`guia_facil.urx`, `umbrix_studio.urx`, `umbrix_files.urx`, `showcase.urx`).
- `tests/` → **Suite de pruebas escrita en `.urx`** (`tests/suite.urx`).
- `bridges/` → **Ejemplos llamando a Umbrix desde Python, C, C#, Go y Node.js**.
- `compiler/` → **El compilador de Umbrix, escrito en Umbrix**.
- `crates/` → **Motor de Umbrix, en Rust** (no necesitas tocarlo para programar en Umbrix).
