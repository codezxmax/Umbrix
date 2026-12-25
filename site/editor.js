// Editor en línea. El compilador de Umbrix (WebAssembly) convierte el código en
// JavaScript, y este se ejecuta en un Worker aparte que se puede detener.

const $ = (id) => document.getElementById(id);
const codigo = $("codigo");
const colores = $("colores");
const salida = $("salida");
const boton = $("ejecutar");

const TIEMPO_MAXIMO = 10_000;
const SALIDA_MAXIMA = 200_000;

// ---------- Palabras del lenguaje, en español y en su forma corta ----------
const PAREJAS = {
  usar: "use", fijo: "def", dato: "var", accion: "act", dar: "give", decir: "say",
  si: "when", sino: "else", segun: "match", bucle: "loop", en: "in", mientras: "while",
  parar: "stop", seguir: "skip", si_falla: "or", paralelo: "spawn", puente: "bridge",
  estructura: "shape", verdadero: "true", falso: "false",
};
const A_ESPANOL = Object.fromEntries(Object.entries(PAREJAS).map(([es, corto]) => [corto, es]));
const TROZOS = /(###[\s\S]*?(?:###|$)|#[^\n]*)|("""[\s\S]*?(?:"""|$)|'''[\s\S]*?(?:'''|$)|"(?:\\.|[^"\\\n])*"?)|(\b\d[\d_]*(?:\.\d+)?\b)|([\p{L}_][\p{L}\p{N}_]*)/gu;

const escapar = (s) => s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
const esPalabra = (p) => Object.hasOwn(PAREJAS, p) || Object.hasOwn(A_ESPANOL, p);

function pintar(marcarCambios = false) {
  let html = "";
  let desde = 0;
  for (const t of codigo.value.matchAll(TROZOS)) {
    html += escapar(codigo.value.slice(desde, t.index));
    desde = t.index + t[0].length;
    const [todo, comentario, texto, numero, palabra] = t;
    let clase = comentario ? "com" : texto ? "txt" : numero ? "num" : "";
    if (palabra && (esPalabra(palabra) || (palabra === "opciones" && /^\s+\p{Lu}/u.test(codigo.value.slice(desde))))) {
      clase = marcarCambios && esPalabra(palabra) ? "pal cambio" : "pal";
    }
    html += clase ? `<span class="${clase}">${escapar(todo)}</span>` : escapar(todo);
  }
  // El salto final hace que la última línea vacía también ocupe su lugar.
  colores.innerHTML = html + escapar(codigo.value.slice(desde)) + "\n";
}

function traducir(texto, idioma) {
  const tabla = idioma === "corto" ? PAREJAS : A_ESPANOL;
  return texto.replace(TROZOS, (todo, _c, _t, _n, palabra) =>
    palabra && Object.hasOwn(tabla, palabra) ? tabla[palabra] : todo);
}
const idiomaElegido = () => document.querySelector("[name=idioma]:checked").value;

// ---------- Resultado ----------
function mostrar(texto, clase = "") {
  const linea = document.createElement("span");
  linea.className = clase;
  linea.textContent = texto;
  salida.append(linea);
}

// ---------- Compilador ----------
let wasm = null;

async function cargarCompilador() {
  const respuesta = await fetch("umbrix_web.wasm");
  if (!respuesta.ok) throw new Error(`no se pudo descargar (${respuesta.status})`);
  const { instance } = await WebAssembly.instantiate(await respuesta.arrayBuffer());
  wasm = instance.exports;
}

function compilar(fuente) {
  const bytes = new TextEncoder().encode(fuente);
  const entrada = wasm.umbrix_alloc(bytes.length);
  new Uint8Array(wasm.memory.buffer, entrada, bytes.length).set(bytes);
  const resultado = wasm.umbrix_compile(entrada, bytes.length);
  wasm.umbrix_free(entrada, bytes.length);
  const largo = new DataView(wasm.memory.buffer).getUint32(resultado, true);
  const json = new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, resultado + 4, largo));
  wasm.umbrix_free(resultado, largo + 4);
  return JSON.parse(json);
}

// ---------- Ejecución ----------
// Lo mínimo de una página que el programa compilado espera encontrar.
const PREPARACION = `
const document = {
  getElementById: () => ({ append(x) { postMessage(typeof x === "string" ? { texto: x } : { error: x.textContent }); } }),
  createElement: () => ({}),
};
function prompt() { throw new Error("input() no está disponible en el editor en línea"); }
`;

let trabajo = null;

function terminar(aviso) {
  if (!trabajo) return;
  trabajo.worker.terminate();
  clearTimeout(trabajo.reloj);
  URL.revokeObjectURL(trabajo.url);
  trabajo = null;
  boton.textContent = "Ejecutar";
  if (aviso) mostrar(aviso, "error");
  else if (!salida.textContent) mostrar("El programa terminó sin mostrar nada. Usa decir para ver un resultado.", "vacia");
}

function ejecutar() {
  if (!wasm) return;
  terminar();
  salida.textContent = "";
  let compilado;
  try {
    compilado = compilar(codigo.value);
  } catch {
    // Un fallo interno deja el módulo en un estado dudoso: se carga de nuevo.
    wasm = null;
    mostrar("El compilador no pudo con este programa. Recarga la página para seguir.", "error");
    return;
  }
  if (compilado.error) {
    mostrar(compilado.error, "error");
    return;
  }
  const programa = compilado.html.split("<script>\n")[1].split("\n</script>")[0];
  const fuente = `${PREPARACION}\n${programa}\nsetTimeout(() => postMessage({ fin: true }));`;
  const url = URL.createObjectURL(new Blob([fuente], { type: "text/javascript" }));
  const worker = new Worker(url);
  let escrito = 0;
  worker.onmessage = ({ data }) => {
    if (data.fin) return terminar();
    const texto = data.texto ?? data.error;
    escrito += texto.length;
    mostrar(texto, data.error === undefined ? "" : "error");
    if (escrito > SALIDA_MAXIMA) terminar("\nSe detuvo porque mostraba demasiado texto.");
  };
  worker.onerror = (e) => terminar(`Error al ejecutar: ${e.message}`);
  trabajo = {
    worker, url,
    reloj: setTimeout(() => terminar("Se detuvo a los 10 segundos. ¿Hay un bucle que no termina?"), TIEMPO_MAXIMO),
  };
  boton.textContent = "Detener";
}

// ---------- Código inicial, ejemplos y enlaces ----------
function poner(texto) {
  codigo.value = traducir(texto, idiomaElegido());
  pintar();
}

async function abrirEjemplo(nombre) {
  const respuesta = await fetch(`ejemplos/${nombre}.urx`);
  if (!respuesta.ok) {
    salida.textContent = "";
    mostrar("No se pudo cargar el ejemplo. Revisa tu conexión e inténtalo otra vez.", "error");
    return;
  }
  poner((await respuesta.text()).trimEnd());
  $("ejemplo").value = nombre;
  ejecutar();
}

const aEnlace = (texto) =>
  btoa(Array.from(new TextEncoder().encode(texto), (b) => String.fromCharCode(b)).join(""))
    .replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
const deEnlace = (texto) =>
  new TextDecoder().decode(Uint8Array.from(atob(texto.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0)));

async function copiar(elemento, texto) {
  const original = elemento.dataset.texto ??= elemento.textContent;
  try {
    await navigator.clipboard.writeText(texto);
    elemento.textContent = "Copiado";
  } catch {
    elemento.textContent = "No se pudo copiar";
  }
  setTimeout(() => { elemento.textContent = original; }, 1800);
}

// Escribe en el cursor conservando el historial de deshacer.
function escribir(texto) {
  if (!document.execCommand("insertText", false, texto)) {
    codigo.setRangeText(texto, codigo.selectionStart, codigo.selectionEnd, "end");
    pintar();
  }
}

// ---------- Eventos ----------
let salirConTab = false;
codigo.addEventListener("input", () => pintar());
codigo.addEventListener("keydown", (e) => {
  if (e.key === "Escape") { salirConTab = true; return; }
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
    e.preventDefault();
    ejecutar();
  } else if (e.key === "Tab" && !e.shiftKey && !salirConTab) {
    e.preventDefault();
    escribir("    ");
  } else if (e.key === "Enter") {
    // Conserva la sangría, y agrega un nivel después de abrir una llave.
    e.preventDefault();
    const linea = codigo.value.slice(0, codigo.selectionStart).split("\n").pop();
    const sangria = /^\s*/.exec(linea)[0] + (/\{\s*$/.test(linea) ? "    " : "");
    escribir("\n" + sangria);
  }
  salirConTab = false;
});
boton.addEventListener("click", () => (trabajo ? terminar("Detenido.") : ejecutar()));
$("ejemplo").addEventListener("change", (e) => abrirEjemplo(e.target.value));
document.querySelectorAll("[name=idioma]").forEach((r) =>
  r.addEventListener("change", () => {
    codigo.value = traducir(codigo.value, idiomaElegido());
    pintar(true);
  }));
$("enlace").addEventListener("click", (e) => {
  history.replaceState(null, "", `#codigo=${aEnlace(codigo.value)}`);
  copiar(e.currentTarget, location.href);
});
$("copiar").addEventListener("click", (e) => copiar(e.currentTarget, $("comando").textContent));
$("ver-error").addEventListener("click", () => {
  abrirEjemplo("ayuda");
  document.querySelector(".editor").scrollIntoView({ block: "center" });
});

const sistema = /Win/.test(navigator.userAgent) ? "windows" : "unix";
document.querySelector(`[data-sistema=${sistema}]`).classList.add("tuyo");

// ---------- Inicio ----------
const compartido = /^#codigo=([\w-]+)$/.exec(location.hash)?.[1];
let propio = null;
if (compartido) {
  try { propio = deEnlace(compartido); } catch { /* enlace cortado: se abre el ejemplo */ }
}
if (propio !== null) {
  codigo.value = propio;
  pintar();
}
try {
  await cargarCompilador();
  boton.disabled = false;
  salida.textContent = "";
  // El código de otra persona se muestra, pero solo se ejecuta si tú lo pides.
  if (propio === null) await abrirEjemplo("compras");
  else mostrar("Código recibido por enlace. Revísalo y pulsa Ejecutar.", "vacia");
} catch (e) {
  salida.textContent = "";
  mostrar(`No se pudo cargar Umbrix: ${e.message}. Recarga la página para intentarlo otra vez.`, "error");
}
