class Lista {
  constructor() { this.cabeza = null; this.largo = 0; }
  agregar(valor) {
    const nodo = { valor, sig: null };
    if (this.cabeza === null) this.cabeza = nodo;
    else {
      let n = this.cabeza;
      while (n.sig) n = n.sig;
      n.sig = nodo;
    }
    this.largo += 1;
    return this;
  }
  invertir() {
    let anterior = null, actual = this.cabeza;
    while (actual) {
      const sig = actual.sig;
      actual.sig = anterior;
      anterior = actual;
      actual = sig;
    }
    this.cabeza = anterior;
  }
  aLista() {
    const r = [];
    for (let n = this.cabeza; n !== null; n = n.sig) r.push(n.valor);
    return r;
  }
}
const l = new Lista().agregar(1).agregar(2).agregar(3);
console.log(l.aLista(), l.largo);
l.invertir();
console.log(l.aLista());
