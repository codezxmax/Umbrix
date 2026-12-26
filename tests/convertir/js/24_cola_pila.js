class Pila {
  #datos = [];
  poner(x) { this.#datos.push(x); }
  sacar() { return this.#datos.pop(); }
  get tope() { return this.#datos[this.#datos.length - 1]; }
  get vacia() { return this.#datos.length === 0; }
}
const p = new Pila();
p.poner(1); p.poner("dos");
console.log(p.tope, p.sacar(), p.sacar(), p.vacia, p.sacar());
function balanceado(texto) {
  const pila = [];
  const pares = { ")": "(", "]": "[", "}": "{" };
  for (const c of texto) {
    if ("([{".includes(c)) pila.push(c);
    else if (c in pares) {
      if (pila.pop() !== pares[c]) return false;
    }
  }
  return pila.length === 0;
}
console.log(balanceado("{[()]}"), balanceado("(]"), balanceado("(("));
const grafo = { A: ["B", "C"], B: ["D"], C: ["D"], D: [] };
function recorrer(inicio) {
  const vistos = new Set([inicio]), cola = [inicio], orden = [];
  while (cola.length > 0) {
    const nodo = cola.shift();
    orden.push(nodo);
    for (const v of grafo[nodo]) {
      if (!vistos.has(v)) { vistos.add(v); cola.push(v); }
    }
  }
  return orden;
}
console.log(recorrer("A").join(" -> "));
