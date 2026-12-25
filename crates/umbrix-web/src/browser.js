// The page where a program built with `build --web` runs.
const __host = {
  name: "el navegador",
  out: document.getElementById("out"),
  write: (text) => __host.out.append(text),
  error: (text, e) => {
    const line = document.createElement("span");
    line.className = "error";
    line.textContent = text;
    __host.out.append(line);
    if (!(e instanceof __Error)) console.error(e);
  },
  input: (msg) => prompt(msg) ?? "",
  modules: {
    os: { args: () => [], name: () => "web" },
    http: {
      get: (url, headers) => __request("GET", url, undefined, headers).responseText,
      delete: (url, headers) => __request("DELETE", url, undefined, headers).responseText,
      post: (url, body, headers) => __request("POST", url, body, headers).responseText,
      put: (url, body, headers) => __request("PUT", url, body, headers).responseText,
      patch: (url, body, headers) => __request("PATCH", url, body, headers).responseText,
      request: __exchange,
    },
    get lienzo() { return __drawing; },
  },
};

function __request(method, url, body, headers) {
  const xhr = new XMLHttpRequest();
  // Synchronous on purpose: Umbrix code expects the answer as the call's result.
  xhr.open(method.toUpperCase(), url, false);
  const custom = headers instanceof Map ? [...headers] : [];
  if (body !== undefined && !custom.some(([k]) => k.toLowerCase() === "content-type")) {
    xhr.setRequestHeader("Content-Type", "application/json");
  }
  for (const [k, v] of custom) xhr.setRequestHeader(k, __text(v));
  const data = body === undefined || typeof body === "string" ? body : __jsonText(body);
  try { xhr.send(data); } catch (e) { __fail(`No se pudo conectar con '${url}': ${e.message}`); }
  return xhr;
}
function __exchange(method, url, options = new Map()) {
  const xhr = __request(method, url, options.get("body"), options.get("headers"));
  const lines = xhr.getAllResponseHeaders().trim().split("\r\n").filter(Boolean);
  return new Map([
    ["status", BigInt(xhr.status)],
    ["ok", xhr.status >= 200 && xhr.status < 300],
    ["headers", new Map(lines.map((l) => [l.slice(0, l.indexOf(":")).toLowerCase(), l.slice(l.indexOf(":") + 1).trim()]))],
    ["body", xhr.responseText],
  ]);
}

// ---------- Canvas for drawings and games ----------
// Nothing but `__openCanvas` knows where the canvas is. In a page it is an element. In a
// Worker it is an OffscreenCanvas that the page leaves in `globalThis.__umbrixCanvas`; the
// page also has to pass keys and mouse on, as plain objects, to `__canvas.input`.
const __canvas = {
  ctx: null, width: 0, height: 0, colors: new Map(), images: new Map(),
  held: new Set(), fresh: new Set(), mouse: { x: 0, y: 0, down: false, click: false },
  // The action that draws each frame. While there is one, the program goes on.
  loop: null, waiting: false, last: null,
  get running() { return this.loop !== null; },
  input(event) {
    if (event.type === "key") {
      const name = __KEYS[event.key] ?? event.key.toLowerCase();
      if (!event.down) this.held.delete(name);
      else if (!this.held.has(name)) { this.held.add(name); this.fresh.add(name); }
    } else if (event.type === "mouse") {
      const down = event.down ?? this.mouse.down;
      this.mouse = { x: event.x, y: event.y, down, click: this.mouse.click || (down && !this.mouse.down) };
    } else if (event.type === "blur") {
      this.held.clear();
      this.mouse.down = false;
    }
  },
};
const __KEYS = {
  ArrowLeft: "izquierda", ArrowRight: "derecha", ArrowUp: "arriba", ArrowDown: "abajo", " ": "espacio",
  Enter: "entrar", Escape: "escape", Backspace: "borrar", Tab: "tab", Shift: "mayus", Control: "control",
};
const __COLORS = {
  negro: "#000", blanco: "#fff", gris: "#868e96", rojo: "#e03131", naranja: "#f76707", amarillo: "#fcc419",
  verde: "#2f9e44", celeste: "#4dabf7", azul: "#1c7ed6", morado: "#7048e8", rosado: "#f06595", cafe: "#8d5524",
  transparente: "transparent",
};
const __pen = (fn) => __canvas.ctx ?? __fail(`Abre el lienzo antes de usar ${fn}(): lienzo.abrir(ancho, alto)`);
// The canvas ignores a color it does not understand, so the first time each one is tried
// from two different ones.
function __color(name) {
  const known = __canvas.colors.get(name);
  if (known) return known;
  const { ctx, colors } = __canvas;
  const color = __COLORS[__want(name, "text", "lienzo")] ?? name;
  const [a, b] = ["#000", "#fff"].map((start) => {
    ctx.fillStyle = start;
    ctx.fillStyle = color;
    return ctx.fillStyle;
  });
  if (a !== b) __fail(`Color desconocido '${name}'. Usa un nombre como "rojo" o un código como "#e03131"`);
  colors.set(name, color);
  return color;
}
// Fills the current figure, or only draws its outline if it has a width.
function __ink(ctx, color, border) {
  if (!border) {
    ctx.fillStyle = __color(color);
    ctx.fill();
  } else {
    ctx.strokeStyle = __color(color);
    ctx.lineWidth = __num(border, "lienzo");
    ctx.stroke();
  }
}
function __openCanvas(width, height, title) {
  const [w, h] = [width, height].map((n) => Number(__want(n, "int", "lienzo.abrir")));
  if (w < 1 || h < 1 || w > 8192 || h > 8192) __fail(`Un lienzo mide entre 1 y 8192 puntos por lado, no ${w} x ${h}`);
  const shared = globalThis.__umbrixCanvas;
  const canvas = shared ?? __canvas.ctx?.canvas ?? document.createElement("canvas");
  const scale = shared ? 1 : globalThis.devicePixelRatio || 1;
  canvas.width = Math.round(w * scale);
  canvas.height = Math.round(h * scale);
  const isNew = !__canvas.ctx;
  __canvas.ctx = canvas.getContext("2d");
  __canvas.ctx.setTransform(scale, 0, 0, scale, 0, 0);
  Object.assign(__canvas, { width: w, height: h });
  if (shared) return;
  canvas.style.width = `${w}px`;
  if (title !== undefined) {
    document.title = title;
    canvas.setAttribute("aria-label", title);
  }
  if (!isNew) return;
  canvas.tabIndex = 0;
  document.body.prepend(canvas);
  canvas.focus();
  const key = (down) => (e) => {
    // Shortcuts such as Ctrl+R belong to the browser, but a release always counts.
    if (down && (e.ctrlKey || e.metaKey || e.altKey) && e.key !== "Control") return;
    // The page must not scroll while someone plays.
    if (down && (e.key.startsWith("Arrow") || e.key === " ")) e.preventDefault();
    __canvas.input({ type: "key", key: e.key, down });
  };
  addEventListener("keydown", key(true));
  addEventListener("keyup", key(false));
  addEventListener("blur", () => __canvas.input({ type: "blur" }));
  const mouse = (down) => (e) => {
    const box = canvas.getBoundingClientRect();
    __canvas.input({
      type: "mouse", down,
      x: (e.clientX - box.left) * __canvas.width / box.width,
      y: (e.clientY - box.top) * __canvas.height / box.height,
    });
  };
  canvas.addEventListener("pointerdown", mouse(true));
  addEventListener("pointermove", mouse(undefined));
  addEventListener("pointerup", mouse(false));
}
const __nextFrame = globalThis.requestAnimationFrame?.bind(globalThis) ?? ((f) => setTimeout(() => f(performance.now()), 16));
function __frame(now) {
  __canvas.waiting = false;
  const { loop, last } = __canvas;
  if (!loop) return;
  // Seconds since the last frame. After a pause, such as a hidden tab, the game does not jump.
  const elapsed = last === null ? 0 : Math.min((now - last) / 1000, 0.1);
  __canvas.last = now;
  try { __call(loop, loop.params.length ? [elapsed] : []); } catch (e) {
    __canvas.loop = null;
    __showError("Error de ejecución", e);
  }
  __canvas.fresh.clear();
  __canvas.mouse.click = false;
  __settle();
  __wantFrame();
}
function __wantFrame() {
  if (__canvas.waiting || !__canvas.loop) return;
  __canvas.waiting = true;
  __nextFrame(__frame);
}
// Gives the picture once it has arrived. The ones of a Worker come through fetch.
function __picture(url) {
  const { images } = __canvas;
  if (!images.has(url)) {
    images.set(url, null);
    const failed = () => __showError("Aviso", new __Error(`No se pudo cargar la imagen '${url}'`));
    if (globalThis.__umbrixCanvas) {
      fetch(url).then((r) => r.ok ? r.blob() : Promise.reject()).then(createImageBitmap)
        .then((bitmap) => images.set(url, bitmap)).catch(failed);
    } else {
      const image = new Image();
      image.onload = () => images.set(url, image);
      image.onerror = failed;
      image.src = url;
    }
  }
  return images.get(url);
}
const __drawing = {
  abrir: __openCanvas,
  limpiar: (color = "blanco") => {
    const ctx = __pen("lienzo.limpiar");
    ctx.clearRect(0, 0, __canvas.width, __canvas.height);
    ctx.fillStyle = __color(color);
    ctx.fillRect(0, 0, __canvas.width, __canvas.height);
  },
  rectangulo: (x, y, w, h, color, border) => {
    const ctx = __pen("lienzo.rectangulo");
    ctx.beginPath();
    ctx.rect(...[x, y, w, h].map((n) => __num(n, "lienzo.rectangulo")));
    __ink(ctx, color, border);
  },
  circulo: (x, y, radius, color, border) => {
    const ctx = __pen("lienzo.circulo");
    const [cx, cy, r] = [x, y, radius].map((n) => __num(n, "lienzo.circulo"));
    ctx.beginPath();
    ctx.arc(cx, cy, Math.max(0, r), 0, Math.PI * 2);
    __ink(ctx, color, border);
  },
  linea: (x1, y1, x2, y2, color, width = 1) => {
    const ctx = __pen("lienzo.linea");
    const [a, b, c, d] = [x1, y1, x2, y2].map((n) => __num(n, "lienzo.linea"));
    ctx.beginPath();
    ctx.moveTo(a, b);
    ctx.lineTo(c, d);
    __ink(ctx, color, width);
  },
  poligono: (points, color, border) => {
    const ctx = __pen("lienzo.poligono");
    ctx.beginPath();
    for (const p of __want(points, "list", "lienzo.poligono")) {
      if (!Array.isArray(p) || p.length !== 2) __fail("Los puntos de lienzo.poligono() son pares [x, y]");
      ctx.lineTo(__num(p[0], "lienzo.poligono"), __num(p[1], "lienzo.poligono"));
    }
    ctx.closePath();
    __ink(ctx, color, border);
  },
  texto: (text, x, y, color, size = 16, align = "izquierda") => {
    const ctx = __pen("lienzo.texto");
    const sides = { izquierda: "left", centro: "center", derecha: "right" };
    ctx.textAlign = sides[align] ?? __fail(`Un texto va a la 'izquierda', al 'centro' o a la 'derecha', no '${__text(align)}'`);
    ctx.textBaseline = "top";
    ctx.font = `${__num(size, "lienzo.texto")}px system-ui, sans-serif`;
    ctx.fillStyle = __color(color);
    ctx.fillText(__text(text), __num(x, "lienzo.texto"), __num(y, "lienzo.texto"));
  },
  imagen: (url, x, y, w, h) => {
    const ctx = __pen("lienzo.imagen");
    const image = __picture(__want(url, "text", "lienzo.imagen"));
    if (!image) return false;
    const size = [w ?? image.width, h ?? image.height];
    ctx.drawImage(image, ...[x, y, ...size].map((n) => __num(n, "lienzo.imagen")));
    return true;
  },
  // A key pressed and released between two frames still counts.
  teclas: (onlyNew = false) => [...(onlyNew ? __canvas.fresh : new Set([...__canvas.held, ...__canvas.fresh]))],
  raton: () => {
    const { x, y, down, click } = __canvas.mouse;
    return new Map([["x", x], ["y", y], ["pulsado", down || click], ["clic", click]]);
  },
  animar: (f) => {
    __pen("lienzo.animar");
    if (!(f instanceof __Act)) __fail("lienzo.animar() necesita una acción, que recibe los segundos desde el cuadro anterior");
    __canvas.loop = f;
    __canvas.last = null;
    __wantFrame();
  },
  detener: () => { __canvas.loop = null; },
};
