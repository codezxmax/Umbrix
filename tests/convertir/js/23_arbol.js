class Nodo {
  constructor(valor) {
    this.valor = valor;
    this.izq = null;
    this.der = null;
  }
}
class Arbol {
  constructor() { this.raiz = null; this.cantidad = 0; }
  insertar(valor) {
    const nuevo = new Nodo(valor);
    this.cantidad++;
    if (!this.raiz) { this.raiz = nuevo; return; }
    let actual = this.raiz;
    while (true) {
      if (valor < actual.valor) {
        if (actual.izq === null) { actual.izq = nuevo; break; }
        actual = actual.izq;
      } else {
        if (actual.der === null) { actual.der = nuevo; break; }
        actual = actual.der;
      }
    }
  }
  recorrer(nodo = this.raiz, salida = []) {
    if (nodo) {
      this.recorrer(nodo.izq, salida);
      salida.push(nodo.valor);
      this.recorrer(nodo.der, salida);
    }
    return salida;
  }
  alto(nodo) {
    if (!nodo) return 0;
    return 1 + Math.max(this.alto(nodo.izq), this.alto(nodo.der));
  }
}
const a = new Arbol();
[50, 30, 70, 20, 40, 60, 80].forEach(v => a.insertar(v));
console.log(a.recorrer(), a.cantidad, a.alto(a.raiz));
