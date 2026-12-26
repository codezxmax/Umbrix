//! Explanations of the words of the language and of the native functions.

use umbrix_ast::natives::{Native, NATIVES};
use umbrix_ast::Type;

pub struct Word {
    pub name: &'static str,
    /// Its short form.
    pub short: &'static str,
    pub meaning: &'static str,
    pub example: &'static str,
}

const fn w(
    name: &'static str,
    short: &'static str,
    meaning: &'static str,
    example: &'static str,
) -> Word {
    Word {
        name,
        short,
        meaning,
        example,
    }
}

pub const WORDS: &[Word] = &[
    w("fijo", "def", "Guarda un valor que no cambia.", "fijo pi = 3.14"),
    w("dato", "var", "Guarda un valor que puede cambiar.", "dato total = 0\ntotal += 1"),
    w("accion", "act", "Declara una acción (función).", "accion doble(n: int) -> int => n * 2"),
    w("dar", "give", "Termina la acción y entrega un resultado.", "dar n * 2"),
    w("decir", "say", "Muestra un valor en pantalla.", "decir \"Hola {nombre}\""),
    w("si", "when", "Hace algo solo si se cumple una condición. También da un valor.", "si edad >= 18 {\n    decir \"adulto\"\n} sino {\n    decir \"menor\"\n}"),
    w("sino", "else", "Lo que se hace cuando la condición de `si` no se cumple.", "fijo tipo = si edad >= 18 { \"adulto\" } sino { \"menor\" }"),
    w("segun", "match", "Elige según el valor y su forma. También da un valor.", "segun figura {\n    Figura.Circulo(r) => 3.14 * r * r\n    Figura.Cuadrado(l) => l * l\n    _ => 0.0\n}"),
    w("bucle", "loop", "Repite: un número de veces, sobre una lista o mientras se cumpla algo.", "bucle i en 1..=10 paso 2 {\n    decir i\n}"),
    w("en", "in", "Indica qué recorre un `bucle`.", "bucle clave, valor en mapa { decir \"{clave}: {valor}\" }"),
    w("mientras", "while", "Repite el `bucle` mientras se cumpla la condición.", "bucle mientras vidas > 0 { jugar() }"),
    w("parar", "stop", "Termina el bucle.", "si encontrado { parar }"),
    w("seguir", "skip", "Pasa a la siguiente vuelta del bucle.", "si n % 2 == 0 { seguir }"),
    w("intentar", "try", "Ejecuta un bloque y, si algo falla, sigue en `si_falla`.", "intentar {\n    guardar()\n} si_falla motivo {\n    decir \"No se guardó: {motivo}\"\n}"),
    w("si_falla", "or", "Lo que se hace, o el valor que se usa, cuando algo falla.", "fijo n = int(texto) si_falla 0"),
    w("estructura", "shape", "Declara un tipo con campos y acciones propias.", "estructura Punto {\n    x: int, y: int\n    accion a_texto(self) -> text => \"({self.x}, {self.y})\"\n}"),
    w("contrato", "contract", "Acciones que debe tener toda estructura que lo cumpla.", "contrato Animal {\n    accion nombre(self) -> text\n}\nestructura Perro: Animal {\n    accion nombre(self) -> text => \"perro\"\n}"),
    w("opciones", "enum", "Un valor que es uno de varios casos, cada uno con sus datos.", "opciones Figura {\n    Circulo(radio: float),\n    Punto\n}"),
    w("usar", "use", "Importa un módulo. Con `como` sus nombres quedan detrás de un punto. También trae bibliotecas de Python y JavaScript.", "usar \"std/csv\" como csv\ndecir csv.csv_parse(\"a,b\\n1,2\")\n\nusar python \"math\" como m\ndecir m.factorial(5)"),
    w("externo", "extern", "Declara funciones de una biblioteca de C. Los tipos deben ser los de su documentación.", "externo \"libm\" {\n    accion coseno(x: float) -> float = \"cos\"\n}\ndecir coseno(0.0)"),
    w("como", "as", "Da nombre a un módulo importado.", "usar \"std/csv\" como csv"),
    w("paralelo", "spawn", "Ejecuta un bloque al mismo tiempo que el resto. Su resultado se lee con `esperar`.", "fijo tarea = paralelo { dar calcular() }\ndecir esperar(tarea)"),
    w("puente", "bridge", "Ejecuta código de otro lenguaje y da lo que muestra.", "puente python \"print(2 + 2)\""),
    w("paso", "step", "Cuánto avanza un rango en cada vuelta.", "bucle i en 0..100 paso 10 { decir i }"),
    w("verdadero", "true", "El valor lógico verdadero.", "fijo listo = verdadero"),
    w("falso", "false", "El valor lógico falso.", "fijo listo = falso"),
    w("nulo", "null", "La falta de un valor. Un tipo que lo admite termina en `?`.", "accion buscar(id: int) -> text? => nulo\ndecir buscar(1) ?? \"no está\""),
];

/// The word of the language spelled like this, with or without accent.
pub fn word(name: &str) -> Option<&'static Word> {
    let plain = match name {
        "acción" => "accion",
        "según" => "segun",
        other => other,
    };
    WORDS.iter().find(|w| w.name == plain || w.short == plain)
}

/// (name, names of its parameters, what it does)
const FUNCTIONS: &[(&str, &str, &str)] = &[
    ("say", "valores", "Muestra uno o varios valores en una línea."),
    ("print", "valores", "Muestra valores sin pasar a la línea siguiente."),
    ("input", "pregunta", "Espera a que la persona escriba una línea y la da como texto."),
    ("len", "valor", "Cantidad de letras de un texto, de elementos de una lista o de claves de un mapa."),
    ("text", "valor", "Convierte un valor en texto."),
    ("int", "valor", "Convierte en número entero. Falla si no se puede: `int(x) ?? 0`."),
    ("float", "valor", "Convierte en número decimal. Falla si no se puede."),
    ("type_of", "valor", "Nombre del tipo de un valor."),
    ("push", "lista, valor", "Agrega un valor al final de la lista."),
    ("pop", "lista", "Quita el último elemento de la lista y lo da."),
    ("map", "lista, accion", "Lista con el resultado de la acción para cada elemento."),
    ("filter", "lista, condicion", "Lista con los elementos que cumplen la condición."),
    ("reduce", "lista, inicial, accion", "Combina todos los elementos en un solo valor: la acción recibe lo acumulado y cada elemento."),
    ("sum", "lista", "Suma los elementos."),
    ("upper", "texto", "El texto en mayúsculas."),
    ("lower", "texto", "El texto en minúsculas."),
    ("reverse", "valor", "La lista o el texto al revés."),
    ("trim", "texto", "Quita los espacios del comienzo y del final."),
    ("split", "texto, separador", "Divide el texto en una lista. Con `\"\"` da cada letra."),
    ("join", "lista, separador", "Une los elementos en un solo texto."),
    ("replace", "texto, buscado, nuevo", "Cambia todas las apariciones de un texto por otro."),
    ("contains", "donde, que", "Si un texto o una lista contiene algo, o si un mapa tiene la clave."),
    ("starts_with", "texto, inicio", "Si el texto comienza así."),
    ("ends_with", "texto, final", "Si el texto termina así."),
    ("sort", "lista", "Una lista nueva, ordenada de menor a mayor."),
    ("sort_by", "lista, criterio", "Una lista nueva, ordenada por lo que da la acción para cada elemento."),
    ("keys", "mapa", "Las claves del mapa, en orden."),
    ("values", "mapa", "Los valores del mapa, en orden."),
    ("remove", "donde, cual", "Quita el elemento de esa posición o clave y lo da."),
    ("slice", "valor, desde, hasta", "Parte de una lista o un texto. Los números negativos cuentan desde el final."),
    ("index_of", "donde, que", "Posición de la primera aparición, o -1."),
    ("fail", "mensaje", "Termina con un error, que se puede rescatar con `si_falla` o `??`."),
    ("attempt", "accion", "Ejecuta la acción y da `{ ok, valor, error }` en vez de fallar."),
    ("wait", "tarea", "Espera el resultado de una tarea de `paralelo`, o de una lista de ellas."),
    ("range", "inicio, fin, paso, incluir_fin", "Lista de números. Es lo mismo que `inicio..fin paso n`."),
    ("format", "valor, formato", "El valor como texto con un formato: `\".2\"`, `\"miles\"`, `\"05\"`, `\">10\"`."),
    ("char_code", "letra", "Código Unicode de la primera letra."),
    ("from_code", "codigo", "La letra con ese código Unicode."),
    ("math.pi", "", "El número π."),
    ("math.e", "", "El número e."),
    ("math.sqrt", "x", "Raíz cuadrada."),
    ("math.pow", "base, exponente", "Potencia."),
    ("math.abs", "x", "Valor sin signo."),
    ("math.floor", "x", "Redondea hacia abajo."),
    ("math.ceil", "x", "Redondea hacia arriba."),
    ("math.trunc", "x", "Quita los decimales."),
    ("math.round", "x, decimales", "Redondea al más cercano, con los decimales que se pidan."),
    ("math.sin", "radianes", "Seno."),
    ("math.cos", "radianes", "Coseno."),
    ("math.tan", "radianes", "Tangente."),
    ("math.asin", "x", "El ángulo que tiene ese seno, en radianes."),
    ("math.acos", "x", "El ángulo que tiene ese coseno, en radianes."),
    ("math.atan", "x", "El ángulo que tiene esa tangente, en radianes."),
    ("math.atan2", "y, x", "El ángulo desde (0, 0) hasta el punto (x, y), en radianes."),
    ("math.sinh", "x", "Seno hiperbólico."),
    ("math.cosh", "x", "Coseno hiperbólico."),
    ("math.tanh", "x", "Tangente hiperbólica."),
    ("math.log", "x, base", "Logaritmo natural, o en la base indicada."),
    ("math.log10", "x", "Logaritmo en base 10."),
    ("math.exp", "x", "e elevado a x."),
    ("math.min", "a, b", "El menor de los dos."),
    ("math.max", "a, b", "El mayor de los dos."),
    ("math.random", "", "Número al azar entre 0 y 1. Para claves usa `crypto.random_hex`."),
    ("math.random_int", "minimo, maximo", "Entero al azar, incluidos ambos extremos."),
    ("fs.read", "ruta", "Lee un archivo de texto."),
    ("fs.write", "ruta, texto", "Escribe un archivo, reemplazando lo que tenía."),
    ("fs.append", "ruta, texto", "Agrega texto al final de un archivo."),
    ("fs.replace", "ruta, texto", "Escribe un archivo entero de una vez: nadie lo encuentra a medias. Conserva sus permisos."),
    ("fs.exists", "ruta", "Si existe el archivo o la carpeta."),
    ("fs.remove", "ruta", "Borra un archivo."),
    ("fs.remove_dir", "ruta, con_contenido", "Borra una carpeta. Si tiene archivos, hay que pedirlo con `verdadero`."),
    ("fs.list", "carpeta", "Lo que hay en una carpeta: lista de `{ name, path, is_dir, size }`."),
    ("fs.walk", "carpeta", "Rutas de todos los archivos, también los de las subcarpetas."),
    ("fs.stat", "ruta", "Datos de un archivo: `{ name, exists, is_dir, is_file, size }`."),
    ("fs.mkdir", "ruta", "Crea una carpeta y las que falten antes."),
    ("fs.copy", "origen, destino", "Copia un archivo y da su tamaño."),
    ("fs.rename", "origen, destino", "Mueve o cambia de nombre."),
    ("fs.read_bytes", "ruta", "Lee un archivo como lista de números de 0 a 255."),
    ("fs.write_bytes", "ruta, bytes", "Escribe una lista de números de 0 a 255."),
    ("path.join", "carpeta, nombre", "Une dos partes de una ruta."),
    ("path.name", "ruta", "Nombre del archivo, sin la carpeta."),
    ("path.ext", "ruta", "Extensión, sin el punto."),
    ("path.parent", "ruta", "Carpeta que lo contiene."),
    ("json.stringify", "valor", "Convierte un valor en texto JSON."),
    ("json.parse", "texto", "Lee un texto JSON."),
    ("csv.parse", "texto, separador", "Lee un texto CSV como lista de filas."),
    ("time.now", "", "Milisegundos desde 1970."),
    ("time.sleep", "milisegundos", "Espera ese tiempo."),
    ("time.today", "", "Fecha de hoy en UTC: `2026-12-25`."),
    ("time.iso", "", "Fecha y hora en UTC: `2026-12-25T13:00:00Z`."),
    ("time.clock", "", "Hora en UTC: `13:00:00`."),
    ("time.format", "milisegundos, formato, utc", "Fecha como texto, por ejemplo `\"DD/MM/YYYY HH:mm\"`. En hora local, salvo que se pida UTC."),
    ("time.parse", "fecha", "Milisegundos de una fecha escrita como `2026-12-25T13:00:00Z`."),
    ("time.parts", "milisegundos, utc", "`{ anio, mes, dia, hora, minuto, segundo, dia_semana }`."),
    ("time.make", "partes, utc", "Milisegundos a partir de `{ anio, mes, dia, hora, minuto, segundo }`."),
    ("crypto.sha256", "texto", "Resumen SHA-256 en hexadecimal."),
    ("crypto.sha256_file", "ruta", "Resumen SHA-256 de un archivo."),
    ("crypto.b64_encode", "texto", "Codifica en Base64."),
    ("crypto.b64_decode", "texto", "Decodifica Base64."),
    ("crypto.uuid", "", "Identificador único al azar."),
    ("crypto.random_hex", "bytes", "Bytes al azar seguros en hexadecimal, para claves y tokens."),
    ("crypto.hash_password", "clave", "Prepara una clave para guardarla, con sal y PBKDF2."),
    ("crypto.verify_password", "clave, guardada", "Compara una clave con la que se guardó con `hash_password`."),
    ("regex.is_match", "patron, texto", "Si el patrón aparece en el texto."),
    ("regex.find_all", "patron, texto", "Todas las apariciones del patrón."),
    ("regex.replace", "patron, nuevo, texto", "Cambia cada aparición del patrón."),
    ("regex.search", "patron, texto, desde", "La primera aparición del patrón con sus grupos, o `nulo`."),
    ("regex.matches", "patron, texto", "Todas las apariciones, cada una con sus grupos."),
    ("regex.split", "patron, texto", "Divide el texto donde aparece el patrón."),
    ("http.get", "url, cabeceras", "Pide una página y da su texto."),
    ("http.post", "url, datos, cabeceras", "Envía datos con POST y da el texto de la respuesta."),
    ("http.put", "url, datos, cabeceras", "Envía datos con PUT y da el texto de la respuesta."),
    ("http.patch", "url, datos, cabeceras", "Envía datos con PATCH y da el texto de la respuesta."),
    ("http.delete", "url, cabeceras", "Hace una petición DELETE y da el texto de la respuesta."),
    ("http.request", "metodo, url, opciones", "Da `{ status, ok, body, headers }`. Opciones: `{ body, headers, timeout }`, con la espera en segundos."),
    ("http.stream", "metodo, url, opciones, al_recibir", "Como `request`, pero da cada línea a la acción apenas llega. Si la acción da `falso`, corta. No sigue redirecciones, así que las claves no van a otro sitio."),
    ("http.serve", "puerto, rutas, opciones", "Atiende peticiones web. Es lo mismo que `web.serve`."),
    ("web.html", "html", "Respuesta con una página HTML."),
    ("web.json", "valor", "Respuesta con un valor en JSON."),
    ("web.text", "texto", "Respuesta con un texto."),
    ("web.status", "codigo, texto", "Respuesta con un código, como 404."),
    ("web.file", "ruta", "Respuesta con el contenido de un archivo."),
    ("web.sse", "eventos", "Respuesta con una lista de eventos (Server-Sent Events)."),
    ("web.escape", "valor", "Texto seguro para poner dentro de HTML."),
    ("web.form", "cuerpo", "Lee los campos de un formulario enviado."),
    ("web.serve", "puerto, rutas, opciones", "Atiende peticiones web con una acción o un mapa de rutas: `{ \"GET /\": \\req => \"hola\" }`. Opciones: `cors`, los sitios que pueden usarlo desde otra página; `proxy: verdadero` si hay uno delante, para que `req.ip` sea la persona; `solo_local: verdadero` para una aplicación de este equipo; `obreros: 4` para atender varias peticiones a la vez, cada una con su copia de las variables; `max_mb`, lo más que puede traer una petición; `direccion: \"0.0.0.0\"` para recibir a otros equipos; `cabeceras`, las que lleva cada respuesta que no traiga la suya."),
    ("web.send", "conexion, mensaje", "Envía un mensaje por un WebSocket. Da `falso` si ya está cerrado."),
    ("web.close", "conexion, codigo, motivo", "Cierra un WebSocket."),
    ("os.env", "nombre", "Variable de entorno. Falla si no existe: `os.env(\"X\") ?? \"\"`."),
    ("os.args", "", "Argumentos con los que se inició el programa."),
    ("os.cwd", "", "Carpeta actual."),
    ("os.name", "", "Sistema: `windows`, `linux` o `macos`."),
    ("os.exit", "codigo", "Termina el programa."),
    ("os.notify", "titulo, mensaje", "Muestra una notificación del sistema."),
    ("os.run", "programa, argumentos, entrada", "Ejecuta un programa y da `{ codigo, salida, error }`."),
    ("os.launch_window", "url, ancho, alto", "Abre una dirección en una ventana propia."),
    ("sqlite.exec", "archivo, sql, valores", "Ejecuta SQL y da cuántas filas cambiaron. Los `?` toman los valores de la lista."),
    ("sqlite.query", "archivo, sql, valores", "Lista de filas de una consulta SQL, cada una como mapa."),
    ("sqlite.transaction", "archivo, accion", "Ejecuta la acción con todos sus cambios o ninguno: si falla, la base queda como estaba."),
    ("canal.crear", "capacidad", "Canal para pasar valores entre tareas."),
    ("canal.enviar", "canal, valor", "Envía un valor. Espera si el canal está lleno."),
    ("canal.recibir", "canal, espera", "Recibe el siguiente valor, o `nulo` si el canal se cerró. La espera es en milisegundos."),
    ("canal.cerrar", "canal", "Avisa que no se enviará nada más."),
    ("canal.turno", "nombre, accion", "Ejecuta la acción mientras ninguna otra tarea tiene el turno de ese nombre. Da lo que ella dé."),
    ("umbrix.recurso", "nombre", "Texto de un archivo que viene dentro de Umbrix, como `std/math.urx`."),
    ("umbrix.recursos", "", "Nombres de los archivos que vienen dentro de Umbrix."),
    ("umbrix.nativas", "", "Nombres de todas las funciones nativas."),
    ("__externo", "lenguaje, nombre", "Lo que hace `usar python \"numpy\" como np`."),
    ("__externo_c", "biblioteca, funcion, tipos, valores", "Lo que hace cada acción de `externo \"libm\" { ... }`."),
    ("externo.modulo", "lenguaje, nombre", "Una biblioteca de Python o JavaScript, para usarla como un módulo. Es lo que hace `usar python \"numpy\" como np`."),
    ("externo.codigo", "lenguaje, codigo", "Ejecuta código de Python o JavaScript en el mismo proceso que las bibliotecas y da lo que define. El código nunca debe llevar datos de otras personas."),
    ("externo.valor", "objeto", "Copia a Umbrix un objeto de otro lenguaje: una matriz de numpy es una lista, y un conjunto también."),
    ("externo.tupla", "lista", "La lista, que llegará al otro lenguaje como una tupla."),
    ("externo.conjunto", "lista", "La lista, que llegará al otro lenguaje como un conjunto (`set`)."),
    ("externo.fecha", "cuando", "Una fecha como `\"2026-12-25\"` o `\"2026-12-25T10:30:00\"`, o milisegundos desde 1970, que llegará al otro lenguaje como una fecha suya."),
    ("externo.corte", "desde, hasta, paso", "Un trozo para usar como índice, como `a[1:3]` en Python. `nulo` es sin límite."),
    ("externo.cerrar", "lenguaje", "Termina el proceso de un lenguaje. Se abre otro la próxima vez que haga falta."),
    ("externo.texto", "bytes", "El texto que una función de C dejó en unos bytes o en una lista, hasta el 0 que lo termina."),
    (
        "umbrix.identidad",
        "valor",
        "Un número que solo tiene esa lista, mapa, estructura o acción mientras existe: dice si dos valores son el mismo y no solo iguales. 0 para los números y textos.",
    ),
    ("umbrix.llamar", "accion, valores, con_nombre = {}", "Llama a una acción con los valores de una lista y, por su nombre, los de un mapa."),
    ("umbrix.firma", "accion", "Nombre y parámetros de una acción: `{ nombre, parametros: [{ nombre, tipo, opcional }] }`."),
    ("bits.y", "a, b", "Bits que están en ambos números."),
    ("bits.o", "a, b", "Bits que están en alguno de los dos."),
    ("bits.xor", "a, b", "Bits que están solo en uno de los dos."),
    ("bits.no", "a", "Invierte todos los bits."),
    ("bits.izquierda", "a, lugares", "Mueve los bits a la izquierda."),
    ("bits.derecha", "a, lugares", "Mueve los bits a la derecha."),
    ("bytes.nuevo", "cantidad, valor", "Datos binarios con esa cantidad de bytes, todos iguales. Sin nada, vacíos."),
    ("bytes.de_lista", "lista", "Los números de una lista, de 0 a 255, como bytes."),
    ("bytes.a_lista", "datos", "Los bytes como una lista de números."),
    ("bytes.de_texto", "texto, codificacion", "Los bytes de un texto en `\"utf-8\"`, `\"utf-16\"`, `\"latin-1\"` o `\"windows-1252\"`."),
    ("bytes.a_texto", "datos, codificacion", "El texto que hay en unos bytes. Falla si no están en esa codificación."),
    ("bytes.codificacion", "datos", "La codificación más probable de un texto, para `bytes.a_texto`."),
    ("bytes.leer", "ruta, desde, cantidad", "Lee un archivo como bytes, entero o solo una parte."),
    ("bytes.escribir", "ruta, datos, al_final", "Escribe bytes en un archivo. Con `al_final` en `verdadero`, los agrega."),
    ("bytes.unir", "partes", "Une bytes y textos en un solo valor."),
    ("bytes.agregar", "destino, datos", "Agrega bytes o un texto al final."),
    ("bytes.agregar_entero", "destino, valor, tamano, grande", "Agrega un entero de 1 a 8 bytes. Con `grande`, primero el byte de más peso."),
    ("bytes.agregar_decimal", "destino, valor, tamano, grande", "Agrega un decimal de 4 u 8 bytes."),
    ("bytes.entero", "datos, posicion, tamano, grande, con_signo", "El entero de 1 a 8 bytes que hay en una posición."),
    ("bytes.decimal", "datos, posicion, tamano, grande", "El decimal de 4 u 8 bytes que hay en una posición."),
    ("bytes.poner", "destino, posicion, datos", "Escribe unos bytes encima de otros."),
    ("bytes.poner_entero", "destino, posicion, valor, tamano, grande", "Escribe un entero encima de los bytes de una posición."),
    ("bytes.buscar", "datos, que, desde", "Posición donde empiezan unos bytes o un texto, o -1."),
    ("bytes.hex", "datos", "Los bytes en hexadecimal."),
    ("bytes.de_hex", "texto", "Los bytes de un texto hexadecimal."),
    ("bytes.base64", "datos, para_url", "Los bytes en Base64."),
    ("bytes.de_base64", "texto", "Los bytes de un texto en Base64."),
    ("bytes.base32", "datos", "Los bytes en Base32."),
    ("bytes.de_base32", "texto", "Los bytes de un texto en Base32."),
    ("bytes.crc32", "datos, anterior", "Suma CRC-32, la de ZIP y PNG. Detecta daños, no protege de cambios a propósito."),
    ("bytes.adler32", "datos, anterior", "Suma Adler-32, la de zlib."),
    ("bytes.sha256", "datos", "Huella SHA-256 en hexadecimal."),
    ("bytes.comprimir", "datos, formato, nivel", "Comprime en `\"zlib\"`, `\"gzip\"` o `\"deflate\"`, con un nivel de 0 a 9."),
    ("bytes.descomprimir", "datos, formato, maximo", "Descomprime. Falla si el resultado pasa del máximo: 100 MB si no dices otro."),
    ("xml.trocear", "texto, desde, cuantos", "Corta un XML en etiquetas y textos: `[trozos, sigue]`. Es la base de `std/xml`, que es más cómodo."),
    ("imagen.info", "datos", "Tamaño y formato de una imagen PNG, JPEG o BMP, sin leerla entera. `std/imagen` es más cómodo."),
    ("imagen.decodificar", "datos, maximo_puntos", "Los puntos de una imagen: `{ ancho, alto, formato, orientacion, pixeles }`, con 4 bytes por punto."),
    ("imagen.codificar", "pixeles, ancho, alto, formato, calidad", "Los bytes de un archivo `\"png\"`, `\"jpeg\"` o `\"bmp\"`."),
    ("imagen.redimensionar", "pixeles, ancho, alto, ancho_nuevo, alto_nuevo, suave", "Los puntos con otro tamaño."),
    ("imagen.recortar", "pixeles, ancho, alto, x, y, ancho_nuevo, alto_nuevo", "Una parte de la imagen."),
    ("imagen.girar", "pixeles, ancho, alto, orientacion", "Cuartos de vuelta y espejos, con los números de EXIF."),
    ("imagen.rotar", "pixeles, ancho, alto, grados, ancho_nuevo, alto_nuevo", "Gira cualquier cantidad de grados alrededor del centro."),
    ("imagen.color", "pixeles, matriz", "Cambia los colores con una matriz de 4 filas de 5 números."),
    ("imagen.filtro", "pixeles, ancho, alto, nucleo", "Mezcla cada punto con sus vecinos según una lista de 9, 25... números."),
    ("imagen.desenfocar", "pixeles, ancho, alto, radio", "Desenfoca la imagen."),
    ("imagen.poligono", "pixeles, ancho, alto, contornos, color", "Pinta contornos `[x, y, x, y...]` con bordes suaves."),
    ("imagen.pegar", "pixeles, ancho, alto, otra, ancho_otra, alto_otra, x, y, opacidad", "Dibuja una imagen encima de otra."),
    ("imagen.canales", "pixeles, cuales", "Solo algunos de los 4 bytes de cada punto: 0 rojo, 1 verde, 2 azul y 3 opacidad."),
    ("tensor.crear", "datos, precision", "Tensor con los números de una lista, o de listas dentro de listas. La precisión es `\"f64\"`, o `\"f32\"` si importa más la velocidad."),
    ("tensor.ceros", "forma, precision", "Tensor lleno de ceros: `tensor.ceros([2, 3])`."),
    ("tensor.unos", "forma, precision", "Tensor lleno de unos."),
    ("tensor.lleno", "forma, valor, precision", "Tensor con el mismo número en todas partes."),
    ("tensor.rango", "desde, hasta, paso, precision", "Números de `desde` hasta antes de `hasta`."),
    ("tensor.identidad", "n, precision", "Matriz de n x n con unos en la diagonal."),
    ("tensor.azar", "forma, semilla, precision", "Números al azar entre 0 y 1. Con la misma semilla salen los mismos."),
    ("tensor.normal", "forma, semilla, precision", "Números al azar con media 0 y desviación 1."),
    ("tensor.permutacion", "n, semilla", "Los números de 0 a n - 1 desordenados."),
    ("tensor.uno_de", "indices, clases, precision", "Una fila por índice, con un 1 en esa columna y ceros en las demás."),
    ("tensor.forma", "x", "Cuánto mide cada eje: `[2, 3]` son 2 filas y 3 columnas."),
    ("tensor.tamano", "x", "Cuántos números tiene."),
    ("tensor.precision", "x", "`\"f32\"` o `\"f64\"`."),
    ("tensor.como", "x, precision", "El mismo tensor con otra precisión."),
    ("tensor.lista", "x", "Los números como listas."),
    ("tensor.enteros", "x", "Los números como listas de `int`. Falla si alguno tiene decimales."),
    ("tensor.valor", "x, lugar", "El número de un tensor de un solo número, o el que está en `[fila, columna]`."),
    ("tensor.exp", "x", "e elevado a cada número."),
    ("tensor.log", "x", "Logaritmo natural de cada número."),
    ("tensor.raiz", "x", "Raíz cuadrada de cada número."),
    ("tensor.abs", "x", "Cada número sin su signo."),
    ("tensor.seno", "x", "Seno de cada número, en radianes."),
    ("tensor.coseno", "x", "Coseno de cada número, en radianes."),
    ("tensor.tanh", "x", "Tangente hiperbólica: lleva cada número a un valor entre -1 y 1."),
    ("tensor.sigmoide", "x", "Lleva cada número a un valor entre 0 y 1."),
    ("tensor.relu", "x", "Cambia los negativos por 0."),
    ("tensor.piso", "x", "El entero de abajo de cada número."),
    ("tensor.redondear", "x", "El entero más cercano a cada número; los que están justo al medio van al par."),
    ("tensor.signo", "x", "-1, 0 o 1 según el signo de cada número."),
    ("tensor.potencia", "x, n", "Cada número elevado a n."),
    ("tensor.mayor", "a, b", "1 donde a es mayor que b y 0 donde no."),
    ("tensor.mayor_igual", "a, b", "1 donde a es mayor o igual que b y 0 donde no."),
    ("tensor.menor", "a, b", "1 donde a es menor que b y 0 donde no."),
    ("tensor.menor_igual", "a, b", "1 donde a es menor o igual que b y 0 donde no."),
    ("tensor.igual", "a, b", "1 donde son iguales y 0 donde no. Para saber si todo es igual usa `a == b`."),
    ("tensor.distinto", "a, b", "1 donde son distintos y 0 donde no."),
    ("tensor.recortar", "x, minimo, maximo", "Lleva los números que se salen al límite más cercano."),
    ("tensor.elegir", "condicion, a, b", "Toma de `a` donde la condición no es 0, y de `b` donde lo es."),
    ("tensor.suma", "x, eje, mantener", "Suma de todos los números, o a lo largo de un eje o de varios. Con `mantener`, ese eje queda midiendo 1."),
    ("tensor.media", "x, eje, mantener", "Promedio de todos los números, o a lo largo de un eje."),
    ("tensor.varianza", "x, eje, mantener", "Varianza de todos los números (divide por n), o a lo largo de un eje."),
    ("tensor.max", "x, eje, mantener", "El número más grande, o el más grande a lo largo de un eje."),
    ("tensor.min", "x, eje, mantener", "El número más chico, o el más chico a lo largo de un eje."),
    ("tensor.posicion_max", "x, eje", "Dónde está el número más grande, o el de cada fila con `eje`."),
    ("tensor.posicion_min", "x, eje", "Dónde está el número más chico."),
    ("tensor.acumulada", "x, eje", "Suma de cada número con todos los anteriores del eje."),
    ("tensor.orden", "x, eje", "Los índices que ordenan un eje de menor a mayor."),
    ("tensor.donde", "x", "Los índices de los números que no son 0: `x.tomar(x.mayor(3).donde())`. Con más de un eje, una fila `[fila, columna]` por cada uno."),
    ("tensor.softmax", "x, eje", "Convierte los números de un eje en probabilidades que suman 1."),
    ("tensor.log_softmax", "x, eje", "Logaritmo de `softmax`, sin perder exactitud."),
    ("tensor.reformar", "x, forma", "Los mismos números con otra forma. Un eje puede ser -1: toma lo que falte."),
    ("tensor.transponer", "x, ejes", "Cambia filas por columnas, o deja los ejes en el orden pedido."),
    ("tensor.unir", "tensores, eje", "Pone los tensores uno a continuación del otro."),
    ("tensor.apilar", "tensores, eje", "Junta tensores de la misma forma en un eje nuevo."),
    ("tensor.cortar", "x, eje, desde, hasta, paso", "Una parte de un eje. Sin `hasta`, hasta el final."),
    ("tensor.tomar", "x, indices, eje", "Las filas pedidas, en ese orden y tantas veces como se pidan."),
    ("tensor.juntar", "x, indices, eje", "De cada fila, el número que indica `indices`."),
    ("tensor.sumar_en", "forma, indices, filas, eje", "Ceros donde cada fila se suma en el lugar que indica su índice. Es lo contrario de `tomar`."),
    ("tensor.expandir", "x, forma", "Repite los ejes que miden 1 hasta tener esa forma."),
    ("tensor.sumar_a", "x, forma", "Suma los ejes repetidos hasta volver a esa forma. Es lo contrario de `expandir`."),
    ("tensor.triangular", "x, diagonal", "Deja en 0 lo que está sobre la diagonal de cada matriz."),
    ("tensor.rellenar", "x, margenes, valor", "Agrega bordes: `[antes, después]` para cada eje."),
    ("tensor.producto", "a, b, girar_a, girar_b", "Producto de matrices. Con `girar_a` o `girar_b` usa la matriz transpuesta."),
    ("tensor.resolver", "a, b", "La x de `a · x = b`."),
    ("tensor.svd", "x", "Descompone una matriz en `{ u, s, v }`, con los valores singulares de mayor a menor."),
    ("tensor.convolucion", "imagenes, filtros, paso, relleno", "Pasa filtros `[salidas, canales, alto, ancho]` por imágenes `[lote, canales, alto, ancho]`."),
    ("tensor.agrupar", "imagenes, ventana, paso, modo", "Achica las imágenes: deja el `\"max\"` o la `\"media\"` de cada ventana."),
    ("tensor.ventanas", "imagenes, alto, ancho, paso, relleno", "Cada ventana de las imágenes como una columna: `[lote, canales * alto * ancho, posiciones]`."),
    ("tensor.desde_ventanas", "columnas, forma, alto, ancho, paso, relleno", "Suma cada ventana en su lugar de la imagen. Es lo contrario de `ventanas`."),
    ("tensor.guardar", "ruta, tensores, datos", "Guarda un mapa de tensores en formato safetensors, con textos que lo describen."),
    ("tensor.cargar", "ruta", "Lee un archivo safetensors: `{ tensores, datos }`."),
    ("tensor.memoria", "megas", "`{ usada, limite }` en megas, de todos los tensores. Con un número cambia el límite."),
    ("tensor.hilos", "cuantos", "Cuántos procesadores usan las operaciones grandes. Con un número lo cambia."),
    ("lienzo.abrir", "ancho, alto, titulo", "Prepara el espacio para dibujar. Es lo primero que hace un juego."),
    ("lienzo.limpiar", "color", "Borra todo y pinta el fondo."),
    ("lienzo.rectangulo", "x, y, ancho, alto, color, borde", "Dibuja un rectángulo. Con borde, solo el contorno."),
    ("lienzo.circulo", "x, y, radio, color, borde", "Dibuja un círculo con su centro en (x, y)."),
    ("lienzo.linea", "x1, y1, x2, y2, color, grosor", "Dibuja una línea entre dos puntos."),
    ("lienzo.poligono", "puntos, color, borde", "Une una lista de puntos `[x, y]`."),
    ("lienzo.texto", "texto, x, y, color, tamano, alineado", "Escribe en el dibujo."),
    ("lienzo.imagen", "archivo, x, y, ancho, alto", "Dibuja una imagen. Da `falso` mientras se descarga."),
    ("lienzo.teclas", "solo_nuevas", "Teclas pulsadas, o solo las que se acaban de pulsar."),
    ("lienzo.raton", "", "`{ x, y, pulsado, clic }`."),
    ("lienzo.animar", "cuadro", "Llama a la acción unas 60 veces por segundo, con los segundos que pasaron."),
    ("lienzo.detener", "", "Termina la animación."),
];

/// The function called `name` in `module`, by any of its names.
pub fn native(module: &str, name: &str) -> Option<&'static Native> {
    NATIVES
        .iter()
        .find(|n| n.module == module && (n.name == name || n.aliases.contains(&name)))
}

fn entry(n: &Native) -> Option<&'static (&'static str, &'static str, &'static str)> {
    let full = if n.module.is_empty() {
        n.name.to_string()
    } else {
        format!("{}.{}", n.module, n.name)
    };
    FUNCTIONS.iter().find(|(name, ..)| *name == full)
}

pub fn meaning(n: &Native) -> Option<&'static str> {
    entry(n).map(|(.., meaning)| *meaning)
}

/// `accion cortar(valor: any, desde: int, hasta: int = ...) -> any`
pub fn label(n: &Native, name: &str) -> String {
    let full = if n.module.is_empty() {
        name.to_string()
    } else {
        format!("{}.{}", n.module, name)
    };
    let Type::Act {
        params,
        required,
        ret,
    } = n.ty()
    else {
        return format!("fijo {}: {}", full, n.ty());
    };
    let names: Vec<&str> = entry(n).map_or(Vec::new(), |(_, names, _)| {
        names.split(", ").filter(|n| !n.is_empty()).collect()
    });
    let mut shown: Vec<String> = params
        .iter()
        .enumerate()
        .map(|(i, ty)| {
            let optional = if i >= required { " = ..." } else { "" };
            match names.get(i) {
                Some(name) => format!("{}: {}{}", name, ty, optional),
                None => format!("{}{}", ty, optional),
            }
        })
        .collect();
    if n.is_variadic() {
        shown = vec![format!("...{}", names.first().unwrap_or(&"valores"))];
    }
    let ret = match *ret {
        Type::Any => String::new(),
        ret => format!(" -> {}", ret),
    };
    format!("accion {}({}){}", full, shown.join(", "), ret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explanations_match_the_functions() {
        for (name, params, _) in FUNCTIONS {
            let (module, short) = name.split_once('.').unwrap_or(("", name));
            let n = native(module, short).unwrap_or_else(|| panic!("no existe {name}"));
            let count = match n.ty() {
                _ if n.is_variadic() => 1,
                Type::Act { params, .. } => params.len(),
                _ => 0,
            };
            let given = params.split(", ").filter(|p| !p.is_empty()).count();
            assert_eq!(given, count, "{name}");
        }
        let sin_explicar: Vec<_> = NATIVES.iter().filter(|n| entry(n).is_none()).collect();
        assert!(sin_explicar.len() < 10, "faltan muchas funciones por explicar");
        let n = native("", "cortar").unwrap();
        assert_eq!(
            label(n, "cortar"),
            "accion cortar(valor: any, desde: int, hasta: int = ...)"
        );
        assert_eq!(label(native("math", "pi").unwrap(), "pi"), "fijo math.pi: float");
    }

    #[test]
    fn every_example_is_a_program() {
        use umbrix_lexer::Lexer;
        use umbrix_parser::Parser;
        for w in WORDS {
            let tokens = Lexer::tokenize(w.example).unwrap();
            assert!(Parser::parse(tokens).is_ok(), "{}", w.name);
            // The ones that start a statement are really words of the language.
            if !matches!(w.name, "paso" | "como" | "contrato" | "opciones" | "intentar" | "externo") {
                assert_eq!(umbrix_lexer::keyword(w.name), umbrix_lexer::keyword(w.short));
                assert!(umbrix_lexer::keyword(w.name).is_some(), "{}", w.name);
            }
        }
    }
}
