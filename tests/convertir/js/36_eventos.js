class Emisor {
  constructor() { this.oyentes = {}; }
  on(evento, f) {
    if (!this.oyentes[evento]) this.oyentes[evento] = [];
    this.oyentes[evento].push(f);
    return () => { this.oyentes[evento] = this.oyentes[evento].filter(g => g !== f); };
  }
  emit(evento, ...datos) {
    (this.oyentes[evento] || []).forEach(f => f(...datos));
    return this;
  }
}
const e = new Emisor();
const quitar = e.on("saludo", n => console.log("hola", n));
e.on("saludo", n => console.log("chao", n));
e.emit("saludo", "Ana").emit("nada");
quitar();
e.emit("saludo", "Leo");
const estado = { cuenta: 0 };
const reductor = (s, accion) => {
  switch (accion.tipo) {
    case "sumar": return { ...s, cuenta: s.cuenta + accion.n };
    case "borrar": return { ...s, cuenta: 0 };
    default: return s;
  }
};
console.log([{ tipo: "sumar", n: 5 }, { tipo: "sumar", n: 2 }, { tipo: "x" }].reduce(reductor, estado), estado);
