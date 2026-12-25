// Curso interactivo. Una lección está bien cuando el programa muestra lo esperado.
import { cargarCompilador, correr, pintar, prepararEditor } from "./umbrix.js";

const $ = (id) => document.getElementById(id);
const codigo = $("codigo");
const salida = $("salida");
const aviso = $("aviso");
const CLAVE = "umbrix-curso";

// `codigo` entre comillas invertidas se muestra con letra de programa.
function parrafo(texto) {
  const p = document.createElement("p");
  for (const [i, trozo] of texto.split("`").entries()) {
    if (i % 2 === 0) { p.append(trozo); continue; }
    const c = document.createElement("code");
    c.textContent = trozo;
    p.append(c);
  }
  return p;
}

function avisar(clase, ...partes) {
  aviso.className = partes.length ? `aviso ${clase}` : "";
  aviso.replaceChildren(...partes);
}

let guardado = { actual: 0, hechas: [], codigos: {} };
try { guardado = { ...guardado, ...JSON.parse(localStorage.getItem(CLAVE) ?? "{}") }; } catch { /* sin avance previo */ }
function guardar() {
  try { localStorage.setItem(CLAVE, JSON.stringify(guardado)); } catch { /* el navegador no deja guardar */ }
}

const lecciones = await (await fetch("curso.json")).json();
let actual = Math.min(Number(/^#(\d+)$/.exec(location.hash)?.[1] ?? guardado.actual + 1) - 1, lecciones.length - 1);
if (!(actual >= 0)) actual = 0;
let detener = null;

const editor = prepararEditor(codigo, $("colores"), comprobar);
codigo.addEventListener("input", () => { guardado.codigos[actual] = codigo.value; guardar(); });

function abrir(n, conFoco = true) {
  detener?.();
  actual = n;
  guardado.actual = n;
  guardar();
  history.replaceState(null, "", `#${n + 1}`);
  const leccion = lecciones[n];
  document.title = `${leccion.titulo} · Aprende Umbrix`;
  $("titulo").textContent = leccion.titulo;
  $("texto").replaceChildren(...leccion.texto.map(parrafo));
  editor.poner(guardado.codigos[n] ?? leccion.inicio);
  salida.textContent = "";
  avisar();
  $("temas").replaceChildren(...lecciones.map((l, i) => {
    const li = document.createElement("li");
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = l.titulo;
    if (guardado.hechas.includes(i)) {
      b.className = "hecha";
      b.setAttribute("aria-label", `${l.titulo}, hecha`);
    }
    if (i === n) b.setAttribute("aria-current", "step");
    b.addEventListener("click", () => abrir(i));
    li.append(b);
    return li;
  }));
  if (conFoco) $("titulo").focus({ preventScroll: true });
}

function comprobar() {
  if ($("comprobar").disabled) return;
  detener?.();
  salida.textContent = "";
  avisar();
  let texto = "";
  let fallo = false;
  const leccion = lecciones[actual];
  detener = correr(codigo.value, (trozo, esError) => {
    fallo ||= esError;
    if (!esError) texto += trozo;
    const linea = document.createElement("span");
    if (esError) linea.className = "error";
    linea.textContent = trozo;
    salida.append(linea);
  }, () => {
    detener = null;
    if (fallo) return avisar("", parrafo("El programa se detuvo. Lee el mensaje: dice en qué línea está el problema."));
    if (texto.trimEnd() !== leccion.espera) {
      const pre = document.createElement("pre");
      pre.textContent = leccion.espera;
      return avisar("", parrafo("Todavía no. Debería mostrar:"), pre);
    }
    if (!guardado.hechas.includes(actual)) { guardado.hechas.push(actual); guardar(); }
    $("temas").querySelector("[aria-current]").className = "hecha";
    const partes = [parrafo("¡Bien! Eso era.")];
    if (actual + 1 < lecciones.length) {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = `Seguir con ${lecciones[actual + 1].titulo.toLowerCase()}`;
      b.addEventListener("click", () => abrir(actual + 1));
      partes.push(b);
    } else {
      const p = document.createElement("p");
      const a = document.createElement("a");
      a.href = "./#instalar";
      a.textContent = "Instala Umbrix";
      p.append("Terminaste el curso. ", a, " para crear tus propios programas.");
      partes.push(p);
    }
    avisar("bien", ...partes);
  });
}

$("comprobar").addEventListener("click", comprobar);
$("pista").addEventListener("click", () => avisar("", parrafo(lecciones[actual].pista)));
$("solucion").addEventListener("click", () => {
  const pre = document.createElement("pre");
  pre.innerHTML = pintar(lecciones[actual].solucion);
  avisar("", parrafo("Una forma de hacerlo:"), pre);
});
$("reiniciar").addEventListener("click", () => {
  delete guardado.codigos[actual];
  abrir(actual, false);
});
addEventListener("hashchange", () => {
  const n = Number(location.hash.slice(1)) - 1;
  if (n >= 0 && n < lecciones.length && n !== actual) abrir(n);
});

abrir(actual, false);
try {
  await cargarCompilador();
  $("comprobar").disabled = false;
} catch (e) {
  avisar("", parrafo(`No se pudo cargar Umbrix: ${e.message}. Recarga la página para intentarlo otra vez.`));
}
