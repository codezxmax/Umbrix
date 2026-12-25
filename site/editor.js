// Editor en línea de la portada.
import { cargarCompilador, correr, prepararEditor, traducir } from "./umbrix.js";

const $ = (id) => document.getElementById(id);
const codigo = $("codigo");
const salida = $("salida");
const boton = $("ejecutar");
const dibujo = $("dibujo");
const idiomaElegido = () => document.querySelector("[name=idioma]:checked").value;

function mostrar(texto, clase = "") {
  const linea = document.createElement("span");
  linea.className = clase;
  linea.textContent = texto;
  salida.append(linea);
}

let detener = null;

function ejecutar() {
  if (boton.disabled) return;
  detener?.();
  salida.textContent = "";
  dibujo.replaceChildren();
  boton.textContent = "Detener";
  let terminado = false;
  const parar = correr(codigo.value, (texto, esError) => mostrar(texto, esError ? "error" : ""), () => {
    terminado = true;
    detener = null;
    boton.textContent = "Ejecutar";
    if (!salida.textContent && !dibujo.childElementCount) {
      mostrar("El programa terminó sin mostrar nada. Usa decir para ver un resultado.", "vacia");
    }
  }, (lienzo, sigue) => {
    dibujo.replaceChildren(lienzo);
    // Las teclas de un juego son para el juego.
    if (sigue) lienzo.focus({ preventScroll: true });
  });
  if (!terminado) detener = parar;
}

const editor = prepararEditor(codigo, $("colores"), ejecutar);

// ---------- Código inicial, ejemplos y enlaces ----------
function poner(texto) {
  editor.poner(traducir(texto, idiomaElegido()));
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

// ---------- Eventos ----------
boton.addEventListener("click", () => (detener ? detener("Detenido.") : ejecutar()));
$("ejemplo").addEventListener("change", (e) => abrirEjemplo(e.target.value));
document.querySelectorAll("[name=idioma]").forEach((r) =>
  r.addEventListener("change", () => {
    editor.poner(traducir(codigo.value, idiomaElegido()), true);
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
  editor.poner(propio);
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
