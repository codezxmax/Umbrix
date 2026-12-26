function* n() { let i = 0; while (true) yield i++; }
for (const x of n()) { if (x > 3) break; console.log(x); }
const [a, b] = n(); console.log(a, b);
class Arbol { constructor(v, h = []) { this.v = v; this.h = h; } *[Symbol.iterator]() { yield this.v; for (const x of this.h) yield* x; } }
console.log([...new Arbol(1, [new Arbol(2), new Arbol(3, [new Arbol(4)])])]);
const tomar = function* (it, k) { let i = 0; for (const x of it) { if (i++ >= k) return; yield x; } };
console.log([...tomar(n(), 3)]);
