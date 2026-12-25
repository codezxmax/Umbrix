// Lo que comparten el editor de la portada y el curso: colores, compilador y ejecución.
// El compilador de Umbrix (WebAssembly) convierte el código en JavaScript, y este se
// ejecuta en un Worker aparte que se puede detener.

const TIEMPO_MAXIMO = 10_000;
const SALIDA_MAXIMA = 200_000;

// ---------- Palabras del lenguaje, en español y en su forma corta ----------
const PAREJAS = {
  usar: "use", fijo: "def", dato: "var", accion: "act", dar: "give", decir: "say",
  si: "when", sino: "else", segun: "match", bucle: "loop", en: "in", mientras: "while",
  parar: "stop", seguir: "skip", si_falla: "or", paralelo: "spawn", puente: "bridge",
  estructura: "shape", verdadero: "true", falso: "false", nulo: "null", contrato: "contract",
  opciones: "enum", intentar: "try", paso: "step", como: "as",
};
const A_ESPANOL = Object.fromEntries(Object.entries(PAREJAS).map(([es, corto]) => [corto, es]));
const TROZOS = /(###[\s\S]*?(?:###|$)|#[^\n]*)|("""[\s\S]*?(?:"""|$)|'''[\s\S]*?(?:'''|$)|"(?:\\.|[^"\\\n])*"?)|(\b\d[\d_]*(?:\.\d+)?\b)|([\p{L}_][\p{L}\p{N}_]*)/gu;

const escapar = (s) => s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
const TIPOS = new Set(["int", "float", "text", "bool", "map", "any", "void"]);

// Estas palabras solo son del lenguaje en su lugar; en el resto son nombres corrientes.
const SEGUN_LUGAR = {
  opciones: /^\s+\p{Lu}/u, enum: /^\s+\p{Lu}/u, contrato: /^\s+\p{Lu}/u, contract: /^\s+\p{Lu}/u,
  intentar: /^\s*\{/, try: /^\s*\{/, paso: /^ +[-\w(]/, step: /^ +[-\w(]/, como: /^ +\p{Ll}/u, as: /^ +\p{Ll}/u,
};
const esPalabra = (p, antes, despues) => {
  if (antes.endsWith(".") && !antes.endsWith("..")) return false;
  const lugar = Object.hasOwn(SEGUN_LUGAR, p) && SEGUN_LUGAR[p];
  return lugar ? lugar.test(despues) : Object.hasOwn(PAREJAS, p) || Object.hasOwn(A_ESPANOL, p);
};

export function pintar(fuente, marcarCambios = false) {
  let html = "";
  let desde = 0;
  for (const t of fuente.matchAll(TROZOS)) {
    html += escapar(fuente.slice(desde, t.index));
    desde = t.index + t[0].length;
    const [todo, comentario, texto, numero, palabra] = t;
    let clase = comentario ? "com" : texto ? "txt" : numero ? "num" : "";
    if (palabra && esPalabra(palabra, fuente.slice(Math.max(0, t.index - 2), t.index), fuente.slice(desde, desde + 40))) {
      clase = marcarCambios ? "pal cambio" : "pal";
    } else if (TIPOS.has(palabra)) clase = "tipo";
    html += clase ? `<span class="${clase}">${escapar(todo)}</span>` : escapar(todo);
  }
  // El salto final hace que la última línea vacía también ocupe su lugar.
  return html + escapar(fuente.slice(desde)) + "\n";
}

export function traducir(fuente, idioma) {
  const tabla = idioma === "corto" ? PAREJAS : A_ESPANOL;
  return fuente.replace(TROZOS, (todo, _c, _t, _n, palabra, lugar) => {
    if (!palabra || !Object.hasOwn(tabla, palabra)) return todo;
    const despues = fuente.slice(lugar + todo.length, lugar + todo.length + 40);
    return esPalabra(palabra, fuente.slice(Math.max(0, lugar - 2), lugar), despues) ? tabla[palabra] : todo;
  });
}

// ---------- Editor ----------
// Un cuadro de texto transparente sobre el mismo código en colores.
export function prepararEditor(codigo, colores, alEjecutar) {
  const repintar = (marcar) => { colores.innerHTML = pintar(codigo.value, marcar); };
  // Escribe en el cursor conservando el historial de deshacer.
  const escribir = (texto) => {
    if (!document.execCommand("insertText", false, texto)) {
      codigo.setRangeText(texto, codigo.selectionStart, codigo.selectionEnd, "end");
      repintar();
    }
  };
  let salirConTab = false;
  codigo.addEventListener("input", () => repintar());
  codigo.addEventListener("keydown", (e) => {
    if (e.key === "Escape") { salirConTab = true; return; }
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      alEjecutar();
    } else if (e.key === "Tab" && !e.shiftKey && !salirConTab) {
      e.preventDefault();
      escribir("    ");
    } else if (e.key === "Enter") {
      // Conserva la sangría, y agrega un nivel después de abrir una llave.
      e.preventDefault();
      const linea = codigo.value.slice(0, codigo.selectionStart).split("\n").pop();
      escribir("\n" + /^\s*/.exec(linea)[0] + (/\{\s*$/.test(linea) ? "    " : ""));
    }
    salirConTab = false;
  });
  return {
    poner(texto, marcar) { codigo.value = texto; repintar(marcar); },
  };
}

// ---------- Compilador ----------
let wasm = null;

export async function cargarCompilador() {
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

// Primero llega el programa, con el lienzo donde puede dibujar; después, las teclas y el ratón.
const ARRANQUE = `
onmessage = ({ data }) => {
  if (data.evento) return __canvas.input(data.evento);
  globalThis.__umbrixCanvas = data.lienzo;
  (0, eval)(data.programa);
  setTimeout(() => {
    const { ctx, width, height } = __canvas;
    if (ctx) postMessage({ dibuja: [width, height], sigue: __canvas.running });
    const reloj = setInterval(() => {
      if (__canvas.running) return;
      clearInterval(reloj);
      // Un momento para que el último dibujo llegue a la página.
      setTimeout(() => postMessage({ fin: true }), ctx ? 100 : 0);
    }, __canvas.running ? 200 : 0);
  });
};
`;

// Un Worker que nace de una dirección data: no es parte de este sitio: el código que alguien
// comparte no puede leer ni usar nada de la página, solo recibir y enviar mensajes.
const TRABAJADOR = `data:text/javascript;charset=utf-8,${encodeURIComponent(ARRANQUE)}`;

// Un lienzo que envía al programa lo que hace la persona.
function crearLienzo(worker) {
  const lienzo = document.createElement("canvas");
  lienzo.tabIndex = 0;
  lienzo.setAttribute("aria-label", "Dibujo del programa");
  const enviar = (evento) => worker.postMessage({ evento });
  const tecla = (down) => (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey || e.key === "Tab") return;
    // La página no debe moverse mientras alguien juega.
    if (e.key.startsWith("Arrow") || e.key === " ") e.preventDefault();
    enviar({ type: "key", key: e.key, down });
  };
  const raton = (down) => (e) => {
    const caja = lienzo.getBoundingClientRect();
    const [ancho, alto] = lienzo.medidas ?? [caja.width, caja.height];
    enviar({ type: "mouse", down, x: (e.clientX - caja.left) * ancho / caja.width, y: (e.clientY - caja.top) * alto / caja.height });
  };
  lienzo.addEventListener("keydown", tecla(true));
  lienzo.addEventListener("keyup", tecla(false));
  lienzo.addEventListener("blur", () => enviar({ type: "blur" }));
  lienzo.addEventListener("pointerdown", (e) => { lienzo.setPointerCapture(e.pointerId); raton(true)(e); });
  lienzo.addEventListener("pointermove", raton(undefined));
  lienzo.addEventListener("pointerup", raton(false));
  return lienzo;
}

// Compila y ejecuta. `alMostrar(texto, esError)` recibe la salida, y `alTerminar(aviso)` se
// llama una vez, con el motivo si algo la detuvo. `alDibujar(lienzo, sigue)` recibe el dibujo
// de un programa que usa lienzo. Devuelve la función que la detiene.
export function correr(fuente, alMostrar, alTerminar, alDibujar = () => {}) {
  let compilado;
  try {
    compilado = compilar(fuente);
  } catch {
    // Un fallo interno deja el módulo en un estado dudoso.
    compilado = { error: "El compilador no pudo con este programa. Recarga la página para seguir." };
  }
  if (compilado.error) {
    alMostrar(compilado.error, true);
    alTerminar("error");
    return () => {};
  }
  const programa = compilado.html.split("<script>\n")[1].split("\n</script>")[0];
  const worker = new Worker(TRABAJADOR);
  const lienzo = crearLienzo(worker);
  let reloj;
  let activo = true;
  const terminar = (motivo) => {
    if (!activo) return;
    activo = false;
    worker.terminate();
    clearTimeout(reloj);
    if (motivo) alMostrar(motivo, true);
    alTerminar(motivo);
  };
  let escrito = 0;
  worker.onmessage = ({ data }) => {
    if (!activo) return;
    if (data.fin) return terminar();
    if (data.dibuja) {
      lienzo.medidas = data.dibuja;
      // Un juego dura lo que la persona quiera; se detiene con el botón.
      if (data.sigue) clearTimeout(reloj);
      return alDibujar(lienzo, data.sigue);
    }
    const texto = data.texto ?? data.error;
    escrito += texto.length;
    alMostrar(texto, data.error !== undefined);
    if (escrito > SALIDA_MAXIMA) terminar("\nSe detuvo porque mostraba demasiado texto.");
  };
  worker.onerror = (e) => terminar(`Error al ejecutar: ${e.message}`);
  reloj = setTimeout(() => terminar("Se detuvo a los 10 segundos. ¿Hay un bucle que no termina?"), TIEMPO_MAXIMO);
  const fuera = lienzo.transferControlToOffscreen?.();
  // Lo que declara un programa evaluado queda dentro de él, y ARRANQUE necesita su lienzo.
  const completo = `${PREPARACION}\n${programa}\nglobalThis.__canvas = __canvas;`;
  worker.postMessage({ programa: completo, lienzo: fuera }, fuera ? [fuera] : []);
  return terminar;
}
