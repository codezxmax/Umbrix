# Cambios

## 1.6.0 — 2026-12-26

El convertidor entiende el código difícil, y ahora también va de Umbrix a Python.

### De Umbrix a Python

- `umbrix convertir ventas.urx` escribe `ventas.py`, y con una carpeta convierte el proyecto entero. El resultado funciona con Python 3.10 o más nuevo, sin instalar nada y sin tener Umbrix.
- Es Python del que escribiría una persona: clases con `@dataclass`, `match`, listas por comprensión y pistas de tipo, con tus nombres y tus comentarios.
- Lo que usa de la librería de Umbrix va aparte, en `umbrix_std`, y solo lo que hace falta. Lo que Python no tiene, como `tensor` o `lienzo`, queda avisado.

### De Python, JavaScript y TypeScript a Umbrix

- Python: `*args` y `**kwargs` que pasan de una función a otra, decoradores con y sin datos, generadores que no terminan o reciben valores, `with` con todos sus casos, `getattr` y `setattr`, propiedades, clases que heredan de `dict` o `list`, `functools`, `itertools`, `collections`, `pathlib`, `struct`, `re` completo, archivos binarios, números complejos y fracciones.
- JavaScript: prototipos, `call`, `apply` y `bind`, `arguments`, `this` como dato, `get` y `set`, etiquetas en los bucles, `switch` que sigue en el caso de abajo, plantillas con etiqueta, clases como valor, bloques `static`, `Symbol.iterator`, generadores de verdad, funciones con campos propios, `Map` y `Set` con objetos como clave, `Promise.race`, `any` y `allSettled`, y los atajos con que se escriben las librerías (`var max = Math.max`, `root.Symbol`).
- `===` entre objetos y `is` preguntan si son el mismo, y no solo iguales.
- Si a una función a veces le llega algo que no se sabe qué es, el resultado ya no supone que siempre es lo mismo.
- Probado con código de otros: dan lo mismo que el original 475 de 479 programas del paquete `algorithms` de Python y 209 de los 231 ejemplos de la documentación de `lodash` que se compararon. Los demás se detienen y lo dicen, o muestran distinto un `undefined`.

### Lenguaje

- `[1] + [2]` une dos listas en una nueva.
- Una estructura puede declarar `proximo(self)`, que da `[valor]` o `[]` al terminar: así `bucle x en` también recorre valores nulos.
- `valor["metodo"]` da el método de una estructura por su nombre, igual que sus campos.
- `math.asin`, `acos`, `atan`, `atan2`, `sinh`, `cosh` y `tanh`.
- Expresiones regulares: lo que hay alrededor (`(?=…)`, `(?<!…)`), grupos repetidos (`\1`, `\k<nombre>`), y los escapes `\A`, `\z`, `\xHH` y `\uHHHH`.
- `umbrix.llamar(accion, valores, { nombre: valor })` llama a una acción con los datos de una lista y un mapa, y `umbrix.identidad(valor)` dice si dos valores son el mismo.
- `std/generador`, `std/complejo` y `std/acentos`.
- Un programa termina aunque queden tareas esperando algo que ya nadie les va a mandar.

## 1.5.0 — 2026-12-25

La versión que abre Umbrix a los demás lenguajes: usa sus bibliotecas, convierte sus programas y habla con cualquier API. Además es seguro por defecto, entrena modelos, trae 29 módulos nuevos y se compila a código nativo.

### Seguridad

- Textos con etiqueta: `html"<p>{nombre}</p>"`, `sql"... WHERE id = {id}"` y `comando"git log -- {archivo}"` mantienen los datos separados del código. Con ellos, lo que escribe otra persona no puede cambiar una página, una consulta ni una orden. También puedes crear las tuyas.
- `umbrix run --aislado` ejecuta un programa sin dejarle tocar archivos, red, otros programas ni variables de entorno. `--permitir=leer:datos` abre lo necesario, y `--tiempo` y `--memoria` lo limitan. Un proyecto declara lo que necesita en la tabla `[permisos]` de `umbrix.toml`.
- `umbrix auditar` sigue cada dato desde que llega hasta que se usa, y explica los riesgos que encuentra y cómo arreglarlos.
- Las respuestas de `web.serve` llevan cabeceras de protección. `con_csp` agrega una política que solo deja ejecutar tus scripts.
- Al seguir una redirección a otro sitio, `http.*` ya no le envía las claves que iban en cabeceras propias, como `X-Api-Key`.
- El ejemplo `umbrix_files.urx` podía leer cualquier archivo del equipo. Ahora solo muestra una carpeta.

### Compatibilidad con otros lenguajes

- Bibliotecas de Python y de Node como si fueran módulos: `usar python "numpy" como np`, `usar node "lodash"`. También archivos `.py` y `.js` tuyos. `umbrix add python:numpy` las instala solo para el proyecto.
- Bibliotecas de C con `externo "libm" { accion cos(x: float) -> float }`, sin escribir nada en C.
- `umbrix convertir` pasa a Umbrix programas de Python, JavaScript y TypeScript, también proyectos de varios archivos. Lo que no sabe convertir queda señalado con `# REVISAR` y detiene el programa ahí: nunca hace otra cosa en silencio.
- `std/api` usa cualquier API de internet: arma y lee el JSON, junta las páginas, insiste cuando conviene y cuida la clave.
- `umbrix api openapi.json -o cliente.urx` escribe el cliente de una API a partir de su documento OpenAPI o Swagger.
- `std/github`, y `std/mensajes` para Telegram, Discord y Slack.
- `firma_valida` en `std/crypto` comprueba los avisos firmados (webhooks) de GitHub y otros servicios.

### Librerías nuevas, sin instalar nada

- Documentos: `std/excel` crea y lee libros con formatos y fórmulas; `std/pdf` crea documentos con tablas, imágenes y pies de página, y lee, une y separa los que ya existen. Ninguno necesita ya Python.
- Archivos: `std/zip` y `std/bytes`, sobre el nuevo tipo `bytes`, que ocupa 16 veces menos memoria que una lista.
- Imágenes y sonido: `std/imagen` abre, cambia y dibuja PNG, JPEG y BMP; `std/qr` hace códigos QR y de barras; `std/audio` trabaja con WAV.
- Formatos: `std/yaml`, `std/xml`, `std/markdown`, `std/html_lectura` (busca en una página como en CSS), `std/ics` (calendarios) y `std/vcard` (contactos).
- `umbrix convertir-datos ventas.csv ventas.xlsx` pasa datos entre CSV, Excel, JSON, YAML, XML, SQLite y otros. En un programa, `std/datos`.
- Cuentas: `std/finanzas`, `std/matrices`, `std/geometria`, `std/grafos` y `std/unidades`.
- `std/validar` comprueba RUT, CUIT, DNI, NIE, CURP, RFC, NIT, cédulas, tarjetas, IBAN y más.
- `std/fisica`: gravedad y choques para juegos.

### Velocidad

- `umbrix build` traduce programas completos a código nativo, con todo lo que usan. En las pruebas de cálculo, listas, mapas y estructuras van entre 1,6 y 15 veces más rápido que Python, y a la par en las de texto. Necesita Rust instalado.
- `build --web` y `build --node` escriben un JavaScript entre 1,4 y 4,5 veces más rápido que el de la 1.4.0.
- El motor de `umbrix run` tarda entre un 5 y un 35 % menos.

### Entrenar modelos

- `std/aprender`: regresiones, árboles, bosques, refuerzo, vecinos, agrupación y más, con preparación de datos, validación y medidas.
- `std/red`: redes neuronales con gradientes automáticos, desde una capa densa hasta un transformador pequeño.
- Tipo `tensor` y módulo `tensor`: cálculo con muchos números a la vez, en varios procesadores, y archivos `safetensors`.
- `std/tokens` y `std/conversaciones`: piezas de texto y archivos JSONL para ajustar modelos.
- `std/charts` dibuja líneas, puntos y matrices. Tres programas completos en `examples/entrenamiento`.

### Inteligencia artificial

- `umbrix mcp` conecta Umbrix con un asistente de IA: revisa, ejecuta de forma aislada, prueba, audita y busca en la documentación.
- `umbrix guia-ia` y el `AGENTS.md` de cada proyecto nuevo le enseñan el lenguaje.
- `std/ai` conversa con OpenAI, Anthropic, Gemini, Ollama y servicios compatibles, con respuestas por partes, datos estructurados y límites de gasto.
- `std/agente`: modelos que usan las acciones de tu programa como herramientas, con confirmación para las que cambian algo.
- `std/embeddings` guarda un índice de tus documentos.

### Más fácil de entender

- Cada error tiene un código y una página: `umbrix explicar U0301`.
- `umbrix explicar programa.urx` cuenta en español qué hace un programa, y con `--diagrama` lo dibuja.
- `umbrix explicar "leer un csv"` encuentra qué función sirve para algo.
- Umbrix reconoce lo que se escribe por costumbre de Python o JavaScript, y dice cómo se hace aquí.

### Lenguaje

- Mapas con tipo: `map<text, int>`. El verificador sabe qué hay en `precios["pan"]`, al recorrerlo y al cambiarlo.
- Estructuras y opciones con tipos: `estructura Caja<T>`, `opciones Resultado<T>`. Cada valor recuerda los suyos, y `Caja<int>` ya no acepta un `text`.
- `Result<T, E>` de `std/result` es ahora una estructura de verdad: `r.valor` tiene el tipo que le corresponde.
- Un error dentro de una lista o un mapa se marca en el elemento equivocado, no en todo el valor.

### Servidores

- `web.serve(8080, rutas, { obreros: 4 })` atiende varias peticiones a la vez.
- Subida de archivos: `req.form` y `req.files`, y `upload_recibir` en `std/upload`. `max_mb` cambia el límite de 10 MB.
- `{ direccion: "0.0.0.0" }` abre el servidor a la red, para contenedores y alojamientos.

### Herramientas

- Depurar desde VS Code: puntos de pausa con condiciones y mensajes, variables, pila de llamadas y expresiones. `umbrix dap` da lo mismo a otros editores.
- `--json` en `check`, `lint`, `test`, `run` y `fmt --revisar`, para otras herramientas.
- `umbrix doc` muestra como código los ejemplos de cada módulo.

### Al actualizar

- `excel_exportar` y las funciones de `std/pdf` ya no usan Python. `excel_exportar` escribe siempre un `.xlsx`.
- Los errores terminan con su código: `--> app.urx:3:5 [U0301]`.
- `umbrix run` rechaza las opciones que no conoce si van antes del archivo. Las que van después siguen siendo del programa.
- Toda respuesta de `web.serve` lleva `X-Frame-Options: SAMEORIGIN`. Si tu página se muestra dentro de otro sitio, usa `{ cabeceras: { "X-Frame-Options": "" } }`.
- Una opción mal escrita en `web.serve` es un error que nombra las que hay. Antes se ignoraba.
- Un nombre de cabecera inválido en `http.*` es un error. Tras una redirección 301, 302 o 303, un `POST` sigue como `GET`, igual que en los navegadores.
- `std/html` y `std/sql` traen nombres nuevos (`html`, `sql`). Si otro módulo tuyo usa los mismos, impórtalo con `como`.

## 1.4.0 — 2026-12-25

La versión que convierte a Umbrix en un lenguaje completo: motor nuevo, tipos que detectan los datos que faltan, módulos de verdad y herramientas a la altura.

### Motor

- Un solo motor, entre 6 y 9 veces más rápido que el de la 1.3.0 en las pruebas de cálculo, listas y estructuras. Reemplaza al intérprete anterior y a la máquina virtual, que solo entendía parte del lenguaje.
- Una operación cuyo resultado no cabe en un `int` es un error. Antes daba un número equivocado sin avisar.
- Los errores muestran qué acciones llevaron hasta ahí.
- `umbrix build` siempre crea un programa: en código nativo si puede y, si no, empaquetado con el motor.

### Lenguaje

- `nulo`, tipos que pueden faltar (`text?`) y `cliente?.direccion`. El verificador exige tratar el caso antes de usar el valor.
- `opciones` con datos: `Circulo(radio: float)`.
- `segun` entiende listas, mapas, rangos, alternativas (`1 | 2`) y condiciones (`_ si x > 3`).
- Contratos: `contrato Figura { accion area(self) -> float }`, con acciones que se heredan.
- Tipos genéricos: `accion primero<T>(lista: [T]) -> T?`.
- Operadores propios: una estructura con la acción `mas` se puede sumar con `+`. También `menos`, `por`, `entre`, `comparar`, `igual`, `a_texto`...
- Argumentos por nombre (`reservar(noches: 3)`) y `...` en llamadas, listas, mapas y desestructuración.
- `intentar { ... } si_falla motivo { ... }`, y lambdas de varias líneas: `\x { ... }`.
- Rangos `1..=10` y `0..100 paso 5`.
- Formato de números: `{precio:.2}`, `{total:miles}`, `{x:.1%}`.
- Estructuras que se recorren con `bucle` si declaran `siguiente`.
- Números `0xFF`, `0b101` y `1e9`. `según` y `acción` también se pueden escribir con tilde.
- Una acción se puede usar antes de la línea donde se escribe.

### Módulos

- Los módulos se buscan desde la carpeta del programa, no desde la carpeta donde estás. Antes, ejecutar tu programa dentro de una carpeta ajena podía cargar código de ella.
- Cada archivo tiene sus propios nombres. Antes, una acción tuya que se llamara como una de la librería la reemplazaba, o al revés.
- `usar "std/csv" como csv`, nombres privados con `_`, y aviso cuando dos módulos comparten un nombre.

### Funciones nuevas

- Canales para comunicar tareas (`canal.crear`, `enviar`, `recibir`, `cerrar`).
- `canal.turno(nombre, accion)`, para que dos tareas no hagan algo a la vez, y `fs.replace`, que guarda un archivo entero o no lo toca. `std/db` suma `db_cambiar`.
- `web.serve` admite `{ proxy: verdadero }` y `{ solo_local: verdadero }`.
- `os.run` para ejecutar programas, `bits.*`, `reducir`, `rango`, `formatear`, `codigo` y `caracter`.

### Librería estándar

Trece módulos nuevos, todos escritos en Umbrix (60 en total):

- **Datos:** `tabla` (SQLite sin escribir SQL), `config` (TOML, INI, `.env`), `conjunto` y `cola`.
- **Números exactos:** `decimal` para dinero, `grande`, `fraccion` y `estadistica`.
- **Web:** `ws` (WebSockets), `formulario` y `limite`. `web` entrega carpetas, y `session` protege contra CSRF.
- **Programas:** `lienzo` para dibujos y juegos, y `argumentos` para opciones de terminal. `cron` ahora programa tareas de verdad ("lunes a viernes 08:30").
- Ejemplos nuevos: un [chat en vivo](examples/chat.urx) y el [juego de la serpiente](examples/juego.urx), que también se juega en el editor en línea.

### Seguridad

- Un visitante podía leer archivos del servidor si una acción devolvía, sin convertirlos, los datos que él mismo envió.
- Una expresión regular escrita por otra persona podía detener el programa.
- El servidor limita la memoria y el tiempo que puede ocupar cada visitante, y un error interno ya no le muestra el detalle.
- Con `auth_login(..., req.ip)`, un visitante podía bloquear la entrada de todos cuando había un proxy. Usa `web.serve(puerto, rutas, { proxy: verdadero })` para conocer la dirección real.
- `form_numero`, `form_area` y `ui_grid` dejaban pasar código en sus números, y `web.sse`, eventos falsos.
- `std/db` conserva los permisos del archivo al guardar, y dos registros o sesiones a la vez ya no se pierden.
- Los módulos que usan Python ya no cargan archivos `.py` de la carpeta actual.
- El código compartido por enlace corre separado del sitio en el editor en línea.
- Los instaladores hechos con `std/installer` podían ejecutar órdenes escondidas en el nombre de una carpeta.
- `std/email` no comprobaba la identidad del servidor de correo, y aceptaba destinatarios ocultos en el asunto.
- `std/session` guardaba los códigos de sesión tal cual; ahora solo su huella. Las sesiones abiertas siguen valiendo.
- `form_ventana`, `ui_modal`, `ui_nav_item`, `con_cookie` y `plantilla_render` dejaban pasar código u opciones escritas por otra persona.
- `site_exportar` e `installer_copiar_carpeta` podían escribir fuera de su carpeta.

### Verificador de tipos

- Sigue lo que se sabe de cada variable y de cada campo por todos los caminos: `si y == nulo { y = 5 }`, bucles que esperan un valor, `si self.cabeza != nulo`...
- `segun` dice qué casos faltan, también los de adentro: `'Punto(Azul)'`, `'[_, _, ...]'`, `'nulo'`.
- Escrito de nuevo. Deduce el tipo de las lambdas y de las acciones sin anotar, y detecta tipos que no existen, caminos sin `dar`, casos imposibles y contratos incompletos.
- Los mensajes usan las palabras en español.

### Herramientas

- `umbrix fmt` formatea de verdad (antes solo ajustaba la sangría), acepta carpetas y tiene `--revisar`.
- `umbrix doc` genera una página con buscador e incluye estructuras, opciones y comentarios.
- [Curso interactivo](https://codezxmax.github.io/Umbrix/aprender.html) de 14 lecciones que se corrigen solas.
- [Referencia del lenguaje](docs/UMBRIX_SPEC.md) con la gramática completa.
- `umbrix build --node` convierte un programa en uno para Node.js.
- El compilador de Umbrix está escrito en Umbrix (`compiler/`) y se compila a sí mismo. Reemplaza a `std/selfhost`, que solo entendía una parte mínima.
- `umbrix lsp` ayuda a cualquier editor. La extensión de VS Code 1.2.0 lo usa: errores mientras escribes con arreglos de un clic, autocompletado de tu programa, ir a la definición, buscar usos y renombrar en todo el proyecto.
- `umbrix depurar` ejecuta un programa paso a paso, y `umbrix perfil` muestra qué acciones tardan más.
- `umbrix test` corre los archivos a la vez y tiene `--cobertura`, `--vigilar` y `--filtro`.
- `umbrix add ...@v1.0` pide una versión, `umbrix.lock` la deja fija para todos, y los paquetes pueden usar otros paquetes. `umbrix actualizar` trae las nuevas.
- `umbrix new --plantilla` crea un proyecto de `consola`, `web`, `api` o `juego`, con sus pruebas.
- La consola acepta bloques de varias líneas y tiene `:tipo`, `:cargar`, `:historial` y `:borrar`.

### Cambios que pueden afectar a programas existentes

- Un entero que se desborda detiene el programa. Usa `float` o `std/decimal` para números enormes.
- `x ?? y` también da `y` cuando `x` es `nulo`.
- Un valor vacío se muestra como `nulo`, no `void`. Los mapas se muestran y se convierten a JSON en el orden en que se escribieron, no en orden alfabético.
- `fijo [a, b, c] = lista` es un error si la lista tiene menos elementos. Usa `...resto` para aceptar los que haya.
- `split(texto, "")` da solo las letras, sin textos vacíos en los extremos.
- `int(x)` es un error si el número no cabe. `math.min` y `math.max` de dos enteros dan un entero.
- Los nombres que empiezan con `_` no se ven desde otros archivos.
- `umbrix test` ejecuta varios archivos a la vez. Si comparten datos en disco, usa `--hilos 1`.
- Dos instrucciones en una línea necesitan `;` entre ellas. Antes, `decir "Total:" total` mostraba solo `Total:`.
- Un `std/` propio en tu proyecto necesita un `umbrix.toml` a su lado para reemplazar al de Umbrix.
- `[1, 2.5]` es una lista de `float`, y no se acepta donde se pide `[int]`.
- Las acciones de una estructura declarada dentro de otra acción no ven las variables de esa acción. Antes fallaba al ejecutarse; ahora lo dice el verificador.
- En `std/regex`, `a**` es un error, y buscar todas las coincidencias falla si el patrón relee demasiado el texto.
- `excel_exportar` deja como texto lo que empieza con `=`. Para fórmulas agrega `formulas: verdadero`.
- Los campos numéricos de un formulario admiten hasta 100 caracteres, y `upload_guardar` mide en bytes.
- `desktop_app` solo responde en `127.0.0.1` y `localhost`.
- `umbrix vm` hace lo mismo que `umbrix run`, y `umbrix disasm` ya no existe.

### Correcciones

- Los errores dentro de textos de varias líneas señalaban otra línea, y la marca del error se corría si había tildes antes.
- `segun` no tenía en cuenta las condiciones ni los casos `nulo` anteriores al revisar los tipos.

- `math.round` daba resultados equivocados con números enormes en la versión web.
- `umbrix build` copiaba las listas que recibía una acción, y podía dar otro resultado que `umbrix run`. También al dividir decimales por cero y con algunos valores por defecto.
- `==` daba `falso` entre valores muy anidados aunque fueran iguales, y no usaba la acción `igual` dentro de listas y mapas.
- `x |> f(_, _)` calculaba `x` dos veces.
- Dos bloques que declaraban una estructura con el mismo nombre se mezclaban.
- El programa de escritorio del README pasaba un mapa donde iba un texto, y no funcionaba.
- `std/regex` daba resultados equivocados con `a|b`, `{n}`, `(ab)+` y `\b`. Tiene un motor nuevo que nunca se queda pegado, sea cual sea el texto.
- Las acciones locales que se llaman a sí mismas ya no dejan memoria ocupada.
- Un comentario `###` conserva su forma al formatear.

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
