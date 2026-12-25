# Cambios

## 1.3.0 — 2026-12-25

### Lenguaje

- `+=`, `-=`, `*=`, `/=` y `%=`.
- Comillas dentro de la interpolación: `"{persona["nombre"]}"`.
- Textos de varias líneas con `"""` (con interpolación) y `'''` (tal cual, para CSS o JSON).
- Valores por defecto en parámetros y campos: `accion saludar(nombre: text = "mundo")`.
- `si` y `segun` se pueden usar como valor.
- `opciones Estado { Activo, Inactivo }` para datos con un conjunto cerrado de valores.
- `bucle clave, valor en mapa` y `bucle indice, valor en lista`. Los mapas conservan el orden en que se escriben.
- `paralelo { ... }` puede devolver un resultado, que se lee con `esperar`.
- Lambdas de varios parámetros sin paréntesis (`\a, b => a + b`) y sin parámetros (`\() => 1`).

### Funciones nuevas

- `ordenar`, `ordenar_por`, `claves`, `valores`, `quitar`, `cortar`, `posicion`, `fallar`, `intentar` y `esperar`.
- `math.round`, `random`, `random_int`, `log`, `log10`, `exp`, `tan` y `trunc`.
- `fs.append`, `fs.remove_dir`, `os.args`, `os.cwd`, `os.name` y `os.notify`.
- `http.put`, `patch`, `delete` y `http.request`, que da el código y las cabeceras de la respuesta.
- `web.form` para formularios HTML, y rutas con parámetros (`/usuarios/:id`) en `web.serve` y `std/router`.
- `std/datetime`: sumar días y meses, comparar, dar formato y leer fechas, en la hora local.
- `std/csv` entiende celdas entre comillas y otros separadores.
- `std/sql` funciona sin Python, con el SQLite del sistema.
- `std/notify` muestra notificaciones reales.

### Detección de errores

- Avisa de funciones nativas que no existen, campos sin valor y casos que faltan en `segun`, y sugiere el nombre correcto cuando algo está mal escrito.

### Herramientas

- Editor en línea en https://codezxmax.github.io/Umbrix/
- Descargas e instalador para Linux y macOS, y `umbrix update` también en esos sistemas.
- `umbrix test` ejecuta las pruebas del proyecto.
- La librería estándar va dentro del programa: `umbrix` es un solo archivo.
- Extensión de VS Code 1.1.0: autocompletado en español, plantillas y sugerencias en los errores.
- `examples/inventario`: una aplicación completa.

### Cambios que pueden afectar a programas existentes

- Crear una estructura sin todos sus campos es un error. Agrega los que falten o dales un valor por defecto.
- `fecha_hoy` y `hora_actual` usan la hora local; antes daban la de UTC.
- `sql_query` lanza un error si la consulta está mal, en vez de devolver una lista vacía.
- `json.parse`, `claves` y los bucles entregan los campos en su orden original.

### Correcciones

- Un índice o una llamada después de una expresión de varias líneas (`f(...)[0]`) se ignoraba.
- `umbrix fmt` ya no modifica un archivo que contiene errores.

## 1.2.0 — 2026-12-25

### Cambios que pueden afectar a programas existentes

- **Tipos:** `run` y `check` ahora también revisan los programas que usan `usar`. Pueden aparecer errores que antes pasaban inadvertidos.
- **Servidor web:** ya no permite peticiones de otros sitios por defecto. Autoriza tu frontend con `web.serve(puerto, rutas, { cors: "https://mi-app.com" })`.
- **`std/ui`, `std/html`, `std/forms`, `std/csv`, `std/charts`, `std/components`, `std/office`:** los parámetros de texto (títulos, etiquetas, celdas...) se escapan. Si pasabas HTML en ellos, usa `tag()`, `div()` o los parámetros de contenido.
- **`db_abrir`:** da error si el archivo está dañado, en vez de abrir una base vacía que borraba los datos al guardar.
- **`os.env`:** da error si la variable no existe, para que funcione `os.env("X") ?? "defecto"`.
- **`std/session`:** las sesiones vencen a las 24 horas.
- **`test_resumen`:** termina el programa con código 1 si alguna prueba falló.
- **`umbrix add`:** solo acepta `github:usuario/repo`; los nombres sueltos no descargaban nada.

### Seguridad

- `std/auth` guardaba las claves de forma reversible. Ahora usa PBKDF2-SHA256 con sal, y los tokens son aleatorios. Las cuentas antiguas se convierten solas la próxima vez que inician sesión; las que no entren conservan el formato anterior, así que conviene pedirles que cambien la clave.
- Nuevas `sql_exec_params` y `sql_query_params`, con parámetros `?`.
- Los datos y scripts para Python, Node.js y curl ya no viajan como argumentos ni se mezclan con el código.
- `umbrix update` verifica el SHA-256 del instalador antes de ejecutarlo.

### Correcciones

- `std/web` y `std/pdf` (`pdf_info`) no funcionaban por llaves sin escapar.
- `paralelo` / `spawn` no veía las variables del entorno; por eso `desktop_app` no abría la ventana.
- `build --web` descartaba funciones, bucles y condiciones. Ahora compila el lenguaje completo.
- La VM admite `&&`, `||`, `segun`, `bucle x en`, más funciones nativas y `seguir` en `bucle N`, y ya no falla con variables dentro de bloques.
- El servidor atiende a varios clientes a la vez y entrega cabeceras, cookies y archivos binarios.
- `json.parse` entiende `\uXXXX`, exponentes con signo y enteros enormes.
- La recursión infinita, los valores que se contienen a sí mismos y las divisiones extremas dan un error en vez de cerrar el programa.
- Los errores dentro de un módulo señalan su archivo y línea.
- `vm`, `build` y `bundle` encuentran `std` y tus módulos desde cualquier carpeta; en Linux y macOS, `bundle` genera un archivo ejecutable.
- Los paquetes instalados con `umbrix add` se pueden importar.
- `umbrix fmt` respeta las llaves dentro de textos y la sangría tras `sino`.
